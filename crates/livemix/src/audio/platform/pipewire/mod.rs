//! The mixer as a PipeWire client node.
//!
//! Livemix is one node in the graph like any other: the daemon owns the clock,
//! decides when this node runs, and hands it the buffers it is to read and write.
//! So what is here is a poller and the two callbacks it dispatches to; everything
//! that has an opinion is in a module beside it.
//!
//! - [`bridge`] is the control plane, the pass between cycles.
//! - [`device`] is a strip standing in the graph as a node of its own.
//! - [`ear`] is the port livemix listens to a control surface on.
//! - [`graph`] reconciles stored links against the links that are up.
//! - [`format`] is what livemix says it carries, and what it accepts.
//! - [`transport`] is one cycle, seen from the mixer's side.

mod bridge;
// The control-plane half of the network seam: which of a peer's streams feed
// which of the desk's ports.
mod device;
mod ear;
mod feeds;
mod format;
mod graph;
/// The one test that reaches the real transport, which is the one thing no rig
/// can be taught to do; see the module's own note.
#[cfg(test)]
mod probe;
mod transport;

use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::events::{
    ObjectKind, RemovePortParamEvent, SetNodeParamEvent, SetPortParamEvent, StreamEvent,
};
use client::{ClientNodeId, Direction, Stream};
use protocol::Connection;
use protocol::{Properties, id, object, prop};
use system::{Interest, Poll, PollEvent, RecvBuf, Token};

use crate::audio::control;
use crate::mixer::{PROCESS_ARENA_BYTES, Processor};
use crate::shared::Health;
use crate::{SharedClient, Wake};

use self::bridge::Bridge;
use self::device::cross_channel;
use self::format::{
    audio_format, control_format, enforce_quantum, format_name, publish_graph_clock,
};
use self::graph::client_direction;
use self::transport::PipeWire;

/// How many descriptors one wakeup takes at a time.
///
/// A cycle signals every node livemix runs — the mixer and one per port standing
/// as a node of its own — so a batch that is smaller than the desk splits a
/// cycle's wakeups across two of them, and a device on the wrong side of that
/// split is read a block late however carefully the run is ordered. Sized for a
/// desk with room to spare rather than for the one node this used to be; it is
/// an array on the stack of the audio thread, so the whole of what it costs is
/// its own size.
const POLL_EVENTS: usize = 16;

/// How many times a wakeup will sweep for more before giving up and processing
/// what it has. See `AudioBackend::run`.
const POLL_SWEEPS: usize = 4;

/// How often the scheduling diagnostic says where every node stands, once it
/// has been switched on. See `AudioBackend::run`.
const SCHEDULE_REPORT: Duration = Duration::from_secs(1);

/// The mixer as a PipeWire client node.
///
/// Livemix is one node in the graph like any other: the daemon owns the clock,
/// decides when this node runs, and hands it the buffers it is to read and
/// write. So the loop below is a poller — over the daemon connection, and over
/// the two doorbells the runtime rings — rather than anything that keeps time of
/// its own.
///
/// See [`super::super`] for what every backend owes the mixer, and
/// [`Bridge`] for the other half of this one: the pass between cycles that
/// reconciles shared state into the graph and into [`Processor`].
pub struct AudioBackend<'a> {
    inner: Processor,
    bridge: Bridge,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a Wake,
    notify: &'a Wake,
    client: &'a SharedClient,
    current_node: Option<ClientNodeId>,
    events: [PollEvent; POLL_EVENTS],
    recv: RecvBuf,
    stream: Stream,
    poll: Poll,
    n: usize,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl Send for AudioBackend<'_> {}

impl<'a> AudioBackend<'a> {
    /// Construct a new audio backend.
    /// The `icon` is the theme name a device publishes, or `None` where livemix
    /// has not installed one. Resolved by the caller because the answer is a
    /// question for the file system and this is the thread that must not ask
    /// one; see `device_props`.
    pub(crate) fn new(
        shutdown: &'a Wake,
        notify: &'a Wake,
        client: &'a SharedClient,
        engine: Arc<crate::network::Engine>,
        icon: Option<String>,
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

        let events = [PollEvent::EMPTY; POLL_EVENTS];
        let recv = RecvBuf::new();

        Ok(AudioBackend {
            bridge: Bridge::new(engine, icon),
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

        // **A stalled graph is silent, and a diagnostic that waits for a wakeup
        // would stall with it.** So switching this on is also what bounds the
        // wait below: run with `RUST_LOG=livemix::schedule=debug` and every node
        // livemix owns says once a second where it stands — its status, what it
        // is still waiting for, and the same for every peer it is expected to
        // wake. A graph that has stopped is a set of numbers that have stopped
        // with it, and the node whose `pending` never reaches zero is the one
        // holding the cycle.
        //
        // Asked once: a filter is a fact about how the process was started.
        let diagnose = tracing::enabled!(target: "livemix::schedule", tracing::Level::DEBUG);
        let mut report_at = Instant::now();

        loop {
            self.run_stream(&mut alloc)?;

            // Say where every device's fader is, if it has moved. Here rather
            // than on an event because there is no event to hang it on: gain and
            // mute are knob-rate, so the surface writes the lock-free cell and
            // coalesces behind a dirty flag, and nothing wakes this thread for
            // them. See `Bridge::sync_device_props`, which is two loads per
            // device when nothing has moved.
            self.bridge.sync_device_props(&mut self.stream)?;

            // **What a control surface said, acted on here rather than in the
            // cycle that heard it.** Moving a mapped control needs the model —
            // which mappings answer to the message, what the control is worth
            // now, whether a learn is armed — and the cycle may not take a lock
            // to find out. So the cycle copies and this drains, one wakeup
            // later, on this thread, beside every other control-plane pass.
            //
            // Unconditional and cheap: a desk with no control surface has no
            // ears, and the walk is over an empty vector.
            {
                let shared = self.client.shared();
                let feedback = &mut self.bridge.feedback;

                control::deliver_surfaces(feedback, &mut self.inner, &shared);

                // After, so a knob turned this wakeup is answered with silence
                // rather than with what it just said.
                control::deliver_feedback(feedback, &mut self.inner, &shared);
            }

            // **And the doorbell, once for everything the cycle put in.** A link
            // that waited on a clock instead would add up to that clock's period
            // to every run, and on the fast path that delay is the whole of what
            // the fast path was for.
            //
            // Here rather than in the cycle, because ringing takes a lock: the
            // cycle sets a flag per tap and this reads them, which is a walk of a
            // very short vector on a desk with links and an empty one on a desk
            // without. See `Engine::ring`.
            let mut rang = false;

            for (_, tap) in self.bridge.taps.iter_mut() {
                rang |= tap.take_wrote();
            }

            if rang {
                self.bridge.engine.ring();
            }

            // And what the feeds threw away catching up with a backlog, which
            // is here for the reason ringing is: it takes a lock, and a cycle
            // may not. A desk that is keeping up says nothing, so this is a
            // walk of a short vector and no lock at all. See `Engine::skipped`.
            for (_, feed) in self.bridge.feeds.iter_mut() {
                self.bridge.engine.skipped(feed.at().link, feed.take_late());
            }

            // Bounded only while the diagnostic is on, and by exactly its
            // period, so an idle desk still reports and a busy one is not woken
            // for it.
            self.n = self.poll.poll(
                &mut self.events,
                if diagnose {
                    SCHEDULE_REPORT.as_millis() as i32
                } else {
                    -1
                },
            )?;

            if self.stream_drive()? {
                return Ok(());
            }

            // **Notice everything a cycle has already signalled before any of it
            // is processed**, so the run of nodes handed to `run_stream` is the
            // whole of what is ready rather than however much of it fitted in
            // one `epoll_wait`. The order within that run is then ours to pick,
            // which is what puts an input device ahead of the mixer; a device
            // whose wakeup arrived in the *next* batch would have missed the
            // reordering entirely and been read a block late.
            //
            // **Sweeping is not waiting, and the difference is the whole of why
            // this is safe.** Each pass takes what is readable *now* and returns
            // at once when there is nothing, so the thread never blocks on a
            // node that has not been signalled. It must not: an input device is
            // signalled when the application feeding it has produced, and an
            // application that is late is exactly the case livemix's own node is
            // asynchronous in order to survive. Waiting for one would trade a
            // block of delay on a single channel for the mixer missing its own
            // deadline — every channel, and an xrun rather than a lag.
            //
            // Bounded because it is on the audio thread. `handle_read` drains
            // the eventfd it was woken for, so a sweep converges on its own;
            // the bound is there so that a descriptor which somehow stayed
            // readable would cost a few syscalls rather than the cycle.
            //
            // The interests each pass changed are applied before the next one,
            // which is what makes that convergence true of the connection as
            // well: its write interest is level-triggered and is dropped by the
            // very flush that emptied the buffer, so a sweep that polled before
            // applying it would be told the socket is writable for as long as
            // the bound allowed.
            for _ in 0..POLL_SWEEPS {
                self.stream.sync_interest(&self.poll)?;
                self.n = self.poll.poll(&mut self.events, 0)?;

                if self.n == 0 {
                    break;
                }

                if self.stream_drive()? {
                    return Ok(());
                }
            }

            // After the sweep, so what is reported is the state the cycle
            // actually ended in rather than whatever it was mid-drain.
            if diagnose {
                let now = Instant::now();

                if now >= report_at {
                    report_at = now + SCHEDULE_REPORT;
                    self.stream.report_scheduling();
                    self.bridge.stats.report();
                }
            }
        }
    }

    /// One cycle of the mixer itself: the whole of `read_inputs` through
    /// `write_outputs`, and what it reports about how long that took.
    fn process_main(&mut self, node: ClientNodeId, alloc: &mut bumpalo::Bump) -> Result<()> {
        let node = self.stream.node(node)?;
        alloc.reset();

        let mut transport = PipeWire::new(
            node,
            &mut self.bridge.stats,
            &mut self.bridge.sequence_scratch,
            &mut self.bridge.sequence_events,
            &mut self.bridge.feeds,
            &mut self.bridge.taps,
            alloc,
        );

        self.inner
            .process(alloc, &mut transport)
            .context("Processing node")?;

        // Publish the negotiated sample rate so the web layer can label spectrum
        // frequencies, and the quantum beside it so it can report the latency the
        // graph is actually running at. Cheap relaxed stores per cycle.
        self.client.shared().set_graph_rate(self.inner.graph_rate);
        self.client
            .shared()
            .set_graph_quantum(self.inner.duration as u32);

        control::publish_timings(&mut self.inner, self.client);

        // Meter levels are computed inline in `process` and published to
        // per-target atomics; nothing is shipped from here.
        Ok(())
    }

    /// One cycle of a port standing as a node of its own.
    ///
    /// **This is the whole of what a device does**: one pass carrying each
    /// channel from the side the desktop reaches to the side livemix is linked
    /// to, or back. No fader, no meter, no chain — everything a strip *is*
    /// happens on the mixer's own cycle, where it always did, against exactly
    /// the same slot.
    ///
    /// Which way the copy goes is the direction, and it reads backwards until it
    /// is said out loud: a livemix **input** is an `Audio/Sink`, so applications
    /// play into its input ports and this hands what arrived on to the auxiliary
    /// outputs the mixer is linked to; an **output** is an `Audio/Source`, and
    /// this carries what the mixer left on the auxiliary inputs out to the ports
    /// the desktop captures from.
    ///
    /// **A cycle that was claimed is settled whatever happens in it, and that is
    /// not a nicety.** A device node is *not* async, so the driver counts it in
    /// the `pending` it waits on and everything linked to it counts it in
    /// `required` — a claimed cycle that returns without `end_process` is a
    /// counter that never reaches zero and a graph that never completes. So
    /// every early return below is after the claim and goes through it.
    ///
    /// The mirror rule is that a cycle we were *not* triggered for is not ours
    /// to end either; see [`ClientNode::end_process`], which is where both
    /// halves are written down.
    fn process_device(&mut self, node_id: ClientNodeId) -> Result<()> {
        // **A wakeup that outlived its node is spent, not fatal.** The wakeup is
        // noticed on one pass and processed on the next, so a device switched
        // off in between leaves one behind naming nothing — and refusing it here
        // ended the audio thread, which is the whole desk rather than the one
        // channel that was turned off. Same reasoning as `Op::NodeUpdate`.
        let Ok(node) = self.stream.node(node_id) else {
            tracing::trace!(?node_id, "Cycle for a node that has gone");
            return Ok(());
        };

        // **A cycle we were not triggered for is not ours to run, or to end.**
        // The previous cycle's output buffers have not been recycled, and the
        // status belongs to whoever *is* running this cycle — writing to it here
        // is how a wakeup gets eaten. Word for word the head of `process_node`
        // in `impl-node.c`, which returns without touching anything; see
        // `ClientNode::end_process` for what happens to a sync node that does.
        if !node.start_process(&mut self.bridge.stats)? {
            return Ok(());
        }

        // A node whose device has gone. Its own removal is on the way, but until
        // it lands the graph is still triggering this node and still waiting on
        // it — so the cycle is claimed above and settled here with nothing in
        // it, rather than dropped. This is a device node's version of what
        // PipeWire does for a node scheduled after it stopped being active: run
        // nothing, signal the peers anyway.
        let Some(index) = self.bridge.device_for_node(node_id) else {
            node.end_process(&mut self.bridge.stats)?;
            return Ok(());
        };

        let cycle = node.clock().map_or(0, |clock| clock.cycle);
        let duration = node.clock().map_or(0, |clock| clock.duration as usize);

        // **A device's cycle is counted like the mixer's.** Everything below can
        // fail the way a cycle of the mix can — no free buffer to write into,
        // nothing ready to read, a block that is not a whole cycle long — and
        // every one of those is heard rather than seen. Left uncounted (which
        // they were) a device could drop or repeat a block on every cycle while
        // the DSP panel, the status badge and the tray all read clean, because
        // all three are fed from `Processor::window` and nothing outside the
        // mixer's own callback was writing to it.
        //
        // The counters are the mixer's, deliberately: what happens here *is* an
        // output xrun and an input xrun, and giving a device its own vocabulary
        // for the same faults would be two names for one thing.
        let mut health = Health::default();
        let mut peers = false;
        let mut device_port = None;

        if let Some(device) = self.bridge.devices[index].as_ref() {
            // **A node reads its input ports and writes its output ports**,
            // whichever way round the device is; what the direction decides is
            // which of its two sets is which. A sink is handed audio by the
            // desktop and passes it to the mixer, so it reads the desktop-facing
            // ports; a source is the same sentence backwards and reads the
            // auxiliaries the mixer feeds.
            let (sources, sinks) = match device.direction {
                Direction::Input => (&device.channels, &device.aux),
                Direction::Output => (&device.aux, &device.channels),
            };

            device_port = Some(device.port);

            for (&source, &sink) in sources.iter().zip(sinks) {
                peers |= cross_channel(node, source, sink, cycle, duration, &mut health);
            }
        }

        if let Some(device) = self.bridge.devices[index].as_mut() {
            device.peers = peers;
        }

        node.end_process(&mut self.bridge.stats)?;

        // **Named in the log as well as counted**, because the window they are
        // folded into is the whole desk's: a climbing `input_xruns` says
        // *something* is starving without saying whether it was a strip or one
        // of these. Only written when something actually went wrong, so a desk
        // running clean says nothing at all.
        if !health.is_clean() {
            tracing::debug!(port = ?device_port, ?health, "Device cycle faulted");
        }

        // Folded into the same window the mixer reports through, so a device
        // that is glitching shows up in the DSP panel, the status badge and the
        // tray exactly as a glitching mix does.
        self.inner.window.merge(&health);
        Ok(())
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
                    // The same icon the devices name, and for the same reason:
                    // this node is what a patchbay draws the whole mixer as, and
                    // it is the one row there that is livemix itself rather than
                    // one of its channels. Named only when it is installed; see
                    // `device_props`.
                    if let Some(icon) = &self.bridge.icon {
                        properties.insert(prop::DEVICE_ICON_NAME, icon);
                    }

                    self.stream.create_object("client-node", &properties)?;
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        // **`Props` is a device's claim, not every node's.** It
                        // is marked writable by `publish_device_props`, which is
                        // the one place that also *answers* a write. Claiming it
                        // here marked the mixer's own node writable too — an
                        // `Audio/Duplex` telling the desktop it would take a
                        // volume and then dropping it, since `apply_device_props`
                        // has nothing to aim a strip's fader at for a node that
                        // stands for the whole desk.
                        self.stream.client_node_set_active(node_id, true)?;

                        // **Only the mixer's own node is `current_node`.**
                        // `Stream::create_object` reports every client node
                        // through this event, and a port standing as a node of
                        // its own is one — so a device's creation claimed the
                        // name the whole pass below is addressed against, and
                        // the next `update_from_client` looked every livemix
                        // port's local ids up in the *device's* port table.
                        // That is `Port N not found in <direction> ports`, and
                        // it took the audio thread with it a moment after the
                        // switch was pressed.
                        //
                        // A device's node needs nothing here anyway:
                        // `Bridge::open_device` is called from that same pass
                        // and the ports, the properties and the scratch are all
                        // built before it returns.
                        if self.bridge.device_for_node(node_id).is_some() {
                            continue;
                        }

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
                // **A device's node has a cycle of its own**, and it is not
                // the mixer's: all it does is carry a block between its own two
                // sides. Which of them runs first is the graph's business now
                // that a link states the dependency, so there is nothing to
                // order here.
                StreamEvent::Process(node) if Some(node) != self.current_node => {
                    self.process_device(node)?;
                }
                StreamEvent::Process(node) => {
                    self.process_main(node, alloc)?;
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

                                if let Some(index) = self.bridge.transport_index(node_id, port_id) {
                                    self.inner.set_format(
                                        client_direction(direction),
                                        index,
                                        audio_format(&negotiated),
                                    );
                                }
                            }
                            // A sequence, which is the whole of what it says.
                            // There is no graph-wide reading to publish the way
                            // an audio format's name is: `application/control`
                            // is one thing, and a port either negotiated it or
                            // has no format at all.
                            id::MediaType::APPLICATION => {
                                if let Some(index) = self.bridge.transport_index(node_id, port_id) {
                                    self.inner.set_format(
                                        client_direction(direction),
                                        index,
                                        control_format(),
                                    );
                                }
                            }
                            other => {
                                tracing::error!(?other, "Unsupported media type on port");
                            }
                        }
                    }
                }
                StreamEvent::RemovePortParam(RemovePortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    tracing::trace!("Removed format parameter from port {direction}/{port_id}");

                    if let Some(index) = self.bridge.transport_index(node_id, port_id) {
                        self.inner
                            .set_format(client_direction(direction), index, None);
                    }
                }
                // **The desktop's own volume control, arriving.** A port
                // standing as a node of its own is a sink or a source as far as
                // the desktop is concerned, so it is drawn with a slider in
                // KDE's audio applet, in `wpctl`, in `pavucontrol` — and a
                // slider that moves nothing is worse than none. See
                // `Bridge::apply_device_props` for which way the values go.
                StreamEvent::SetNodeParam(SetNodeParamEvent {
                    node_id,
                    param: id::Param::PROPS,
                    ..
                }) => {
                    self.bridge.apply_device_props(
                        node_id,
                        &self.client.shared(),
                        &mut self.stream,
                    )?;
                }
                // **A session manager configuring the device**, and `PortConfig`
                // alone is the write that asks for an answer. `Format` arrives
                // just before it and is a statement about the node rather than a
                // question about its ports — answering that one too rebuilt the
                // ports twice per configure, and the second rebuild pulled the
                // ports out from under the adapter that had just resolved them
                // ("Failed to create links because of wrong ports"). See
                // `Bridge::apply_device_config`.
                StreamEvent::SetNodeParam(SetNodeParamEvent {
                    node_id,
                    param: id::Param::PORT_CONFIG,
                    ..
                }) => {
                    self.bridge.apply_device_config(node_id, &mut self.stream)?;
                }
                // Anything else the server writes is stored by the stream and
                // needs no answer; logged so the next one that does need an
                // answer is not silent for as long as `PortConfig` was.
                StreamEvent::SetNodeParam(SetNodeParamEvent { node_id, param, .. }) => {
                    tracing::debug!(target: "livemix::device", ?node_id, ?param, "Unhandled node param");
                }
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_)
                // A link appearing or going is what the patchbay's third state
                // is read off, and what a rule already in force has to be
                // applied over — so it dirties the pass like any other move of
                // the graph.
                | StreamEvent::GraphConnectionAdded(_)
                | StreamEvent::GraphConnectionRemoved(_) => {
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
                StreamEvent::GraphLinkFailed { object, error } => {
                    self.bridge.note_graph_link_failed(object, &error);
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
                // **Nothing the server says is dropped without saying so.** This
                // arm is where `PortConfig` sat for as long as a device node has
                // existed: the write arrived, was stored, and answered nobody,
                // and the only way to find it was to read WirePlumber's source
                // against a live graph. A silent catch-all is what made that
                // cost hours; a named one makes the next gap a `grep`.
                ev => {
                    tracing::debug!(?ev, "Unhandled stream event");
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
                if self.shutdown.take()? {
                    tracing::info!("Received shutdown signal, shutting down");
                    return Ok(true);
                }
            }

            if e.token == self.notify_token {
                if self.notify.take()? {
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
