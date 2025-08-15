use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;

use anyhow::{Context, Result, bail};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::{ClientNode, ClientNodeId, MixId, Port, PortId, Stats, Stream};
use pod::{ChoiceType, Type};
use protocol::Connection;
use protocol::consts::Direction;
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::object;
use protocol::param;
use protocol::prop;
use protocol::{Properties, id};
use system::{EventFd, Interest, Poll, PollEvent, RecvBuf};

use crate::SharedClient;
use crate::shared::ClientMask;

const BUFFER_SAMPLES: u32 = 128;
const M_PI_M2: f32 = std::f32::consts::PI * 2.0;
const DEFAULT_RATE: u32 = 48000;
const DEFAULT_VOLUME: f32 = 0.0;
const TONE: f32 = 440.0;

struct InputBuffer {
    format: object::AudioFormat,
    buf: Vec<f32>,
}

pub struct AudioBackend {
    tick: usize,
    formats: HashMap<(Direction, PortId), object::AudioFormat>,
    accumulators: HashMap<PortId, f32>,
    inputs: HashMap<(PortId, MixId), InputBuffer>,
    stats: Stats,
    volumes: Vec<f32>,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl Send for AudioBackend {}

impl AudioBackend {
    pub fn new() -> Self {
        AudioBackend {
            tick: 0,
            formats: HashMap::new(),
            accumulators: HashMap::new(),
            inputs: HashMap::new(),
            stats: Stats::default(),
            volumes: vec![DEFAULT_VOLUME; 64],
        }
    }

    #[tracing::instrument(skip(self, node))]
    fn process(&mut self, node: &mut ClientNode) -> Result<()> {
        self.tick = self.tick.wrapping_add(1);
        node.start_process()?;

        let Some(duration) = node.duration() else {
            bail!("Clock duration is not configured on node")
        };

        for port in node.ports.inputs_mut() {
            let Some(format) = self.formats.get(&(port.direction, port.id)) else {
                continue;
            };

            if format.channels != 1 || format.format != id::AudioFormat::F32P || format.rate == 0 {
                tracing::warn!(?format, "Unsupported format on output port");
                continue;
            }

            for mix in port.mixes.iter_mut() {
                let Some(ib) = port.port_buffers.next_input(mix) else {
                    self.stats.no_input_buffer += 1;
                    continue;
                };

                let b = match self.inputs.entry((port.id, ib.mix_id())) {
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

                let buffer = ib.buffer();
                let _ = &buffer.metas[0];
                let data = &buffer.datas[0];

                unsafe {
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
                }

                ib.need_data()?;
            }
        }

        for port in node.ports.outputs_mut() {
            let Some(format) = self.formats.get(&(port.direction, port.id)) else {
                continue;
            };

            if format.channels != 1 || format.format != id::AudioFormat::F32P || format.rate == 0 {
                tracing::warn!(?format, "Unsupported format on output port");
                continue;
            }

            let Some(mut ob) = port.port_buffers.next_output(&mut port.mixes) else {
                self.stats.no_output_buffer += 1;
                continue;
            };

            let accumulator = self.accumulators.entry(port.id).or_default();

            let b = ob.buffer_mut();

            let _ = &b.metas[0];
            let data = &mut b.datas[0];

            let mut region = data.uninit_region().cast_array::<MaybeUninit<f32>>()?;
            let samples = region.len().min(duration as usize);

            let Some(volume) = self.volumes.get(port.id.index()).copied() else {
                continue;
            };

            for d in region.as_slice_mut().iter_mut().take(samples) {
                d.write(accumulator.sin() * volume);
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

            ob.have_data()?;
        }

        node.end_process()?;
        Ok(())
    }

    fn update_from_client(
        &mut self,
        client: &SharedClient,
        current_node: Option<ClientNodeId>,
        stream: &mut Stream,
    ) -> Result<()> {
        let mask = client.mask();

        if mask.is_empty() {
            return Ok(());
        }

        if mask & ClientMask::VOLUMES {
            for port_id in client.volumes() {
                let volume = client.volume(port_id);

                if let Some(volume) = volume {
                    self.volumes[port_id.index()] = volume;
                }
            }
        }

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let state = client.shared();

        if mask & ClientMask::PORTS {
            let ports = state.ports();
            let node = stream.node_mut(node_id)?;

            fn api_direction(direction: api::Direction) -> Direction {
                match direction {
                    api::Direction::Input => Direction::INPUT,
                    api::Direction::Output => Direction::OUTPUT,
                }
            }

            for (direction, shared_port_id) in client.modified_ports() {
                let port_id = PortId::new(shared_port_id.into_u32());
                let d = api_direction(direction);
                let port = node.ports.get_mut(d, port_id)?;

                if let Some(p) = ports.get(direction, shared_port_id) {
                    if port.props.get(prop::PORT_NAME) != Some(&p.name) {
                        port.props.insert(prop::PORT_NAME, &p.name);
                    }

                    if !mem::replace(&mut port.used, true) {
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port)?;
                    }

                    node.changes.insert_updated(d, port_id);
                } else {
                    if mem::replace(&mut port.used, false) {
                        port.clear();
                    }

                    node.changes.insert_removed(d, port_id);
                }
            }
        }

        if !mask.is_empty() {
            stream.node_updated(node_id);
        }

        Ok(())
    }

    /// Run the audio backend asynchronously.
    pub fn run(
        &mut self,
        shutdown: &EventFd,
        notify: &EventFd,
        client: &SharedClient,
    ) -> Result<()> {
        let mut poll = Poll::new()?;

        let mut c = Connection::open()?;
        c.set_nonblocking(true)?;

        let mut properties = Properties::new();
        properties.insert(prop::APPLICATION_NAME, "livemix");

        let mut stream = Stream::new(c, properties)?;

        let shutdown_token = stream.token()?;
        poll.add(shutdown.as_raw_fd(), shutdown_token, Interest::READ)?;

        let notify_token = stream.token()?;
        poll.add(notify.as_raw_fd(), notify_token, Interest::READ)?;

        let mut events = [PollEvent::EMPTY; 4];
        let mut recv = RecvBuf::new();

        let mut current_node = None;

        loop {
            while let Some(ev) = stream.run(&mut poll, &mut recv)? {
                match ev {
                    StreamEvent::Started => {
                        let mut properties = Properties::new();

                        properties.insert(prop::NODE_NAME, "livemix");
                        properties.insert(prop::NODE_DESCRIPTION, "Livemix I/O node");
                        properties.insert(prop::MEDIA_CLASS, "Audio/Duplex");
                        properties.insert(prop::MEDIA_TYPE, "Audio");
                        properties.insert(prop::MEDIA_CATEGORY, "Duplex");
                        properties.insert(prop::MEDIA_ROLE, "DSP");

                        stream.create_object("client-node", &properties)?;
                    }
                    StreamEvent::ObjectCreated(kind) => match kind {
                        ObjectKind::Node(node_id) => {
                            let node = stream.node_mut(node_id)?;
                            node.params.set_writable(id::Param::PROPS);
                            node.ports.resize(Direction::INPUT, 64)?;
                            node.ports.resize(Direction::OUTPUT, 64)?;
                            stream.client_node_set_active(node_id, true)?;
                            current_node = Some(node_id);
                            client.initialize();
                            self.update_from_client(&client, current_node, &mut stream)?;
                        }
                        _ => {
                            bail!("Unsupported object kind {kind:?}");
                        }
                    },
                    StreamEvent::Process(node) => {
                        let node = stream.node_mut(node)?;
                        self.process(node).context("Processing node")?;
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
                                    self.formats.insert((direction, port_id), audio_format);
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
                        tracing::trace!("Removed format parameter from port {direction}/{port_id}");
                        self.formats.remove(&(direction, port_id));
                    }
                    _ => {
                        // Other events, ignore.
                    }
                }
            }

            let n = poll.poll(&mut events)?;

            for &e in &events[..n] {
                if e.interest.is_error() || e.interest.is_hup() {
                    bail!(
                        "File descriptor with token {:?} and interest {:?} unexpectedly errored or huped",
                        e.token,
                        e.interest
                    );
                }

                if e.token == shutdown_token {
                    let n = shutdown.read()?;
                    if n > 0 {
                        tracing::info!("Received shutdown signal, shutting down");
                        return Ok(());
                    }
                }

                if e.token == notify_token {
                    let n = notify.read()?;

                    if n > 0 {
                        self.update_from_client(client, current_node, &mut stream)?;
                        continue;
                    }
                }

                stream.drive(&mut recv, e)?;
            }
        }
    }
}

fn add_port_params(port: &mut Port) -> Result<()> {
    port.params.clear();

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
                        id::AudioFormat::S16,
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
