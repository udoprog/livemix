use std::collections::{HashMap, VecDeque};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::slice;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use anyhow::{Context, Result, anyhow, bail};
// `client::PortId` (a pipewire buffer/port index) and the local `BusId` index
// type share the bare `Id` names, so the api identifiers are aliased here.
use api::{BusId as ApiBusId, Link, PortId as ApiPortId, SampleTarget};
use bittle::{Bits, BitsMut};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::{ClientNode, ClientNodeId, Direction, Port, PortId, PortOutputBuffer, Stats, Stream};
use pod::{ChoiceType, Type};
use protocol::Connection;
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::object;
use protocol::param;
use protocol::prop;
use protocol::{Properties, id};
use system::{EventFd, Interest, Poll, PollEvent, RecvBuf, Token};
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc::Sender;

use crate::SharedClient;
use crate::gain_smoother::{DEFAULT_SMOOTHING_NANOS, GainSmoother};
use crate::shared::{AtomicState, ClientEvent, Sampling, Timings};

const TIMING_SAMPLES: usize = 128;
const WANTED_BUFFER_SAMPLES: u32 = 128;
const WANTED_DEFAULT_RATE: u32 = 48000;
// Fallback wall-clock time of a process cycle, used when the driver clock rate
// is not yet available so gains still converge instead of stalling.
const FALLBACK_CYCLE_NANOS: u64 = DEFAULT_SMOOTHING_NANOS;

struct Output<'a> {
    port_id: PortId,
    ob: Option<PortOutputBuffer<'a>>,
    // The number of samples that have been initialized.
    init: usize,
    gain: f32,
}

#[derive(Default, Clone)]
pub struct PortData {
    id: ApiPortId,
    gain: GainSmoother,
    mute: bool,
    solo: bool,
    /// Lock-free handle to the shared control state (gain/mute/solo), polled
    /// once per process cycle instead of reacting to per-change events.
    control: Option<Arc<AtomicState>>,
    /// Samples collected.
    samples: Vec<f32>,
    /// The audio format associated with the port.
    format: Option<object::AudioFormat>,
}

impl PortData {
    fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.gain.reset(1.0);
        self.mute = false;
        self.solo = false;
        self.control = None;
        self.samples.clear();
    }
}

pub struct AudioBackend<'a, P> {
    inner: Processor,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a EventFd,
    notify: &'a EventFd,
    client: &'a SharedClient,
    sampling_return: Receiver<Sampling>,
    sampling_send: Sender<Sampling>,
    current_node: Option<ClientNodeId>,
    events: [PollEvent; 4],
    recv: RecvBuf,
    stream: Stream,
    poll: P,
    n: usize,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl<P> Send for AudioBackend<'_, P> {}

/// Trait for coercing something into a [`Poll`] reference.
pub trait AsPoll {
    fn as_poll(&self) -> &Poll;
}

impl AsPoll for AsyncFd<Poll> {
    #[inline]
    fn as_poll(&self) -> &Poll {
        AsyncFd::get_ref(self)
    }
}

impl AsPoll for Poll {
    #[inline]
    fn as_poll(&self) -> &Poll {
        self
    }
}

impl<'a, P> AudioBackend<'a, P>
where
    P: AsPoll,
{
    fn new_inner(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
        sampling_return: Receiver<Sampling>,
        sampling_send: Sender<Sampling>,
        poll: P,
    ) -> Result<Self> {
        let c = Connection::open()?;
        c.set_nonblocking(true)?;

        let mut properties = Properties::new();
        properties.insert(prop::APPLICATION_NAME, "livemix");

        let mut stream = Stream::new(c, properties)?;

        let shutdown_token = stream.token()?;
        poll.as_poll()
            .add(shutdown.as_raw_fd(), shutdown_token, Interest::READ)?;

        let notify_token = stream.token()?;
        poll.as_poll()
            .add(notify.as_raw_fd(), notify_token, Interest::READ)?;

        let events = [PollEvent::EMPTY; 4];
        let recv = RecvBuf::new();

        Ok(AudioBackend {
            inner: Processor {
                tick: 0,
                duration: 0,
                stats: Stats::default(),
                input_data: Vec::new(),
                output_data: Vec::new(),
                bus_data: Vec::new(),
                to_port: HashMap::new(),
                to_bus: HashMap::new(),
                input_queue: VecDeque::new(),
                output_queue: VecDeque::new(),
                input_mix: Vec::new(),
                timings: VecDeque::new(),
            },
            shutdown_token,
            notify_token,
            shutdown,
            notify,
            client,
            sampling_return,
            sampling_send,
            current_node: None,
            events,
            recv,
            stream,
            poll,
            n: 0,
        })
    }

    fn run_stream(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        while let Some(ev) = self.stream.run(self.poll.as_poll(), &mut self.recv)? {
            match ev {
                StreamEvent::Started => {
                    let mut properties = Properties::new();

                    properties.insert(prop::NODE_NAME, "livemix");
                    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
                    properties.insert(prop::MEDIA_CLASS, "Audio/Duplex");
                    properties.insert(prop::MEDIA_TYPE, "Audio");
                    properties.insert(prop::MEDIA_CATEGORY, "Duplex");
                    properties.insert(prop::MEDIA_ROLE, "DSP");

                    self.stream.create_object("client-node", &properties)?;
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        let node = self.stream.node_mut(node_id)?;
                        node.params.set_writable(id::Param::PROPS);
                        self.stream.client_node_set_active(node_id, true)?;
                        self.current_node = Some(node_id);
                        self.client.initialize();
                        self.inner.update_from_client(
                            &self.client,
                            self.current_node,
                            &mut self.stream,
                        )?;
                    }
                    _ => {
                        bail!("Unsupported object kind {kind:?}");
                    }
                },
                StreamEvent::Process(node) => {
                    let node = self.stream.node(node)?;
                    alloc.reset();
                    self.inner.process(alloc, node).context("Processing node")?;

                    let timings = &self.inner.timings;

                    if !timings.is_empty() {
                        let mut update = Timings {
                            sum: 0,
                            count: timings.len() as u64,
                            min: u64::MAX,
                            max: u64::MIN,
                        };

                        for &s in timings {
                            update.sum = update.sum.saturating_add(s);
                            update.min = update.min.min(s);
                            update.max = update.max.max(s);
                        }

                        self.client.shared().update_timings(update);
                    }

                    if let Ok(mut sampling) = self.sampling_return.try_recv() {
                        for d in self.inner.input_data.iter().chain(&self.inner.output_data) {
                            if d.id.is_empty() {
                                continue;
                            }

                            if d.samples.is_empty() {
                                continue;
                            }

                            let rate = match d.format.as_ref() {
                                Some(f) => f.rate,
                                None => 0,
                            };

                            let id = SampleTarget::Port { id: d.id };
                            let mut buf =
                                sampling.alloc(d.samples.len(), rate, self.inner.duration);
                            buf.data.extend_from_slice(&d.samples);
                            sampling.samples.push((id, buf));
                        }

                        for b in &self.inner.bus_data {
                            for (from, to) in b.routes.iter_ports() {
                                let Some(link) = b.links.get(from.index(), to.index()) else {
                                    continue;
                                };

                                if link.samples.is_empty() {
                                    continue;
                                }

                                let Some(f) = self
                                    .inner
                                    .input_data
                                    .get(from.index())
                                    .and_then(|d| d.format.as_ref())
                                else {
                                    continue;
                                };

                                let id = SampleTarget::BusLink {
                                    id: b.id,
                                    link: Link::new(link.from, link.to),
                                };
                                let mut buf =
                                    sampling.alloc(link.samples.len(), f.rate, self.inner.duration);
                                buf.data.extend_from_slice(&link.samples);
                                sampling.samples.push((id, buf));
                            }
                        }

                        _ = self.sampling_send.try_send(sampling);
                    }
                }
                StreamEvent::SetPortParam(SetPortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    let node = self.stream.node(node_id)?;
                    let port = node.ports.get(direction, port_id)?;

                    if let [param] = port.params.get(id::Param::FORMAT) {
                        let format = param.value.as_ref().read::<object::Format>()?;

                        match format.media_type {
                            id::MediaType::AUDIO => {
                                let audio_format =
                                    param.value.as_ref().read::<object::AudioFormat>()?;

                                let datas = match direction {
                                    Direction::Input => &mut self.inner.input_data,
                                    Direction::Output => &mut self.inner.output_data,
                                };

                                if let Some(d) = datas.get_mut(port_id.index()) {
                                    d.format = Some(audio_format);
                                }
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

                    let datas = match direction {
                        Direction::Input => &mut self.inner.input_data,
                        Direction::Output => &mut self.inner.output_data,
                    };

                    if let Some(d) = datas.get_mut(port_id.index()) {
                        d.format = None;
                    }
                }
                _ => {
                    // Other events, ignore.
                }
            }
        }

        Ok(())
    }

    fn stream_drive(&mut self) -> Result<bool> {
        for &e in &self.events[..self.n] {
            if e.interest.is_error() || e.interest.is_hup() {
                bail!(
                    "File descriptor with token {:?} and interest {:?} unexpectedly errored or huped",
                    e.token,
                    e.interest
                );
            }

            if e.token == self.shutdown_token {
                let n = self.shutdown.read()?;
                if n > 0 {
                    tracing::info!("Received shutdown signal, shutting down");
                    return Ok(true);
                }
            }

            if e.token == self.notify_token {
                let n = self.notify.read()?;

                if n > 0 {
                    self.inner.update_from_client(
                        &self.client,
                        self.current_node,
                        &mut self.stream,
                    )?;
                    continue;
                }
            }

            self.stream.drive(&mut self.recv, e)?;
        }

        Ok(false)
    }
}

impl<'a> AudioBackend<'a, Poll> {
    /// Construct a new synchronous audio backend.
    #[allow(unused)]
    pub(crate) fn new(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
        sampling_return: Receiver<Sampling>,
        sampling_send: Sender<Sampling>,
    ) -> Result<Self> {
        let poll = Poll::new()?;

        Self::new_inner(
            shutdown,
            notify,
            client,
            sampling_return,
            sampling_send,
            poll,
        )
    }

    /// Run the audio backend synchronously.
    #[allow(unused)]
    pub(crate) fn run(&mut self) -> Result<()> {
        let mut alloc = bumpalo::Bump::new();

        loop {
            self.run_stream(&mut alloc)?;
            self.n = self.poll.poll(&mut self.events)?;

            if self.stream_drive()? {
                return Ok(());
            }
        }
    }
}

impl<'a> AudioBackend<'a, AsyncFd<Poll>> {
    /// Construct a new asynchronous audio backend.
    #[allow(unused)]
    pub(crate) fn new_async(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
        sampling_return: Receiver<Sampling>,
        sampling_send: Sender<Sampling>,
    ) -> Result<Self> {
        let poll = Poll::new()?;
        poll.set_nonblocking(true)?;
        let poll = AsyncFd::new(poll)?;

        Self::new_inner(
            shutdown,
            notify,
            client,
            sampling_return,
            sampling_send,
            poll,
        )
    }

    /// Run the audio backend asynchronously.
    #[allow(unused)]
    pub(crate) async fn run_async(&mut self) -> Result<()> {
        let mut alloc = bumpalo::Bump::new();

        loop {
            self.run_stream(&mut alloc)?;

            let mut guard = self.poll.readable().await?;
            self.n = guard.get_ref().get_ref().poll(&mut self.events)?;

            if self.n == 0 {
                guard.clear_ready();
            }

            if self.stream_drive()? {
                return Ok(());
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BusId(usize);

impl BusId {
    /// Get the index of the bus identifier.
    #[inline]
    fn index(&self) -> usize {
        self.0
    }
}

#[derive(Clone)]
struct BusLink {
    from: ApiPortId,
    to: ApiPortId,
    gain: GainSmoother,
    mute: bool,
    solo: bool,
    /// Lock-free handle to the shared control state, polled once per process
    /// cycle instead of reacting to per-change events.
    control: Option<Arc<AtomicState>>,
    /// Samples collected.
    samples: Vec<f32>,
}

impl Default for BusLink {
    fn default() -> Self {
        Self {
            from: ApiPortId::EMPTY,
            to: ApiPortId::EMPTY,
            gain: GainSmoother::new(1.0),
            mute: false,
            solo: false,
            control: None,
            samples: Vec::new(),
        }
    }
}

struct Matrix<T> {
    data: Vec<Vec<T>>,
}

impl<T> Matrix<T> {
    fn new() -> Self {
        let mut data = Vec::with_capacity(64);

        // Pre-size buffers to avoid future allocations.
        for _ in 0..64 {
            data.push(Vec::with_capacity(64));
        }

        Self { data }
    }

    #[inline]
    fn reserve(&mut self, x: usize, y: usize, default: T)
    where
        T: Clone,
    {
        let needed_x = x.saturating_add(1);

        if needed_x >= self.data.len() {
            self.data.resize(needed_x, Vec::new());
        }

        let Some(line) = self.data.get_mut(x) else {
            return;
        };

        let needed_y = y.saturating_add(1);

        if needed_y >= line.len() {
            line.resize(needed_y, default);
        }
    }

    #[inline]
    fn get(&self, x: usize, y: usize) -> Option<&T> {
        self.data.get(x)?.get(y)
    }

    #[inline]
    fn get_mut(&mut self, x: usize, y: usize) -> Option<&mut T> {
        self.data.get_mut(x)?.get_mut(y)
    }

    #[inline]
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.data.iter_mut().flat_map(|row| row.iter_mut())
    }
}

impl<T> Matrix<T>
where
    [T]: Bits,
{
    #[inline]
    fn iter_outputs(&self, x: usize) -> impl Iterator<Item = PortId> + '_ {
        self.data
            .get(x)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter_ones()
            .map(PortId::new)
    }

    #[inline]
    fn iter_ports(&self) -> impl Iterator<Item = (PortId, PortId)> {
        self.data.iter().enumerate().flat_map(|(from, row)| {
            row.iter_ones()
                .map(move |to| (PortId::new(from as u32), PortId::new(to)))
        })
    }
}

impl<T> Matrix<T>
where
    [T]: BitsMut,
{
    #[inline]
    fn set_bit(&mut self, x: u32, y: u32)
    where
        T: Default + Copy,
    {
        let needed_x = (x as usize).saturating_add(1);

        if needed_x >= self.data.len() {
            self.data.resize(needed_x, Vec::new());
        }

        let Some(line) = self.data.get_mut(x as usize) else {
            return;
        };

        let needed_y = ((y as usize) / (mem::size_of::<T>() * 8)).saturating_add(1);

        if needed_y >= line.len() {
            line.resize(needed_y, T::default());
        }

        line.set_bit(y);
    }

    #[inline]
    fn clear_bit(&mut self, x: u32, y: u32) {
        if let Some(line) = self.data.get_mut(x as usize) {
            if line.is_empty() {
                return;
            }

            line.clear_bit(y);
        }
    }

    #[inline]
    fn clear_row_bit(&mut self, index: u32) {
        if let Some(line) = self.data.get_mut(index as usize) {
            line.clear_bits();
        }
    }

    #[inline]
    fn clear_column_bit(&mut self, index: u32) {
        for line in &mut self.data[..] {
            if !line.is_empty() {
                line.clear_bit(index);
            }
        }
    }
}

struct BusData {
    /// The associated bus identifier.
    id: ApiBusId,
    // The routes of the bus.
    routes: Matrix<u64>,
    // Master gain on the bus.
    gain: f32,
    // The state of input ports associated with the bus.
    links: Matrix<BusLink>,
}

struct Processor {
    tick: usize,
    duration: u64,
    stats: Stats,
    input_data: Vec<PortData>,
    output_data: Vec<PortData>,
    bus_data: Vec<BusData>,
    to_port: HashMap<ApiPortId, (Direction, PortId)>,
    to_bus: HashMap<ApiBusId, BusId>,
    // Input queue being processed.
    input_queue: VecDeque<PortId>,
    // Output queue being processed.
    output_queue: VecDeque<PortId>,
    // Buffer used to sum all input channels when mixing.
    input_mix: Vec<f32>,
    // Collected timings.
    timings: VecDeque<u64>,
}

impl Processor {
    /// Whether the negotiated format on `port` is one we can process this
    /// cycle. `graph_rate` is the driver clock's sample rate (`rate.denom`).
    ///
    /// The port's format rate must equal the graph rate: in PipeWire the whole
    /// graph runs on a single negotiated clock, and rate conversion is the job
    /// of dedicated adapter nodes at the graph boundary, not a DSP node like
    /// this one. A disagreement means formats are mid-renegotiation (or a bug),
    /// so we skip the port until they reconcile rather than play it back at the
    /// wrong pitch.
    fn format_matches(&self, port: &Port, graph_rate: u32) -> bool {
        let datas = match port.direction {
            Direction::Input => &self.input_data,
            Direction::Output => &self.output_data,
        };

        let Some(f) = datas.get(port.id.index()).and_then(|d| d.format.as_ref()) else {
            return false;
        };

        if f.channels != 1
            || !matches!(f.format, id::AudioFormat::F32P | id::AudioFormat::F32)
            || f.rate == 0
        {
            return false;
        }

        if graph_rate != 0 && f.rate != graph_rate {
            tracing::warn!(
                port = ?port.id,
                port_rate = f.rate,
                graph_rate,
                "Port format rate disagrees with graph clock rate, skipping port"
            );
            return false;
        }

        true
    }

    fn handle_input(&mut self, port: &Port, outputs: &mut [Output<'_>]) -> Result<()> {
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

        let input_gain = if let Some(d) = self.input_data.get(port.id.index()) {
            d.gain.current()
        } else {
            1.0
        };

        'skip: {
            if let Some(PortData { mute: true, .. }) = self.input_data.get(port.id.index()) {
                break 'skip;
            }

            for bus in self.bus_data.iter_mut() {
                let iter = bus.routes.iter_outputs(port.id.index());

                for output_id in iter {
                    let (bus_gain, bus_link) =
                        match bus.links.get_mut(port.id.index(), output_id.index()) {
                            Some(d) if d.mute => (0.0, Some(d)),
                            Some(d) => (d.gain.current(), Some(d)),
                            // Since we don't want to blow people's eardrums off, IF
                            // we don't have a port setting, we assume that the
                            // channel is quiet.
                            None => (0.0, None),
                        };

                    if let Some(d) = bus_link {
                        d.samples.clear();
                        d.samples.extend_from_slice(&self.input_mix);
                    }

                    let Some(output) = outputs.get_mut(output_id.index()) else {
                        continue;
                    };

                    let Some(ob) = &output.ob else {
                        continue;
                    };

                    // Premultiply all the relevant gains for profit.
                    let gain = input_gain * bus_gain * output.gain;

                    let output_buffer = ob.buffer();
                    let output_data = &output_buffer.datas[0];

                    let output_region = output_data
                        .uninit_region()
                        .cast_array::<MaybeUninit<f32>>()?;

                    let len = output_region.len();
                    let ptr = output_region.as_mut_ptr();
                    let init_at = output.init.min(len);
                    let uninit_len = len.saturating_sub(init_at);

                    let init = unsafe { slice::from_raw_parts_mut(ptr.cast::<f32>(), init_at) };
                    let uninit =
                        unsafe { slice::from_raw_parts_mut(ptr.wrapping_add(init_at), uninit_len) };

                    let (input_mix_init, input_mix_uninit) =
                        match self.input_mix.split_at_checked(init_at) {
                            Some((head, tail)) => (head, tail),
                            None => (&self.input_mix[..], &[][..]),
                        };

                    for (o, i) in init.iter_mut().zip(input_mix_init) {
                        *o += *i * gain;
                    }

                    for (o, i) in uninit.iter_mut().zip(input_mix_uninit) {
                        o.write(*i * gain);
                    }

                    output.init += uninit.len().min(input_mix_uninit.len());
                }
            }
        };

        if let Some(d) = self.input_data.get_mut(port.id.index()) {
            d.samples.clear();
            d.samples.extend_from_slice(&self.input_mix);
        }

        Ok(())
    }

    fn handle_output(&mut self, output: &mut Output<'_>, ob: PortOutputBuffer<'_>) -> Result<()> {
        let b = ob.buffer();
        let data = &b.datas[0];

        let uninit_region = data.uninit_region().cast_array::<MaybeUninit<f32>>()?;
        let ptr = uninit_region.as_mut_ptr();
        let len = uninit_region.len();
        let base = ptr.wrapping_add(output.init);
        let extra = len.min(self.duration as usize).saturating_sub(output.init);

        let mut output_region;

        // Zero the region. This is equivalent to writing 0.0f32.
        unsafe {
            base.write_bytes(0, extra);
            output.init += extra;
            output_region = uninit_region
                .cast_array_unchecked::<f32>()
                .size_unchecked(output.init);
        }

        if let Some(d) = self.output_data.get_mut(output.port_id.index()) {
            d.samples.clear();
            d.samples.extend_from_slice(output_region.as_slice());
        }

        if let Some(PortData { mute: true, .. }) = self.output_data.get(output.port_id.index()) {
            for s in output_region.as_slice_mut().iter_mut() {
                *s = 0.0;
            }
        }

        if output.init < self.duration as usize {
            self.stats.duration_underwrites += 1;
        }

        data.write_chunk(ffi::Chunk {
            size: u32::try_from(output.init.saturating_mul(mem::size_of::<f32>()))
                .unwrap_or(u32::MAX),
            offset: 0,
            stride: 4,
            flags: ChunkFlags::NONE,
        });

        ob.have_data();

        Ok(())
    }

    /// Pull the latest control state (gain/mute/solo) from the lock-free
    /// mirrors and advance every gain smoother by the wall-clock time of a
    /// single process cycle.
    ///
    /// Reading the control state here — rather than reacting to an event per
    /// change — means a fast gain-knob drag never contends on the shared
    /// `ports`/`buses` lock or wakes this backend; only the latest value is
    /// observed and the smoother ramps towards it, avoiding clicks. Called
    /// exactly once per cycle.
    fn advance_gains(&mut self, cycle_nanos: u64) {
        for d in self.output_data.iter_mut() {
            if let Some(control) = &d.control {
                let s = control.load();
                d.gain.set_target(s.gain);
                d.mute = s.mute;
                d.solo = s.solo;
            }

            d.gain.advance(cycle_nanos);
        }

        // Input ports: as above, but a false -> true mute transition must clear
        // the stale metering samples on the bus links this input feeds, since
        // they will no longer be updated while muted.
        for (index, d) in self.input_data.iter_mut().enumerate() {
            let was_muted = d.mute;

            if let Some(control) = &d.control {
                let s = control.load();
                d.gain.set_target(s.gain);
                d.mute = s.mute;
                d.solo = s.solo;
            }

            d.gain.advance(cycle_nanos);

            if d.mute && !was_muted {
                for bus in self.bus_data.iter_mut() {
                    if bus.routes.iter_outputs(index).next().is_some() {
                        for link in bus.links.iter_mut() {
                            link.samples.clear();
                        }
                    }
                }
            }
        }

        for bus in &mut self.bus_data {
            for link in bus.links.iter_mut() {
                if let Some(control) = &link.control {
                    let s = control.load();
                    link.gain.set_target(s.gain);
                    link.mute = s.mute;
                    link.solo = s.solo;
                }

                link.gain.advance(cycle_nanos);
            }
        }
    }

    #[tracing::instrument(skip(self, alloc, node))]
    fn process(&mut self, alloc: &bumpalo::Bump, node: &ClientNode) -> Result<()> {
        let mut outputs = bumpalo::collections::Vec::with_capacity_in(
            node.ports.output_ports().size_hint().1.unwrap_or_default(),
            alloc,
        );

        self.tick = self.tick.wrapping_add(1);
        node.start_process(&mut self.stats)?;

        #[cfg(feature = "log-timings")]
        if let Some(a) = &node.activation {
            if let Some(started) = node.processing_started().map(|t| t.get()) {
                let signal_time = unsafe { client::ptr::volatile!(a, signal_time).read() };
                let diff = started.wrapping_sub(signal_time);
                tracing::warn!(?diff, ?signal_time, ?started);
            }
        }

        let Some(clock) = node.clock() else {
            bail!("Clock is not configured on node")
        };

        self.duration = clock.duration;

        // The graph's negotiated sample rate. In PipeWire the clock rate is a
        // fraction of seconds per sample, so its denominator is the rate in Hz.
        let graph_rate = clock.rate.denom;

        // The wall-clock time this cycle represents, derived from the driver
        // clock's cycle duration (in samples) and rate (seconds per sample).
        // Used to advance the gain smoothers by exactly one cycle.
        let cycle_nanos = clock.nanos().unwrap_or(FALLBACK_CYCLE_NANOS);
        self.advance_gains(cycle_nanos);

        for port in node.ports.output_ports() {
            outputs.push(Output {
                port_id: port.id,
                ob: None,
                init: 0,
                gain: self
                    .output_data
                    .get(port.id.index())
                    .map(|d| d.gain.current())
                    .unwrap_or(1.0),
            });

            if !self.format_matches(port, graph_rate) {
                if let Some(d) = self.output_data.get_mut(port.id.index()) {
                    d.samples.clear();
                }

                continue;
            }

            self.output_queue.push_back(port.id);
        }

        for port in node.ports.input_ports() {
            if !self.format_matches(port, graph_rate) {
                if let Some(d) = self.input_data.get_mut(port.id.index()) {
                    d.samples.clear();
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

                self.handle_input(port, &mut outputs)?;
            }

            // Do one round of output processing, but only to output buffers which
            // have been written to so that they can be re-routed internally if
            // necessary.
            for output in outputs.iter_mut().filter(|o| o.init > 0) {
                if let Some(ob) = output.ob.take() {
                    self.handle_output(output, ob)?;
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
            if let Some(d) = self.input_data.get_mut(port_id.index()) {
                d.samples.clear();
            }
        }

        for mut output in outputs.drain(..) {
            if let Some(ob) = output.ob.take() {
                self.handle_output(&mut output, ob)?;
            }
        }

        if let Some(timing) = node.end_process(&mut self.stats)? {
            self.timings.push_back(timing);

            if self.timings.len() > TIMING_SAMPLES {
                self.timings.pop_front();
            }
        }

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
                api::Direction::Input => Direction::Input,
                api::Direction::Output => Direction::Output,
            }
        }

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let mut node_changed = false;

        while let Some(ev) = client.next() {
            match ev {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();
                    let node = stream.node_mut(node_id)?;

                    let Some(p) = ports.get(id) else {
                        // Port has already been removed.
                        continue;
                    };

                    // A freshly seen port should adopt its gain immediately; an
                    // update to an existing port should ramp to it.
                    let is_new = !self.to_port.contains_key(&id);

                    let local_id = if let Some((_, local_id)) = self.to_port.get(&id).copied() {
                        let port = node.ports.get_mut(api_direction(p.direction), local_id)?;

                        if port.props.insert(prop::PORT_NAME, &p.name) {
                            node_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &p.name) {
                            node_changed = true;
                        }

                        if port
                            .props
                            .insert(prop::AUDIO_CHANNEL, p.channel.as_prop_value())
                        {
                            node_changed = true;
                        }

                        local_id
                    } else {
                        node_changed = true;

                        let port = node.ports.insert(api_direction(p.direction))?;

                        port.props.insert(prop::PORT_NAME, &p.name);
                        port.props.insert(prop::PORT_ALIAS, &p.name);
                        port.props
                            .insert(prop::AUDIO_CHANNEL, p.channel.as_prop_value());
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port)?;

                        self.to_port.insert(id, (port.direction, port.id));
                        port.id
                    };

                    let datas = match p.direction {
                        api::Direction::Input => &mut self.input_data,
                        api::Direction::Output => &mut self.output_data,
                    };

                    if datas.len() <= local_id.index() {
                        datas.resize(local_id.index() + 1, PortData::default());
                    }

                    if let Some(data) = datas.get_mut(local_id.index()) {
                        data.id = p.id;

                        // Attach the lock-free control handle; gain/mute/solo are
                        // then polled from it each process cycle rather than
                        // carried on this event. A freshly seen port snaps to its
                        // stored gain, an existing one ramps.
                        data.control = Some(p.control.clone());

                        if is_new {
                            data.gain.reset(p.state.gain);
                        } else {
                            data.gain.set_target(p.state.gain);
                        }

                        data.mute = p.state.mute;
                        data.solo = p.state.solo;
                    }
                }
                ClientEvent::PortRemoved(port_id) => {
                    let Some((direction, local_id)) = self.to_port.remove(&port_id) else {
                        continue;
                    };

                    let node = stream.node_mut(node_id)?;

                    if node.ports.remove(direction, local_id) {
                        let datas = match direction {
                            Direction::Input => &mut self.input_data,
                            Direction::Output => &mut self.output_data,
                        };

                        node_changed = true;
                        datas[local_id.index()].clear();
                    }

                    for bus in &mut self.bus_data {
                        match direction {
                            Direction::Input => {
                                bus.routes.clear_row_bit(local_id.index() as u32);
                            }
                            Direction::Output => {
                                bus.routes.clear_column_bit(local_id.index() as u32);
                            }
                        }
                    }
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let gain;

                    {
                        let shared = client.shared();
                        let buses = shared.shared_buses();

                        let Some(bus) = buses.get(&bus_id) else {
                            continue;
                        };

                        gain = bus.gain;
                    }

                    if let Some(id) = self.to_bus.get(&bus_id) {
                        let Some(d) = self.bus_data.get_mut(id.index()) else {
                            continue;
                        };

                        d.gain = gain;
                        continue;
                    }

                    let at = self.bus_data.len();

                    self.bus_data.push(BusData {
                        id: bus_id,
                        routes: Matrix::new(),
                        gain,
                        links: Matrix::new(),
                    });

                    self.to_bus.insert(bus_id, BusId(at));
                }
                ClientEvent::BusRemoved(bus_id) => {
                    let Some(bus_id) = self.to_bus.remove(&bus_id) else {
                        continue;
                    };

                    if bus_id.index() >= self.bus_data.len() {
                        continue;
                    }

                    // Remove the bus efficiently.
                    self.bus_data.swap_remove(bus_id.index());

                    // Map the moved bus to the correct id.
                    if let Some(bus) = self.bus_data.get_mut(bus_id.index()) {
                        self.to_bus.insert(bus.id, bus_id);
                    }
                }
                ClientEvent::LinkUpdated(bus_id, link) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some((Direction::Input, from)) = self.to_port.get(&link.from) else {
                        continue;
                    };

                    let Some((Direction::Output, to)) = self.to_port.get(&link.to) else {
                        continue;
                    };

                    let Some(bus_local_id) = self.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    let Some(bus_data) = self.bus_data.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    bus_data
                        .links
                        .reserve(from.index(), to.index(), BusLink::default());

                    let enabled = if let (Some(data), Some(d)) = (
                        bus_data.links.get_mut(from.index(), to.index()),
                        bus.links.get(&link),
                    ) {
                        data.from = link.from;
                        data.to = link.to;

                        // Snap on first attach, ramp on subsequent updates.
                        if data.control.is_none() {
                            data.gain.reset(d.state.gain);
                        } else {
                            data.gain.set_target(d.state.gain);
                        }

                        // Attach the lock-free control handle; gain/mute/solo are
                        // polled from it each process cycle.
                        data.control = Some(d.control.clone());
                        data.mute = d.state.mute;
                        data.solo = d.state.solo;
                        d.enabled
                    } else {
                        false
                    };

                    if enabled {
                        bus_data
                            .routes
                            .set_bit(from.index() as u32, to.index() as u32);
                    } else {
                        bus_data
                            .routes
                            .clear_bit(from.index() as u32, to.index() as u32);
                    }
                }
                ClientEvent::PortsReordered { .. } => { /* not interested */ }
                ClientEvent::BusesReordered { .. } => { /* not interested */ }
                ClientEvent::ControlTargetAssigned(_, _) => { /* not interested */ }
                ClientEvent::ControlTargetUnassigned(_, _) => { /* not interested */ }
                ClientEvent::ControlTargetRemoved(_) => { /* not interested */ }
            }
        }

        if node_changed {
            stream.node_updated(node_id);
        }

        Ok(())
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
                |c| c.write((WANTED_DEFAULT_RATE, 44100, 48000)),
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
                        WANTED_BUFFER_SAMPLES * mem::size_of::<f32>() as u32,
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
