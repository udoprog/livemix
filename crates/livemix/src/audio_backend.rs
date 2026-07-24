use std::collections::{BTreeMap, HashMap, VecDeque};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::slice;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
// `client::PortId` (a pipewire buffer/port index) and the local `BusId` index
// type share the bare `Id` names, so the api identifiers are aliased here.
use api::{BusId as ApiBusId, GraphLinkId, Insertion, PortId as ApiPortId};
use bittle::{Bits, BitsMut};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::{
    ClientNode, ClientNodeId, Direction, GlobalId, GraphLinkObjectId, Port, PortId,
    PortOutputBuffer, Stats, Stream,
};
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

use crate::SharedClient;
use crate::gain_smoother::{DEFAULT_SMOOTHING_NANOS, GainSmoother};
use crate::input_ring::InputRing;
use crate::meter::PeakMeter;
use crate::shared::{
    AtomicMeter, AtomicSpectrum, AtomicState, ClientEvent, ExternalPort, RuntimeLink, Timings,
};
use crate::spectrum::{SpectrumEngine, SpectrumRing};

const TIMING_SAMPLES: usize = 128;
const WANTED_BUFFER_SAMPLES: u32 = 128;
const WANTED_DEFAULT_RATE: u32 = 48000;
// Fallback wall-clock time of a process cycle, used when the driver clock rate
// is not yet available so gains still converge instead of stalling.
const FALLBACK_CYCLE_NANOS: u64 = DEFAULT_SMOOTHING_NANOS;
// Latency reserve each input ring builds before it starts playing out, expressed
// in whole process cycles (`duration`). With async input buffers the cross-cycle
// decoupling is provided by PipeWire itself (the producer writes one slot while
// livemix reads the other), so the software reserve is disabled (0 = the ring is
// a plain pass-through). Raise it only to cover residual jitter a source's async
// handoff does not absorb, at the cost of `N * duration / rate` seconds latency.
const INPUT_LATENCY_QUANTA: usize = 0;

struct Output<'a> {
    port_id: PortId,
    ob: Option<PortOutputBuffer<'a>>,
    // The number of samples that have been initialized.
    init: usize,
    // Output-port gain at the start and end of this block, ramped per sample.
    gain_start: f32,
    gain_end: f32,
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
    /// Peak-meter envelope, advanced inline while processing.
    meter: PeakMeter,
    /// Lock-free cell the meter level is published to for the UI.
    meter_cell: Option<Arc<AtomicMeter>>,
    /// Where this port's meter (and analyzer) taps its signal.
    meter_insertion: Insertion,
    /// Whether frequency-domain analysis is enabled for this port.
    analyze: bool,
    /// Sliding sample window fed into the FFT when analysis is enabled.
    spectrum_ring: SpectrumRing,
    /// Lock-free cell the spectrum magnitudes are published to for the UI.
    spectrum_cell: Option<Arc<AtomicSpectrum>>,
    /// Carries input samples across cycles so a source delivering more than one
    /// `duration` per cycle is drained losslessly instead of truncated. Only
    /// used for input ports.
    input_ring: InputRing,
    /// The audio format associated with the port.
    format: Option<object::AudioFormat>,
    /// Underruns attributed to this port, accumulated over the current ~1s
    /// diagnostics window and reset when the per-port line is emitted. Lets a
    /// starving source be identified individually (diagnostics only).
    diag_underruns: u32,
    /// Largest single-cycle delivery seen this window. A value above `duration`
    /// proves the source sends catch-up bursts, so a deeper reserve can refill
    /// after a skip; a value stuck at `duration` means it never catches up
    /// (diagnostics only).
    diag_max_delivered: usize,
    /// Smallest post-drain backlog seen this window — how close the reserve came
    /// to running dry (diagnostics only).
    diag_min_backlog: usize,
}

impl PortData {
    fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.gain.reset(1.0);
        self.mute = false;
        self.solo = false;
        self.control = None;
        self.meter = PeakMeter::default();
        self.meter_cell = None;
        self.meter_insertion = Insertion::default();
        self.analyze = false;
        self.spectrum_ring.reset();
        self.spectrum_cell = None;
        self.input_ring.reset();
    }
}

pub struct AudioBackend<'a, P> {
    inner: Processor,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a EventFd,
    notify: &'a EventFd,
    client: &'a SharedClient,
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
                cycle: 0,
                stats: Stats::default(),
                input_data: Vec::new(),
                output_data: Vec::new(),
                bus_data: Vec::new(),
                to_port: HashMap::new(),
                to_bus: HashMap::new(),
                input_queue: VecDeque::new(),
                output_queue: VecDeque::new(),
                input_mix: Vec::new(),
                input_accum: Vec::new(),
                scaled_mix: Vec::new(),
                timings: VecDeque::new(),
                graph: GraphLinkReconciler::default(),
                spectrum: SpectrumEngine::new(),
                graph_rate: 0,
                report_accum_nanos: 0,
                report_diag: false,
                diag_input_skipped: 0,
                diag_output_dropped: 0,
                diag_max_backlog: 0,
                diag_output_deferred: 0,
            },
            shutdown_token,
            notify_token,
            shutdown,
            notify,
            client,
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
            tracing::trace!(?ev, "Processing stream event");

            match ev {
                StreamEvent::Started => {
                    let mut properties = Properties::new();

                    properties.insert(prop::NODE_NAME, "livemix");
                    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
                    properties.insert(prop::MEDIA_CLASS, "Audio/Duplex");
                    properties.insert(prop::MEDIA_TYPE, "Audio");
                    properties.insert(prop::MEDIA_CATEGORY, "Duplex");
                    properties.insert(prop::MEDIA_ROLE, "DSP");
                    // Run as an async node so PipeWire hands input buffers over a
                    // cycle boundary (via the async buffer areas advertised on
                    // input ports), decoupling livemix from producers that don't
                    // complete within its cycle.
                    properties.insert(prop::NODE_ASYNC, "true");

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

                    // Publish the negotiated sample rate so the web layer can
                    // label spectrum frequencies. Cheap relaxed store per cycle.
                    self.client.shared().set_graph_rate(self.inner.graph_rate);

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

                    // Meter levels are computed inline in `process` and published
                    // to per-target atomics; nothing is shipped from here.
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
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_) => {
                    // The graph changed; re-run reconciliation once, after the
                    // event drain, rather than doing per-event work.
                    self.inner.graph.dirty = true;
                }
                StreamEvent::GraphLinkCreated { object, id } => {
                    self.inner.note_graph_link_created(object, id);
                }
                StreamEvent::GraphLinkRemoved { object } => {
                    self.inner.note_graph_link_removed(object);
                }
                _ => {
                    // Other events, ignore.
                }
            }
        }

        if let Some(node_id) = self.current_node {
            self.inner
                .reconcile_graph(self.client, node_id, &mut self.stream)?;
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
    ) -> Result<Self> {
        let poll = Poll::new()?;

        Self::new_inner(shutdown, notify, client, poll)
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
    ) -> Result<Self> {
        let poll = Poll::new()?;
        poll.set_nonblocking(true)?;
        let poll = AsyncFd::new(poll)?;

        Self::new_inner(shutdown, notify, client, poll)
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
    /// Peak-meter envelope, advanced inline while processing.
    meter: PeakMeter,
    /// Lock-free cell the meter level is published to for the UI.
    meter_cell: Option<Arc<AtomicMeter>>,
    /// Where this link's meter (and analyzer) taps its signal.
    meter_insertion: Insertion,
    /// Where this route injects the source signal, relative to the source fader.
    insertion: Insertion,
    /// Sliding sample window fed into the FFT when the owning bus has analysis
    /// enabled.
    spectrum_ring: SpectrumRing,
    /// Lock-free cell the spectrum magnitudes are published to for the UI.
    spectrum_cell: Option<Arc<AtomicSpectrum>>,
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
            meter: PeakMeter::default(),
            meter_cell: None,
            meter_insertion: Insertion::default(),
            insertion: Insertion::default(),
            spectrum_ring: SpectrumRing::default(),
            spectrum_cell: None,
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
    fn get_mut(&mut self, x: usize, y: usize) -> Option<&mut T> {
        self.data.get_mut(x)?.get_mut(y)
    }

    #[inline]
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.data.iter_mut().flat_map(|row| row.iter_mut())
    }

    #[inline]
    fn iter(&self) -> impl Iterator<Item = &T> {
        self.data.iter().flat_map(|row| row.iter())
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
    // Whether frequency-domain analysis is enabled for this bus's links.
    analyze: bool,
    // The state of input ports associated with the bus.
    links: Matrix<BusLink>,
}

struct Processor {
    tick: usize,
    duration: u64,
    /// Graph cycle counter for the current process call; selects the async
    /// input IO reader slot.
    cycle: u32,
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
    // Buffer holding the exactly-`duration`-long block drained from an input
    // port's ring each cycle; fed to routing, metering and analysis.
    input_mix: Vec<f32>,
    // Scratch that sums all of an input port's mixes before the summed block is
    // pushed into the port's ring.
    input_accum: Vec<f32>,
    // Scratch holding a gain-scaled copy of `input_mix`, used to feed post-fader
    // meters and analyzers.
    scaled_mix: Vec<f32>,
    // Collected timings.
    timings: VecDeque<u64>,
    // Reconciles persistent graph links against the live PipeWire graph.
    graph: GraphLinkReconciler,
    // Shared FFT machinery reused across every analyzed target.
    spectrum: SpectrumEngine,
    // The graph's negotiated sample rate (Hz) as of the last processed cycle,
    // published to shared state so the UI can label spectrum frequencies.
    graph_rate: u32,
    // Wall-clock nanoseconds accumulated since the last diagnostics emission.
    // Rolls over roughly every second to pace the once-per-second logging below
    // independently of the clock rate/quantum.
    report_accum_nanos: u64,
    // Set on cycles where the ~1s diagnostics window has elapsed; read by
    // `handle_input` so it can emit a per-port line on the same cycle. Only ever
    // acted on when the `livemix::audio_backend` debug level is enabled.
    report_diag: bool,
    // Diagnostics accumulated across the whole ~1s window (not sampled on the
    // report cycle), so intermittent glitches are not missed:
    // - connected input ports that were never processed in a cycle because their
    //   upstream had no data ready (`have_data() == false`); these contribute
    //   silence and are NOT counted as ring underruns.
    diag_input_skipped: u64,
    // - routed contributions dropped because the target output buffer had already
    //   been finalized earlier in the same cycle (premature finalize).
    diag_output_dropped: u64,
    // - the largest ring backlog observed, to catch a slow drift the sampled
    //   per-port line might step over.
    diag_max_backlog: usize,
    // - times an output port had no free buffer and was deferred to a later loop
    //   pass. Since inputs are all consumed in the first pass, an output that
    //   only acquires its buffer afterwards receives no input and is emitted as
    //   silence — a prime suspect for a channel dropping out under buffer
    //   pressure (e.g. a second active source or a slow downstream sink).
    diag_output_deferred: u64,
}

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone)]
struct DesiredLink {
    /// The livemix port to link.
    port: ApiPortId,
    /// The direction of the livemix port (determines link orientation).
    direction: api::Direction,
    /// The `node.name` of the external endpoint.
    node_name: String,
    /// The `port.name` of the external endpoint.
    port_name: String,
    /// Whether the link should be active.
    enabled: bool,
}

/// A graph link this backend has created (or is waiting to bind).
struct LiveLink {
    /// The local handle returned by the stream.
    object: GraphLinkObjectId,
    /// The global id, once the link has bound.
    global: Option<GlobalId>,
}

/// Reconciles the set of desired persistent graph links against the live
/// PipeWire graph, creating links when both endpoints are present and
/// recreating them when an endpoint disappears and later returns.
#[derive(Default)]
struct GraphLinkReconciler {
    /// Desired links, mirrored from `ClientEvents`.
    desired: HashMap<GraphLinkId, DesiredLink>,
    /// Live PipeWire links we have created. Because `node.name` is not unique, a
    /// single desired link may fan out to several external ports, so each is
    /// tracked per external-port global id.
    created: HashMap<GraphLinkId, HashMap<GlobalId, LiveLink>>,
    /// Reverse index from a created link's local handle to (desired link,
    /// external port global) so bind/removal events can be applied.
    by_object: HashMap<GraphLinkObjectId, (GraphLinkId, GlobalId)>,
    /// Last external-port snapshot pushed to shared state (for the UI browser).
    external_seen: BTreeMap<(String, String), ExternalPort>,
    /// Last live-link snapshot pushed to shared state (for the UI detail view).
    runtime_seen: Vec<RuntimeLink>,
    /// Set when the desired set or the graph model changed; drives a coalesced
    /// reconcile pass.
    dirty: bool,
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
        // Sum every mix on this port into the accumulator. Its length is
        // producer-controlled and can exceed one cycle's `duration`.
        self.input_accum.clear();

        // Whether the port has any peers at all. A fully disconnected port has
        // no mixes and is silent by nature, not underrun.
        let mut connected = false;
        // Number of mixes that delivered data this cycle (diagnostics only). A
        // connected port whose sources were all late contributes nothing to the
        // ring this cycle and leans entirely on the latency reserve.
        let mut mix_count = 0usize;

        for mix in port.mixes() {
            connected = true;

            // A source that has not delivered for this cycle is skipped rather
            // than waited on; its audio arrives next cycle and the ring's
            // latency reserve bridges the gap. This is what lets a mix of
            // async, cross-rate sources stay glitch-free.
            if !mix.have_data(self.cycle) {
                continue;
            }

            let ib = mix.next_input(self.cycle)?;
            mix_count += 1;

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

            if self.input_accum.is_empty() {
                self.input_accum.extend_from_slice(input);
            } else {
                if self.input_accum.len() < input.len() {
                    self.input_accum.resize(input.len(), 0.0);
                }

                for (o, s) in self.input_accum.iter_mut().zip(input) {
                    *o += *s;
                }
            }

            unsafe {
                ib.need_data();
            }
        }

        // Absorb the freshly-arrived block into the port's ring and drain
        // exactly one cycle's worth. Surplus is carried across to later cycles
        // (no data loss); a starved ring underruns and its shortfall is treated
        // as silence — which also drives a disconnected port's meter and
        // analyzer toward zero, since an empty mix produces a silent block.
        let duration = self.duration as usize;
        // Samples this cycle's producers delivered, before the ring absorbs
        // them. A value that consistently differs from `duration` is the
        // buffer-size mismatch we are hunting; captured here for diagnostics.
        let delivered = self.input_accum.len();
        self.input_mix.clear();
        self.input_mix.resize(duration, 0.0);

        // Ring backlog and drained count, surfaced by the per-port diagnostic.
        let mut ring_backlog = 0;
        let mut drained = 0;
        // This port's windowed stats, read out on report.
        let mut port_underruns = 0;
        let mut port_max_delivered = 0;
        let mut port_min_backlog = 0;
        // The rate livemix believes this port negotiated (diagnostics only): if
        // this still reads the source's native rate rather than the graph rate,
        // no resampler was inserted.
        let mut fmt_rate = 0;

        if let Some(d) = self.input_data.get_mut(port.id.index()) {
            fmt_rate = d.format.as_ref().map(|f| f.rate).unwrap_or(0);
            if connected {
                d.diag_max_delivered = d.diag_max_delivered.max(delivered);
            }

            // Keep a reserve of a few cycles so a late source is bridged with
            // buffered audio rather than silence. Set each cycle so it tracks any
            // change in `duration`.
            d.input_ring.set_latency(duration.saturating_mul(INPUT_LATENCY_QUANTA));

            if d.input_ring.push(&self.input_accum) > 0 {
                self.stats.input_overruns += 1;
            }

            drained = d.input_ring.drain(&mut self.input_mix);
            ring_backlog = d.input_ring.len();
            self.diag_max_backlog = self.diag_max_backlog.max(ring_backlog);
            if connected {
                d.diag_min_backlog = d.diag_min_backlog.min(ring_backlog);
            }

            if drained < duration {
                for s in self.input_mix[drained..].iter_mut() {
                    *s = 0.0;
                }

                // A connected source that could not supply a full cycle even out
                // of the reserve is a genuine underrun (the reserve is being
                // built, or the source is sustainedly under-delivering). An idle
                // (disconnected) port is simply silent.
                if connected {
                    self.stats.input_underruns += 1;
                    d.diag_underruns += 1;
                }
            }

            // Read out this port's windowed diagnostics on the report cycle.
            if self.report_diag {
                port_underruns = d.diag_underruns;
                port_max_delivered = d.diag_max_delivered;
                port_min_backlog = if d.diag_min_backlog == usize::MAX {
                    ring_backlog
                } else {
                    d.diag_min_backlog
                };
                d.diag_underruns = 0;
                d.diag_max_delivered = 0;
                d.diag_min_backlog = usize::MAX;
            }
        }

        // Paced to ~1/s by `report_diag`; only formats when the level is on.
        // One line per fed port exposes whether a source delivers fewer than
        // `duration` samples per cycle (a rate deficit) and how many underruns
        // are attributed to it over the last window — so a single starving
        // source can be told apart from healthy ones.
        if self.report_diag && connected {
            tracing::debug!(
                port = port.id.index(),
                mixes = mix_count,
                delivered,
                duration,
                drained,
                ring_backlog,
                underruns = port_underruns,
                max_delivered = port_max_delivered,
                min_backlog = port_min_backlog,
                fmt_rate,
                "input port cycle"
            );
        }

        // Peak of this port's drained input block, fed (pre-fader) into the
        // meter envelopes; post-fader taps scale it by the relevant gain below.
        let input_peak = self
            .input_mix
            .iter()
            .fold(0.0f32, |peak, s| peak.max(s.abs()));

        let (input_start, input_end) = if let Some(d) = self.input_data.get(port.id.index()) {
            (d.gain.previous(), d.gain.current())
        } else {
            (1.0, 1.0)
        };

        // The gain ramps linearly across the block's `duration` samples, so a
        // gain change is spread over every sample instead of stepping at the
        // block boundary (which is what causes zipper-noise crackle).
        let ramp_len = self.duration.max(1) as f32;

        'skip: {
            if let Some(PortData { mute: true, .. }) = self.input_data.get(port.id.index()) {
                break 'skip;
            }

            for bus in self.bus_data.iter_mut() {
                let iter = bus.routes.iter_outputs(port.id.index());

                for output_id in iter {
                    let mut bus_start = 0.0;
                    let mut bus_end = 0.0;
                    // Missing link settings default to post-fader and silence, so
                    // we never blow eardrums off on an unconfigured route.
                    let mut route_post = true;

                    if let Some(d) = bus.links.get_mut(port.id.index(), output_id.index()) {
                        route_post = d.insertion.is_post_fader();

                        if !d.mute {
                            bus_start = d.gain.previous();
                            bus_end = d.gain.current();
                        }

                        // A pre-fader route taps the source ahead of the input
                        // port's fader; a post-fader route includes it.
                        let route_gain = if route_post { input_end.abs() } else { 1.0 };
                        let base_peak = input_peak * route_gain;

                        // The link meter applies the link's own fader when
                        // post-fader (so a muted post-fader link reads zero).
                        let meter_gain = if d.meter_insertion.is_post_fader() {
                            bus_end.abs()
                        } else {
                            1.0
                        };

                        d.meter.attack(base_peak * meter_gain);

                        // Feed this route's signal into its spectrum window only
                        // when the bus opts in, keeping the FFT cost strictly
                        // proportional to what is being analyzed. The analyzer
                        // tracks the meter's insertion point.
                        if bus.analyze {
                            let scale = route_gain * meter_gain;

                            if scale != 1.0 {
                                self.scaled_mix.clear();
                                self.scaled_mix
                                    .extend(self.input_mix.iter().map(|s| *s * scale));
                                d.spectrum_ring.push(&self.scaled_mix);
                            } else {
                                d.spectrum_ring.push(&self.input_mix);
                            }
                        }
                    }

                    let Some(output) = outputs.get_mut(output_id.index()) else {
                        continue;
                    };

                    let Some(ob) = &output.ob else {
                        // No buffer held right now. If the output was already
                        // written this cycle (`init > 0`) it means it was
                        // finalized before this input got to contribute — a
                        // dropped mix, i.e. the premature-finalize path. A
                        // never-written output (`init == 0`) is just idle here.
                        if output.init > 0 {
                            self.diag_output_dropped += 1;
                        }

                        continue;
                    };

                    // A pre-fader route bypasses the input port's fader in the
                    // routed audio too.
                    let (route_start, route_end) = if route_post {
                        (input_start, input_end)
                    } else {
                        (1.0, 1.0)
                    };

                    // Premultiply all the relevant gains at the block's start and
                    // end; the per-sample value is interpolated between them.
                    let gain_start = route_start * bus_start * output.gain_start;
                    let gain_end = route_end * bus_end * output.gain_end;
                    let gain_step = (gain_end - gain_start) / ramp_len;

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

                    // The two regions are contiguous within the block, so the
                    // ramp continues from where the init region leaves off.
                    let mut gain = gain_start;

                    for (o, i) in init.iter_mut().zip(input_mix_init) {
                        *o += *i * gain;
                        gain += gain_step;
                    }

                    let mut gain = gain_start + gain_step * init_at as f32;

                    for (o, i) in uninit.iter_mut().zip(input_mix_uninit) {
                        o.write(*i * gain);
                        gain += gain_step;
                    }

                    output.init += uninit.len().min(input_mix_uninit.len());
                }
            }
        };

        // The input port meter shows the input signal (after the fader when
        // post-fader, before it when pre-fader) regardless of mute. The analyzer
        // tracks the same insertion point.
        if let Some(d) = self.input_data.get_mut(port.id.index()) {
            let meter_gain = if d.meter_insertion.is_post_fader() {
                input_end.abs()
            } else {
                1.0
            };

            d.meter.attack(input_peak * meter_gain);

            if d.analyze {
                if meter_gain != 1.0 {
                    self.scaled_mix.clear();
                    self.scaled_mix
                        .extend(self.input_mix.iter().map(|s| *s * meter_gain));
                    d.spectrum_ring.push(&self.scaled_mix);
                } else {
                    d.spectrum_ring.push(&self.input_mix);
                }
            }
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

        // Meter the output signal before any mute is applied, so a muted output
        // still shows its level.
        let output_peak = output_region
            .as_slice()
            .iter()
            .fold(0.0f32, |peak, s| peak.max(s.abs()));

        if let Some(d) = self.output_data.get_mut(output.port_id.index()) {
            d.meter.attack(output_peak);

            if d.analyze {
                d.spectrum_ring.push(output_region.as_slice());
            }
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
    fn advance_dynamics(&mut self, cycle_nanos: u64) {
        for d in self.output_data.iter_mut() {
            if let Some(control) = &d.control {
                let s = control.load();
                d.gain.set_target(s.gain);
                d.mute = s.mute;
                d.solo = s.solo;
            }

            d.gain.advance(cycle_nanos);
            // Release the meter for the elapsed cycle before this cycle's peak
            // is folded in during processing.
            d.meter.decay(cycle_nanos);
        }

        for d in self.input_data.iter_mut() {
            if let Some(control) = &d.control {
                let s = control.load();
                d.gain.set_target(s.gain);
                d.mute = s.mute;
                d.solo = s.solo;
            }

            d.gain.advance(cycle_nanos);
            d.meter.decay(cycle_nanos);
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
                link.meter.decay(cycle_nanos);
            }
        }
    }

    /// Publish each target's current meter level to its shared cell for the UI.
    fn publish_meters(&self) {
        for d in self.input_data.iter().chain(&self.output_data) {
            if let Some(cell) = &d.meter_cell {
                cell.store(d.meter.level());
            }
        }

        for bus in &self.bus_data {
            for link in bus.links.iter() {
                if let Some(cell) = &link.meter_cell {
                    cell.store(link.meter.level());
                }
            }
        }
    }

    /// Run the FFT for any analyzed target whose window has advanced by a hop,
    /// publishing the magnitudes to its shared cell.
    ///
    /// The comparatively expensive transform is confined to this once-per-cycle
    /// pass (the hot path only accumulates samples), and it runs only for
    /// targets that opted in, so a mix with no analyzers enabled pays nothing
    /// beyond the branch. The engine's scratch buffers are reused across every
    /// target, so no allocation happens here.
    fn compute_spectra(&mut self) {
        // Destructure so the engine and the per-target data can be borrowed
        // disjointly and mutably at the same time.
        let Processor {
            spectrum,
            input_data,
            output_data,
            bus_data,
            ..
        } = self;

        for d in input_data.iter_mut().chain(output_data.iter_mut()) {
            if !d.analyze {
                continue;
            }

            if d.spectrum_ring.take_ready() {
                let mags = spectrum.analyze(&d.spectrum_ring);

                if let Some(cell) = &d.spectrum_cell {
                    cell.store(mags);
                }
            }
        }

        for bus in bus_data.iter_mut() {
            if !bus.analyze {
                continue;
            }

            for link in bus.links.iter_mut() {
                if link.spectrum_ring.take_ready() {
                    let mags = spectrum.analyze(&link.spectrum_ring);

                    if let Some(cell) = &link.spectrum_cell {
                        cell.store(mags);
                    }
                }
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
        // The graph cycle counter, whose low bit selects the reader slot of an
        // async input IO area.
        self.cycle = clock.cycle;

        // The graph's negotiated sample rate. In PipeWire the clock rate is a
        // fraction of seconds per sample, so its denominator is the rate in Hz.
        let graph_rate = clock.rate.denom;
        self.graph_rate = graph_rate;

        // The wall-clock time this cycle represents, derived from the driver
        // clock's cycle duration (in samples) and rate (seconds per sample).
        // Advances the gain smoothers and releases the meters by exactly one
        // cycle.
        let cycle_nanos = clock.nanos().unwrap_or(FALLBACK_CYCLE_NANOS);

        self.advance_dynamics(cycle_nanos);

        // Pace the input diagnostics to roughly one emission per second so a
        // troubleshooting session (`RUST_LOG=livemix::audio_backend=debug`) gets
        // a readable per-port picture instead of one line per cycle. The flag is
        // consumed by `handle_input` below and cleared at the end of the cycle.
        self.report_accum_nanos = self.report_accum_nanos.saturating_add(cycle_nanos);
        self.report_diag = self.report_accum_nanos >= 1_000_000_000;

        for port in node.ports.output_ports() {
            let (gain_start, gain_end) = self
                .output_data
                .get(port.id.index())
                .map(|d| (d.gain.previous(), d.gain.current()))
                .unwrap_or((1.0, 1.0));

            outputs.push(Output {
                port_id: port.id,
                ob: None,
                init: 0,
                gain_start,
                gain_end,
            });

            if !self.format_matches(port, graph_rate) {
                // Not processed this cycle; its meter simply releases to zero.
                continue;
            }

            self.output_queue.push_back(port.id);
        }

        for port in node.ports.input_ports() {
            if !self.format_matches(port, graph_rate) {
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
                        self.diag_output_deferred += 1;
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

                // Every connected input is processed unconditionally each cycle:
                // its ring is drained to produce exactly one cycle of audio even
                // when the source delivered nothing this cycle (the latency
                // reserve covers the gap). Mixes without data are simply skipped
                // inside `handle_input`, so there is no longer any need to defer a
                // port until all its mixes are ready — deferring is what used to
                // strand a late source's audio (`input_skipped`).
                self.handle_input(port, &mut outputs)?;
            }

            // Finalize written outputs only once every input that was ready this
            // cycle has drained (the input queue is empty). Finalizing while
            // inputs are still pending closes an output buffer before a
            // late-arriving input can sum into it, discarding that input's audio
            // — seen as `output_dropped` in the diagnostics with cross-rate
            // sources whose data lands mid-cycle. Routing is strictly
            // input→output (no output feeds a livemix input), so nothing depends
            // on an output being finalized mid-loop.
            if self.input_queue.is_empty() {
                for output in outputs.iter_mut().filter(|o| o.init > 0) {
                    if let Some(ob) = output.ob.take() {
                        self.handle_output(output, ob)?;
                    }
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

        // Any input ports still queued here were connected but never had data
        // ready this cycle, so they were never processed: they contribute
        // silence to whatever they route to (a gap), and — because the ring was
        // never drained — this is invisible to the underrun counter. Count it.
        self.diag_input_skipped += self.input_queue.len() as u64;
        self.input_queue.clear();

        for mut output in outputs.drain(..) {
            if let Some(ob) = output.ob.take() {
                self.handle_output(&mut output, ob)?;
            }
        }

        // Publish the meter envelopes (decayed this cycle, attacked during
        // processing) to their shared cells for the UI to read.
        self.publish_meters();

        // Run any due FFTs and publish the resulting spectra. Skipped entirely
        // for targets without analysis enabled.
        self.compute_spectra();

        // Roughly once per second, emit accumulated input-ring health so a
        // crackle can be pinned to under-delivery (underruns), over-delivery
        // (overruns / a climbing backlog, logged per port in `handle_input`) or
        // short output writes. Costs nothing unless the level is enabled; the
        // counters are reset here so each line reflects the elapsed window.
        if self.report_diag {
            self.report_accum_nanos = 0;
            self.report_diag = false;

            if tracing::enabled!(tracing::Level::DEBUG) {
                tracing::debug!(
                    duration = self.duration,
                    graph_rate = self.graph_rate,
                    input_underruns = self.stats.input_underruns,
                    input_overruns = self.stats.input_overruns,
                    duration_underwrites = self.stats.duration_underwrites,
                    input_skipped = self.diag_input_skipped,
                    output_dropped = self.diag_output_dropped,
                    output_deferred = self.diag_output_deferred,
                    max_backlog = self.diag_max_backlog,
                    "input ring health (last ~1s)"
                );
            }

            self.stats.input_underruns = 0;
            self.stats.input_overruns = 0;
            self.stats.duration_underwrites = 0;
            self.diag_input_skipped = 0;
            self.diag_output_dropped = 0;
            self.diag_output_deferred = 0;
            self.diag_max_backlog = 0;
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
            tracing::trace!(?ev, "Processing client event");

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
                        // Pin the advertised format to the current graph clock
                        // rate so sources at other rates are resampled to it,
                        // rather than linked through and starving livemix. Falls
                        // back to the default until the first cycle establishes
                        // the real rate.
                        let rate = if self.graph_rate != 0 {
                            self.graph_rate
                        } else {
                            WANTED_DEFAULT_RATE
                        };
                        add_port_params(port, rate)?;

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
                        // And the meter cell the level is published to.
                        data.meter_cell = Some(p.meter.clone());
                        // And the spectrum cell + analysis toggle.
                        data.analyze = p.analyze;
                        data.spectrum_cell = Some(p.spectrum.clone());
                        // Where this port's meter and analyzer tap their signal.
                        data.meter_insertion = p.meter_insertion;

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
                    let analyze;

                    {
                        let shared = client.shared();
                        let buses = shared.shared_buses();

                        let Some(bus) = buses.get(&bus_id) else {
                            continue;
                        };

                        gain = bus.gain;
                        analyze = bus.analyze;
                    }

                    if let Some(id) = self.to_bus.get(&bus_id) {
                        let Some(d) = self.bus_data.get_mut(id.index()) else {
                            continue;
                        };

                        d.gain = gain;
                        d.analyze = analyze;
                        continue;
                    }

                    let at = self.bus_data.len();

                    self.bus_data.push(BusData {
                        id: bus_id,
                        routes: Matrix::new(),
                        gain,
                        analyze,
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
                        data.meter_cell = Some(d.meter.clone());
                        data.spectrum_cell = Some(d.spectrum.clone());
                        data.meter_insertion = d.meter_insertion;
                        data.insertion = d.insertion;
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
                ClientEvent::GraphLinkUpdated(id) => {
                    let shared = client.shared();
                    let graph_links = shared.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        self.graph.desired.insert(
                            id,
                            DesiredLink {
                                port: gl.port,
                                direction: gl.direction,
                                node_name: gl.node_name.clone(),
                                port_name: gl.port_name.clone(),
                                enabled: gl.enabled,
                            },
                        );
                    }

                    self.graph.dirty = true;
                }
                ClientEvent::GraphLinkRemoved(id) => {
                    self.graph.desired.remove(&id);

                    // Tear down every fanned-out link for this desired link.
                    if let Some(links) = self.graph.created.remove(&id) {
                        for live in links.into_values() {
                            self.graph.by_object.remove(&live.object);
                            stream.destroy_graph_link(live.object)?;
                        }
                    }

                    self.graph.dirty = true;
                }
                ClientEvent::ExternalPortDiscovered(_)
                | ClientEvent::ExternalPortRemoved(_)
                | ClientEvent::RuntimeLinksChanged => {
                    // Produced by this backend from the graph model; ignore the echo.
                }
            }
        }

        if node_changed {
            stream.node_updated(node_id);
        }

        self.reconcile_graph(client, node_id, stream)?;

        Ok(())
    }

    /// Record that a link we created has bound to a global id.
    fn note_graph_link_created(&mut self, object: GraphLinkObjectId, id: GlobalId) {
        if let Some(&(glid, ext_port)) = self.graph.by_object.get(&object)
            && let Some(live) = self
                .graph
                .created
                .get_mut(&glid)
                .and_then(|m| m.get_mut(&ext_port))
        {
            live.global = Some(id);
            // The link's active status changed; re-run so the UI snapshot is
            // republished with `active = true`.
            self.graph.dirty = true;
        }
    }

    /// Record that a link we created has been removed by the server (e.g. an
    /// endpoint disappeared), so it is recreated when the endpoint returns.
    fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, ext_port)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&ext_port);
            }

            self.graph.dirty = true;
        }
    }

    /// Reconcile desired graph links and the external-port mirror against the
    /// live graph. Coalesced: only runs when the graph or desired set changed.
    fn reconcile_graph(
        &mut self,
        client: &SharedClient,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        if !self.graph.dirty {
            return Ok(());
        }

        self.graph.dirty = false;

        let Some(our_node_global) = stream.node_global(node_id) else {
            // Our node isn't bound yet; retry on the next graph change.
            self.graph.dirty = true;
            return Ok(());
        };

        self.reconcile_graph_links(node_id, our_node_global, stream)?;
        self.reconcile_external_ports(client, our_node_global, stream);
        self.publish_runtime_links(client, stream);
        Ok(())
    }

    /// Publish the current set of live links into shared state so the UI can
    /// show, per node group, exactly what has been connected.
    fn publish_runtime_links(&mut self, client: &SharedClient, stream: &Stream) {
        let mut links = Vec::new();

        for (&graph_link, per_port) in &self.graph.created {
            for (&ext_port_global, live) in per_port {
                // Resolve the external node behind this port for a friendly label
                // and a unique id; skip if it has already vanished.
                let (node_id, node_label) = match stream.graph_port(ext_port_global) {
                    Some(port) => {
                        let node = stream.graph_node(port.node);
                        (port.node.get(), node.and_then(|n| n.description.clone()))
                    }
                    None => continue,
                };

                links.push(RuntimeLink {
                    graph_link,
                    node_id,
                    node_label,
                    active: live.global.is_some(),
                });
            }
        }

        // Stable order so change detection and the UI stay steady.
        links.sort_by(|a, b| (a.graph_link.get(), a.node_id).cmp(&(b.graph_link.get(), b.node_id)));

        if links != self.graph.runtime_seen {
            self.graph.runtime_seen = links.clone();
            client.shared().set_runtime_links(links);
        }
    }

    /// Create/destroy PipeWire links so the graph matches the desired set.
    ///
    /// Because `node.name` is not unique, each desired link fans out to *every*
    /// currently-present external port matching its `(node.name, port.name)`.
    fn reconcile_graph_links(
        &mut self,
        node_id: ClientNodeId,
        our_node_global: GlobalId,
        stream: &mut Stream,
    ) -> Result<()> {
        // Snapshot desired links so `created`/`by_object` can be mutated freely.
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        for (glid, want) in wants {
            // Our own port's global id, if the link is enabled and our port has
            // been echoed by the registry yet.
            let own_port_global = want
                .enabled
                .then(|| self.to_port.get(&want.port).copied())
                .flatten()
                .and_then(|(dir, port)| stream.own_port_global(node_id, dir, port));

            // Every external port this link should currently connect to. Empty
            // when disabled or our own port isn't ready.
            let matches = if own_port_global.is_some() {
                stream.resolve_external_ports(&want.node_name, &want.port_name)
            } else {
                Vec::new()
            };

            // Tear down any links whose external port is no longer wanted.
            let existing = self
                .graph
                .created
                .get(&glid)
                .map(|m| m.keys().copied().collect::<Vec<_>>())
                .unwrap_or_default();

            for ext_port in existing {
                if matches.iter().any(|(_, port)| *port == ext_port) {
                    continue;
                }

                if let Some(m) = self.graph.created.get_mut(&glid)
                    && let Some(live) = m.remove(&ext_port)
                {
                    self.graph.by_object.remove(&live.object);
                    stream.destroy_graph_link(live.object)?;
                }
            }

            // Create a link for each newly matching external port.
            if let Some(own_port_global) = own_port_global {
                for (ext_node_global, ext_port_global) in matches {
                    let already = self
                        .graph
                        .created
                        .get(&glid)
                        .is_some_and(|m| m.contains_key(&ext_port_global));

                    if already {
                        continue;
                    }

                    // Orient: a livemix output feeds an external input; a livemix
                    // input captures from an external output.
                    let (out_node, out_port, in_node, in_port) = match want.direction {
                        api::Direction::Output => (
                            our_node_global,
                            own_port_global,
                            ext_node_global,
                            ext_port_global,
                        ),
                        api::Direction::Input => (
                            ext_node_global,
                            ext_port_global,
                            our_node_global,
                            own_port_global,
                        ),
                    };

                    let object = stream.create_graph_link(out_node, out_port, in_node, in_port)?;
                    self.graph.created.entry(glid).or_default().insert(
                        ext_port_global,
                        LiveLink {
                            object,
                            global: None,
                        },
                    );
                    self.graph.by_object.insert(object, (glid, ext_port_global));
                }
            }

            // Drop the (now empty) map so a disabled/removed link leaves no trace.
            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }
        }

        Ok(())
    }

    /// Push the current set of external ports into shared state so the web UI
    /// can browse them. Diffs against the last snapshot to emit minimal deltas.
    fn reconcile_external_ports(
        &mut self,
        client: &SharedClient,
        our_node_global: GlobalId,
        stream: &Stream,
    ) {
        let mut nodes: HashMap<GlobalId, &client::GraphNode> = HashMap::new();

        for node in stream.graph_nodes() {
            nodes.insert(node.id, node);
        }

        let mut current: BTreeMap<(String, String), ExternalPort> = BTreeMap::new();

        for port in stream.graph_ports() {
            if port.node == our_node_global {
                // Skip our own ports.
                continue;
            }

            // livemix only handles audio; hide MIDI/video/control ports so they
            // can neither be shown nor (mis)linked.
            if !port.is_audio() {
                continue;
            }

            let Some(node) = nodes.get(&port.node) else {
                continue;
            };

            let Some(node_name) = &node.name else {
                continue;
            };

            let Some(port_name) = &port.name else {
                continue;
            };

            let ep = ExternalPort {
                node_name: node_name.clone(),
                // Display-only friendlier name; identity stays `node.name`.
                node_label: node.description.clone(),
                port_name: port_name.clone(),
                direction: client_direction(port.direction),
                object_path: node.object_path.clone(),
            };

            current.insert((ep.node_name.clone(), ep.port_name.clone()), ep);
        }

        let shared = client.shared();

        for (key, ep) in &current {
            if self.graph.external_seen.get(key) != Some(ep) {
                shared.upsert_external_port(ep.clone());
            }
        }

        for key in self.graph.external_seen.keys() {
            if !current.contains_key(key) {
                shared.remove_external_port(&key.0, &key.1);
            }
        }

        self.graph.external_seen = current;
    }
}

/// Convert a client-library direction into the api direction.
fn client_direction(direction: Direction) -> api::Direction {
    match direction {
        Direction::Input => api::Direction::Input,
        Direction::Output => api::Direction::Output,
    }
}

fn add_port_params(port: &mut Port, rate: u32) -> Result<()> {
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
            // Advertise a *single* rate — the graph clock rate — not a range.
            // livemix has no inline resampler and always processes at the driver
            // clock, so it must only accept that one rate. Advertising a range
            // that includes a source's native rate (e.g. 44100) lets PipeWire
            // link the source without a resampler; livemix then consumes that
            // slower-rate stream at the graph clock and starves by exactly the
            // rate ratio (44100/48000 ≈ 8%). Pinning the rate forces PipeWire to
            // insert the resampler on the source side instead.
            obj.property(id::Format::AUDIO_RATE).write(rate as i32)?;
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

    // Input ports also offer an async (double-slot) buffer area. Paired with the
    // `node.async` property this lets PipeWire hand a source's buffer over a
    // cycle boundary — livemix reads the buffer the producer completed last
    // cycle — decoupling livemix from a producer that doesn't finish writing
    // before livemix runs (a bursty live source). Output stays synchronous.
    if port.direction == Direction::Input {
        port.params.push(pod.clear_mut().embed(param::Io {
            ty: id::IoType::ASYNC_BUFFERS,
            size: mem::size_of::<ffi::IoAsyncBuffers>(),
        })?)?;
    }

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
