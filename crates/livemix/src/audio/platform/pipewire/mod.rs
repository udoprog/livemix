//! The mixer as a set of PipeWire client nodes.
//!
//! A portless anchor named `livemix` keeps the desk scheduled with nothing
//! linked; each virtual device is a node of its own; and each strip without
//! one is a capture or playback stream of its own (see `streams`). No link joins two of them. They share one `node.group`, so
//! they run under one driver, and `schedule` orders the mix within the cycle.

mod bridge;
mod device;
mod endpoints;
mod feeds;
mod format;
mod graph;
mod latency;
/// Probes of real daemon scheduling and transport, beyond the cycle rig.
#[cfg(test)]
mod probe;
mod retirement;
mod schedule;
mod stream_volume;
mod streams;
mod targets;
/// A private PipeWire, WirePlumber and pipewire-pulse for those probes.
#[cfg(test)]
mod testbed;
mod transport;

use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use client::events::{
    ObjectKind, RemovePortParamEvent, SetNodeParamEvent, SetPortParamEvent, StreamEvent,
};
use client::{ClientNodeId, Stream};
use protocol::Connection;
use protocol::{Properties, id, object, prop};
use system::{Interest, Poll, PollEvent, RecvBuf, Token};

use crate::audio::{Identity, control};
use crate::mixer::{PROCESS_ARENA_BYTES, Processor};
use crate::{SharedClient, Wake};

use self::bridge::{Bridge, nodes_of_side};
use self::format::{enforce_quantum, format_name, publish_graph_clock};
use self::schedule::Side;
use self::transport::PipeWire;

/// How many descriptors one wakeup takes at a time.
const POLL_EVENTS: usize = 16;

/// How many times a wakeup will sweep for more before giving up and processing
/// what it has. See `AudioBackend::run`.
const POLL_SWEEPS: usize = 4;

/// How often the scheduling diagnostic says where every node stands, once it
/// has been switched on. See `AudioBackend::run`.
const SCHEDULE_REPORT: Duration = Duration::from_secs(1);

/// The name and identifier livemix owns its client and nodes under.
const APPLICATION: &str = "livemix";

/// The properties of livemix's client object, which libpipewire would fill in
/// for a client linked against it.
fn client_properties(identity: &Identity) -> Properties {
    let mut properties = Properties::new();

    for (key, value) in application_properties(identity.icon.as_deref()) {
        properties.insert(key, value);
    }

    properties.insert(prop::APPLICATION_PROCESS_ID, std::process::id().to_string());

    let process = [
        (prop::APPLICATION_PROCESS_BINARY, &identity.binary),
        (prop::APPLICATION_PROCESS_USER, &identity.user),
        (prop::APPLICATION_PROCESS_HOST, &identity.host),
    ];

    for (key, value) in process {
        if let Some(value) = value {
            properties.insert(key, value.as_str());
        }
    }

    properties
}

/// The ownership every node livemix creates names, beside its own identity.
pub(super) fn application_properties(icon: Option<&str>) -> Vec<(&'static str, String)> {
    let mut properties = vec![
        (prop::APPLICATION_NAME.as_str(), APPLICATION.to_owned()),
        (prop::APPLICATION_ID.as_str(), APPLICATION.to_owned()),
    ];

    if let Some(icon) = icon {
        properties.push((prop::APPLICATION_ICON_NAME.as_str(), icon.to_owned()));
    }

    properties
}

/// What every node livemix creates says about who owns it and which desk it
/// belongs to.
pub(super) struct Common {
    group: String,
    icon: Option<String>,
    /// Whether the output side hands on its mix a cycle late; see
    /// [`Common::output_properties`].
    pub(super) async_outputs: bool,
}

impl Common {
    /// The ownership of this process's nodes. The group is named after the
    /// process, so two desks running side by side never merge into one.
    pub(super) fn new(icon: Option<String>) -> Self {
        Self {
            group: format!("livemix-{}", std::process::id()),
            icon,
            async_outputs: false,
        }
    }

    /// What every output-side node (a playback stream, a virtual source) says
    /// about how it is scheduled. It runs once the mix has triggered it, so it
    /// hands on this cycle's mix. Made async, what it feeds stops waiting for
    /// it and reads the cycle before instead: one quantum later, but a mix that
    /// runs long cannot make the graph late. Input-side nodes are never async,
    /// which would add a quantum on the way in and protect nothing.
    pub(super) fn output_properties(&self) -> [(&'static str, String); 2] {
        [
            (prop::NODE_TRIGGER.as_str(), "true".to_owned()),
            (prop::NODE_ASYNC.as_str(), self.async_outputs.to_string()),
        ]
    }

    /// **The properties of a capture stream: the same, less the policy group.**
    /// livemix recording a device is livemix using it, for takes, meters and
    /// what it plays out, and not a filter passing it on to whoever records
    /// from the desk. WirePlumber counts a recording stream in a link group
    /// only through an app recording from that group, so a grouped capture of
    /// a Bluetooth headset's microphone never put the headset in the headset
    /// profile it needs to capture at all. Without the group it counts like
    /// any recorder; autoconnect off and dont-move still keep WirePlumber from
    /// linking or moving it, and the scheduling group is unchanged.
    pub(super) fn capture_properties(&self) -> Vec<(&'static str, String)> {
        let mut properties = self.properties();
        properties.retain(|(key, _)| *key != prop::NODE_LINK_GROUP.as_str());
        properties
    }

    /// The icon theme name nodes name, where livemix has installed one.
    pub(super) fn icon(&self) -> Option<&str> {
        self.icon.as_deref()
    }

    /// The properties every node carries: one scheduling group, so all of
    /// them run under one driver and in one cycle, one policy group, so
    /// WirePlumber treats the desk as one filter and never links two of its
    /// nodes to each other, and who owns them. A capture stream leaves the
    /// policy group out; see [`Common::capture_properties`].
    pub(super) fn properties(&self) -> Vec<(&'static str, String)> {
        let mut properties = vec![
            (prop::NODE_GROUP.as_str(), self.group.clone()),
            (prop::NODE_LINK_GROUP.as_str(), self.group.clone()),
        ];

        properties.extend(application_properties(self.icon()));
        properties
    }
}

/// Properties for the anchor: the portless node that keeps the desk scheduled
/// with nothing linked, for internal playback and MIDI, and whose cycle the mix
/// runs in. It is no device and no stream, so no policy applies to it.
fn anchor_properties(common: &Common) -> Properties {
    let mut properties = Properties::new();
    properties.insert(prop::NODE_NAME, "livemix");
    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
    properties.insert(prop::MEDIA_TYPE, "Audio");
    // Releases, tails and meters still advance with nothing linked. PipeWire
    // supplies the driver; this node does not drive its own clock.
    properties.insert(prop::NODE_ALWAYS_PROCESS, "true");

    for (key, value) in common.properties() {
        properties.insert(key, value);
    }

    properties
}

/// The mixer as a set of PipeWire client nodes.
pub struct AudioBackend<'a> {
    inner: Processor,
    bridge: Bridge,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a Wake,
    notify: &'a Wake,
    client: &'a SharedClient,
    /// The anchor, once asked for.
    anchor: Option<ClientNodeId>,
    /// The anchor, once the daemon has made it.
    current_node: Option<ClientNodeId>,
    events: [PollEvent; POLL_EVENTS],
    recv: RecvBuf,
    stream: Stream,
    poll: Poll,
    n: usize,
}

unsafe impl Send for AudioBackend<'_> {}

impl<'a> AudioBackend<'a> {
    /// Construct a new audio backend.
    /// The `identity` is resolved by the caller because it asks the file system
    /// and the user database, and this is the thread that must not; its icon is
    /// `None` where livemix has not installed one, see `device_props`.
    pub(crate) fn new(
        shutdown: &'a Wake,
        notify: &'a Wake,
        client: &'a SharedClient,
        engine: Arc<crate::network::Engine>,
        identity: Identity,
        unlinked: bool,
    ) -> Result<Self> {
        let poll = Poll::new()?;

        let c = Connection::open()?;
        c.set_nonblocking(true)?;

        let mut stream = Stream::new(c, client_properties(&identity))?;

        let shutdown_token = stream.token()?;
        poll.add(shutdown.as_raw_fd(), shutdown_token, Interest::READ)?;

        let notify_token = stream.token()?;
        poll.add(notify.as_raw_fd(), notify_token, Interest::READ)?;

        let events = [PollEvent::EMPTY; POLL_EVENTS];
        let recv = RecvBuf::new();

        let mut bridge = Bridge::new(engine, identity.icon);
        bridge.graph.unlinked = unlinked;

        Ok(AudioBackend {
            bridge,
            inner: Processor::new(),
            shutdown_token,
            notify_token,
            shutdown,
            notify,
            client,
            anchor: None,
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
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        let diagnose = tracing::enabled!(target: "livemix::schedule", tracing::Level::DEBUG);
        let mut report_at = Instant::now();

        loop {
            // Before the cycles rather than after them, which is the other way
            // round from `deliver_controllers`: that acts on what a cycle
            // heard, and this puts a pitch somewhere for the next cycle to
            // play. Behind `run_stream` a press would wait out the quantum it
            // arrived in.
            {
                let shared = self.client.shared();
                control::deliver_auditions(&mut self.inner, &shared);
            }

            self.run_stream(&mut alloc)?;

            if self.current_node.is_some() {
                self.bridge.advance_retirements(
                    &mut self.inner,
                    &mut self.stream,
                    Instant::now(),
                )?;
            }

            self.bridge.sync_device_props(&mut self.stream)?;
            self.bridge.sync_stream_props(&mut self.stream)?;

            self.bridge.sync_latency(
                &mut self.inner,
                self.client,
                self.current_node,
                &mut self.stream,
            )?;

            {
                let shared = self.client.shared();
                let feedback = &mut self.bridge.feedback;

                control::deliver_controllers(feedback, &mut self.inner, &shared);

                control::deliver_feedback(feedback, &mut self.inner, &shared);
            }

            control::publish_carries(&mut self.inner, self.client);

            let mut rang = false;

            for (_, tap) in self.bridge.taps.iter_mut() {
                tap.flush();
                rang |= tap.take_wrote();
                self.bridge
                    .engine
                    .dropped(tap.at().link, tap.take_dropped());
            }

            if rang {
                self.bridge.engine.ring();
            }

            for (_, feed) in self.bridge.feeds.iter_mut() {
                self.bridge.engine.skipped(feed.at().link, feed.take_late());
            }

            let now = Instant::now();

            let deadline = match (
                self.bridge.retirement_timeout(now),
                self.bridge.stuck_link_timeout(now),
            ) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };

            if self.bridge.graph.dirty && self.current_node.is_some() {
                self.bridge
                    .reconcile_graph(self.client, &mut self.inner, &mut self.stream)?;
            }

            let timeout = match (diagnose, deadline) {
                (true, Some(timeout)) => timeout.min(SCHEDULE_REPORT.as_millis() as i32),
                (true, None) => SCHEDULE_REPORT.as_millis() as i32,
                (false, Some(timeout)) => timeout,
                (false, None) => -1,
            };
            self.n = self.poll.poll(&mut self.events, timeout)?;

            if self.stream_drive()? {
                self.bridge.warn_retirements_on_shutdown();
                return Ok(());
            }

            for _ in 0..POLL_SWEEPS {
                self.stream.sync_interest(&self.poll)?;
                self.n = self.poll.poll(&mut self.events, 0)?;

                if self.n == 0 {
                    break;
                }

                if self.stream_drive()? {
                    self.bridge.warn_retirements_on_shutdown();
                    return Ok(());
                }
            }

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

    /// One node's cycle. An output-side node only hands on what the mix
    /// wrote it; an input-side node counts towards the cycle's mix, and the
    /// last of them runs it.
    fn process(&mut self, node_id: ClientNodeId, alloc: &mut bumpalo::Bump) -> Result<()> {
        let Ok(node) = self.stream.node(node_id) else {
            tracing::trace!(?node_id, "Cycle for a node that has gone");
            return Ok(());
        };

        if !node.start_process(&mut self.bridge.stats)? {
            return Ok(());
        }

        let cycle = node.driver_id().zip(node.clock().map(|clock| clock.cycle));
        self.bridge.write_monitors(node, node_id);
        node.end_process(&mut self.bridge.stats)?;

        let Some(anchor) = self.current_node else {
            return Ok(());
        };

        let side = if node_id == anchor {
            Some(Side::Input)
        } else {
            self.bridge.side(node_id)
        };

        if side != Some(Side::Input) {
            return Ok(());
        }

        let Some(cycle) = cycle else {
            return Ok(());
        };

        // Only the anchor's driver is counted: a node another driver has
        // reached for a moment, while the group is joined up, does not start a
        // second mix in somebody else's cycle.
        if self.stream.node(anchor)?.driver_id() != Some(cycle.0) {
            return Ok(());
        }

        let participants = nodes_of_side(
            Side::Input,
            anchor,
            &self.bridge.devices,
            &self.bridge.streams,
        );

        if !self.bridge.schedule.arrive(node_id, cycle, participants) {
            return Ok(());
        }

        self.process_main(anchor, alloc)?;

        let outputs = nodes_of_side(
            Side::Output,
            anchor,
            &self.bridge.devices,
            &self.bridge.streams,
        );

        for output in outputs {
            if let Err(error) = self.stream.trigger(output) {
                tracing::debug!(?output, %error, "Could not trigger an output");
            }
        }

        Ok(())
    }

    /// One cycle of the mixer itself: the whole of `read_inputs` through
    /// `write_outputs`, and what it reports about how long that took. Every
    /// output buffer it writes is handed on when its node is triggered.
    fn process_main(&mut self, anchor: ClientNodeId, alloc: &mut bumpalo::Bump) -> Result<()> {
        let outputs = nodes_of_side(
            Side::Output,
            anchor,
            &self.bridge.devices,
            &self.bridge.streams,
        );

        for output in outputs {
            if let Ok(node) = self.stream.node(output) {
                node.recycle_buffers();
            }
        }

        let node = self.stream.node(anchor)?;
        alloc.reset();

        let mut transport = PipeWire::new(
            &self.stream,
            node,
            &self.bridge.endpoints,
            &mut self.bridge.sequence_scratch,
            &mut self.bridge.sequence_events,
            &mut self.bridge.feeds,
            &mut self.bridge.taps,
            &mut self.bridge.inject,
            &self.bridge.retiring,
            alloc,
        );

        let previous_clock = (self.inner.graph_rate, self.inner.duration);
        self.inner
            .process(alloc, &mut transport)
            .context("Processing node")?;

        self.bridge.latency_dirty |= previous_clock != (self.inner.graph_rate, self.inner.duration);
        self.client.shared().set_graph_rate(self.inner.graph_rate);
        self.client
            .shared()
            .set_graph_quantum(self.inner.duration as u32);

        control::publish_timings(&mut self.inner, self.client);

        Ok(())
    }

    fn run_stream(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        while let Some(ev) = self.stream.run(&self.poll, &mut self.recv)? {
            tracing::trace!(?ev, "Processing stream event");

            match ev {
                StreamEvent::Started => {
                    let properties = anchor_properties(&self.bridge.common);

                    if let ObjectKind::Node(node) =
                        self.stream.create_object("client-node", &properties)?
                    {
                        self.anchor = Some(node);
                    }
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        self.stream.client_node_set_active(node_id, true)?;

                        if self.anchor != Some(node_id) || self.current_node.is_some() {
                            continue;
                        }

                        self.current_node = Some(node_id);
                        self.bridge.common.async_outputs =
                            self.client.shared().graph_config().async_outputs;
                        self.client.initialize(false);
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
                    self.process(node, alloc)?;
                }
                StreamEvent::SetPortParam(SetPortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    self.bridge.latency_dirty = true;
                    let node = self.stream.node(node_id)?;
                    let port = node.ports.get(direction, port_id)?;

                    if let [param] = port.params.get(id::Param::FORMAT) {
                        let format = param.value.as_ref().read::<object::Format>()?;

                        if format.media_type == id::MediaType::AUDIO {
                            let negotiated = param.value.as_ref().read::<object::AudioFormat>()?;
                            let name = format_name(negotiated.format);

                            self.client
                                .shared()
                                .update_graph_clock(|clock| clock.format = name);
                        } else if format.media_type != id::MediaType::APPLICATION {
                            tracing::error!(other = ?format.media_type, "Unsupported media type on port");
                        }
                    }

                    if let Some(index) = self.bridge.endpoints.index(node_id, direction, port_id) {
                        self.bridge
                            .sync_format(&mut self.inner, direction, index, &self.stream);
                    }
                }
                StreamEvent::RemovePortParam(RemovePortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    self.bridge.latency_dirty = true;
                    tracing::trace!("Removed format parameter from port {direction}/{port_id}");

                    if let Some(index) = self.bridge.endpoints.index(node_id, direction, port_id) {
                        self.bridge
                            .sync_format(&mut self.inner, direction, index, &self.stream);
                    }
                }
                StreamEvent::SetPortParam(SetPortParamEvent {
                    param: id::Param::LATENCY,
                    ..
                })
                | StreamEvent::RemovePortParam(RemovePortParamEvent {
                    param: id::Param::LATENCY,
                    ..
                }) => {
                    self.bridge.latency_dirty = true;
                }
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
                StreamEvent::SetNodeParam(SetNodeParamEvent {
                    node_id,
                    param: id::Param::PORT_CONFIG,
                    ..
                }) => {
                    self.bridge.apply_device_config(node_id, &mut self.stream)?;
                }
                StreamEvent::SetNodeParam(SetNodeParamEvent { node_id, param, .. }) => {
                    tracing::debug!(target: "livemix::device", ?node_id, ?param, "Unhandled node param");
                }
                StreamEvent::GraphPortLatencyChanged(_) => {
                    self.bridge.latency_dirty = true;
                }
                StreamEvent::GraphPortRemoved(id) => {
                    for object in self.bridge.note_graph_port_removed(id) {
                        self.stream.destroy_graph_link(object)?;
                    }

                    self.bridge.graph.dirty = true;
                    self.bridge.latency_dirty = true;
                }
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphConnectionAdded(_)
                | StreamEvent::GraphConnectionRemoved(_) => {
                    self.bridge.graph.dirty = true;
                    self.bridge.latency_dirty = true;
                }
                StreamEvent::GraphTargetsChanged => {
                    self.bridge.graph.dirty = true;
                }
                StreamEvent::GraphLinkCreated { object, id } => {
                    self.bridge.note_graph_link_created(self.client, object, id);
                }
                StreamEvent::GraphLinkRemoved { object } => {
                    self.bridge.note_graph_link_removed(object);
                }
                StreamEvent::GraphLinkState {
                    object,
                    state,
                    error,
                } => {
                    tracing::debug!(?object, ?state, ?error, "A link of ours changed state");
                    self.bridge.note_graph_link_state(object, state);
                }
                StreamEvent::GraphNodeState { id, state } => {
                    self.bridge.note_peer_node_state(id, state);
                }
                StreamEvent::GraphConnectionState { id, state } => {
                    tracing::debug!(?id, ?state, "A link to an app changed state");
                    self.bridge.graph.dirty = true;
                }
                StreamEvent::GraphLinkFailed { object, error } => {
                    let joined = self.bridge.joined_by_other(object, &self.stream);
                    self.bridge
                        .note_graph_link_failed(self.client, object, &error, joined);
                }
                StreamEvent::GraphSettingsChanged => {
                    publish_graph_clock(self.client, &self.stream);

                    enforce_quantum(self.client, &mut self.stream)?;
                }
                ev => {
                    tracing::debug!(?ev, "Unhandled stream event");
                }
            }
        }

        if self.current_node.is_some() {
            self.bridge
                .reconcile_graph(self.client, &mut self.inner, &mut self.stream)?;
            self.bridge
                .refresh_connections(&mut self.inner, &self.stream);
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

            if e.token == self.shutdown_token && self.shutdown.take()? {
                tracing::info!("Received shutdown signal, shutting down");
                return Ok(true);
            }

            if e.token == self.notify_token && self.notify.take()? {
                self.bridge.update_from_client(
                    &mut self.inner,
                    self.client,
                    self.current_node,
                    &mut self.stream,
                )?;
                continue;
            }

            self.stream.drive(&mut self.recv, e)?;
        }

        Ok(false)
    }
}
