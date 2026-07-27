use std::collections::VecDeque;
use std::future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use api::{
    BusId, ChainHost, ConfigKey, ControlGroupId, ControlTarget, GraphLinkId, MeterLevels, PluginId,
    PortId, SampleTarget, SessionId,
};
use parking_lot::Mutex;
use system::EventFd;
use tokio::sync::Notify;

use super::shared::ExternalPort;
use super::spectra::{SpectraExchange, SpectraFrame};
use super::{SharedState, shared};

pub(super) enum ClientNotify {
    /// Asynchronous notification.
    Notify(Notify),
    /// Write to event fd.
    EventFd(Arc<EventFd>),
}

impl ClientNotify {
    #[inline]
    pub(super) fn notify(&self) {
        match self {
            ClientNotify::Notify(notify) => notify.notify_one(),
            ClientNotify::EventFd(event_fd) => {
                if let Err(error) = event_fd.write(1) {
                    tracing::error!("Failed to notify client: {error}");
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ClientEvent {
    /// An application-level JSON configuration value changed.
    ConfigChanged(String),
    /// A session was created, or already existed.
    SessionUpdated(SessionId),
    /// One of a session's configuration values changed: its name or a colour.
    SessionConfigChanged(SessionId, ConfigKey),
    /// A session was removed. Clients in it are moved to the default session by
    /// whoever is holding them, which is the websocket layer.
    SessionRemoved(SessionId),
    /// One of a session's application-level JSON settings changed. Only a
    /// client that has joined that session has any use for it.
    SessionSettingChanged(SessionId, String),
    /// A client joined or left a session, so the count beside each of them has
    /// moved. Carries nothing: the population is counted from the live client
    /// set rather than carried around as a tally.
    SessionPresenceChanged,
    /// Move this client into a session and state everything it is showing.
    ///
    /// Like [`ClientEvent::ForceQuantum`], a command rather than a report, and
    /// the only one addressed to a single client: it is queued on whoever asked
    /// to join, never broadcast, because what a session is showing is only ever
    /// sent to the socket that is in it.
    JoinSession(SessionId),
    /// Write the graph's forced quantum now, or release it with `None`.
    ///
    /// The one command among these events: everything else says what changed and
    /// leaves each observer to decide what that means, while this asks the audio
    /// backend, the only client holding a PipeWire connection, to do something
    /// once. Nothing about it is persisted.
    ForceQuantum(Option<u32>),
    /// A port has been added.
    PortUpdated(PortId),
    /// One of a port's configuration values changed. Carried by key rather than
    /// as a variant per setting, so adding one adds nothing here.
    PortConfigChanged(PortId, ConfigKey),
    /// A port has been removed.
    PortRemoved(PortId),
    /// Ports have been reordered.
    PortsReordered,
    /// A bus has been added.
    BusUpdated(BusId),
    /// One of a bus's configuration values changed.
    BusConfigChanged(BusId, ConfigKey),
    /// A bus has been removed.
    BusRemoved(BusId),
    /// Buses have been reordered.
    BusesReordered,
    /// A source feeding a bus was added or changed.
    BusInputUpdated(BusId, PortId),
    /// A destination the bus mix is delivered to was added or changed.
    BusOutputUpdated(BusId, PortId),
    /// A control target was assigned to a group.
    ControlTargetAssigned(ControlGroupId, ControlTarget),
    /// A control target was unassigned from a group.
    ControlTargetUnassigned(ControlGroupId, ControlTarget),
    /// A control target was removed from all groups.
    ControlTargetRemoved(ControlTarget),
    /// A graph link has been added or updated.
    GraphLinkUpdated(GraphLinkId),
    /// A graph link has been removed.
    GraphLinkRemoved(GraphLinkId),
    /// An external port was discovered in the graph.
    ExternalPortDiscovered(ExternalPort),
    /// An external port disappeared from the graph.
    ExternalPortRemoved(ExternalPort),
    /// The set of live links the backend maintains has changed.
    RuntimeLinksChanged,
    /// A host's plugin chain changed structurally: a plugin added, moved,
    /// bypassed, or shifted between the pre-fader and post-fader chains.
    ///
    PluginsChanged(ChainHost),
    /// One setting changed. The key is parsed and normalized before it enters
    /// the queue.
    PluginSettingChanged {
        host: ChainHost,
        plugin_id: PluginId,
        key: crate::plugins::ConfigKey,
        value: api::ConfigValue,
    },
    /// One rendered analyzer view changed a normalized requirement.
    AnalyzerSettingChanged {
        client_id: usize,
        view_id: u32,
        target: Option<SampleTarget>,
        key: crate::plugins::ConfigKey,
        value: api::ConfigValue,
    },
    /// A rendered analyzer disappeared or its client disconnected.
    AnalyzerViewRemoved { client_id: usize, view_id: u32 },
    /// A plugin has been removed. Always followed by a `PluginsChanged` for the
    /// same host, so the deletion lands before the chain is re-stated.
    PluginRemoved(ChainHost, PluginId),
}

#[derive(Default)]
pub(crate) struct ClientSampling {
    samples: Vec<(SampleTarget, MeterLevels)>,
}

pub(super) struct Inner {
    index: usize,
    // Weak reference to inner collection.
    shared: Arc<shared::Inner>,
    // How to notify the specific client.
    notify: ClientNotify,
    // Queue of client events.
    queue: Mutex<VecDeque<ClientEvent>>,
    // The session this client is looking at, or `None` for a client that never
    // looks at anything: the audio backend and persistence both drain the same
    // queue but are in no session, which is what keeps them out of the count
    // beside each session in the picker.
    session: Mutex<Option<SessionId>>,
    // Set when control state (gain/mute/solo) changed and the client should
    // re-sync. This coalesces a burst of rapid updates (e.g. dragging a gain
    // knob) into a single wake-up and a single re-sync, instead of one queued
    // event and one round of locked work per update.
    state_dirty: AtomicBool,
    // Input samples sent from the audio backend.
    sampling: Mutex<ClientSampling>,
    // Notification send when samples have been updated.
    samples_notify: Notify,
    // Double-buffered spectrum frames sampled from the audio backend's
    // per-target cells.
    spectra: SpectraExchange,
}

impl Inner {
    /// Send a client event.
    #[inline]
    pub(crate) fn send(&self, event: ClientEvent) {
        self.queue.lock().push_back(event);
        self.notify.notify();
    }

    /// Mark the client's control state as dirty and wake it.
    ///
    /// Idempotent while already dirty: the wake-up only fires on the clean ->
    /// dirty transition, so a stream of updates collapses to a single pending
    /// notification. Safe because the producer stores the new state before
    /// marking and the consumer reads the latest state after clearing the flag
    /// (see [`Inner::take_state_dirty`]).
    #[inline]
    pub(crate) fn mark_state_dirty(&self) {
        if !self.state_dirty.swap(true, Ordering::AcqRel) {
            self.notify.notify();
        }
    }

    /// Clear and return the control-state dirty flag.
    #[inline]
    pub(crate) fn take_state_dirty(&self) -> bool {
        self.state_dirty.swap(false, Ordering::AcqRel)
    }

    /// The session this client is in, if it is in one.
    #[inline]
    pub(super) fn session(&self) -> Option<SessionId> {
        *self.session.lock()
    }

    /// Whether this client is the audio backend.
    ///
    /// The audio backend is the sole [`ClientNotify::EventFd`] client; observer
    /// clients (web, persistence) use [`ClientNotify::Notify`].
    #[inline]
    pub(super) fn is_audio_backend(&self) -> bool {
        matches!(self.notify, ClientNotify::EventFd(..))
    }

    /// Update samples.
    #[inline]
    pub(crate) fn update_samples<'s>(
        &self,
        samples: impl IntoIterator<Item = (&'s SampleTarget, MeterLevels)>,
    ) {
        let mut sampling = self.sampling.lock();

        sampling.samples.clear();

        sampling
            .samples
            .extend(samples.into_iter().map(|(id, sample)| (*id, sample)));

        self.samples_notify.notify_one();
    }

    /// Publish the latest spectrum frame and wake the client.
    ///
    /// Copies `source` into the client's private staging buffer and swaps it
    /// into the read slot; neither allocates after warmup.
    #[inline]
    pub(crate) fn publish_spectra(&self, source: &SpectraFrame) {
        self.spectra.publish(source);
    }
}

impl Drop for Inner {
    #[inline]
    fn drop(&mut self) {
        tracing::trace!(client.index = self.index, "Removing client");
        let joined = self.session.lock().take().is_some();
        self.shared.remove_client(self.index);

        // Leaving is the other half of joining: a client that goes away has to
        // stop being counted, and the picker everyone else is looking at says
        // so. Notified after the removal, so the count no longer sees us.
        if joined {
            self.shared.notify(ClientEvent::SessionPresenceChanged);
        }
    }
}

/// A shared client.
#[derive(Clone)]
pub struct SharedClient {
    inner: Arc<Inner>,
}

impl SharedClient {
    #[inline]
    pub(super) fn new(index: usize, shared: Arc<shared::Inner>, notify: ClientNotify) -> Self {
        Self {
            inner: Arc::new(Inner {
                index,
                shared,
                notify,
                queue: Mutex::new(VecDeque::new()),
                session: Mutex::new(None),
                state_dirty: AtomicBool::new(false),
                sampling: Mutex::new(ClientSampling::default()),
                samples_notify: Notify::new(),
                spectra: SpectraExchange::default(),
            }),
        }
    }

    /// Downgrade inner client.
    #[inline]
    pub(super) fn downgrade(&self) -> Weak<Inner> {
        Arc::downgrade(&self.inner)
    }

    /// Get a notification for when samples have been updated.
    #[inline]
    pub(crate) async fn samples_notified(&self) {
        self.inner.samples_notify.notified().await;
    }

    /// Collect output samples.
    #[inline]
    pub(crate) fn take_samples(&self, samples: &mut Vec<(SampleTarget, MeterLevels)>) {
        let mut sampling = self.inner.sampling.lock();
        samples.extend(sampling.samples.drain(..));
    }

    /// Get a notification for when spectra have been updated.
    #[inline]
    pub(crate) async fn spectra_notified(&self) {
        self.inner.spectra.notified().await;
    }

    /// Take the latest spectrum frame into `out`, returning whether a fresh
    /// frame was available. Reuses `out`'s buffers, so it does not allocate.
    #[inline]
    pub(crate) fn take_spectra(&self, out: &mut SpectraFrame) -> bool {
        self.inner.spectra.take(out)
    }

    /// Initialize client with events.
    pub(crate) fn initialize(&self) {
        let shared = self.shared();

        let mut queue = self.inner.queue.lock();

        for key in shared.config().lock().keys() {
            queue.push_back(ClientEvent::ConfigChanged(key.clone()));
        }

        // Every session is listed by every client, whichever one it is in: the
        // picker offers all of them. What a session is *showing* is not sent
        // here, only to whoever joins it.
        for (&session_id, session) in shared.sessions().lock().iter() {
            queue.push_back(ClientEvent::SessionUpdated(session_id));

            for field in api::ConfigField::SESSION {
                if session.config(field).is_some() {
                    queue.push_back(ClientEvent::SessionConfigChanged(session_id, field.key()));
                }
            }
        }

        queue.push_back(ClientEvent::SessionPresenceChanged);

        for port in shared.ports().lock().values() {
            queue.push_back(ClientEvent::PortUpdated(port.id));
        }

        for bus in shared.buses().lock().values() {
            queue.push_back(ClientEvent::BusUpdated(bus.id));

            for &port in bus.inputs.keys() {
                queue.push_back(ClientEvent::BusInputUpdated(bus.id, port));
            }

            for &port in bus.outputs.keys() {
                queue.push_back(ClientEvent::BusOutputUpdated(bus.id, port));
            }
        }

        for (&group_id, group) in shared.control_groups().read().groups.iter() {
            for &target in &group.targets {
                queue.push_back(ClientEvent::ControlTargetAssigned(group_id, target));
            }
        }

        for &id in shared.graph_links().lock().keys() {
            queue.push_back(ClientEvent::GraphLinkUpdated(id));
        }

        for port in shared.external_ports().lock().values() {
            queue.push_back(ClientEvent::ExternalPortDiscovered(port.clone()));
        }

        if !shared.runtime_links().lock().is_empty() {
            queue.push_back(ClientEvent::RuntimeLinksChanged);
        }

        // Existing chains need the same structural event as a newly changed
        // chain. In particular, a freshly connected web client starts with an
        // empty plugin store and can only populate it from these events.
        for &host in shared.plugins().lock().keys() {
            queue.push_back(ClientEvent::PluginsChanged(host));
        }

        // Analyzer requirements are live rather than persisted, but a newly
        // attached audio backend still needs the complete current set before
        // it can apply later deltas correctly.
        for (&(client_id, view_id), view) in shared.analyzer_views().lock().iter() {
            for (key, value) in &view.settings {
                queue.push_back(ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target: view.target,
                    key: key.clone(),
                    value: value.clone(),
                });
            }
        }
    }

    /// Get the next event for the client.
    #[inline]
    pub(crate) fn next(&self) -> Option<ClientEvent> {
        self.inner.queue.lock().pop_front()
    }

    /// Clear and return whether control state (gain/mute/solo) changed since the
    /// last check, signalling the client to re-sync current state.
    #[inline]
    pub(crate) fn take_state_dirty(&self) -> bool {
        self.inner.take_state_dirty()
    }

    /// Get the full shared state.
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState::new(&self.inner.shared)
    }

    /// Get the index of the client.
    pub(crate) fn index(&self) -> usize {
        self.inner.index
    }

    /// The session this client is in, if it has joined one.
    #[inline]
    pub(crate) fn session(&self) -> Option<SessionId> {
        self.inner.session()
    }

    /// Queue an event for this client alone, as opposed to every client.
    ///
    /// Only a command addressed to one client belongs here; everything that
    /// merely reports a change goes through the shared state so that every
    /// client hears the same thing.
    #[inline]
    pub(crate) fn send(&self, event: ClientEvent) {
        self.inner.send(event);
    }

    /// Join a session, reporting whether this moved the client.
    ///
    /// Only the count is published here; what the session is *showing* is sent
    /// by whoever joined it, which is the only place that knows which socket
    /// asked.
    pub(crate) fn join_session(&self, session_id: SessionId) -> bool {
        {
            let mut session = self.inner.session.lock();

            if *session == Some(session_id) {
                return false;
            }

            *session = Some(session_id);
        }

        self.shared().notify_session_presence();
        true
    }

    /// Return a future that can be awaited for notification.
    ///
    /// Note that if this client is not an asynchronous client, this will block
    /// forever.
    pub(crate) async fn notified(&self) {
        match &self.inner.notify {
            ClientNotify::Notify(notify) => notify.notified().await,
            ClientNotify::EventFd(..) => future::pending().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{ChainHost, ConfigValue, Insertion, PluginId, PluginKind, PortId, SampleTarget};

    use super::ClientEvent;
    use crate::config::{Config, Plugin};
    use crate::shared::Shared;

    #[test]
    fn initialize_announces_existing_plugin_chains_after_their_hosts() {
        let mut config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };

        config.plugins.insert(
            host,
            vec![Plugin {
                id: PluginId::random(),
                kind: PluginKind::Eq,
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                settings: BTreeMap::new(),
            }],
        );

        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();
        client.initialize();

        let events = std::iter::from_fn(|| client.next()).collect::<Vec<_>>();
        let bus = events
            .iter()
            .position(|event| matches!(event, ClientEvent::BusUpdated(id) if *id == bus_id))
            .unwrap();
        let plugins = events
            .iter()
            .position(|event| matches!(event, ClientEvent::PluginsChanged(h) if *h == host))
            .unwrap();

        assert!(bus < plugins);
    }

    #[test]
    fn initialize_replays_existing_analyzer_requirements() {
        let shared = Shared::from_config(&Config::new()).unwrap();
        let owner = shared.notify_client();
        let target = SampleTarget::Port { id: PortId::new(9) };
        owner.shared().set_analyzer_setting(
            owner.index(),
            7,
            Some(target),
            "bands",
            &ConfigValue::Int(96),
        );

        let observer = shared.notify_client();
        observer.initialize();

        assert!(std::iter::from_fn(|| observer.next()).any(|event| {
            matches!(
                event,
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id: 7,
                    target: Some(event_target),
                    ref key,
                    value: ConfigValue::Int(96),
                } if client_id == owner.index()
                    && event_target == target
                    && key.matches("bands")
            )
        }));
    }
}
