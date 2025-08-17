use std::collections::{HashMap, VecDeque};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::sync::mpsc::Receiver;
use tokio::sync::mpsc::Sender;

use anyhow::{Context, Result, anyhow, bail};
use bittle::{Bits, BitsMut};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::{ClientNode, ClientNodeId, Port, PortId, PortOutputBuffer, Stats, Stream};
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
use crate::shared::{ClientEvent, Sampling};

const BUFFER_SAMPLES: u32 = 128;
const DEFAULT_RATE: u32 = 48000;

struct Output<'a> {
    port_id: PortId,
    ob: Option<PortOutputBuffer<'a>>,
    written: bool,
    samples: usize,
    gain: f32,
}

pub struct AudioBackend {
    tick: usize,
    formats: HashMap<(Direction, PortId), object::AudioFormat>,
    stats: Stats,
    input_gains: Vec<f32>,
    input_muted: Vec<bool>,
    output_gains: Vec<f32>,
    output_muted: Vec<bool>,
    to_port: HashMap<(api::Direction, api::PortUuid), PortId>,
    routes: Box<[u64; 64]>,
    input_samples: Vec<f32>,
    output_samples: Vec<f32>,
    input_queue: VecDeque<PortId>,
    output_queue: VecDeque<PortId>,
    // Buffer used to sum all input channels when mixing.
    input_mix: Vec<f32>,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl Send for AudioBackend {}

impl AudioBackend {
    pub fn new() -> Self {
        AudioBackend {
            tick: 0,
            formats: HashMap::new(),
            stats: Stats::default(),
            input_gains: Vec::new(),
            input_muted: Vec::new(),
            output_gains: Vec::new(),
            output_muted: Vec::new(),
            to_port: HashMap::new(),
            routes: Box::new([0; 64]),
            input_samples: vec![0.0; 64],
            output_samples: vec![0.0; 64],
            input_queue: VecDeque::new(),
            output_queue: VecDeque::new(),
            input_mix: Vec::new(),
        }
    }

    fn format_matches(&self, port: &Port) -> bool {
        let Some(f) = self.formats.get(&(port.direction, port.id)) else {
            return false;
        };

        if f.channels != 1
            || !matches!(f.format, id::AudioFormat::F32P | id::AudioFormat::F32)
            || f.rate == 0
        {
            return false;
        }

        true
    }

    fn handle_input(
        &mut self,
        port: &Port,
        duration: u64,
        outputs: &mut [Output<'_>],
    ) -> Result<()> {
        self.input_mix.clear();

        for mix in port.mixes() {
            let ib = mix.next_input()?;

            let buffer = ib.buffer();
            let data = &buffer.datas[0];

            // SAFETY: Since this is an input buffer, we assume that it is
            // valid.
            let valid_region = unsafe { data.valid_region() };

            let Some(input_region) = valid_region else {
                bail!("No valid memory region");
            };

            let input_region = input_region.cast_array::<f32>()?;
            let input = input_region.as_slice();

            if self.input_mix.is_empty() {
                self.input_mix.extend_from_slice(input);
            } else {
                if self.input_mix.len() < input.len() {
                    self.input_mix.resize(input.len(), 0.0);
                }

                for (o, s) in self.input_mix.iter_mut().zip(input) {
                    *o += *s;
                }
            }

            unsafe {
                ib.need_data();
            }
        }

        let input_gain = if let Some(volume) = self.input_gains.get(port.id.index()) {
            *volume
        } else {
            1.0
        };

        'skip: {
            if let Some(true) = self.input_muted.get(port.id.index()) {
                break 'skip;
            }

            let line = self
                .routes
                .get(port.id.index())
                .copied()
                .unwrap_or_default();

            for id in line.iter_ones() {
                let Some(output) = outputs.get_mut(id as usize) else {
                    continue;
                };

                let Some(ob) = &output.ob else {
                    continue;
                };

                let gain = input_gain * output.gain;

                let output_buffer = ob.buffer();
                let output_data = &output_buffer.datas[0];

                let output_region = output_data
                    .uninit_region()
                    .cast_array::<MaybeUninit<f32>>()?;

                let samples = output_region
                    .len()
                    .min(self.input_mix.len())
                    .min(duration as usize);

                let mut output_region = unsafe { output_region.size_unchecked(samples) };

                if output.written {
                    // SAFETY: Since it is marked as written, the region must be valid.
                    let mut output_region = unsafe { output_region.cast_array_unchecked::<f32>() };

                    for (o, i) in output_region.as_slice_mut().iter_mut().zip(&self.input_mix) {
                        *o += *i * gain;
                    }

                    output.samples = output.samples.min(samples);
                } else {
                    for (o, i) in output_region.as_slice_mut().iter_mut().zip(&self.input_mix) {
                        o.write(*i * gain);
                    }

                    output.written = true;
                    output.samples = output.samples.min(samples);
                }
            }
        };

        if let Some(o) = self.input_samples.get_mut(port.id.index()) {
            let mut s = 0.0;

            for v in &self.input_mix {
                let v = (*v * input_gain).abs();

                if v > s {
                    s = v;
                }
            }

            *o = s;
        }

        Ok(())
    }

    fn handle_output(
        &mut self,
        output: &mut Output<'_>,
        ob: PortOutputBuffer<'_>,
        duration: u64,
    ) -> Result<()> {
        let mut s = 0.0;

        let b = ob.buffer();
        let data = &b.datas[0];

        let mut output_region;

        if !output.written {
            let mut uninit_output_region = data.uninit_region().cast_array::<MaybeUninit<f32>>()?;

            let samples = uninit_output_region.len().min(duration as usize);

            for s in uninit_output_region.as_slice_mut().iter_mut().take(samples) {
                s.write(0.0);
            }

            output_region = unsafe {
                uninit_output_region
                    .cast_array_unchecked::<f32>()
                    .size_unchecked(samples)
            };

            output.samples = samples;
            output.written = true;
        } else {
            output_region = unsafe {
                data.uninit_region()
                    .cast_array::<f32>()?
                    .size_unchecked(output.samples)
            };
        }

        for v in output_region.as_slice().iter().map(|s| s.abs()) {
            if v > s {
                s = v;
            }
        }

        if let Some(true) = self.output_muted.get(output.port_id.index()) {
            for s in output_region.as_slice_mut().iter_mut() {
                *s = 0.0;
            }
        }

        if output.samples < duration as usize {
            self.stats.duration_underwrites += 1;
        }

        data.write_chunk(ffi::Chunk {
            size: u32::try_from(output.samples.saturating_mul(mem::size_of::<f32>()))
                .unwrap_or(u32::MAX),
            offset: 0,
            stride: 4,
            flags: ChunkFlags::NONE,
        });

        ob.have_data();

        if let Some(o) = self.output_samples.get_mut(output.port_id.index()) {
            *o = s;
        }

        Ok(())
    }

    #[tracing::instrument(skip(self, node))]
    fn process(&mut self, node: &ClientNode) -> Result<()> {
        let mut outputs = Vec::with_capacity(node.ports.output_ports().len());

        self.tick = self.tick.wrapping_add(1);
        node.start_process(&mut self.stats)?;

        let Some(duration) = node.duration() else {
            bail!("Clock duration is not configured on node")
        };

        for port in node.ports.output_ports() {
            outputs.push(Output {
                port_id: port.id,
                ob: None,
                written: false,
                samples: usize::MAX,
                gain: self
                    .output_gains
                    .get(port.id.index())
                    .copied()
                    .unwrap_or(1.0),
            });

            if !self.format_matches(port) {
                continue;
            }

            self.output_queue.push_back(port.id);
        }

        for port in node.ports.input_ports() {
            if !self.format_matches(port) {
                if let Some(o) = self.input_samples.get_mut(port.id.index()) {
                    *o = 0.0;
                }

                continue;
            }

            self.input_queue.push_back(port.id);
        }

        let mut last = None;

        loop {
            let mut limit = self.output_queue.len();
            while limit > 0
                && let Some(port_id) = self.output_queue.pop_front()
            {
                limit -= 1;
                let port = node.ports.output_port(port_id)?;

                let Some(output) = outputs.get_mut(port.id.index()) else {
                    continue;
                };

                // Some output ports will be clobbered by having no free buffers,
                // since they *depend* on input ports being processed first. So if
                // the cause is no free buffers, defer their processing.
                let ob = match port.next_output() {
                    Ok(ob) => ob,
                    Err(e) if e.no_free_buffer() => {
                        self.output_queue.push_back(port.id);
                        continue;
                    }
                    Err(e) => return Err(anyhow!(e)),
                };

                output.ob = Some(ob);
            }

            let mut limit = self.input_queue.len();

            while limit > 0
                && let Some(port_id) = self.input_queue.pop_front()
            {
                limit -= 1;
                let port = node.ports.input_port(port_id)?;

                if !port.mixes().all(|m| m.have_data()) {
                    self.input_queue.push_back(port.id);
                    continue;
                }

                self.handle_input(port, duration, &mut outputs)?;
            }

            // Do one round of output processing, but only to output buffers which
            // have been written to so that they can be re-routed internally if
            // necessary.
            for output in outputs.iter_mut().filter(|o| o.written) {
                if let Some(ob) = output.ob.take() {
                    self.handle_output(output, ob, duration)?;
                }
            }

            if let Some((input_len, output_len)) = last {
                if input_len == self.input_queue.len() && output_len == self.output_queue.len() {
                    break;
                }
            }

            if self.output_queue.is_empty() && self.input_queue.is_empty() {
                break;
            }

            last = Some((self.input_queue.len(), self.output_queue.len()));
        }

        // Finally process the remaining input ports.
        while let Some(port_id) = self.input_queue.pop_front() {
            if let Some(o) = self.input_samples.get_mut(port_id.index()) {
                *o = 0.0;
            }
        }

        for mut output in outputs.drain(..) {
            if let Some(ob) = output.ob.take() {
                self.handle_output(&mut output, ob, duration)?;
            }
        }

        node.end_process(&mut self.stats)?;
        Ok(())
    }

    fn update_from_client(
        &mut self,
        client: &SharedClient,
        current_node: Option<ClientNodeId>,
        stream: &mut Stream,
    ) -> Result<()> {
        fn api_direction(direction: api::Direction) -> Direction {
            match direction {
                api::Direction::Input => Direction::INPUT,
                api::Direction::Output => Direction::OUTPUT,
            }
        }

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let mut changed = false;

        while let Some(ev) = client.next() {
            changed = true;

            match ev {
                ClientEvent::PortUpdated(direction, port_uuid) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();
                    let node = stream.node_mut(node_id)?;

                    let Some(p) = ports.get(direction, port_uuid) else {
                        // Port has already been removed.
                        continue;
                    };

                    let local_id = if let Some(local_id) =
                        self.to_port.get(&(direction, port_uuid)).copied()
                    {
                        let port = node.ports.get_mut(api_direction(direction), local_id)?;

                        if port.props.get(prop::PORT_NAME) != Some(&p.name) {
                            port.props.insert(prop::PORT_NAME, &p.name);
                        }

                        local_id
                    } else {
                        let port = node.ports.insert(api_direction(direction))?;

                        port.props.insert(prop::PORT_NAME, &p.name);
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port)?;

                        self.to_port.insert((direction, port_uuid), port.id);
                        port.id
                    };

                    let (gains, muted) = match direction {
                        api::Direction::Input => (&mut self.input_gains, &mut self.input_muted),
                        api::Direction::Output => (&mut self.output_gains, &mut self.output_muted),
                    };

                    if gains.len() <= local_id.index() {
                        gains.resize(local_id.index() + 1, 0.0);
                        muted.resize(local_id.index() + 1, false);
                    }

                    gains[local_id.index()] = p.volume;
                    muted[local_id.index()] = p.mute;
                }
                ClientEvent::PortRemoved(direction, port_id) => {
                    let Some(local_id) = self.to_port.remove(&(direction, port_id)) else {
                        continue;
                    };

                    let node = stream.node_mut(node_id)?;
                    let _port = node.ports.remove(api_direction(direction), local_id)?;
                    // TODO: Free stuff related to port.
                }
                ClientEvent::LinkAdded(from, to) => {
                    let Some(from) = self.to_port.get(&(api::Direction::Input, from)) else {
                        continue;
                    };

                    let Some(to) = self.to_port.get(&(api::Direction::Output, to)) else {
                        continue;
                    };

                    if let Some(line) = self.routes.get_mut(from.index()) {
                        line.set_bit(to.index() as u32);
                    }
                }
                ClientEvent::LinkRemoved(from, to) => {
                    let Some(from) = self.to_port.get(&(api::Direction::Input, from)) else {
                        continue;
                    };

                    let Some(to) = self.to_port.get(&(api::Direction::Output, to)) else {
                        continue;
                    };

                    if let Some(line) = self.routes.get_mut(from.index()) {
                        line.clear_bit(to.index() as u32);
                    }
                }
            }
        }

        if changed {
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
        sampling_return: Receiver<Sampling>,
        sampling_send: Sender<Sampling>,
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
                        let node = stream.node(node)?;
                        self.process(node).context("Processing node")?;

                        if let Ok(mut sampling) = sampling_return.try_recv() {
                            sampling.inputs.clear();
                            sampling.inputs.extend(self.input_samples.iter().copied());

                            sampling.outputs.clear();
                            sampling.outputs.extend(self.output_samples.iter().copied());

                            _ = sampling_send.try_send(sampling);
                        }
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
                    choice.write((
                        BUFFER_SAMPLES * mem::size_of::<f32>() as u32,
                        8192,
                        i32::MAX,
                    ))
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
