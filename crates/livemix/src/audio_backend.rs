use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::ptr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `Id` name, so the api one is aliased here.
use api::{
    ChainHost, ChannelMap, ConfigValue, GraphLinkId, Insertion, Kind, PluginId,
    PortId as ApiPortId, TrackId, TrackTarget,
};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::memory::Region;
use client::{
    ClientNode, ClientNodeId, Direction, GlobalId, GraphLinkObjectId, Mixes, Port, PortId,
    PortInputBuffer, PortOutputBuffer, Stats, Stream,
};
use pod::{ChoiceType, Id, Type};
use protocol::Connection;
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::object;
use protocol::param;
use protocol::prop;
use protocol::{Properties, id};
use system::{EventFd, Interest, Poll, PollEvent, RecvBuf, Token};

use crate::SharedClient;
use crate::mixer::{
    Acquire, Acquired, Analysis, Balance, BusData, BusId, BusInputMix, BusOutputMix, Clock,
    Deliveries, Delivery, DirectOutMix, Dynamics, Format, PROCESS_ARENA_BYTES, PortChannel,
    PortIndex, Processor, Scratch, Transport, entry,
};
use crate::plugins::{ConfigKey, Inserts};
use std::sync::atomic::AtomicU64;

use crate::shared::{AtomicState, AtomicTrack, ClientEvent, RuntimeLink, Timings};

const WANTED_BUFFER_SAMPLES: u32 = 128;
const WANTED_DEFAULT_RATE: u32 = 48000;
/// The largest quantum livemix is prepared to run, matching PipeWire's default
/// `clock.quantum-limit`. Buffer sizes are advertised against this so a
/// negotiated buffer always holds a whole cycle.
const QUANTUM_LIMIT: u32 = crate::MAX_BLOCK_FRAMES as u32;
/// The processing latency livemix adds, in quanta.
///
/// The node is async, so a block read in one cycle is handed to consumers in
/// the next: exactly one quantum, independent of rate or buffer size.
const PROCESS_LATENCY_QUANTUM: f32 = 1.0;

/// The PipeWire-side state of the backend.
///
/// Everything here is about the graph rather than the mix: how livemix ports
/// map onto local node ports, which persistent links are being reconciled, and
/// the per-cycle handover bookkeeping. Kept apart from [`Processor`] so the
/// mixer core stays free of PipeWire entirely, see [`crate::mixer`].
/// The buffers one restatement of the recording tracks reuses.
///
/// A struct rather than four fields on [`Bridge`] because they are one thing:
/// they are filled, handed to the mixer, and emptied, all within
/// [`Bridge::refresh_tracks`], and nothing else ever looks at them.
/// What one track contributes to a pass, read out from under the tracks lock.
///
/// A named tuple rather than seven positional fields, because it is read back
/// apart in `refresh_tracks` and a `.4` there says nothing about which handle it
/// is.
///
/// The tap is an `Option` and the feed is not, which is the two halves of a lane
/// said exactly: a lane may have nothing to record from, and one with nothing to
/// play into is not a track here at all. See `shared::Track::feeds`.
type TrackHandles = (
    TrackId,
    Option<TrackTarget>,
    Insertion,
    ChannelMap,
    (TrackTarget, Insertion),
    Arc<AtomicTrack>,
    Arc<AtomicU64>,
);

#[derive(Default)]
struct TrackScratch {
    /// What was read out from under the tracks lock, so that the handles below
    /// can be asked for without holding it. See `refresh_tracks`.
    read: Vec<TrackHandles>,
    captures: Vec<crate::mixer::WantedCapture>,
    playbacks: Vec<crate::mixer::WantedPlayback>,
    /// Which tracks still exist, so the exchange can forget the rest.
    live: HashSet<TrackId>,
}

struct Bridge {
    to_port: HashMap<ApiPortId, PortMapping>,
    /// Reconciles persistent graph links against the live PipeWire graph.
    graph: GraphLinkReconciler,
    stats: Stats,
    /// Scratch for the DCA handles riding one strip, reused across every strip
    /// this pass reconciles so a reconcile is one allocation rather than one per
    /// strip. Control plane only.
    dcas: Vec<Arc<AtomicState>>,
    /// Scratch for restating the recording tracks, reused for the same reason.
    ///
    /// This pass runs on every reconcile rather than only when a track moved —
    /// a track's rings are sized against the graph rate, which is not known
    /// until the first cycle has run, and against the width of the strip it
    /// taps, which moves without any track event to say so. Running it always
    /// and comparing is the cheaper half of that trade only if it is not
    /// allocating four vectors each time.
    tracks: TrackScratch,
}

/// The local PipeWire ports backing one livemix port.
#[derive(Clone)]
struct PortMapping {
    /// The direction of the livemix port.
    direction: Direction,
    /// The local port of each channel, in channel order. Never empty; the first
    /// entry is the slot the port's data model and routing live at.
    channels: Vec<PortId>,
}

impl PortMapping {
    /// The slot this port's data model lives at, i.e. the index of its first
    /// channel's local port.
    #[inline]
    fn slot(&self) -> Option<usize> {
        Some(self.channels.first()?.index())
    }
}

/// The name a negotiated sample format is reported under, or `None` for one
/// livemix would not have accepted anyway.
///
/// Named rather than formatted so the value can be published without
/// allocating. Only the two the mixer accepts are spelled out; see
/// [`audio_format`].
fn format_name(format: id::AudioFormat) -> Option<&'static str> {
    match format {
        id::AudioFormat::F32P => Some("F32P"),
        id::AudioFormat::F32 => Some("F32"),
        _ => None,
    }
}

/// Publish what the daemon says about the graph clock, and whether it can be
/// told otherwise.
///
/// Logged as well as published: what the graph is running is the first thing
/// wanted when latency is in question, and it should not take a browser to see
/// it. Only called when something actually changed, so this stays a handful of
/// lines per session.
fn publish_graph_clock(client: &SharedClient, stream: &Stream) {
    let settings = *stream.graph_settings();
    let writable = stream.can_force_graph_quantum();

    tracing::debug!(?settings, writable, "Graph clock settings");

    client.shared().update_graph_clock(|clock| {
        clock.settings = settings;
        clock.writable = writable;
    });
}

/// Bring the graph to the quantum livemix wants, if it is set to insist on it.
///
/// Wanting no particular quantum is an opinion too: what it asks for is a graph
/// that is not forced at all, so enforcing it releases a force somebody else
/// has put on rather than leaving it standing.
///
/// The comparison is against what the daemon holds rather than against what was
/// written last, because the case worth handling is precisely the one where
/// something else has changed it since.
fn enforce_quantum(client: &SharedClient, stream: &mut Stream) -> Result<()> {
    let config = client.shared().graph_config();

    if !config.enforce {
        return Ok(());
    }

    if stream.graph_settings().forced_quantum() == config.quantum {
        return Ok(());
    }

    if !stream.force_graph_quantum(config.quantum)? {
        // Nothing to write to yet. The settings object arrives shortly after
        // connecting and brings its own event, which comes back through here.
        tracing::debug!(
            wanted = ?config.quantum,
            "Graph settings not available to enforce a quantum"
        );
    }

    Ok(())
}

/// Narrow a negotiated PipeWire format down to what the mixer needs, or `None`
/// if it is not something we can process.
///
/// The mixer only ever sees formats that got past here, which is what lets its
/// per-cycle check be a single rate comparison.
fn audio_format(f: &object::AudioFormat) -> Option<Format> {
    if f.channels != 1
        || !matches!(f.format, id::AudioFormat::F32P | id::AudioFormat::F32)
        || f.rate == 0
    {
        return None;
    }

    Some(Format { rate: f.rate })
}

/// The mixer as the audio thread runs it.
///
/// Blocking throughout, and it owns its thread for as long as livemix is up: a
/// cycle has a deadline, so the loop below waits in `poll` and is woken by the
/// graph rather than sharing a thread with anything that could be mid-await when
/// a block arrives. See `Application::run`, which is what gives it that thread
/// and what asks for it to be scheduled accordingly.
pub struct AudioBackend<'a> {
    inner: Processor,
    bridge: Bridge,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a EventFd,
    notify: &'a EventFd,
    client: &'a SharedClient,
    current_node: Option<ClientNodeId>,
    events: [PollEvent; 4],
    recv: RecvBuf,
    stream: Stream,
    poll: Poll,
    n: usize,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl Send for AudioBackend<'_> {}

impl<'a> AudioBackend<'a> {
    /// Construct a new audio backend.
    pub(crate) fn new(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
    ) -> Result<Self> {
        let poll = Poll::new()?;

        let c = Connection::open()?;
        c.set_nonblocking(true)?;

        let mut properties = Properties::new();
        properties.insert(prop::APPLICATION_NAME, "livemix");

        let mut stream = Stream::new(c, properties)?;

        let shutdown_token = stream.token()?;
        poll.add(shutdown.as_raw_fd(), shutdown_token, Interest::READ)?;

        let notify_token = stream.token()?;
        poll.add(notify.as_raw_fd(), notify_token, Interest::READ)?;

        let events = [PollEvent::EMPTY; 4];
        let recv = RecvBuf::new();

        Ok(AudioBackend {
            bridge: Bridge {
                to_port: HashMap::new(),
                graph: GraphLinkReconciler::default(),
                // Counts only: livemix reports health through its own window
                // counters and never calls `Stats::report`, so identifying each
                // peer would hash on the audio thread for nobody to read.
                stats: Stats::counters_only(),
                dcas: Vec::new(),
                tracks: TrackScratch::default(),
            },
            inner: Processor::new(),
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

    /// Run the audio backend, returning when it is asked to shut down.
    pub(crate) fn run(&mut self) -> Result<()> {
        // Provision the arena before PipeWire can invoke the process callback,
        // so its normal cycle-local handle list never grows the system heap.
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        loop {
            self.run_stream(&mut alloc)?;
            self.n = self.poll.poll(&mut self.events, -1)?;

            if self.stream_drive()? {
                return Ok(());
            }
        }
    }

    fn run_stream(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        while let Some(ev) = self.stream.run(&self.poll, &mut self.recv)? {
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
                    // Run as an async node so PipeWire hands input buffers over
                    // a cycle boundary (via the async buffer areas advertised
                    // on input ports), decoupling livemix from producers that
                    // don't complete within its cycle.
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
                        self.bridge.update_from_client(
                            &mut self.inner,
                            self.client,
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

                    let mut transport = PipeWire::new(node, &mut self.bridge.stats, alloc);

                    self.inner
                        .process(alloc, &mut transport)
                        .context("Processing node")?;

                    // Publish the negotiated sample rate so the web layer can
                    // label spectrum frequencies, and the quantum beside it so
                    // it can report the latency the graph is actually running
                    // at. Cheap relaxed stores per cycle.
                    self.client.shared().set_graph_rate(self.inner.graph_rate);
                    self.client
                        .shared()
                        .set_graph_quantum(self.inner.duration as u32);

                    if self.inner.publish_timings && !self.inner.timings.is_empty() {
                        self.inner.publish_timings = false;
                        let timings = &self.inner.timings;
                        let mut update = Timings {
                            sum: 0,
                            sum_squares: 0,
                            count: timings.len() as u64,
                            min: u64::MAX,
                            max: u64::MIN,
                            health: self.inner.health,
                        };

                        for &s in timings {
                            update.sum = update.sum.saturating_add(s);
                            // Squared in the same pass, which is what lets a
                            // deviation be worked out without keeping the window
                            // around to walk a second time. A cycle is bounded by
                            // the graph's own period, so the square of one is far
                            // inside `u64` and a window of them is too; the
                            // saturation is there for the same reason `sum`'s is,
                            // which is that a pathological reading must not
                            // panic the audio thread.
                            update.sum_squares =
                                update.sum_squares.saturating_add(s.saturating_mul(s));
                            update.min = update.min.min(s);
                            update.max = update.max.max(s);
                        }

                        self.client.shared().update_timings(update);
                    }

                    // Meter levels are computed inline in `process` and
                    // published to per-target atomics; nothing is shipped from
                    // here.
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
                                let negotiated =
                                    param.value.as_ref().read::<object::AudioFormat>()?;

                                // Every port negotiates the same thing, so this
                                // is the graph's format as much as this port's.
                                let name = format_name(negotiated.format);

                                self.client
                                    .shared()
                                    .update_graph_clock(|clock| clock.format = name);

                                self.inner.set_format(
                                    client_direction(direction),
                                    PortIndex::new(port_id.index() as u32),
                                    audio_format(&negotiated),
                                );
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
                    self.inner.set_format(
                        client_direction(direction),
                        PortIndex::new(port_id.index() as u32),
                        None,
                    );
                }
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_) => {
                    // The graph changed; re-run reconciliation once, after the
                    // event drain, rather than doing per-event work.
                    self.bridge.graph.dirty = true;
                }
                StreamEvent::GraphLinkCreated { object, id } => {
                    self.bridge.note_graph_link_created(object, id);
                }
                StreamEvent::GraphLinkRemoved { object } => {
                    self.bridge.note_graph_link_removed(object);
                }
                StreamEvent::GraphSettingsChanged => {
                    publish_graph_clock(self.client, &self.stream);

                    // The settings changing is how a graph moved off the wanted
                    // quantum becomes known, whether it was the daemon, another
                    // client, or this one that moved it. Enforcement is
                    // therefore driven from here rather than on a timer: it
                    // re-applies exactly when there is something to re-apply.
                    enforce_quantum(self.client, &mut self.stream)?;
                }
                _ => {
                    // Other events, ignore.
                }
            }
        }

        if let Some(node_id) = self.current_node {
            self.bridge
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
                    self.bridge.update_from_client(
                        &mut self.inner,
                        self.client,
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

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone)]
struct DesiredLink {
    /// The livemix port to link.
    port: ApiPortId,
    /// Which channel of that port to link; `0` for a mono port.
    channel: u32,
    /// The direction of the livemix port (determines link orientation).
    direction: api::Direction,
    /// What the far end is, as a rule over what a graph port and its node say
    /// about themselves.
    rule: api::Rule,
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
pub(crate) struct GraphLinkReconciler {
    /// Desired links, mirrored from `ClientEvents`.
    desired: HashMap<GraphLinkId, DesiredLink>,
    /// Live PipeWire links we have created. Because `node.name` is not unique,
    /// a single desired link may fan out to several external ports, so each is
    /// tracked per external-port global id.
    created: HashMap<GraphLinkId, HashMap<GlobalId, LiveLink>>,
    /// Reverse index from a created link's local handle to (desired link,
    /// external port global) so bind/removal events can be applied.
    by_object: HashMap<GraphLinkObjectId, (GraphLinkId, GlobalId)>,
    /// Last graph snapshot pushed to shared state, which is what a reconcile
    /// pass diffs against so an unmoved graph produces no events at all.
    nodes_seen: BTreeMap<api::GlobalId, api::GraphNode>,
    ports_seen: BTreeMap<api::GlobalId, api::GraphPort>,
    /// Last live-link snapshot pushed to shared state (for the UI detail view).
    runtime_seen: Vec<RuntimeLink>,
    /// Set when the desired set or the graph model changed; drives a coalesced
    /// reconcile pass.
    dirty: bool,
}

/// The PipeWire `port.name` and `audio.channel` for one channel of a livemix
/// port.
///
/// A mono port keeps its own name and channel mapping. A stereo port is two
/// PipeWire ports, so each side is suffixed and pinned to front left/right,
/// the convention peers use to recognize a stereo pair, regardless of the
/// channel configured on the port itself.
fn channel_props(
    name: &str,
    channel: api::Channel,
    kind: Kind,
    index: usize,
) -> (String, Cow<'static, str>) {
    if !kind.is_stereo() {
        return (name.to_owned(), channel.as_prop_value());
    }

    match index {
        0 => (format!("{name}_FL"), Cow::Borrowed("FL")),
        _ => (format!("{name}_FR"), Cow::Borrowed("FR")),
    }
}

/// The control-plane half of the processor.
///
/// Everything here runs between cycles, on the notify eventfd rather than the
/// process callback, where allocating and locking are already the norm. The
/// realtime half, the four phases of a cycle, lives in [`crate::mixer`].
impl Bridge {
    /// Adopt a host's plugin chain as the control plane currently describes it.
    ///
    /// A bus gets one copy of the chain per destination it feeds: the only
    /// signal a bus of crosspoints has is what it delivers to a particular
    /// destination, so that is what its plugins act on. Parameters are shared
    /// between the copies; their state, filter memory, envelopes, is not.
    ///
    /// Runs on the control plane between cycles, where allocating and locking
    /// are already the norm.
    fn attach_plugins(
        &mut self,
        mixer: &mut Processor,
        host: ChainHost,
        chain: &[crate::shared::Plugin],
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let Some(slot) = mapping.slot() else {
                    return;
                };

                let inserts = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.inserts),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.attach(chain);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = mixer.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = mixer.buses.get_mut(bus_id.index()) else {
                    return;
                };

                bus.inserts.attach(chain);
            }
        }

        mixer.refresh_sidechains();
        mixer.refresh_taps();
    }

    /// Restate every recording track: where it taps, and which rings it uses.
    ///
    /// Control plane only, and the one place a ring is ever made. The width and
    /// the rate a track's rings are built for come from the strip it taps and
    /// from the graph, so this is also what notices that a port went stereo
    /// under a track and rebuilds accordingly — which throws away whatever was
    /// in flight, because audio captured at another width is not audio this
    /// track can carry.
    fn refresh_tracks(&mut self, mixer: &mut Processor, client: &SharedClient) {
        let shared = client.shared();

        // Whatever the graph is running. A track cannot be provisioned before
        // the first cycle has established it, which is why this is asked every
        // pass rather than once.
        let rate = mixer.graph_rate;

        if rate == 0 {
            return;
        }

        let exchange = shared.exchange().clone();

        // Read out whole and the lock let go before anything else is asked for.
        // The strip handles below are behind the *ports* and *buses* mutexes,
        // and taking one of those while holding this would be the only place in
        // the mixer where two of them are held at once — which is how a lock
        // order comes to exist and then to be inverted somewhere else.
        let TrackScratch {
            read,
            captures,
            playbacks,
            live,
        } = &mut self.tracks;

        read.clear();
        captures.clear();
        playbacks.clear();
        live.clear();

        // Read out whole and the lock let go before anything else is asked for.
        // The strip handles below are behind the *ports* and *buses* mutexes,
        // and taking one of those while holding this would be the only place in
        // the mixer where two of them are held at once — which is how a lock
        // order comes to exist and then to be inverted somewhere else.
        {
            let tracks = shared.tracks().lock();

            // **A lane with no tap is not a track here at all.** It has nowhere
            // to read from and nowhere to play into, so the mixer is never told
            // about it — which also means the audio thread never learns that
            // being detached is a state, and every walk goes on comparing a
            // strip against a target that is definitely there.
            // **A lane with no tap *and* no feed is not a track here at all.** It
            // has nowhere to read from and nowhere to play into, so the mixer is
            // never told about it — which also means the audio thread never
            // learns that being detached is a state, and every walk goes on
            // comparing a strip against a target that is definitely there.
            //
            // A lane with a feed and no tap is still a track: it records nothing
            // and plays into the strip it was pointed at, which is a perfectly
            // ordinary thing to want of a lane holding takes recorded elsewhere.
            read.extend(tracks.values().filter_map(|t| {
                let feeds = t.feeds()?;

                Some((
                    t.id,
                    t.target,
                    t.insertion,
                    t.channels,
                    feeds,
                    t.control.clone(),
                    t.arrangement.clone(),
                ))
            }));
        }

        for &(id, target, insertion, channels_map, feeds, ref control, ref arrangement) in
            read.iter()
        {
            // **A track that exists keeps its rings, whatever the graph is doing
            // this pass.** Said before the width is asked for, and that ordering
            // is the whole point: `live` is what `Exchange::retain` keeps, and
            // it has to mean "this track is still a track" rather than "this
            // track has a width right now".
            //
            // It meant the second thing, and the cost was a take that was
            // created and never written to. A strip is momentarily absent from
            // the graph on any reconfigure — a port being remapped, a bus not
            // yet reached — so a single such pass dropped that track's ends;
            // the pass after it provisioned a *fresh* pair and handed the audio
            // thread the new producer, while the disk side went on holding the
            // consumer of the old one, because it only claims when its own end
            // is missing. Two ends of two different rings, no audio between
            // them, and nothing anywhere to say so.
            live.insert(id);

            // How wide the strip is, which is how wide the take is.
            //
            // A strip that is not in this cycle's graph is restated at **the
            // width it was last provisioned at** rather than dropped, for the
            // same reason `live` is set above: `Captures::want` rebuilds its
            // whole list from what it is handed, so a track missing from one
            // pass loses its `Capture` — and the producer inside it — and the
            // pass after that cannot get another, because a ring end is handed
            // out once. Keeping it restated costs a comparison and a clone; it
            // captures nothing while its strip is away, because nothing walks a
            // strip the graph does not have.
            //
            // A track that has never been provisioned has no width to fall back
            // to, and is genuinely nothing yet.
            let (feed_target, feed_insertion) = feeds;
            let held = exchange.formats(id);

            // **Two widths, because the two ends of a lane need not be the same
            // strip**: it captures at its tap and plays into its feed, and a feed
            // pointed elsewhere has a layout of its own. A lane with no tap has
            // no capture width and takes the feed's, which costs a ring nothing
            // ever writes to and keeps the pair one shape.
            let capture = match target.and_then(|t| track_width(&self.to_port, mixer, t)) {
                Some(channels) => channels,
                None => match held {
                    Some(formats) => formats.capture.channels,
                    None => 0,
                },
            };

            let playback = match track_width(&self.to_port, mixer, feed_target) {
                Some(channels) => channels,
                None => match held {
                    Some(formats) => formats.playback.channels,
                    None => continue,
                },
            };

            let formats = crate::tracks::Formats {
                capture: crate::tracks::Format {
                    rate,
                    channels: if capture == 0 { playback } else { capture },
                },
                playback: crate::tracks::Format {
                    rate,
                    channels: playback,
                },
            };

            if held != Some(formats) {
                exchange.provision(id, formats);
            }

            let (capture_ring, playback_ring) = exchange.claim_audio(id);

            // A lane with no tap captures nothing, and is simply not offered to
            // the capture side; a ring with no writer is what it already was.
            if let Some(target) = target {
                captures.push(crate::mixer::WantedCapture {
                    id,
                    target,
                    insertion,
                    channels: channels_map,
                    control: control.clone(),
                    ring: capture_ring,
                });
            }

            playbacks.push(crate::mixer::WantedPlayback {
                id,
                target: feed_target,
                insertion: feed_insertion,
                channels: channels_map,
                control: control.clone(),
                arrangement: arrangement.clone(),
                width: usize::from(formats.playback.channels),
                ring: playback_ring,
            });
        }

        // Anything not restated above has gone, or has no strip to tap. Only the
        // *unclaimed* ends go with it: an end already handed to the audio thread
        // is owned by it and stays alive until `want` drops it below, which is
        // what stops a track removed mid-cycle from pulling a buffer out from
        // under a block being written.
        exchange.retain(live);

        // Drained rather than moved, so both vectors keep their storage for the
        // next pass.
        mixer.captures.want(captures.drain(..));
        mixer.playbacks.want(playbacks.drain(..));
    }

    /// Apply one plugin setting without rebuilding the host's chains.
    ///
    /// A port and a bus each own exactly one runtime chain, which keeps its DSP
    /// history and is reconfigured before the next block is processed.
    fn set_plugin_setting(
        &mut self,
        mixer: &mut Processor,
        host: ChainHost,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &ConfigValue,
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let Some(slot) = mapping.slot() else {
                    return;
                };

                let inserts = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|data| &mut data.inserts),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|data| &mut data.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.set_setting(plugin_id, key, value);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = mixer.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = mixer.buses.get_mut(bus_id.index()) else {
                    return;
                };

                bus.inserts.set_setting(plugin_id, key, value);
            }
        }
    }

    fn update_from_client(
        &mut self,
        mixer: &mut Processor,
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

        // Chains are adopted after the event loop rather than inside it:
        // several events imply the same host, the shared `plugins` map has to
        // be locked to read one, and a host that has only just come into
        // existence has no slot to attach to until its own event has been
        // handled.
        let mut attach: Vec<ChainHost> = Vec::new();

        // A DCA appearing, going, or picking up a strip changes what every strip
        // it rides is heading for. Rebuilt once after the loop rather than per
        // event: several events imply the same membership, and the answer is a
        // read of shared state either way.
        let mut dcas_dirty = false;

        // Adopted once, here rather than in `new`, for the reason every other
        // lock-free cell is adopted on this pass: this is the control plane, and
        // it is the only place the process callback's state is allowed to be
        // reached from anything holding a lock.
        if mixer.tape.is_none() {
            mixer.tape = Some(client.shared().transport().clone());
        }

        // Where a change came from is only of interest to the sockets, which use
        // it to recognise their own work. The backend applies everything.
        while let Some((_, ev)) = client.next() {
            tracing::trace!(?ev, "Processing client event");

            match ev {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        // Port has already been removed.
                        continue;
                    };

                    // Pin the advertised format to the current graph clock rate
                    // so sources at other rates are resampled to it, rather
                    // than linked through and starving livemix. Falls back to
                    // the default until the first cycle establishes the real
                    // rate.
                    let rate = if mixer.graph_rate != 0 {
                        mixer.graph_rate
                    } else {
                        WANTED_DEFAULT_RATE
                    };

                    let node = stream.node_mut(node_id)?;

                    // A freshly seen port should adopt its gain immediately; an
                    // update to an existing port should ramp to it.
                    let is_new = !self.to_port.contains_key(&id);

                    let direction = api_direction(p.direction);
                    let wanted = p.kind.channels();

                    let mut mapping = self.to_port.remove(&id).unwrap_or(PortMapping {
                        direction,
                        channels: Vec::new(),
                    });

                    let channels = match direction {
                        Direction::Input => &mut mixer.input_channels,
                        Direction::Output => &mut mixer.output_channels,
                    };

                    // Narrowing (stereo -> mono) drops trailing channels. The
                    // first channel is never removed, so the slot the routing
                    // matrices are keyed on survives a layout change.
                    while mapping.channels.len() > wanted {
                        let Some(local) = mapping.channels.pop() else {
                            break;
                        };

                        if node.ports.remove(direction, local) {
                            node_changed = true;
                        }

                        channels.remove(PortIndex::new(local.index() as u32));
                    }

                    // Widening (mono -> stereo), or a brand new port, adds the
                    // PipeWire ports the layout is missing.
                    while mapping.channels.len() < wanted {
                        node_changed = true;

                        let port = node.ports.insert(direction)?;
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port, rate)?;
                        mapping.channels.push(port.id);
                    }

                    // Name and channel-map every backing port. A stereo port
                    // presents itself to the graph as a front left/right pair
                    // so peers auto-connect it as one stereo device.
                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        let (name, audio_channel) =
                            channel_props(&p.name, p.channel, p.kind, channel);
                        let port = node.ports.get_mut(direction, local)?;

                        if port.props.insert(prop::PORT_NAME, &name) {
                            node_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &name) {
                            node_changed = true;
                        }

                        if port.props.insert(prop::AUDIO_CHANNEL, audio_channel) {
                            node_changed = true;
                        }
                    }

                    let slot = match mapping.slot() {
                        Some(slot) => slot,
                        // A layout always has at least one channel, so this
                        // cannot happen; put the mapping back rather than
                        // losing track of the ports it owns.
                        None => {
                            self.to_port.insert(id, mapping);
                            continue;
                        }
                    };

                    // Attach the lock-free control handle; gain/mute/solo are
                    // then polled from it each process cycle rather than
                    // carried on this event. A freshly seen port snaps to its
                    // stored gain, an existing one ramps. The meter and
                    // spectrum cells are where the levels computed each cycle
                    // are published.
                    // Read before the strip is touched, so `attach` below folds
                    // them in and a strip seen for the first time snaps to where
                    // its DCAs actually leave it rather than sliding there a
                    // cycle later. A live assignment takes the other route; see
                    // `ClientEvent::DcaAssigned`.
                    shared.dcas_riding(api::DcaTarget::Port { id }, &mut self.dcas);

                    let (data_channels, dynamics, analysis, balance, head) = match p.direction {
                        api::Direction::Input => {
                            let data = entry(&mut mixer.inputs, slot);
                            data.id = p.id;
                            data.dry.reserve_limit();
                            data.post.reserve_limit();
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                Some((&mut data.trim, &mut data.polarity)),
                            )
                        }
                        api::Direction::Output => {
                            let data = entry(&mut mixer.outputs, slot);
                            data.id = p.id;
                            // Only an output port can be a monitor, and this is
                            // the one flag that changes what a *different*
                            // strip's routing does: while anything is soloed
                            // this port carries the cue instead of its mix. It
                            // also decides what `SoloMode::Auto` resolves to, so
                            // gaining or losing one changes what solo does
                            // everywhere; see the end of this method.
                            data.monitor = p.monitor;
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                None,
                            )
                        }
                    };

                    dynamics.set_dcas(&self.dcas);
                    dynamics.attach(&p.control, p.state, is_new);
                    analysis.attach(&p.meter, &p.spectra, p.meter_insertion, p.analyze);
                    balance.attach(&p.balance_control, p.balance, is_new);

                    // Only an input port has a trim and a polarity; both are the
                    // head of a capture channel strip, and there is nothing
                    // ahead of an output.
                    if let Some((trim, polarity)) = head {
                        trim.attach(&p.trim_control, p.trim, is_new);
                        polarity.attach(&p.polarity_control, p.polarity, is_new);
                    }

                    // Mirror the layout into the data model and the reverse
                    // index the process path resolves ports through.
                    data_channels.resize_with(wanted, PortChannel::default);

                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        channels.insert(PortIndex::new(local.index() as u32), slot, channel);
                    }

                    self.to_port.insert(id, mapping);

                    // **A port that has changed width has different channels to
                    // link.** A rule names a port *and a channel*, so widening
                    // one from mono back to stereo brings a channel back that
                    // rules were already written for — and nothing else would
                    // ever ask them again. The rules were kept, which is what
                    // makes changing a topology and changing it back
                    // non-destructive; this is what makes it take effect.
                    //
                    // Narrowing needs it just as much, from the other end: the
                    // links for a channel that has gone have to come down, and
                    // the reconcile is what takes them down.
                    //
                    // Set unconditionally rather than only on a change of width.
                    // The reconcile is a comparison against what is already
                    // there, so a pass that finds nothing to do costs a walk of
                    // the desired links and touches nothing.
                    self.graph.dirty = true;

                    // A port that has only just appeared has a chain waiting
                    // for it in shared state with no event of its own, so every
                    // port update re-adopts one. Rebuilding reuses slots by
                    // identifier, so doing so repeatedly costs nothing and
                    // resets no filter.
                    attach.push(ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(port_id) => {
                    let Some(mapping) = self.to_port.remove(&port_id) else {
                        continue;
                    };

                    let direction = mapping.direction;
                    let node = stream.node_mut(node_id)?;

                    let channels = match direction {
                        Direction::Input => &mut mixer.input_channels,
                        Direction::Output => &mut mixer.output_channels,
                    };

                    for &local in &mapping.channels {
                        if node.ports.remove(direction, local) {
                            node_changed = true;
                        }

                        channels.remove(PortIndex::new(local.index() as u32));
                    }

                    let Some(slot) = mapping.slot() else {
                        continue;
                    };

                    match direction {
                        Direction::Input => {
                            if let Some(d) = mixer.inputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                        Direction::Output => {
                            if let Some(d) = mixer.outputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                    }

                    // An output port that is gone is no longer a destination for
                    // anything delivered to it directly. The other direction
                    // needs nothing: a direct out is held on its *source*, so
                    // `InputPort::clear` above has already taken those.
                    if direction == Direction::Output {
                        for input in &mut mixer.inputs {
                            if let Some(direct) = input.outputs.get_mut(slot) {
                                *direct = DirectOutMix::default();
                                input.rebuild_direct();
                            }
                        }
                    }

                    // A port that is gone routes nothing, on whichever side of
                    // the bus it sat. The slot itself is kept: a later port can
                    // reuse it, and its own event is what enables it again.
                    for bus in &mut mixer.buses {
                        match direction {
                            Direction::Input => {
                                if let Some(link) = bus.inputs.get_mut(slot) {
                                    *link = BusInputMix::default();
                                }
                            }
                            Direction::Output => {
                                if let Some(dest) = bus.outputs.get_mut(slot) {
                                    *dest = BusOutputMix::default();
                                }
                            }
                        }

                        bus.rebuild_routes();
                    }
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    let analyze = bus.analyze;

                    shared.dcas_riding(api::DcaTarget::Bus { id: bus_id }, &mut self.dcas);

                    let index = match mixer.to_bus.get(&bus_id) {
                        Some(id) => id.index(),
                        None => {
                            let at = mixer.buses.len();

                            mixer.buses.push(BusData {
                                id: bus_id,
                                inputs: Vec::new(),
                                input_slots: Vec::new(),
                                outputs: Vec::new(),
                                output_slots: Vec::new(),
                                scratch: Scratch::preallocated(),
                                inserts: Inserts::default(),
                                dynamics: Dynamics::default(),
                                balance: Balance::default(),
                                analysis: Analysis::default(),
                                kind: bus.kind,
                            });

                            mixer.to_bus.insert(bus_id, BusId(at));
                            at
                        }
                    };

                    let Some(d) = mixer.buses.get_mut(index) else {
                        continue;
                    };

                    // A bus is a fader like any other: attached to its
                    // lock-free cell once, then polled and ramped every cycle.
                    // A freshly seen bus snaps to its gain, an existing one
                    // ramps. The DCAs riding it go on first, for the same reason
                    // a port's do.
                    let is_new = d.dynamics.control.is_none();
                    d.dynamics.set_dcas(&self.dcas);
                    d.dynamics.attach(&bus.control, bus.state, is_new);

                    d.balance.attach(&bus.balance_control, bus.balance, is_new);

                    d.analysis
                        .attach(&bus.meter, &bus.spectra, bus.meter_insertion, analyze);

                    // The channel layout is the one setting that is still
                    // bus-wide: the bus's analyzer toggle is the bus's alone,
                    // and each route into the bus carries its own.
                    d.kind = bus.kind;

                    attach.push(ChainHost::Bus { id: bus_id });
                }
                ClientEvent::BusRemoved(bus_id) => {
                    let Some(bus_id) = mixer.to_bus.remove(&bus_id) else {
                        continue;
                    };

                    if bus_id.index() >= mixer.buses.len() {
                        continue;
                    }

                    // Remove the bus efficiently.
                    mixer.buses.swap_remove(bus_id.index());

                    // Map the moved bus to the correct id.
                    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
                        mixer.to_bus.insert(bus.id, bus_id);
                    }
                }
                ClientEvent::BusInputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    // A route is keyed on the slot of its port, which is the
                    // local port of the first channel and stays put across
                    // layout changes.
                    let Some(slot) = self
                        .to_port
                        .get(&port)
                        .filter(|m| m.direction == Direction::Input)
                        .and_then(PortMapping::slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) else {
                        continue;
                    };

                    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    let data = entry(&mut bus_data.inputs, slot);

                    data.port = port;
                    data.enabled = bi.enabled;
                    data.insertion = bi.insertion;
                    data.channels = bi.channels;

                    // Attach the lock-free control handle; gain/mute/solo are
                    // polled from it each process cycle. Snap on first attach,
                    // ramp on subsequent updates.
                    // A send carries no DCA: it is a route into a bus rather
                    // than a strip, which is exactly what `DcaTarget` leaves no
                    // room to say.
                    let is_new = data.dynamics.control.is_none();

                    data.dynamics.attach(&bi.control, bi.state, is_new);

                    data.balance.attach(&bi.balance_control, bi.balance, is_new);

                    // Each route carries its own analyzer toggle, so one source
                    // through a bus can be examined on its own.
                    data.analysis
                        .attach(&bi.meter, &bi.spectra, bi.meter_insertion, bi.analyze);

                    // The enabled slots are what the mix walks, so they are
                    // recomputed here rather than derived every cycle.
                    bus_data.rebuild_routes();
                }
                ClientEvent::BusOutputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(slot) = self
                        .to_port
                        .get(&port)
                        .filter(|m| m.direction == Direction::Output)
                        .and_then(PortMapping::slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) else {
                        continue;
                    };

                    let channels = bo.channels;

                    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    let data = entry(&mut bus_data.outputs, slot);
                    data.port = port;
                    // A destination is "routed" as soon as it has a row.
                    // Whether that row delivers anything is its map against the
                    // widths in play, which the mix resolves per cycle,
                    // precomputing it here would go stale the moment either
                    // width changed.
                    data.routed = true;
                    data.channels = channels;

                    bus_data.rebuild_routes();
                }
                ClientEvent::PortOutputUpdated(from_port, to_port) => {
                    // Keyed on the slot of each port, which is the local port of
                    // its first channel and stays put across layout changes —
                    // the same indexing both sides of a bus use.
                    let Some(from_slot) = self
                        .to_port
                        .get(&from_port)
                        .filter(|m| m.direction == Direction::Input)
                        .and_then(PortMapping::slot)
                    else {
                        continue;
                    };

                    let Some(to_slot) = self
                        .to_port
                        .get(&to_port)
                        .filter(|m| m.direction == Direction::Output)
                        .and_then(PortMapping::slot)
                    else {
                        continue;
                    };

                    let shared = client.shared();
                    let ports = shared.ports().lock();

                    let Some(&channels) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                    else {
                        continue;
                    };

                    drop(ports);

                    let Some(input) = mixer.inputs.get_mut(from_slot) else {
                        continue;
                    };

                    let data = entry(&mut input.outputs, to_slot);
                    data.port = to_port;
                    // Routed as soon as there is a row. Whether it delivers
                    // anything is its map against the two widths in play, which
                    // the cycle resolves; precomputing it here would go stale
                    // the moment either width changed.
                    data.routed = true;
                    data.channels = channels;

                    input.rebuild_direct();
                }
                ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                    attach.push(host)
                }
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    value,
                } => self.set_plugin_setting(mixer, host, plugin_id, &key, &value),
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target,
                    insertion,
                    key,
                    value,
                } => mixer
                    .spectrum
                    .set_setting(client_id, view_id, target, insertion, key, value),
                ClientEvent::AnalyzerViewRemoved { client_id, view_id } => {
                    mixer.spectrum.remove_view(client_id, view_id);
                }
                ClientEvent::PluginRemoved(..) => {
                    // Always followed by a `PluginsChanged` for the same host,
                    // which is what adopts the chain the removal left behind.
                }
                // A DCA moving its fader needs no event at all: every strip
                // under it polls the same lock-free cell. What these carry is
                // the *membership* changing, which is a change to the strips.
                ClientEvent::DcaUpdated(_)
                | ClientEvent::DcaRemoved(_)
                | ClientEvent::DcaAssigned(..) => {
                    dcas_dirty = true;
                }
                // The wanted quantum is the one application setting the graph
                // cares about. Enforcement is re-evaluated rather than applied:
                // the setting may just as well have been switched off.
                ClientEvent::ConfigChanged(key) if key == api::GraphConfig::KEY => {
                    enforce_quantum(client, stream)?;
                }
                // Where a soloed strip is tapped, what happens to everything
                // else, and how loud the cue is. Read on the control plane so
                // the process path finds it already decided, exactly as it finds
                // every fader already polled.
                ClientEvent::ConfigChanged(key) if key == api::SoloConfig::KEY => {
                    // Acted on after the loop, with everything else this pass
                    // brought in; see the end of this method.
                }
                ClientEvent::ConfigChanged(_)
                | ClientEvent::ConfigRemoved(_)
                | ClientEvent::SessionSettingRemoved(..) => { /* not interested */ }
                ClientEvent::ForceQuantum(quantum) => {
                    if !stream.force_graph_quantum(quantum)? {
                        tracing::warn!(
                            ?quantum,
                            "Cannot write the graph quantum: no graph settings bound"
                        );
                    }
                }
                // A name and a colour are how a port or a bus is drawn, not how
                // it is mixed. The one keyed value the graph does care about is
                // a port's channel, which reaches it through `PortUpdated`.
                ClientEvent::PortConfigChanged(..) => { /* not interested */ }
                ClientEvent::BusConfigChanged(..) => { /* not interested */ }
                ClientEvent::DcaConfigChanged(..) => { /* not interested */ }
                ClientEvent::DcasReordered => { /* not interested */ }
                // A session is a way of looking at the mixer. Nothing about one
                // reaches the graph.
                ClientEvent::SessionUpdated(..)
                | ClientEvent::SessionConfigChanged(..)
                | ClientEvent::SessionRemoved(..)
                | ClientEvent::SessionSettingChanged(..)
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(..) => { /* not interested */ }
                ClientEvent::PortsReordered => { /* not interested */ }
                ClientEvent::BusesReordered => { /* not interested */ }
                ClientEvent::GraphLinkUpdated(id) => {
                    let shared = client.shared();
                    let graph_links = shared.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        self.graph.desired.insert(
                            id,
                            DesiredLink {
                                port: gl.port,
                                channel: gl.channel,
                                direction: gl.direction,
                                rule: gl.rule.clone(),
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
                ClientEvent::GraphNodeUpdated(_)
                | ClientEvent::GraphNodeRemoved(_)
                | ClientEvent::GraphPortUpdated(_)
                | ClientEvent::GraphPortRemoved(_)
                | ClientEvent::RuntimeLinksChanged => {
                    // Produced by this backend from the graph model; ignore the
                    // echo.
                }
                // Which strip a track taps, and where on it, is what decides
                // which points this cycle captures from and injects into — but
                // no flag is set for it. The set is restated after the loop on
                // every pass regardless, because the things that move it are not
                // all track events; see `refresh_tracks`.
                ClientEvent::TrackUpdated(_) | ClientEvent::TrackRemoved(_) => {
                    /* restated below */
                }
                // A take is a file on disk and a place on the timeline. Neither
                // is something the graph knows about: what the audio thread
                // reads and writes are the ring buffers `crate::tracks` fills
                // and drains, and which takes those are made of is settled
                // there. A lane's order is a fact about the window.
                ClientEvent::SnippetUpdated(_)
                | ClientEvent::SnippetRemoved(..)
                | ClientEvent::HistoryChanged
                | ClientEvent::RecordingUpdated(_)
                | ClientEvent::RecordingRemoved(_)
                | ClientEvent::TrackConfigChanged(..)
                | ClientEvent::TracksReordered => { /* not interested */ }
                // Whether the tape is rolling is polled from its own lock-free
                // cell every cycle, exactly as every fader is, so the event is
                // only how the *other* clients hear about it.
                ClientEvent::TransportChanged => { /* not interested */ }
            }
        }

        if dcas_dirty {
            let shared = client.shared();

            // Every strip a DCA can ride, restated. The smoother is deliberately
            // left where it is: putting a strip under a DCA that is pulled down,
            // or taking one back out, is a fader move and ramps like one.
            for (&id, mapping) in self.to_port.iter() {
                let Some(slot) = mapping.slot() else {
                    continue;
                };

                let dynamics = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.dynamics),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.dynamics),
                };

                let Some(dynamics) = dynamics else {
                    continue;
                };

                shared.dcas_riding(api::DcaTarget::Port { id }, &mut self.dcas);
                dynamics.set_dcas(&self.dcas);
            }

            for bus in mixer.buses.iter_mut() {
                shared.dcas_riding(api::DcaTarget::Bus { id: bus.id }, &mut self.dcas);
                bus.dynamics.set_dcas(&self.dcas);
            }
        }

        // Restated on every pass rather than behind a dirty flag, and that is
        // deliberate: a track's rings are sized against the graph rate, which is
        // not known until the first cycle has run, and against the width of the
        // strip it taps, which moves on a `PortUpdated` that says nothing about
        // tracks. A flag would have to be set at every point either of those can
        // change, including the ones nobody thinks of as touching a track.
        //
        // It compares rather than rebuilds — a ring is only remade when its
        // format actually moved — and it reuses its buffers, so a pass over a
        // mixer whose tracks have not changed is a walk and no allocation. A
        // track that has *gone* needs no flag either: it is simply not in what
        // the walk reads, so its rings are dropped by the same comparison.
        self.refresh_tracks(mixer, client);

        // How soloing listens, restated once per pass rather than tracked by a
        // dirty flag. Two entirely separate things move it (the `solo` config
        // row and whether any output is flagged a monitor), and a flag would
        // have to be set at every point either of them can change, including
        // the port that quietly stopped being a monitor by being removed. It
        // costs one lock on a path that already takes several.
        {
            let config = client.shared().solo_config();

            mixer.solo.insertion = config.insertion;
            mixer.solo.ignores_mute = config.ignores_mute;
            // Decibels are the setting; the audio path only ever wants the
            // linear gain, so the conversion happens here rather than per
            // cycle. `from_db` is exactly zero at the bottom of the range,
            // which is what makes the default a memset rather than a multiply
            // by something very small.
            mixer.solo.dim = dsp::from_db(config.dim_db);
            mixer.solo.level = dsp::from_db(config.level_db);
            // Resolved here and not in the cycle: whether anything is a monitor
            // is a question about the control plane's own list, and a process
            // callback that had to walk it before it knew what a fader meant
            // would be asking it at the worst possible moment.
            mixer.solo.routing = config.mode.resolve(mixer.outputs.iter().any(|d| d.monitor));
        }

        if !attach.is_empty() {
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            for host in attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                self.attach_plugins(mixer, host, chain);
            }
        }

        // After the chains have been attached above, since a plugin tap is one
        // of the three things that can reach an output port.
        mixer.refresh_feeds();

        // This also covers ports, buses, or links attached after the analyzer
        // view that requested them.
        mixer.sync_analyzer_requests();

        // Analyzer settings arrive on this control-plane pass. Rebuild their
        // shared coefficient bank here whenever the graph rate is already
        // known, leaving only an actual graph-rate transition to be handled by
        // the process callback.
        if mixer.graph_rate != 0 {
            drop(mixer.spectrum.config(mixer.graph_rate));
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

        // Before the links are reconciled, because that is what they are
        // matched against: a rule is answered with exactly the ports the
        // browser was told about.
        self.publish_graph(client, our_node_global, stream);
        self.reconcile_graph_links(node_id, our_node_global, stream)?;
        self.publish_runtime_links(client, stream);
        Ok(())
    }

    /// Every graph port a rule currently matches, as `(node, port)` globals.
    ///
    /// Answered from the snapshot rather than from the live graph, so what a
    /// link connects and what the rules window lists as matching are the same
    /// set by construction, including both filters, since a rule that named a
    /// MIDI port would otherwise link one that no browser ever showed.
    ///
    /// `direction` is the *livemix* port's, and what is looked for is the other
    /// way round. Not something the rule is left to say: a rule broad enough to
    /// name a whole node names both sides of it, and a link from an input to an
    /// input is not a link at all.
    fn matching_ports(
        &self,
        rule: &api::Rule,
        direction: api::Direction,
    ) -> Vec<(GlobalId, GlobalId)> {
        let mut matches = Vec::new();
        let wanted = direction.opposite();

        for port in self.graph.ports_seen.values() {
            if port.direction != wanted {
                continue;
            }

            let Some(node) = self.graph.nodes_seen.get(&port.node) else {
                continue;
            };

            if !rule.is_match(&port.matched(node)) {
                continue;
            }

            matches.push((GlobalId::new(node.id.get()), GlobalId::new(port.id.get())));
        }

        matches
    }

    /// Publish the current set of live links into shared state so the UI can
    /// show, per node group, exactly what has been connected.
    fn publish_runtime_links(&mut self, client: &SharedClient, stream: &Stream) {
        let mut links = Vec::new();

        for (&graph_link, per_port) in &self.graph.created {
            for (&ext_port_global, live) in per_port {
                // Resolve the port and the node behind it, for a friendly label
                // and for the two ids; skip if it has already vanished.
                let Some(port) = stream.graph_port(ext_port_global) else {
                    continue;
                };

                let node = stream.graph_node(port.node);

                links.push(RuntimeLink {
                    graph_link,
                    node: api::GlobalId::new(port.node.get()),
                    node_label: node.and_then(|n| n.description().map(str::to_owned)),
                    port: api::GlobalId::new(port.id.get()),
                    port_name: port.name().map(str::to_owned),
                    active: live.global.is_some(),
                });
            }
        }

        // Stable order so change detection and the UI stay steady.
        links.sort_by_key(|l| (l.graph_link.get(), l.node.get(), l.port.get()));

        if links != self.graph.runtime_seen {
            self.graph.runtime_seen = links.clone();
            client.shared().set_runtime_links(links);
        }
    }

    /// Create/destroy PipeWire links so the graph matches the desired set.
    ///
    /// A link names a rule rather than one endpoint, so it fans out to *every*
    /// port currently matching it, which is what makes one link able to say
    /// "both capture channels of that interface", and what always had to happen
    /// anyway, since `node.name` is not unique and two identical devices share
    /// one.
    ///
    /// Matched against the snapshot `publish_graph` just took rather than
    /// against the live graph, which is what makes the ports this connects
    /// exactly the ports the browser listed as matching: one filter, one
    /// conversion, one answer.
    fn reconcile_graph_links(
        &mut self,
        node_id: ClientNodeId,
        our_node_global: GlobalId,
        stream: &mut Stream,
    ) -> Result<()> {
        // Snapshot desired links so `created`/`by_object` can be mutated
        // freely.
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        for (glid, want) in wants {
            // Our own port's global id, if the link is enabled and the channel
            // it attaches to has been echoed by the registry yet.
            let own_port_global = want
                .enabled
                .then(|| self.to_port.get(&want.port))
                .flatten()
                .and_then(|m| {
                    let local = *m.channels.get(want.channel as usize)?;
                    stream.own_port_global(node_id, m.direction, local)
                });

            // Every external port this link should currently connect to. Empty
            // when disabled or our own port isn't ready.
            let matches = if own_port_global.is_some() {
                self.matching_ports(&want.rule, want.direction)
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

                    // Orient: a livemix output feeds an external input; a
                    // livemix input captures from an external output.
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

            // Drop the (now empty) map so a disabled/removed link leaves no
            // trace.
            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }
        }

        Ok(())
    }

    /// Push what livemix can see of the graph into shared state, so that every
    /// browser has the same model of it. Diffs against the last snapshot so a
    /// graph that has not moved produces nothing.
    ///
    /// Two filters, and they are the only two. Our own node is left out (its
    /// ports are livemix's own strips, and offering them here would be offering
    /// to link livemix to itself), and so is anything that is not audio, since
    /// a MIDI port shown in a patchbay is one that can be named in a rule and
    /// then never linked. Everything that survives both is reported *whole*:
    /// which properties matter is the rule's business, not this pass's.
    fn publish_graph(&mut self, client: &SharedClient, our_node_global: GlobalId, stream: &Stream) {
        let mut seen: HashMap<GlobalId, &client::GraphNode> = HashMap::new();

        for node in stream.graph_nodes() {
            seen.insert(node.id, node);
        }

        let mut nodes: BTreeMap<api::GlobalId, api::GraphNode> = BTreeMap::new();
        let mut ports: BTreeMap<api::GlobalId, api::GraphPort> = BTreeMap::new();

        for port in stream.graph_ports() {
            if port.node == our_node_global || !port.is_audio() {
                continue;
            }

            // A port whose node has not been announced yet is one nothing can
            // be said about: it is named as a channel of a device, and half of
            // that is missing. The next graph change brings it back.
            let Some(node) = seen.get(&port.node) else {
                continue;
            };

            let node_id = api::GlobalId::new(node.id.get());

            nodes.entry(node_id).or_insert_with(|| api::GraphNode {
                id: node_id,
                props: props(&node.props),
            });

            let id = api::GlobalId::new(port.id.get());

            ports.insert(
                id,
                api::GraphPort {
                    id,
                    node: node_id,
                    direction: client_direction(port.direction),
                    props: props(&port.props),
                },
            );
        }

        let shared = client.shared();

        // Nodes arrive before the ports that belong to them, and leave after
        // them, so nothing downstream ever holds a port whose node it has not
        // been told about.
        for (id, node) in &nodes {
            if self.graph.nodes_seen.get(id) != Some(node) {
                shared.upsert_graph_node(node.clone());
            }
        }

        for (id, port) in &ports {
            if self.graph.ports_seen.get(id) != Some(port) {
                shared.upsert_graph_port(port.clone());
            }
        }

        for &id in self.graph.ports_seen.keys() {
            if !ports.contains_key(&id) {
                shared.remove_graph_port(id);
            }
        }

        for &id in self.graph.nodes_seen.keys() {
            if !nodes.contains_key(&id) {
                shared.remove_graph_node(id);
            }
        }

        self.graph.nodes_seen = nodes;
        self.graph.ports_seen = ports;
    }
}

/// Copy what an object announced itself with onto the wire.
fn props(props: &Properties) -> api::Props {
    props
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect()
}

/// Convert a client-library direction into the api direction.
fn client_direction(direction: Direction) -> api::Direction {
    match direction {
        Direction::Input => api::Direction::Input,
        Direction::Output => api::Direction::Output,
    }
}

/// [`Transport`] over a PipeWire client node, for the span of one cycle.
///
/// Built fresh each cycle in the arena the mixer is already using, so it costs
/// nothing beyond the borrows it holds.
struct PipeWire<'a, 'arena> {
    node: &'a ClientNode,
    stats: &'a mut Stats,
    /// Buffers taken this cycle, indexed by [`Acquired`].
    ///
    /// Held here rather than by the mixer so `PortOutputBuffer`'s own recycling
    /// keeps working untouched: `bumpalo::collections::Vec` runs its elements'
    /// destructors, so one that is never published still returns its
    /// reservation through `Drop` exactly as before. (`Bump::alloc` would
    /// *not*, that distinction is load-bearing here.)
    acquired: bumpalo::collections::Vec<'arena, Option<PortOutputBuffer<'a>>>,
}

impl<'a, 'arena> PipeWire<'a, 'arena> {
    fn new(node: &'a ClientNode, stats: &'a mut Stats, alloc: &'arena bumpalo::Bump) -> Self {
        Self {
            node,
            stats,
            acquired: bumpalo::collections::Vec::new_in(alloc),
        }
    }
}

impl Transport for PipeWire<'_, '_> {
    fn clock(&self) -> Option<Clock> {
        let clock = self.node.clock()?;

        Some(Clock {
            // In PipeWire the clock rate is a fraction of seconds per sample,
            // so its denominator is the rate in Hz.
            rate: clock.rate.denom,
            duration: clock.duration as usize,
            cycle: clock.cycle,
            nanos: clock.nanos(),
        })
    }

    fn start_cycle(&mut self) -> Result<bool> {
        let started = self.node.start_process(self.stats)?;

        #[cfg(feature = "timings")]
        if started
            && let Some(a) = &self.node.activation
            && let Some(at) = self.node.processing_started().map(|t| t.get())
        {
            let signal_time = unsafe { client::ptr::volatile!(a, signal_time).read() };
            let diff = at.wrapping_sub(signal_time);
            tracing::info!(target: "timings", ?diff, ?signal_time, started = ?at);
        }

        Ok(started)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        self.node.end_process(self.stats)
    }

    fn inputs(
        &mut self,
        cycle: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        for port in self.node.ports.input_ports() {
            let mut deliveries = PipeWireDeliveries {
                mixes: port.mixes(),
                cycle,
                current: None,
                error: None,
            };

            visit(PortIndex::new(port.id.index() as u32), &mut deliveries);

            // Release whatever the visitor was last handed, plus anything it
            // did not bother to walk to.
            deliveries.release();

            if let Some(e) = deliveries.error {
                return Err(e);
            }
        }

        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for port in self.node.ports.output_ports() {
            visit(PortIndex::new(port.id.index() as u32));
        }
    }

    fn has_peers(&self, port: PortIndex) -> bool {
        let Ok(port) = self
            .node
            .ports
            .get(Direction::Output, PortId::new(port.index() as u32))
        else {
            return false;
        };

        port.mixes().next().is_some()
    }

    fn acquire(&mut self, port: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire> {
        let local = PortId::new(port.index() as u32);

        let Ok(port) = self.node.ports.get(Direction::Output, local) else {
            return Err(Acquire::Unnegotiated);
        };

        let ob = match port.next_output(cycle) {
            Ok(ob) => ob,
            Err(e) if e.no_free_buffer() => return Err(Acquire::Busy),
            Err(_) => return Err(Acquire::Unnegotiated),
        };

        // **The first block, asked for rather than indexed.** livemix advertises
        // one block per buffer, but how many a buffer actually has is read off
        // the wire in `use_buffers` and is the daemon's to decide — so a peer
        // announcing none is a `[0]` that panics the audio thread. A port with
        // no block is one that has not finished negotiating, which is a state
        // this already has an answer for.
        //
        // The region is a capacity rather than a length, so it may well be
        // larger than the quantum; the mixer decides what a short one means.
        let Some(data) = ob.buffer().datas.first() else {
            return Err(Acquire::Unnegotiated);
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
            return Err(Acquire::Unnegotiated);
        };

        let capacity = region.len();
        let handle = Acquired::new(self.acquired.len() as u32);
        self.acquired.push(Some(ob));
        Ok((handle, capacity))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(slot) = self.acquired.get_mut(acquired.index()) else {
            return 0;
        };

        let Some(ob) = slot.take() else {
            return 0;
        };

        // Asked for rather than indexed; see `acquire`. Nothing written is
        // nothing published, which is what a zero already means here.
        let Some(data) = ob.buffer().datas.first() else {
            return 0;
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
            return 0;
        };

        let len = region.len().min(samples.len());

        // SAFETY: The region is at least `len` samples long, and it is distinct
        // memory from the mixer's accumulator being copied out of.
        unsafe {
            ptr::copy_nonoverlapping(samples.as_ptr(), region.as_mut_ptr().cast::<f32>(), len);
        }

        data.write_chunk(ffi::Chunk {
            size: u32::try_from(len.saturating_mul(mem::size_of::<f32>())).unwrap_or(u32::MAX),
            offset: 0,
            stride: mem::size_of::<f32>() as i32,
            flags: ChunkFlags::NONE,
        });

        ob.have_data().stalled
    }
}

/// The sources feeding one PipeWire input port.
///
/// A buffer stays outstanding until the reader has moved on to the next one, so
/// the block the mixer is summing is never marked for refill underneath it.
struct PipeWireDeliveries<'a> {
    mixes: Mixes<'a>,
    cycle: u32,
    /// The buffer currently lent to the reader, and the region descriptor the
    /// lent slice points through.
    ///
    /// The descriptor has to be held rather than dropped after taking a slice
    /// from it: it owns nothing and frees nothing, but the slice borrows *it*
    /// rather than the mapping, so it has to outlive what the reader is given.
    current: Option<(PortInputBuffer<'a>, Region<[f32]>)>,
    error: Option<anyhow::Error>,
}

impl PipeWireDeliveries<'_> {
    /// Hand back the buffer currently lent out, if any.
    fn release(&mut self) {
        if let Some((ib, _)) = self.current.take() {
            // SAFETY: The reader is done with this block, it has either asked
            // for the next one or finished the port.
            unsafe {
                ib.need_data();
            }
        }
    }
}

impl Deliveries for PipeWireDeliveries<'_> {
    fn next(&mut self) -> Option<Delivery<'_>> {
        self.release();

        if self.error.is_some() {
            return None;
        }

        let mix = self.mixes.next()?;

        // A source that has not handed over its buffer by the time this
        // cycle runs cannot be waited for: the block is due now.
        if !mix.have_data(self.cycle) {
            return Some(Delivery::Missed);
        }

        let ib = match mix.next_input(self.cycle) {
            Ok(ib) => ib,
            Err(e) => {
                self.error = Some(e.into());
                return None;
            }
        };

        // Asked for rather than indexed; see `PipeWire::acquire`. A buffer with
        // no block is a peer that announced none, which is the error funnel this
        // path already has rather than a panicked audio thread.
        let Some(data) = ib.buffer().datas.first() else {
            self.error = Some(anyhow!("An input buffer with no data block"));
            return None;
        };

        // SAFETY: This is an input buffer the producer has handed over, so
        // its region is initialized.
        let Some(region) = (unsafe { data.valid_region() }) else {
            self.error = Some(anyhow!("No valid memory region"));
            return None;
        };

        let region = match region.cast_array::<f32>() {
            Ok(region) => region,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };

        // Stored before the slice is taken, so what the reader gets borrows
        // from `self` and lives until the next call to `release`.
        let (_, region) = self.current.insert((ib, region));
        Some(Delivery::Block(region.as_slice()))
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
            // Advertise a *single* rate, the graph clock rate, not a range.
            // livemix has no inline resampler and always processes at the
            // driver clock, so it must only accept that one rate. Advertising a
            // range that includes a source's native rate (e.g. 44100) lets
            // PipeWire link the source without a resampler; livemix then
            // consumes that slower-rate stream at the graph clock and starves
            // by exactly the rate ratio (44100/48000, about 8%). Pinning the rate
            // forces PipeWire to insert the resampler on the source side
            // instead.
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

    // Every port offers an async (double-slot) buffer area alongside the plain
    // one, so PipeWire can hand buffers over a cycle boundary in both
    // directions: livemix reads what a producer completed last cycle, and a
    // consumer reads what livemix completed last cycle.
    //
    // This must not be restricted to input ports. PipeWire only sets
    // `PW_IMPL_PORT_FLAG_ASYNC` on a port that enumerates `SPA_IO_AsyncBuffers`
    // here (`check_param_io` in pipewire's `impl-port.c`), and a link is async
    // only when *both* of its ports carry that flag (`impl-link.c`).
    // Advertising it on inputs alone therefore leaves every livemix->sink link
    // synchronous no matter what `node.async` says, which forces the sink to
    // consume within the same cycle livemix produced. PipeWire's own comment on
    // that path spells out that same-cycle handover is only safe when the peer
    // has *reliable* scheduling; a bluetooth sink does not, and crackles.
    // `pipewire-jack` advertises both areas on every port with no direction
    // check.
    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::ASYNC_BUFFERS,
        size: mem::size_of::<ffi::IoAsyncBuffers>(),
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

            // A SPA range choice is written (default, min, max) and the default
            // has to lie inside the range -- this previously advertised a
            // default of 512 against a minimum of 8192, which is not a range
            // any peer can intersect meaningfully.
            //
            // The default is the value that actually decides the outcome:
            // PipeWire parses this property as a plain Int (so it reads the
            // choice's default, not its bounds) and then takes the largest
            // default across both ends of the link, in `pw_buffers_negotiate`.
            // It therefore has to cover the largest quantum livemix could be
            // asked to run, exactly as PipeWire's own ports size theirs against
            // `clock.quantum-limit`. The minimum stays at the smallest block
            // livemix would accept.
            obj.property(id::ParamBuffers::SIZE).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| {
                    choice.write((
                        QUANTUM_LIMIT * mem::size_of::<f32>() as u32,
                        WANTED_BUFFER_SAMPLES * mem::size_of::<f32>() as u32,
                        i32::MAX,
                    ))
                },
            )?;

            obj.property(id::ParamBuffers::STRIDE)
                .write(mem::size_of::<f32>())?;
            Ok(())
        },
    )?)?;

    // Report the latency this port contributes so PipeWire can accumulate it
    // along the graph. Without this the node is a hole in that accumulation:
    // livemix is async, so it really does delay audio by a full cycle, and
    // every consumer downstream was being told nothing about it. The delay is
    // exactly one quantum whatever the rate or buffer size, so it is expressed
    // in quanta and the rate/nanosecond fields are left at zero.
    port.params.push(pod.clear_mut().embed(param::Latency {
        direction: Id(match port.direction {
            Direction::Input => 0,
            Direction::Output => 1,
        }),
        min_quantum: PROCESS_LATENCY_QUANTUM,
        max_quantum: PROCESS_LATENCY_QUANTUM,
        min_rate: 0,
        max_rate: 0,
        min_ns: 0,
        max_ns: 0,
    })?)?;

    port.params.set_writable(id::Param::FORMAT);
    Ok(())
}

/// How many channels the strip a track taps carries.
///
/// `None` for a strip this cycle's graph does not have, which is a track whose
/// port has been unplugged: it captures nothing and plays nothing until the port
/// comes back, rather than recording silence at a width guessed from the last
/// time it was there.
///
/// A free function rather than a method, so that the port table and the reusable
/// buffers beside it can be borrowed apart while the tracks are restated.
fn track_width(
    to_port: &HashMap<ApiPortId, PortMapping>,
    mixer: &Processor,
    target: TrackTarget,
) -> Option<u8> {
    let count = match target {
        TrackTarget::Port { id } => {
            let mapping = to_port.get(&id)?;
            let slot = mapping.slot()?;

            match mapping.direction {
                Direction::Input => mixer.inputs.get(slot)?.channels.len(),
                Direction::Output => mixer.outputs.get(slot)?.channels.len(),
            }
        }
        TrackTarget::Bus { id } => {
            let bus_id = mixer.to_bus.get(&id)?;
            mixer.buses.get(bus_id.index())?.kind.channels()
        }
    };

    // A strip with no channels this cycle is one that is not being fed at all;
    // a ring of zero width would be a take with no frames in it.
    u8::try_from(count.clamp(0, api::MAX_CHANNELS))
        .ok()
        .filter(|&c| c > 0)
}
