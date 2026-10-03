use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::{ClientNode, Direction, MixId, Port, PortId, Stats};
use pod::{ChoiceType, Type};
use protocol::Connection;
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::object;
use protocol::param;
use protocol::prop;
use protocol::{Properties, id};
use system::{Interest, Poll, PollEvent, RecvBuf, TimerFd};

const BUFFER_SAMPLES: u32 = 128;
const M_PI_M2: f32 = std::f32::consts::PI * 2.0;
const DEFAULT_RATE: u32 = 48000;
const DEFAULT_VOLUME: f32 = 0.1;
const TONE: f32 = 440.0;

struct InputBuffer {
    format: object::AudioFormat,
    buf: Vec<f32>,
}

/// A plain 32-bit-float WAV this debug tool writes its capture to, appending
/// across ticks rather than rewriting the whole file each time. No RF64: a
/// capture here is a short test clip, nowhere near WAV's 4 GiB ceiling.
struct SineWav {
    file: File,
    channels: u16,
    rate: u32,
    data_bytes: u64,
}

impl SineWav {
    const HEADER_LEN: u64 = 44;

    fn create(path: &Path, channels: u16, rate: u32) -> Result<Self> {
        let mut file = File::create(path)?;
        Self::write_header(&mut file, channels, rate, 0)?;
        Ok(Self {
            file,
            channels,
            rate,
            data_bytes: 0,
        })
    }

    /// The file at `path`, positioned to append, if it is a WAV this same
    /// writer could have produced. `Ok(None)` for anything else -- missing,
    /// too short, or not the shape this writer understands -- which the
    /// caller treats as reason to start fresh rather than as an error.
    fn open(path: &Path) -> Result<Option<Self>> {
        let mut file = match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };

        let mut header = [0u8; Self::HEADER_LEN as usize];

        if file.read_exact(&mut header).is_err() {
            return Ok(None);
        }

        if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" || &header[36..40] != b"data" {
            return Ok(None);
        }

        let format_tag = u16::from_le_bytes([header[20], header[21]]);
        let channels = u16::from_le_bytes([header[22], header[23]]);
        let rate = u32::from_le_bytes(header[24..28].try_into().unwrap());
        let bits = u16::from_le_bytes([header[34], header[35]]);

        if format_tag != 3 || bits != 32 {
            return Ok(None);
        }

        let data_bytes = u64::from(u32::from_le_bytes(header[40..44].try_into().unwrap()));
        file.seek(SeekFrom::Start(Self::HEADER_LEN + data_bytes))?;

        Ok(Some(Self {
            file,
            channels,
            rate,
            data_bytes,
        }))
    }

    fn matches(&self, channels: u16, rate: u32) -> bool {
        self.channels == channels && self.rate == rate
    }

    fn spec(&self) -> (u16, u32) {
        (self.channels, self.rate)
    }

    fn write_sample(&mut self, sample: f32) -> Result<()> {
        self.file.write_all(&sample.to_le_bytes())?;
        self.data_bytes += 4;
        Ok(())
    }

    /// Samples written so far.
    fn len(&self) -> u64 {
        self.data_bytes / 4
    }

    fn finalize(mut self) -> Result<()> {
        Self::write_header(&mut self.file, self.channels, self.rate, self.data_bytes)?;
        self.file.flush()?;
        Ok(())
    }

    fn write_header(file: &mut File, channels: u16, rate: u32, data_bytes: u64) -> Result<()> {
        let block_align = channels * 4;
        let byte_rate = rate * u32::from(block_align);
        let riff_size = 36 + data_bytes as u32;

        file.seek(SeekFrom::Start(0))?;
        file.write_all(b"RIFF")?;
        file.write_all(&riff_size.to_le_bytes())?;
        file.write_all(b"WAVE")?;
        file.write_all(b"fmt ")?;
        file.write_all(&16u32.to_le_bytes())?;
        file.write_all(&3u16.to_le_bytes())?;
        file.write_all(&channels.to_le_bytes())?;
        file.write_all(&rate.to_le_bytes())?;
        file.write_all(&byte_rate.to_le_bytes())?;
        file.write_all(&block_align.to_le_bytes())?;
        file.write_all(&32u16.to_le_bytes())?;
        file.write_all(b"data")?;
        file.write_all(&(data_bytes as u32).to_le_bytes())?;
        file.seek(SeekFrom::End(0))?;
        Ok(())
    }
}

struct ExampleApplication {
    tick: usize,
    formats: HashMap<(Direction, PortId), object::AudioFormat>,
    accumulators: HashMap<PortId, f32>,
    inputs: HashMap<(PortId, MixId), InputBuffer>,
    stats: Stats,
}

impl ExampleApplication {
    #[tracing::instrument(skip(self, node))]
    fn process(&mut self, node: &mut ClientNode) -> Result<()> {
        self.tick = self.tick.wrapping_add(1);

        // A cycle we were not triggered for is not ours to run, and not ours to
        // end either; wait for the next wakeup.
        if !node.start_process(&mut self.stats)? {
            return Ok(());
        }

        let Some(duration) = node.duration() else {
            bail!("Clock duration is not configured on node")
        };

        // This example uses synchronous buffer areas, so the cycle only matters
        // for async areas; pass it through for correctness regardless.
        let cycle = node.clock().map(|c| c.cycle).unwrap_or(0);

        for port in node.ports.input_ports() {
            let Some(format) = self.formats.get(&(port.direction, port.id)) else {
                continue;
            };

            if format.channels != 1 || format.format != id::AudioFormat::F32P || format.rate == 0 {
                tracing::warn!(?format, "Unsupported format on output port");
                continue;
            }

            for mix in port.mixes() {
                if !mix.have_data(cycle) {
                    continue;
                }

                let ib = mix.next_input(cycle)?;

                let b = match self.inputs.entry((port.id, mix.id())) {
                    Entry::Occupied(mut e) => {
                        if e.get().format != *format {
                            e.get_mut().buf.clear();
                            e.get_mut().format = format.clone();
                        }

                        e.into_mut()
                    }
                    Entry::Vacant(e) => e.insert(InputBuffer {
                        format: format.clone(),
                        buf: Vec::with_capacity(duration as usize),
                    }),
                };

                unsafe {
                    let buffer = ib.buffer();
                    let _ = &buffer.metas[0];
                    let data = &buffer.datas[0];

                    let Some(region) = data.valid_region() else {
                        bail!("No valid memory region");
                    };

                    let region = region.cast_array::<f32>()?;

                    b.buf.reserve(region.len());

                    b.buf
                        .as_mut_ptr()
                        .add(b.buf.len())
                        .copy_from_nonoverlapping(region.as_ptr(), region.len());

                    b.buf.set_len(b.buf.len() + region.len());
                    ib.need_data();
                }
            }
        }

        for port in node.ports.output_ports() {
            let Some(format) = self.formats.get(&(port.direction, port.id)) else {
                continue;
            };

            if format.channels != 1 || format.format != id::AudioFormat::F32P || format.rate == 0 {
                tracing::warn!(?format, "Unsupported format on output port");
                continue;
            }

            let ob = port.next_output(cycle)?;

            let accumulator = self.accumulators.entry(port.id).or_default();

            let b = ob.buffer();

            let _ = &b.metas[0];
            let data = &b.datas[0];

            let mut region = data.uninit_region().cast_array::<MaybeUninit<f32>>()?;
            let samples = region.len().min(duration as usize);

            // SAFETY: the reserved output buffer is exclusively held until
            // publication below, and MaybeUninit permits unwritten samples.
            for d in unsafe { region.as_slice_mut() }.iter_mut().take(samples) {
                d.write(accumulator.sin() * DEFAULT_VOLUME);
                *accumulator += M_PI_M2 * TONE / format.rate as f32;

                if *accumulator >= M_PI_M2 {
                    *accumulator -= M_PI_M2;
                }
            }

            data.write_chunk(ffi::Chunk {
                size: u32::try_from(samples.saturating_mul(mem::size_of::<f32>()))
                    .unwrap_or(u32::MAX),
                offset: 0,
                stride: 4,
                flags: ChunkFlags::NONE,
            });

            ob.have_data();
        }

        node.end_process(&mut self.stats)?;
        Ok(())
    }

    /// Process client.
    #[tracing::instrument(skip_all)]
    pub fn tick(&mut self) -> Result<()> {
        for (&(port_id, mix_id), b) in &mut self.inputs {
            if b.format.format != id::AudioFormat::F32P {
                b.buf.clear();
                continue;
            }

            let channels = b.format.channels as u16;
            let rate = b.format.rate;

            if !b.buf.is_empty() {
                let file = PathBuf::from(format!("capture_{port_id}_{mix_id}.wav"));

                let mut writer = 'writer: {
                    if let Some(existing) = SineWav::open(&file)? {
                        if existing.matches(channels, rate) {
                            break 'writer existing;
                        }

                        tracing::warn!(
                            ?file,
                            existing = ?existing.spec(),
                            wanted = ?(channels, rate),
                            "File format mismatch, overwriting"
                        );
                    }

                    SineWav::create(&file, channels, rate)?
                };

                let mut samples = 0;
                let mut sum = 0.0;

                for sample in b.buf.drain(..) {
                    writer.write_sample(sample)?;
                    sum += sample;
                    samples += 1;
                }

                tracing::warn!(?file, samples, sum, len = writer.len(), "Wrote");
                writer.finalize()?;
            }
        }

        self.stats.report();
        Ok(())
    }
}

pub(crate) fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let poll = Poll::new()?;

    let c = Connection::open()?;
    c.set_nonblocking(true)?;

    let timer = TimerFd::new()?;
    timer.set_nonblocking(true)?;
    timer.set_interval(Duration::from_secs(10))?;

    let mut properties = Properties::new();
    properties.insert(prop::APPLICATION_NAME, "livemix");

    let mut stream = client::Stream::new(c, properties)?;

    let timer_token = stream.token()?;
    poll.add(timer.as_raw_fd(), timer_token, Interest::READ)?;

    let mut events = [PollEvent::EMPTY; 4];
    let mut recv = RecvBuf::new();

    let stats = Stats::default();

    let mut app = ExampleApplication {
        tick: 0,
        formats: HashMap::new(),
        accumulators: HashMap::new(),
        inputs: HashMap::new(),
        stats,
    };

    loop {
        while let Some(ev) = stream.run(&poll, &mut recv)? {
            match ev {
                StreamEvent::Started => {
                    let mut properties = Properties::new();

                    properties.insert(prop::NODE_NAME, "livemix");
                    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
                    properties.insert(prop::MEDIA_CLASS, "Audio/Duplex");
                    properties.insert(prop::MEDIA_TYPE, "Audio");
                    properties.insert(prop::MEDIA_CATEGORY, "Duplex");
                    properties.insert(prop::MEDIA_ROLE, "DSP");

                    stream.create_object("client-node", &properties)?;
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        let node = stream.node_mut(node_id)?;

                        node.params.set_writable(id::Param::ENUM_FORMAT);
                        node.params.set_writable(id::Param::FORMAT);
                        node.params.set_writable(id::Param::PROP_INFO);
                        node.params.set_writable(id::Param::PROPS);
                        node.params.set_writable(id::Param::ENUM_PORT_CONFIG);
                        node.params.set_writable(id::Param::PORT_CONFIG);
                        node.params.set_writable(id::Param::LATENCY);
                        node.params.set_writable(id::Param::PROCESS_LATENCY);
                        node.params.set_writable(id::Param::TAG);

                        let port = node.ports.insert(Direction::Input)?;
                        port.props.insert(prop::PORT_NAME, "input");
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port)?;

                        let port = node.ports.insert(Direction::Output)?;
                        port.props.insert(prop::PORT_NAME, "output");
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port)?;

                        stream.client_node_set_active(node_id, true)?;
                    }
                    _ => {
                        bail!("Unsupported object kind {kind:?}");
                    }
                },
                StreamEvent::Process(node) => {
                    let node = stream.node_mut(node)?;
                    app.process(node).context("Processing node")?;
                }
                StreamEvent::SetPortParam(SetPortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    let node = stream.node(node_id)?;
                    let port = node.ports.get(direction, port_id)?;

                    if let [param] = port.params.get(id::Param::FORMAT) {
                        let format = param.value.as_ref().read::<object::Format>()?;

                        match format.media_type {
                            id::MediaType::AUDIO => {
                                let audio_format =
                                    param.value.as_ref().read::<object::AudioFormat>()?;
                                app.formats.insert((direction, port_id), audio_format);
                            }
                            other => {
                                tracing::error!(?other, "Unsupported media type on port");
                            }
                        }
                    }
                }
                StreamEvent::RemovePortParam(RemovePortParamEvent {
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    tracing::info!("Removed format parameter from port {direction}/{port_id}");
                    app.formats.remove(&(direction, port_id));
                }
                _ => {
                    // Other events, ignore.
                }
            }
        }

        let n = poll.poll(&mut events, -1)?;

        for &e in &events[..n] {
            if e.interest.is_error() || e.interest.is_hup() {
                bail!(
                    "File descriptor with token {:?} and interest {:?} unexpectedly errored or huped",
                    e.token,
                    e.interest
                );
            }

            if e.token == timer_token {
                if e.interest.is_read() {
                    timer.read().context("reading the timer")?;
                    app.tick()?;
                }

                continue;
            }

            stream.drive(&mut recv, e)?;
        }
    }
}

fn add_port_params(port: &mut Port) -> Result<()> {
    let mut pod = pod::array();

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::FORMAT,
        id::Param::ENUM_FORMAT,
        |obj| {
            obj.property(id::Format::MEDIA_TYPE)
                .write(id::MediaType::AUDIO)?;
            obj.property(id::Format::MEDIA_SUB_TYPE)
                .write(id::MediaSubType::DSP)?;
            obj.property(id::Format::AUDIO_FORMAT).write_choice(
                ChoiceType::ENUM,
                Type::ID,
                |choice| {
                    choice.write((
                        id::AudioFormat::F32,
                        id::AudioFormat::F32,
                        id::AudioFormat::F32P,
                    ))
                },
            )?;
            obj.property(id::Format::AUDIO_CHANNELS).write(1)?;
            obj.property(id::Format::AUDIO_RATE).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |c| c.write((DEFAULT_RATE, 44100, 48000)),
            )?;
            Ok(())
        },
    )?)?;

    port.params.push(pod.clear_mut().embed(param::Meta {
        ty: id::Meta::HEADER,
        size: mem::size_of::<ffi::MetaHeader>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::BUFFERS,
        size: mem::size_of::<ffi::IoBuffers>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::CLOCK,
        size: mem::size_of::<ffi::IoClock>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::POSITION,
        size: mem::size_of::<ffi::IoPosition>(),
    })?)?;

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::PARAM_BUFFERS,
        id::Param::BUFFERS,
        |obj| {
            obj.property(id::ParamBuffers::BUFFERS).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| choice.write((1, 1, 32)),
            )?;

            obj.property(id::ParamBuffers::BLOCKS).write(1i32)?;

            obj.property(id::ParamBuffers::SIZE).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| {
                    choice.write((BUFFER_SAMPLES * mem::size_of::<f32>() as u32, 32, i32::MAX))
                },
            )?;

            obj.property(id::ParamBuffers::STRIDE)
                .write(mem::size_of::<f32>())?;
            Ok(())
        },
    )?)?;

    port.params.set_writable(id::Param::FORMAT);
    Ok(())
}
