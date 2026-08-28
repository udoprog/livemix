use std::collections::VecDeque;
use std::future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use api::{
    BusId, ChainHost, ConfigKey, DcaId, DcaTarget, GlobalId, GraphLinkId, MeterLevels, PluginId,
    PortId, RecordingId, SampleTarget, SessionId, SnippetId, TrackId,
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
    PortConfigChanged(PortId, ConfigKey),
    PortRemoved(PortId),
    PortsReordered,
    BusUpdated(BusId),
    BusConfigChanged(BusId, ConfigKey),
    BusRemoved(BusId),
    BusesReordered,
    DcaUpdated(DcaId),
    DcaConfigChanged(DcaId, ConfigKey),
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
        host: ChainHost,
        plugin_id: PluginId,
    },
    PluginOutViewRemoved {
        client_id: usize,
        view_id: u32,
    },
    PluginRemoved(ChainHost, PluginId),
    PluginAdded(ChainHost, PluginId),
    TrackUpdated(TrackId),
    TrackConfigChanged(TrackId, ConfigKey),
    TrackRemoved(TrackId),
    TracksReordered,
    SnippetUpdated(SnippetId),
    SnippetRemoved(TrackId, SnippetId),
    HistoryChanged,
    RecordingUpdated(RecordingId),
    RecordingRemoved(RecordingId),
    TransportChanged,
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
    // Queue of client events, each with where the change that caused it came
    // from. See [`Inner::send`].
    queue: Mutex<VecDeque<(ChannelId, ClientEvent)>>,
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
    // Who asked for what the flag above stands for, exactly as a queued event
    // carries it (see [`Inner::send`]): the re-sync is a report of a change like
    // any other and has to be recognisable by whoever caused it.
    //
    // Two cells rather than one, because [`ChannelId::NONE`] is a *dirty* value
    // here (it is what a change livemix made itself is attributed to, and what
    // a burst more than one channel contributed to collapses to), so it cannot
    // also stand for having nothing to report. The flag is what says there is
    // something; this says whose. See [`Inner::mark_state_dirty`].
    state_origin: AtomicChannelId,
    // Input samples sent from the audio backend.
    sampling: Mutex<ClientSampling>,
    // Notification send when samples have been updated.
    samples_notify: Notify,
    // Double-buffered spectrum frames sampled from the audio backend's
    // per-target cells.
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

        sampling.samples.clear();

        sampling
            .samples
            .extend(samples.into_iter().map(|(id, sample)| (*id, sample)));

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

        // Leaving is the other half of joining: a client that goes away has to
        // stop being counted, and the picker everyone else is looking at says
        // so. Notified after the removal, so the count no longer sees us.
        // Attributed to nobody: a client that has gone is in no position to have
        // already applied this, and everyone still here needs it.
        if joined {
            self.shared
                .notify(ChannelId::NONE, ClientEvent::SessionPresenceChanged);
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
    pub(crate) fn initialize(&self) {
        let shared = self.shared();

        let mut queue = self.inner.queue.lock();

        // A restate of what is already true rather than a report of a change, so
        // none of it is attributed to a client: whoever is connecting needs all
        // of it regardless of who last touched any of it.
        let mut push = |event| queue.push_back((ChannelId::NONE, event));

        for key in shared.config().lock().keys() {
            push(ClientEvent::ConfigChanged(*key));
        }

        // Every session is listed by every client, whichever one it is in: the
        // picker offers all of them. What a session is *showing* is not sent
        // here, only to whoever joins it.
        for (&session_id, session) in shared.sessions().lock().iter() {
            push(ClientEvent::SessionUpdated(session_id));

            for field in api::ConfigField::SESSION {
                if session.config(field).is_some() {
                    push(ClientEvent::SessionConfigChanged(session_id, field.key()));
                }
            }
        }

        push(ClientEvent::SessionPresenceChanged);

        // Ahead of the strips they ride, because a strip adopts the DCAs riding
        // it as it is created and snaps its fader to where that actually leaves
        // it. A DCA announced afterwards would leave every strip under it
        // sliding to its real level on the cycle after it appeared.
        for dca in shared.dcas().lock().values() {
            push(ClientEvent::DcaUpdated(dca.id));

            for field in api::ConfigField::DCA {
                if dca.config(field).is_some() {
                    push(ClientEvent::DcaConfigChanged(dca.id, field.key()));
                }
            }
        }

        for port in shared.ports().lock().values() {
            push(ClientEvent::PortUpdated(port.id));
        }

        // A pass of its own, after every port has been named: a direct out joins
        // two of them, and the destination is as likely to come later in the map
        // than the source as earlier.
        for port in shared.ports().lock().values() {
            for &to in port.outputs.keys() {
                push(ClientEvent::PortOutputUpdated(port.id, to));
            }
        }

        for bus in shared.buses().lock().values() {
            push(ClientEvent::BusUpdated(bus.id));

            for &port in bus.inputs.keys() {
                push(ClientEvent::BusInputUpdated(bus.id, port));
            }

            for &port in bus.outputs.keys() {
                push(ClientEvent::BusOutputUpdated(bus.id, port));
            }
        }

        // Membership comes after both ends of it exist. The audio backend does
        // not need these (a strip reads the DCAs riding it as it is created),
        // but a browser has nothing to draw the assignment against until it has
        // been told about the strip.
        for dca in shared.dcas().lock().values() {
            for &target in &dca.targets {
                push(ClientEvent::DcaAssigned(dca.id, target, true));
            }
        }

        for (&id, gl) in shared.graph_links().lock().iter() {
            push(ClientEvent::GraphLinkUpdated(gl.port, id));
        }

        // Nodes before ports, so a client is never handed a port belonging to
        // something it has not been told about.
        for node in shared.graph_nodes().lock().values() {
            push(ClientEvent::GraphNodeUpdated(node.clone()));
        }

        for port in shared.graph_ports().lock().values() {
            push(ClientEvent::GraphPortUpdated(port.clone()));
        }

        // After the ports, since a foreign link names one of each: a client is
        // told what a link lands on before it is told the link is there.
        if !shared.foreign_links().lock().is_empty() {
            push(ClientEvent::ForeignLinksChanged);
        }

        if !shared.shared_devices().lock().is_empty() {
            push(ClientEvent::SharedDevicesChanged);
        }

        // Existing chains need the same structural event as a newly changed
        // chain. In particular, a freshly connected web client starts with an
        // empty plugin store and can only populate it from these events.
        for &host in shared.plugins().lock().keys() {
            push(ClientEvent::PluginsChanged(host));
        }

        // After the strips, because a track names one: a client told about a
        // lane before the channel it taps would have nothing to draw the lane's
        // name and colour against, and the audio backend would resolve its
        // target to a strip it has not been given yet.
        //
        // The takes follow each track for the same reason, and the transport
        // last: it is the one thing here that is nobody's row, and a client that
        // learned the playhead was rolling before it had any lanes would draw a
        // moving ruler over an empty window.
        // The recordings before any of it, because a take names one: a client
        // told about a take whose recording it has never heard of has a take it
        // cannot draw and cannot play.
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

        // Analyzer requirements are live rather than persisted, but a newly
        // attached audio backend still needs the complete current set before
        // it can apply later deltas correctly.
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

        // The plugin-output views for the same reason: a fresh audio backend
        // has to know which outputs are being watched before it decides what to
        // render.
        for (&(client_id, view_id), &(host, plugin_id)) in shared.plugin_out_views().lock().iter() {
            push(ClientEvent::PluginOutViewChanged {
                client_id,
                view_id,
                host,
                plugin_id,
            });
        }
    }

    /// Get the next event for the client, and the channel whose request caused
    /// it. See [`Inner::send`].
    #[inline]
    pub(crate) fn next(&self) -> Option<(ChannelId, ClientEvent)> {
        self.inner.queue.lock().pop_front()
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

    /// Get the full shared state for acting on a request that arrived over
    /// `origin`.
    #[inline]
    pub(crate) fn shared_from(&self, origin: ChannelId) -> SharedState<'_> {
        SharedState::new(&self.inner.shared, origin)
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
    use std::sync::atomic::Ordering;

    use api::{
        ChainHost, Insertion, PluginId, PluginKind, PortId, SampleTarget, Sidechain, Value,
        ValueExt,
    };
    use musli_web::api::ChannelId;

    use super::ClientEvent;
    use crate::config::{Config, Plugin};
    use crate::shared::Shared;

    /// A knob-rate change is reported like every other change: attributed to
    /// whoever asked for it, so the surface that moved the control drops the
    /// re-sync instead of taking back a value the hand has already moved past.
    #[test]
    fn a_knob_rate_change_carries_the_channel_that_asked() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();
        let channel = ChannelId::from_u16(7);

        client.shared_from(channel).set_bus_balance(bus_id, 0.25);

        assert_eq!(client.take_state_dirty(), Some(channel));
        // Taking it leaves the client clean, so a drain that found nothing to
        // do does not restate the mix to everyone a second time.
        assert_eq!(client.take_state_dirty(), None);
    }

    /// A change livemix made by itself belongs to nobody, and everyone hears it.
    #[test]
    fn a_change_livemix_made_itself_is_unattributed() {
        let config = Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let shared = Shared::from_config(&config).unwrap();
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
        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();

        let first = ChannelId::from_u16(7);
        let second = ChannelId::from_u16(9);

        client.shared_from(first).set_bus_balance(bus_id, 0.25);
        // Still one hand: a burst from one channel keeps it, which is the whole
        // of a fader drag.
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
                insertion: Insertion::PreFader,
                order: 0,
                enabled: true,
                settings: BTreeMap::new(),
                sidechain: Sidechain::NONE,
                output: 0,
                in_chain: true,
                taps: Vec::new(),
            }],
        );

        let shared = Shared::from_config(&config).unwrap();
        let client = shared.notify_client();
        client.initialize();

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

    #[test]
    fn initialize_replays_existing_analyzer_requirements() {
        let shared = Shared::from_config(&Config::new()).unwrap();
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
        observer.initialize();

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
                    && value.as_i64() == Some(96)
            )
        }));
    }
}
