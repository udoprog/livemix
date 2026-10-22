use std::collections::VecDeque;
use std::future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use api::{
    BusId, ChainHost, ConfigKey, DcaId, DcaTarget, GlobalId, GraphLinkId, MeterLevels, PluginId,
    PortId, ProjectId, RecordingId, SampleTarget, SessionId, SnippetId, TrackId,
};
use musli_web::api::{AtomicChannelId, ChannelId};
use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::Wake;

use super::spectra::{SpectraExchange, SpectraFrame};
use super::{SharedState, shared};

pub(super) enum ClientNotify {
    Notify(Notify),
    Wake(Arc<Wake>),
}

impl ClientNotify {
    #[inline]
    pub(super) fn notify(&self) {
        match self {
            ClientNotify::Notify(notify) => notify.notify_one(),
            ClientNotify::Wake(wake) => {
                if let Err(error) = wake.signal() {
                    tracing::error!("Failed to notify client: {error}");
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ClientEvent {
    ConfigChanged(ConfigKey),
    ConfigRemoved(ConfigKey),
    SessionSettingRemoved(SessionId, ConfigKey),
    SessionUpdated(SessionId),
    SessionConfigChanged(SessionId, ConfigKey),
    SessionRemoved(SessionId),
    SessionSettingChanged(SessionId, ConfigKey),
    SessionPresenceChanged,
    MidiLearnChanged,
    PeersChanged,
    MidiPanic,
    JoinSession(SessionId),
    /// Run at this block size and rate now, taking whatever the machine wants
    /// for either with `None`.
    #[cfg_attr(
        not(unix),
        allow(dead_code, reason = "only a shared graph can drift off a quantum")
    )]
    ForceQuantum {
        quantum: Option<u32>,
        rate: Option<u32>,
    },
    PortUpdated(PortId),
    PortCarriesChanged(PortId),
    PortConfigChanged(PortId, ConfigKey),
    PortConfigRemoved(PortId, ConfigKey),
    PortRemoved(PortId),
    PortsReordered,
    /// Transient playback control; never a configuration or persistence write.
    PortPlayerChanged(PortId),
    BusUpdated(BusId),
    /// Transient playback control; never a configuration or persistence write.
    BusPlayerChanged(BusId),
    BusCarriesChanged(BusId),
    BusConfigChanged(BusId, ConfigKey),
    BusConfigRemoved(BusId, ConfigKey),
    BusRemoved(BusId),
    BusesReordered,
    DcaUpdated(DcaId),
    DcaConfigChanged(DcaId, ConfigKey),
    DcaConfigRemoved(DcaId, ConfigKey),
    DcaRemoved(DcaId),
    DcasReordered,
    DcaAssigned(DcaId, DcaTarget, bool),
    BusInputUpdated(BusId, PortId),
    BusOutputUpdated(BusId, PortId),
    PortOutputUpdated(PortId, PortId),
    GraphLinkUpdated(PortId, GraphLinkId),
    GraphLinkRemoved(PortId, GraphLinkId),
    /// Somebody asked for one rule's links to be wired again.
    #[cfg_attr(
        not(unix),
        allow(
            dead_code,
            reason = "which link was reapplied only matters where links are made one at a time"
        )
    )]
    GraphLinkReapplied(GraphLinkId),
    GraphNodeUpdated(api::GraphNode),
    GraphNodeRemoved(GlobalId),
    GraphPortUpdated(api::GraphPort),
    GraphPortRemoved(GlobalId),
    VirtualInstrumentReady,
    /// A pitch was pressed or released in the piano roll and is waiting for the
    /// audio pass. Carried as an event only to wake that pass: an audition is
    /// meant to be heard the moment the key goes down, and a quiet graph would
    /// otherwise hold it until something else happened.
    AuditionReady,
    ForeignLinksChanged,
    SharedDevicesChanged,
    PluginsChanged(ChainHost),
    PluginSettingChanged {
        host: ChainHost,
        plugin_id: PluginId,
        key: crate::plugins::ConfigKey,
        value: api::Value,
    },
    AnalyzerSettingChanged {
        client_id: usize,
        view_id: u32,
        target: Option<SampleTarget>,
        insertion: api::Insertion,
        key: crate::plugins::ConfigKey,
        value: api::Value,
    },
    AnalyzerViewRemoved {
        client_id: usize,
        view_id: u32,
    },
    PluginOutViewChanged {
        client_id: usize,
        view_id: u32,
        view: crate::shared::PluginView,
    },
    PluginOutViewRemoved {
        client_id: usize,
        view_id: u32,
    },
    PluginRemoved(ChainHost, PluginId),
    PluginAdded(ChainHost, PluginId),
    TrackUpdated(TrackId),
    TrackConfigChanged(TrackId, ConfigKey),
    TrackConfigRemoved(TrackId, ConfigKey),
    TrackRemoved(TrackId),
    TracksReordered,
    SnippetUpdated(SnippetId),
    SnippetRemoved(TrackId, SnippetId),
    HistoryChanged,
    RecordingUpdated(RecordingId),
    RecordingRemoved(RecordingId),
    /// A folder in the takes folder was made, renamed or removed.
    LibraryFoldersChanged,
    ProjectUpdated(ProjectId),
    ProjectRemoved(ProjectId),
    /// A folder projects are filed under was made, renamed or removed.
    ProjectFoldersChanged,
    CurrentProjectChanged,
    TransportChanged,
}

#[derive(Default)]
pub(crate) struct ClientSampling {
    samples: Vec<(SampleTarget, MeterLevels)>,
    /// Whether this client asked for what arrives at every strip.
    arriving: bool,
}

pub(super) struct Inner {
    index: usize,
    shared: Arc<shared::Inner>,
    notify: ClientNotify,
    queue: Mutex<VecDeque<(ChannelId, ClientEvent)>>,
    session: Mutex<Option<SessionId>>,
    state_dirty: AtomicBool,
    state_origin: AtomicChannelId,
    sampling: Mutex<ClientSampling>,
    samples_notify: Notify,
    spectra: SpectraExchange,
}

impl Inner {
    /// Send a client event, attributed to the channel whose request caused it.
    #[inline]
    pub(crate) fn send(&self, origin: ChannelId, event: ClientEvent) {
        self.queue.lock().push_back((origin, event));
        self.notify.notify();
    }

    /// Mark the client's control state as dirty and wake it, attributed to the
    /// channel whose request caused it.
    #[inline]
    pub(crate) fn mark_state_dirty(&self, origin: ChannelId) {
        let previous = self.state_origin.replace(origin, Ordering::AcqRel);
        let was_clean = !self.state_dirty.swap(true, Ordering::AcqRel);

        if !was_clean && previous != origin {
            self.state_origin.store(ChannelId::NONE, Ordering::Release);
        }

        if was_clean {
            self.notify.notify();
        }
    }

    /// Clear the control-state dirty flag, answering the channel the change is
    /// attributed to, or `None` when there was nothing to report.
    #[inline]
    pub(crate) fn take_state_dirty(&self) -> Option<ChannelId> {
        let dirty = self.state_dirty.swap(false, Ordering::AcqRel);
        let origin = self.state_origin.take(Ordering::AcqRel);
        dirty.then_some(origin)
    }

    /// The session this client is in, if it is in one.
    #[inline]
    pub(super) fn session(&self) -> Option<SessionId> {
        *self.session.lock()
    }

    /// Whether this client is the audio backend.
    #[inline]
    pub(super) fn is_audio_backend(&self) -> bool {
        matches!(self.notify, ClientNotify::Wake(..))
    }

    /// Update samples.
    #[inline]
    pub(crate) fn update_samples<'s>(
        &self,
        samples: impl IntoIterator<Item = (&'s SampleTarget, MeterLevels)>,
    ) {
        let mut sampling = self.sampling.lock();
        let arriving = sampling.arriving;

        sampling.samples.clear();

        sampling.samples.extend(
            samples
                .into_iter()
                .filter(|(id, _)| arriving || !matches!(id, SampleTarget::Arriving { .. }))
                .map(|(id, sample)| (*id, sample)),
        );

        self.samples_notify.notify_one();
    }

    /// Publish the latest spectrum frame and wake the client.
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

        if joined {
            self.shared
                .notify(ChannelId::NONE, ClientEvent::SessionPresenceChanged);
        }
    }
}

/// Every port and bus, as the events that state them from nothing -- what a
/// newly-connecting client is told to build its own copy, and what a client
/// whose copy was deliberately left out of that first pass (see
/// [`SharedClient::initialize`]) is told again, later, to catch it up.
fn channel_events(shared: &SharedState<'_>) -> Vec<ClientEvent> {
    let mut events = Vec::new();

    for port in shared.ports().lock().values() {
        events.push(ClientEvent::PortUpdated(port.id));
    }

    for port in shared.ports().lock().values() {
        for &to in port.outputs.keys() {
            events.push(ClientEvent::PortOutputUpdated(port.id, to));
        }
    }

    for bus in shared.buses().lock().values() {
        events.push(ClientEvent::BusUpdated(bus.id));

        for &port in bus.inputs.keys() {
            events.push(ClientEvent::BusInputUpdated(bus.id, port));
        }

        for &port in bus.outputs.keys() {
            events.push(ClientEvent::BusOutputUpdated(bus.id, port));
        }
    }

    events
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
                state_origin: AtomicChannelId::NONE,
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
        samples.append(&mut sampling.samples);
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
    ///
    /// `defer_channels` leaves the ports and buses out of this pass -- a
    /// test's way of holding back this one connection's own initial sync of
    /// them, so a browser scenario can mount against a world that is
    /// otherwise fully stated but bare of channels, and prove what happens
    /// once [`Self::replay_channels`] delivers them later. Production never
    /// sets it: every real connection is stated whole, the same as before.
    pub(crate) fn initialize(&self, defer_channels: bool) {
        let shared = self.shared();

        let mut queue = self.inner.queue.lock();

        let mut push = |event| queue.push_back((ChannelId::NONE, event));

        for key in shared.config().lock().keys() {
            push(ClientEvent::ConfigChanged(*key));
        }

        for (&session_id, session) in shared.sessions().lock().iter() {
            push(ClientEvent::SessionUpdated(session_id));

            for field in api::ConfigField::SESSION {
                if session.config(field).is_some() {
                    push(ClientEvent::SessionConfigChanged(session_id, field.key()));
                }
            }
        }

        push(ClientEvent::SessionPresenceChanged);

        for dca in shared.dcas().lock().values() {
            push(ClientEvent::DcaUpdated(dca.id));

            for field in api::ConfigField::DCA {
                if dca.config(field).is_some() {
                    push(ClientEvent::DcaConfigChanged(dca.id, field.key()));
                }
            }
        }

        if !defer_channels {
            for event in channel_events(&shared) {
                push(event);
            }
        }

        for dca in shared.dcas().lock().values() {
            for &target in &dca.targets {
                push(ClientEvent::DcaAssigned(dca.id, target, true));
            }
        }

        for (&id, gl) in shared.graph_links().lock().iter() {
            push(ClientEvent::GraphLinkUpdated(gl.port, id));
        }

        for node in shared.graph_nodes().lock().values() {
            push(ClientEvent::GraphNodeUpdated(node.clone()));
        }

        for port in shared.graph_ports().lock().values() {
            push(ClientEvent::GraphPortUpdated(port.clone()));
        }

        if !shared.foreign_links().lock().is_empty() {
            push(ClientEvent::ForeignLinksChanged);
        }

        if !shared.shared_devices().lock().is_empty() {
            push(ClientEvent::SharedDevicesChanged);
        }

        for &host in shared.plugins().lock().keys() {
            push(ClientEvent::PluginsChanged(host));
        }

        for &recording_id in shared.recordings().lock().keys() {
            push(ClientEvent::RecordingUpdated(recording_id));
        }

        for track in shared.tracks().lock().values() {
            push(ClientEvent::TrackUpdated(track.id));

            for field in api::ConfigField::TRACK {
                if track.config(field).is_some() {
                    push(ClientEvent::TrackConfigChanged(track.id, field.key()));
                }
            }

            for &snippet_id in track.snippets.keys() {
                push(ClientEvent::SnippetUpdated(snippet_id));
            }
        }

        push(ClientEvent::TransportChanged);

        for (&(client_id, view_id), view) in shared.analyzer_views().lock().iter() {
            for (key, value) in &view.settings {
                push(ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target: view.target,
                    insertion: view.insertion,
                    key: *key,
                    value: value.clone(),
                });
            }
        }

        for (&(client_id, view_id), &view) in shared.plugin_out_views().lock().iter() {
            push(ClientEvent::PluginOutViewChanged {
                client_id,
                view_id,
                view,
            });
        }
    }

    /// Get the next event for the client, and the channel whose request caused
    /// it. See [`Inner::send`].
    #[inline]
    pub(crate) fn next(&self) -> Option<(ChannelId, ClientEvent)> {
        self.inner.queue.lock().pop_front()
    }

    /// **Deliver this client's own ports and buses now**, as if they had only
    /// just changed -- what a connection started with `defer_channels` set on
    /// [`Self::initialize`] asks for once a test is done observing the world
    /// they were left out of. Queued and woken exactly like a live change to
    /// either would be, so this client learns of them no differently than a
    /// slow sync actually landing after the fact would have looked.
    pub(crate) fn replay_channels(&self) {
        let shared = self.shared();

        for event in channel_events(&shared) {
            self.send(event);
        }
    }

    /// Clear the control-state (gain/mute/solo) dirty flag, signalling the
    /// client to re-sync current state.
    #[inline]
    pub(crate) fn take_state_dirty(&self) -> Option<ChannelId> {
        self.inner.take_state_dirty()
    }

    /// Get the full shared state, for a change livemix is making by itself.
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState::new(&self.inner.shared, ChannelId::NONE)
    }

    pub(crate) fn logging(&self) -> Arc<dyn logging::Log> {
        self.inner.shared.logging_source()
    }

    /// Get the full shared state for acting on a request that arrived over
    /// `origin`.
    #[inline]
    pub(crate) fn shared_from(&self, origin: ChannelId) -> SharedState<'_> {
        SharedState::new(&self.inner.shared, origin)
    }

    /// Keep server state alive without retaining this connection's presence or keys.
    pub(crate) fn server(&self) -> super::Shared {
        super::Shared::from_inner(self.inner.shared.clone())
    }

    /// Start or stop sending this client what arrives at every strip.
    pub(crate) fn watch_arriving(&self, watch: bool) {
        self.inner.sampling.lock().arriving = watch;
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
    #[inline]
    pub(crate) fn send(&self, event: ClientEvent) {
        self.inner.send(ChannelId::NONE, event);
    }

    /// Join a session, reporting whether this moved the client.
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
    pub(crate) async fn notified(&self) {
        match &self.inner.notify {
            ClientNotify::Notify(notify) => notify.notified().await,
            ClientNotify::Wake(..) => future::pending().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use api::{ChainHost, Insertion, PluginId, PluginKind, PortId, SampleTarget, Value, ValueExt};
    use musli_web::api::ChannelId;

    use super::ClientEvent;
    use crate::config::{Config, Plugin};
    use crate::shared::Shared;

    #[test]
    fn background_server_handle_does_not_retain_the_connection() {
        let shared =
            Shared::from_config(&Config::new(), Arc::new(crate::storage::Memory::new())).unwrap();
        let observer = shared.notify_client();
        let client = shared.notify_client();
        let weak = client.downgrade();
        let server = client.server();
        drop(client);

        assert!(weak.upgrade().is_none());
        assert!(
            std::iter::from_fn(|| observer.next())
                .any(|(_, event)| { matches!(event, ClientEvent::AuditionReady) })
        );
        assert!(server.shared().session_presence().is_empty());
    }

    /// A knob-rate change is reported like every other change: attributed to
    /// whoever asked for it, so the surface that moved the control drops the
    /// re-sync instead of taking back a value the hand has already moved past.
    #[test]
    fn a_knob_rate_change_carries_the_channel_that_asked() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();
        let channel = ChannelId::from_u16(7);

        client.shared_from(channel).set_bus_balance(bus_id, 0.25);

        assert_eq!(client.take_state_dirty(), Some(channel));
        assert_eq!(client.take_state_dirty(), None);
    }

    /// A change livemix made by itself belongs to nobody, and everyone hears it.
    #[test]
    fn a_change_livemix_made_itself_is_unattributed() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();

        client.shared().set_bus_balance(bus_id, 0.25);

        assert_eq!(client.take_state_dirty(), Some(ChannelId::NONE));
    }

    /// The re-sync restates the mix whole, so one that two channels contributed
    /// to is nobody's to drop: attributing it to either would withhold the
    /// other's move from the one client that has to be told about it.
    #[test]
    fn two_channels_in_one_burst_leave_the_re_sync_unattributed() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();

        let first = ChannelId::from_u16(7);
        let second = ChannelId::from_u16(9);

        client.shared_from(first).set_bus_balance(bus_id, 0.25);
        client.shared_from(first).set_bus_balance(bus_id, 0.5);
        assert_eq!(
            client.inner.state_origin.load(Ordering::Acquire),
            first,
            "one channel's burst stays that channel's"
        );

        client.shared_from(second).set_bus_balance(bus_id, 0.75);

        assert_eq!(client.take_state_dirty(), Some(ChannelId::NONE));
    }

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
                name: String::new(),
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                width: api::PluginWidth::FOLLOW,
                settings: BTreeMap::new(),
                keys: Vec::new(),
                ports: api::ChainPorts::DEFAULT,
                taps: Vec::new(),
            }],
        );

        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let client = shared.notify_client();
        client.initialize(false);

        let events = std::iter::from_fn(|| client.next())
            .map(|(_, event)| event)
            .collect::<Vec<_>>();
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

    /// Without a recording lane, Carries only changes the surface's controls
    /// and does not require another backend reconciliation.
    #[test]
    fn what_a_bus_carries_reaches_the_surface_and_not_the_backend() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();

        let surface = shared.notify_client();
        let backend = shared.wake_client(Arc::new(crate::Wake::new().unwrap()));

        let both = api::Carries {
            audio: true,
            events: true,
        };

        backend.shared().set_bus_carries(&[(bus_id, both)]);

        assert_eq!(
            backend
                .shared()
                .shared_buses()
                .get(&bus_id)
                .unwrap()
                .carries,
            both
        );

        assert!(
            std::iter::from_fn(|| surface.next()).any(
                |(_, event)| matches!(event, ClientEvent::BusCarriesChanged(id) if id == bus_id)
            ),
            "the surface was not told what the bus carries"
        );

        assert!(
            std::iter::from_fn(|| backend.next()).next().is_none(),
            "the backend was told its own finding back"
        );

        backend.shared().set_bus_carries(&[(bus_id, both)]);

        assert!(
            std::iter::from_fn(|| surface.next()).next().is_none(),
            "an answer that did not move was reported anyway"
        );
    }

    #[test]
    fn a_bus_carries_change_reconciles_its_recording_lane() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared =
            Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        shared
            .shared()
            .add_track(
                Some(api::TrackTarget::Bus { id: bus_id }),
                Insertion::PostFader,
            )
            .unwrap();
        let surface = shared.notify_client();
        let wake = Arc::new(crate::Wake::new().unwrap());
        let backend = shared.wake_client(wake.clone());

        for carries in [
            api::Carries {
                audio: false,
                events: false,
            },
            api::Carries {
                audio: true,
                events: false,
            },
            api::Carries {
                audio: true,
                events: true,
            },
            api::Carries {
                audio: false,
                events: true,
            },
        ] {
            backend.shared().set_bus_carries(&[(bus_id, carries)]);
            assert!(wake.take().unwrap(), "capture provisioning must be woken");
            for client in [&backend, &surface] {
                let (origin, event) = client.next().expect("Carries notification");
                assert_eq!(origin, ChannelId::NONE);
                assert!(matches!(event, ClientEvent::BusCarriesChanged(id) if id == bus_id));
                assert!(client.next().is_none(), "no configuration event is needed");
            }

            backend.shared().set_bus_carries(&[(bus_id, carries)]);
            assert!(!wake.take().unwrap(), "unchanged Carries must settle");
            assert!(backend.next().is_none());
            assert!(surface.next().is_none());
        }
    }

    #[test]
    fn initialize_replays_existing_analyzer_requirements() {
        let shared = Shared::from_config(
            &Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let owner = shared.notify_client();
        let target = SampleTarget::Port { id: PortId::new(9) };
        owner.shared().set_analyzer_setting(
            owner.index(),
            7,
            Some(target),
            Insertion::PreFader,
            "bands",
            &Value::i64(96),
        );

        let observer = shared.notify_client();
        observer.initialize(false);

        assert!(std::iter::from_fn(|| observer.next()).any(|(_, event)| {
            matches!(
                event,
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id: 7,
                    target: Some(event_target),
                    insertion: Insertion::PreFader,
                    ref key,
                    ref value,
                } if client_id == owner.index()
                    && event_target == target
                    && key.matches("bands")
                    && value.to_i64() == Some(96)
            )
        }));
    }

    /// What arrives at each strip goes only to a client that asked for it,
    /// and stops when it says so.
    #[test]
    fn arriving_samples_reach_only_a_client_watching_them() {
        let shared =
            Shared::from_config(&Config::new(), Arc::new(crate::storage::Memory::new())).unwrap();
        let client = shared.notify_client();

        let port = SampleTarget::Port { id: PortId::new(1) };
        let arriving = SampleTarget::Arriving {
            host: ChainHost::Port { id: PortId::new(1) },
        };

        let sampled = |client: &super::SharedClient| {
            client.inner.update_samples([
                (&port, api::MeterLevels::default()),
                (&arriving, api::MeterLevels::default()),
            ]);

            let mut out = Vec::new();
            client.take_samples(&mut out);
            out.into_iter()
                .map(|(target, _)| target)
                .collect::<Vec<_>>()
        };

        assert_eq!(sampled(&client), [port]);

        client.watch_arriving(true);
        assert_eq!(sampled(&client), [port, arriving]);

        client.watch_arriving(false);
        assert_eq!(sampled(&client), [port]);
    }
}
