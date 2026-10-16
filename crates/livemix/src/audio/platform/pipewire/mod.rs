//! The mixer as a PipeWire client node.

mod bridge;
mod device;
mod feeds;
mod format;
mod graph;
mod latency;
/// Probes of real daemon scheduling and transport, beyond the cycle rig.
#[cfg(test)]
mod probe;
mod retirement;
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

use crate::audio::{Identity, control};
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

/// Properties for the aggregate graph node, which intentionally is not a Pulse device.
///
/// Pulse treats a device class as a promise of device formats; strip nodes own
/// those classes and publish their formats instead.
fn mixer_properties(icon: Option<&str>) -> Properties {
    let mut properties = Properties::new();
    properties.insert(prop::NODE_NAME, "livemix");
    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
    properties.insert(prop::MEDIA_TYPE, "Audio");
    properties.insert(prop::MEDIA_CATEGORY, "Duplex");
    properties.insert(prop::MEDIA_ROLE, "DSP");
    properties.insert(prop::NODE_ASYNC, "true");
    // Internal MIDI and playback need a graph clock without native links.
    // Keep it after disconnect too: releases, tails and meters still advance.
    // PipeWire supplies the driver; this node does not drive its own clock.
    properties.insert("node.always-process", "true");
    for (key, value) in application_properties(icon) {
        properties.insert(key, value);
    }
    if let Some(icon) = icon {
        properties.insert(prop::DEVICE_ICON_NAME, icon);
    }
    properties
}

/// The mixer as a PipeWire client node.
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

            if let Some(node) = self.current_node {
                self.bridge.advance_retirements(
                    &mut self.inner,
                    node,
                    &mut self.stream,
                    Instant::now(),
                )?;
            }

            self.bridge.sync_device_props(&mut self.stream)?;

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

            let timeout = match (diagnose, self.bridge.retirement_timeout(Instant::now())) {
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

    /// One cycle of a port standing as a node of its own.
    fn process_device(&mut self, node_id: ClientNodeId) -> Result<()> {
        let Ok(node) = self.stream.node(node_id) else {
            tracing::trace!(?node_id, "Cycle for a node that has gone");
            return Ok(());
        };

        if !node.start_process(&mut self.bridge.stats)? {
            return Ok(());
        }

        let Some(index) = self.bridge.device_for_node(node_id) else {
            node.end_process(&mut self.bridge.stats)?;
            return Ok(());
        };

        let cycle = node.clock().map_or(0, |clock| clock.cycle);
        let duration = node.clock().map_or(0, |clock| clock.duration as usize);

        let mut health = Health::default();
        let mut peers = false;
        let mut device_port = None;

        if let Some(device) = self.bridge.devices[index].as_ref() {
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

        if !health.is_clean() {
            tracing::debug!(port = ?device_port, ?health, "Device cycle faulted");
        }

        self.inner.window.merge(&health);
        Ok(())
    }

    fn run_stream(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        while let Some(ev) = self.stream.run(&self.poll, &mut self.recv)? {
            tracing::trace!(?ev, "Processing stream event");

            match ev {
                StreamEvent::Started => {
                    let properties = mixer_properties(self.bridge.icon.as_deref());
                    self.stream.create_object("client-node", &properties)?;
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        self.stream.client_node_set_active(node_id, true)?;

                        if self.bridge.device_for_node(node_id).is_some() {
                            continue;
                        }

                        self.current_node = Some(node_id);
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
                    self.bridge.latency_dirty = true;
                    let node = self.stream.node(node_id)?;
                    let port = node.ports.get(direction, port_id)?;

                    if let [param] = port.params.get(id::Param::FORMAT) {
                        let format = param.value.as_ref().read::<object::Format>()?;

                        match format.media_type {
                            id::MediaType::AUDIO => {
                                let negotiated =
                                    param.value.as_ref().read::<object::AudioFormat>()?;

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
                    self.bridge.latency_dirty = true;
                    tracing::trace!("Removed format parameter from port {direction}/{port_id}");

                    if let Some(index) = self.bridge.transport_index(node_id, port_id) {
                        self.inner
                            .set_format(client_direction(direction), index, None);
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
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_)
                | StreamEvent::GraphConnectionAdded(_)
                | StreamEvent::GraphConnectionRemoved(_) => {
                    self.bridge.graph.dirty = true;
                    self.bridge.latency_dirty = true;
                }
                StreamEvent::GraphLinkCreated { object, id } => {
                    self.bridge.note_graph_link_created(self.client, object, id);
                }
                StreamEvent::GraphLinkRemoved { object } => {
                    self.bridge.note_graph_link_removed(object);
                }
                StreamEvent::GraphLinkFailed { object, error } => {
                    self.bridge
                        .note_graph_link_failed(self.client, object, &error);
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

        if let Some(node_id) = self.current_node {
            self.bridge
                .reconcile_graph(self.client, node_id, &mut self.stream)?;
            self.bridge
                .refresh_connections(&mut self.inner, node_id, &self.stream);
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
