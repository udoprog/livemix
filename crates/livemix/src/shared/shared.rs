use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{
    BusId, ChainHost, Channel, ChannelMap, ConfigField, ConfigKey, ControlTarget, DcaId, DcaTarget,
    DesktopTarget, Direction, GlobalId, GraphConfig, GraphLinkId, Insertion, Kind, MeterLevels,
    MidiMeter, PluginId, PluginKind, PluginTap, Polarity, PortId, RecordingId, Rule, SampleTarget,
    SessionId, Sidechain, Signal, SnippetId, Style, TrackId, TrackTarget, Value, ValueExt,
};
use musli::{Decode, Encode};
use musli_web::api::ChannelId;
use parking_lot::{Mutex, MutexGuard};
use slab::Slab;

/// The name a newly added port or bus takes.
fn next_name(base: &str, taken: &std::collections::HashSet<&str>) -> String {
    for n in 1.. {
        let name = format!("{base}{n}");

        if !taken.contains(name.as_str()) {
            return name;
        }
    }

    base.to_owned()
}

/// A key as `host` is allowed to have it.
fn keyable(host: ChainHost, sidechain: Sidechain) -> Sidechain {
    match host {
        ChainHost::Port { id } if id == sidechain.port => Sidechain::NONE,
        _ if !sidechain.is_keyed() => Sidechain::NONE,
        _ => sidechain,
    }
}

/// Whether `host` may deliver a tap to the port `tap` names.
fn tappable(host: ChainHost, tap: PluginTap) -> bool {
    !matches!(host, ChainHost::Port { id } if id == tap.port)
}
use tokio::sync::{Notify, broadcast};

use crate::Wake;
use crate::config::{self, Config};

use super::spectra::SpectraFrame;
use super::transport::Transport;
use super::{ClientEvent, ClientNotify, SharedClient, client};

/// Order is a position in the host's whole chain, not within one of its two
/// halves: the insertion point is what splits them when processing, so a single
/// sequence is enough to describe both and cannot get out of step with itself.
impl api::ChainPlugin for Plugin {
    #[inline]
    fn plugin_id(&self) -> PluginId {
        self.id
    }

    #[inline]
    fn insertion(&self) -> Insertion {
        self.insertion
    }

    #[inline]
    fn set_insertion(&mut self, insertion: Insertion) {
        self.insertion = insertion;
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

/// Non-persistent requirements owned by one rendered analyzer component.
#[derive(Default)]
pub(crate) struct AnalyzerView {
    pub(crate) target: Option<SampleTarget>,
    pub(crate) insertion: Insertion,
    pub(crate) settings: BTreeMap<ConfigKey, Value>,
}

/// Shared state for the server.
#[derive(Clone)]
pub struct Shared {
    inner: Arc<Inner>,
}

impl Shared {
    /// Construct new shared.
    #[inline]
    pub(crate) fn from_config(config: &Config) -> Result<Self> {
        // A strip's arm is derived, so it is derived here rather than read back:
        // the column is a cache kept only so the state survives a restart, and a
        // cache read as the answer can disagree with the lanes under it.
        let armed = |target: TrackTarget| {
            config
                .tracks
                .values()
                .any(|t| t.target == Some(target) && t.armed)
        };

        let mut ports = config
            .ports
            .iter()
            .map(|p| (p.id, p.to_shared()))
            .collect::<HashMap<_, _>>();

        let mut buses = HashMap::new();

        for b in config.buses.values() {
            // The bus is the config model's own answer; the links name ports, so
            // they belong to whoever has both to hand.
            let mut bus = b.to_shared();

            for (&port, data) in &b.inputs {
                bus.inputs.insert(port, data.to_shared());
            }

            for (&port, data) in &b.outputs {
                bus.outputs.insert(port, data.to_shared());
            }

            buses.insert(bus.id, bus);
        }

        // Applied once the strips exist, over both kinds together: the value is
        // the lanes', and the column is only a cache of it.
        for port in ports.values_mut() {
            port.record = armed(TrackTarget::Port { id: port.id });
        }

        for bus in buses.values_mut() {
            bus.record = armed(TrackTarget::Bus { id: bus.id });
        }

        let dcas = config
            .dcas
            .values()
            .map(|d| (d.id, d.to_shared()))
            .collect::<HashMap<_, _>>();

        let graph_links = config
            .graph_links
            .iter()
            .map(|gl| (gl.id, gl.to_shared()))
            .collect::<HashMap<_, _>>();

        let plugins = config
            .plugins
            .iter()
            .map(|(&host, chain)| (host, chain.iter().map(config::Plugin::to_shared).collect()))
            .collect::<HashMap<_, _>>();

        Ok(Self {
            inner: Arc::new(Inner {
                midi_learn: Mutex::new(None),
                midi_grips: Mutex::new(HashMap::new()),
                peers: Mutex::new(HashMap::new()),
                timings: Mutex::new(Timings {
                    sum: 0,
                    sum_squares: 0,
                    count: 0,
                    min: 0,
                    max: 0,
                    health: Health::default(),
                }),
                timings_history: Mutex::new(TimingsHistory::new()),
                device_health: Mutex::new(Vec::new()),
                graph_rate: AtomicU32::new(0),
                graph_quantum: AtomicU32::new(0),
                graph_config: Mutex::new(
                    config
                        .config
                        .get(&GraphConfig::KEY)
                        .and_then(GraphConfig::decode)
                        .unwrap_or_default(),
                ),
                device_periods: Mutex::new(
                    config
                        .config
                        .get(&api::DevicePeriods::KEY)
                        .and_then(api::DevicePeriods::decode)
                        .unwrap_or_default(),
                ),
                graph_clock: Mutex::new(GraphClock::default()),
                config: Mutex::new(config.config.clone()),
                sessions: Mutex::new(
                    config
                        .sessions
                        .iter()
                        .map(|(&id, s)| (id, s.to_shared()))
                        .collect(),
                ),
                session_config: Mutex::new(config.session_config.clone()),
                ports: Mutex::new(ports),
                buses: Mutex::new(buses),
                dcas: Mutex::new(dcas),
                solo_config: Mutex::new(
                    config
                        .config
                        .get(&api::SoloConfig::KEY)
                        .and_then(api::SoloConfig::decode)
                        .unwrap_or_default(),
                ),
                graph_links: Mutex::new(graph_links),
                graph_nodes: Mutex::new(BTreeMap::new()),
                graph_ports: Mutex::new(BTreeMap::new()),
                foreign_links: Mutex::new(Vec::new()),
                shared_devices: Mutex::new(Vec::new()),
                driving: Mutex::new(HashMap::new()),
                fast: Mutex::new(HashSet::new()),
                faults: Mutex::new(HashMap::new()),
                // Deep enough for a chord and a fader sweep between two wakeups,
                // small enough that an idle link costs nothing.
                heard: broadcast::Sender::new(256),
                telling: broadcast::Sender::new(256),
                told: Mutex::new(Vec::new()),
                monitor: Mutex::new(super::Monitor::new()),
                plugins: Mutex::new(plugins),
                analyzer_views: Mutex::new(HashMap::new()),
                config_seq: Mutex::new(HashMap::new()),
                plugin_out_views: Mutex::new(HashMap::new()),
                tracks: Mutex::new(
                    config
                        .tracks
                        .values()
                        .map(|t| (t.id, t.to_shared()))
                        .collect(),
                ),
                undo: Mutex::new(History::default()),
                recordings: Mutex::new(
                    config
                        .recordings
                        .values()
                        .map(|r| (r.id, r.to_shared()))
                        .collect(),
                ),
                transport: Arc::new(Transport::default()),
                exchange: Arc::new(crate::tracks::Exchange::default()),
                live_peaks: Mutex::new(HashMap::new()),
                commanding: Mutex::new(()),
                // Empty until the server has read the setting and asked the
                // platform for its data directory; an empty path is what a track
                // with nowhere to write reads as.
                tracks_directory: Mutex::new(std::path::PathBuf::new()),
                // The filesystem unless the server says otherwise.
                storage: Mutex::new(Arc::new(crate::storage::Disk)),
                clients: Mutex::new(Slab::new()),
            }),
        })
    }

    /// Get a reference to the shared state, for a change livemix is making by
    /// itself. See [`SharedClient::shared`].
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState::new(&self.inner, ChannelId::NONE)
    }

    /// Where the audio thread and the disk side hand each other ring buffers.
    #[inline]
    pub(crate) fn exchange(&self) -> Arc<crate::tracks::Exchange> {
        self.inner.exchange.clone()
    }

    /// Set up a new client.
    #[inline]
    pub(crate) fn notify_client(&self) -> SharedClient {
        self.client_inner(ClientNotify::Notify(Notify::new()))
    }

    /// Set up a new client.
    #[inline]
    pub(crate) fn wake_client(&self, wake: Arc<Wake>) -> SharedClient {
        self.client_inner(ClientNotify::Wake(wake))
    }

    /// Set up a new client.
    #[inline]
    fn client_inner(&self, notify: ClientNotify) -> SharedClient {
        let shared = self.inner.clone();
        let mut clients = self.inner.clients.lock();
        let client = SharedClient::new(clients.vacant_key(), shared, notify);
        clients.insert(client.downgrade());
        client
    }
}

/// Accessor for full shared state.
pub struct SharedState<'a> {
    inner: &'a Inner,
    origin: ChannelId,
}

impl<'a> SharedState<'a> {
    /// **Whether a configuration write is the newest this client has sent for
    /// this key**, recording it where it is.
    ///
    /// Compared and recorded under one lock, since the two requests racing here
    /// are two tasks: checking and then writing would let both read the same
    /// number and both decide they were newest. See [`Inner::config_seq`].
    pub(crate) fn config_write_is_current(
        &self,
        client: usize,
        scope: api::ConfigScope,
        key: ConfigKey,
        seq: u64,
    ) -> bool {
        let mut held = self.inner.config_seq.lock();

        match held.get(&(client, scope, key)) {
            // Behind what this client has already sent for this key, so it is a
            // write it has itself replaced.
            Some(&had) if seq <= had => false,
            _ => {
                held.insert((client, scope, key), seq);
                true
            }
        }
    }

    #[inline]
    pub(super) fn new(inner: &'a Inner, origin: ChannelId) -> Self {
        Self { inner, origin }
    }

    /// Report a change to every client, attributed to whoever asked for it.
    #[inline]
    pub(super) fn notify(&self, event: ClientEvent) {
        self.restate_arrangement(&event);
        self.inner.notify(self.origin, event);
    }

    /// Republish what a lane plays, if the event is about a take.
    fn restate_arrangement(&self, event: &ClientEvent) {
        let track_id = match *event {
            ClientEvent::SnippetUpdated(snippet_id) => {
                let tracks = self.inner.tracks.lock();
                Self::track_of(&tracks, snippet_id)
            }
            ClientEvent::SnippetRemoved(track_id, _) => Some(track_id),
            _ => return,
        };

        let Some(track_id) = track_id else {
            return;
        };

        self.restate_lane(track_id);
    }

    /// Publish what one lane plays.
    pub(crate) fn restate_lane(&self, track_id: TrackId) {
        let tracks = self.inner.tracks.lock();

        let Some(track) = tracks.get(&track_id) else {
            return;
        };

        track
            .arrangement
            .store(arrangement_of(&track.snippets), Ordering::Relaxed);
    }

    /// Report a knob-rate change (gain, mute, solo, trim, balance) to every
    /// observer, attributed to whoever asked for it.
    #[inline]
    fn mark_state_dirty(&self) {
        self.inner.mark_observers_state_dirty(self.origin);
    }

    /// Report a change to every client, including whoever asked for it.
    #[inline]
    fn notify_created(&self, event: ClientEvent) {
        self.restate_arrangement(&event);
        self.inner.notify(ChannelId::NONE, event);
    }

    /// Get application-level JSON configuration.
    #[inline]
    pub(crate) fn config(&self) -> &Mutex<BTreeMap<ConfigKey, Value>> {
        &self.inner.config
    }

    /// What livemix is waiting to hear from a control surface; see
    /// [`super::midi`].
    #[inline]
    pub(crate) fn inner_midi_learn(&self) -> &Mutex<Option<super::midi::Learning>> {
        &self.inner.midi_learn
    }

    /// Where each configured link to another livemix stands.
    #[inline]
    pub(crate) fn inner_peers(&self) -> &Mutex<HashMap<api::PeerId, api::PeerState>> {
        &self.inner.peers
    }

    /// Whether each mapping's control has caught up with its hardware.
    #[inline]
    pub(crate) fn inner_midi_grips(&self) -> &Mutex<HashMap<api::MidiBindingId, api::Grip>> {
        &self.inner.midi_grips
    }

    /// Get the saved sessions.
    #[inline]
    pub(crate) fn sessions(&self) -> &Mutex<BTreeMap<SessionId, Session>> {
        &self.inner.sessions
    }

    /// Get the application-level JSON configuration of every session.
    #[inline]
    pub(crate) fn session_config(&self) -> &Mutex<BTreeMap<SessionId, BTreeMap<ConfigKey, Value>>> {
        &self.inner.session_config
    }

    /// Get ports.
    #[inline]
    pub(crate) fn ports(&self) -> &Mutex<HashMap<PortId, Port>> {
        &self.inner.ports
    }

    /// Get buses.
    #[inline]
    pub(crate) fn buses(&self) -> &Mutex<HashMap<BusId, Bus>> {
        &self.inner.buses
    }

    /// Get DCAs.
    #[inline]
    pub(crate) fn dcas(&self) -> &Mutex<HashMap<DcaId, Dca>> {
        &self.inner.dcas
    }

    /// How soloing listens.
    #[inline]
    pub(crate) fn solo_config(&self) -> api::SoloConfig {
        *self.inner.solo_config.lock()
    }

    /// Collect the lock-free handle of every DCA riding `target` into `out`.
    pub(crate) fn dcas_riding(&self, target: DcaTarget, out: &mut Vec<Arc<AtomicState>>) {
        out.clear();

        let dcas = self.inner.dcas.lock();

        let mut riding = dcas
            .values()
            .filter(|d| d.targets.contains(&target))
            .map(|d| (d.id, &d.control))
            .collect::<Vec<_>>();

        riding.sort_unstable_by_key(|&(id, _)| id);
        out.extend(riding.into_iter().map(|(_, control)| control.clone()));
    }

    /// Get the persistent graph links.
    #[inline]
    pub(crate) fn graph_links(&self) -> &Mutex<HashMap<GraphLinkId, GraphLink>> {
        &self.inner.graph_links
    }

    /// Get the nodes livemix has seen in the graph.
    #[inline]
    pub(crate) fn graph_nodes(&self) -> &Mutex<BTreeMap<GlobalId, api::GraphNode>> {
        &self.inner.graph_nodes
    }

    /// Get the ports livemix has seen in the graph.
    #[inline]
    pub(crate) fn graph_ports(&self) -> &Mutex<BTreeMap<GlobalId, api::GraphPort>> {
        &self.inner.graph_ports
    }

    /// Get the links somebody else made onto livemix's ports.
    #[inline]
    pub(crate) fn foreign_links(&self) -> &Mutex<Vec<api::ForeignLink>> {
        &self.inner.foreign_links
    }

    /// What every joined machine is currently sharing.
    #[inline]
    pub(crate) fn shared_devices(&self) -> &Mutex<Vec<api::SharedDevice>> {
        &self.inner.shared_devices
    }

    /// Which machine drives each of this desk's shared devices; see
    /// [`SharedState::set_driving`].
    #[inline]
    pub(crate) fn inner_driving(&self) -> &Mutex<HashMap<api::ControllerId, api::MachineId>> {
        &self.inner.driving
    }

    /// Which configured links are carrying over datagrams; see
    /// [`SharedState::set_peer_fast`].
    #[inline]
    pub(crate) fn inner_fast(&self) -> &Mutex<HashSet<api::PeerId>> {
        &self.inner.fast
    }

    /// What each configured link has failed to carry; see
    /// [`SharedState::set_peer_faults`].
    #[inline]
    pub(crate) fn inner_faults(&self) -> &Mutex<HashMap<api::PeerId, api::PeerFaults>> {
        &self.inner.faults
    }

    /// Take a copy of everything this desk's devices say from now on.
    #[inline]
    pub(crate) fn on_heard(&self) -> broadcast::Receiver<(api::ControllerId, Arc<[u8]>)> {
        self.inner.heard.subscribe()
    }

    /// Everything this desk's devices have said; see `super::monitor`.
    #[inline]
    pub(crate) fn inner_monitor(&self) -> &Mutex<super::Monitor> {
        &self.inner.monitor
    }

    /// Pass one message on to whatever links are listening.
    #[inline]
    pub(crate) fn heard(&self, controller: api::ControllerId, data: &[u8]) {
        // Asked before it is copied: this runs on the audio thread once per
        // message, and the copy allocates.
        if self.inner.heard.receiver_count() == 0 {
            return;
        }

        let _ = self.inner.heard.send((controller, Arc::from(data)));
    }

    /// Take a copy of everything this desk tells devices on other machines.
    #[inline]
    pub(crate) fn on_telling(&self) -> broadcast::Receiver<(api::ControllerId, Arc<[u8]>)> {
        self.inner.telling.subscribe()
    }

    /// Tell a device on another machine where one of its controls is.
    #[inline]
    pub(crate) fn tell_shared(&self, controller: api::ControllerId, data: &[u8]) {
        // Asked before it is copied, for the reason [`SharedState::heard`] is.
        if self.inner.telling.receiver_count() == 0 {
            return;
        }

        let _ = self.inner.telling.send((controller, Arc::from(data)));
    }

    /// How many messages wait for the audio thread before the oldest are let go.
    const TOLD_LIMIT: usize = 512;

    /// Hold one message for a device of this desk, from a machine driving it.
    pub(crate) fn tell_device(&self, controller: api::ControllerId, data: &[u8]) {
        let mut told = self.inner.told.lock();

        // The oldest goes: it says where a fader was, and the newer one says
        // where it is.
        if told.len() >= Self::TOLD_LIMIT {
            told.remove(0);
        }

        told.push((controller, data.to_vec()));
    }

    /// Take everything waiting to be passed on to this desk's own devices.
    pub(crate) fn take_told(&self, out: &mut Vec<(api::ControllerId, Vec<u8>)>) {
        out.clear();
        core::mem::swap(&mut *self.inner.told.lock(), out);
    }

    /// Get the plugin chains, keyed by what they are attached to.
    #[inline]
    pub(crate) fn plugins(&self) -> &Mutex<HashMap<ChainHost, Vec<Plugin>>> {
        &self.inner.plugins
    }

    /// Get the recording tracks.
    #[inline]
    pub(crate) fn tracks(&self) -> &Mutex<HashMap<TrackId, Track>> {
        &self.inner.tracks
    }

    /// The playhead every track shares.
    #[inline]
    pub(crate) fn transport(&self) -> &Arc<Transport> {
        &self.inner.transport
    }

    /// Where the audio thread and the disk side hand each other ring buffers.
    #[inline]
    pub(crate) fn exchange(&self) -> &Arc<crate::tracks::Exchange> {
        &self.inner.exchange
    }

    /// Where takes are written.
    #[inline]
    pub(crate) fn tracks_directory(&self) -> std::path::PathBuf {
        self.inner.tracks_directory.lock().clone()
    }

    /// Say where takes are written, once the server has worked it out.
    #[inline]
    pub(crate) fn set_tracks_directory(&self, directory: std::path::PathBuf) {
        *self.inner.tracks_directory.lock() = directory;
    }

    /// Where recordings are kept: the directory a take is named in, and what
    /// that name means.
    #[inline]
    pub(crate) fn track_files(&self) -> crate::tracks::Files {
        crate::tracks::Files {
            directory: self.inner.tracks_directory.lock().clone(),
            storage: self.inner.storage.lock().clone(),
        }
    }

    /// Say how takes are kept. Called once, before anything can record, exactly
    /// as [`SharedState::set_tracks_directory`] is.
    #[inline]
    pub(crate) fn set_storage(&self, storage: Arc<dyn crate::Storage>) {
        *self.inner.storage.lock() = storage;
    }

    /// Live analyzer requirements, keyed by the browser client and rendered
    /// view that owns them.
    #[inline]
    pub(crate) fn analyzer_views(&self) -> &Mutex<HashMap<(usize, u32), AnalyzerView>> {
        &self.inner.analyzer_views
    }

    /// Live plugin-output requirements, keyed the same way: which plugin's
    /// outputs each rendered view is reading.
    #[inline]
    pub(crate) fn plugin_out_views(&self) -> &Mutex<HashMap<(usize, u32), (ChainHost, PluginId)>> {
        &self.inner.plugin_out_views
    }

    /// Set one application-level JSON configuration value.
    pub(crate) fn set_config(&self, key: ConfigKey, value: Value) {
        self.set_config_inner(key, value, self.origin);
    }

    /// Store a row the desk decided on, and tell everybody.
    ///
    /// The counterpart of [`SharedState::retire_port`]: an ordinary write is
    /// reported to everyone but the client that asked, which is wrong for a row
    /// the desk wrote back at it. A browser that presses "make a controller"
    /// would otherwise be the one place it goes on looking portless.
    pub(crate) fn restate_config(&self, key: ConfigKey, value: Value) {
        self.set_config_inner(key, value, ChannelId::NONE);
    }

    fn set_config_inner(&self, key: ConfigKey, value: Value, origin: ChannelId) {
        {
            let mut config = self.inner.config.lock();

            if config.get(&key) == Some(&value) {
                return;
            }

            // The keys the server acts on are decoded where they are written, so
            // everything downstream reads a typed value. An unreadable payload
            // falls back to the default, which for each of these is the
            // do-nothing answer.
            if key == GraphConfig::KEY {
                *self.inner.graph_config.lock() = GraphConfig::decode(&value).unwrap_or_default();
            }

            if key == api::DevicePeriods::KEY {
                *self.inner.device_periods.lock() =
                    api::DevicePeriods::decode(&value).unwrap_or_default();
            }

            if key == api::SoloConfig::KEY {
                *self.inner.solo_config.lock() =
                    api::SoloConfig::decode(&value).unwrap_or_default();
            }

            // The one key acted on outside this struct: what it moves is the
            // process's subscriber, of which there is no second copy. An
            // unreadable payload hands the run back to `RUST_LOG`. Applied here
            // rather than where the row is stored so a level lands the moment a
            // browser writes it; see `crate::logging::set_level`.
            if key == api::ServerConfig::KEY {
                crate::logging::set_level(
                    api::ServerConfig::decode(&value).and_then(|config| config.level),
                );
            }

            config.insert(key, value);
        }

        self.inner.notify(origin, ClientEvent::ConfigChanged(key));
    }

    /// Forget one application-level configuration value.
    pub(crate) fn remove_config(&self, key: ConfigKey) {
        if self.inner.config.lock().remove(&key).is_none() {
            return;
        }

        self.notify(ClientEvent::ConfigRemoved(key));
    }

    /// Forget one of a session's application-level JSON settings.
    pub(crate) fn remove_session_setting(&self, session_id: SessionId, key: ConfigKey) {
        {
            let mut config = self.inner.session_config.lock();

            let Some(settings) = config.get_mut(&session_id) else {
                return;
            };

            if settings.remove(&key).is_none() {
                return;
            }
        }

        self.notify(ClientEvent::SessionSettingRemoved(session_id, key));
    }

    /// Create a session, and return what it was given as an identifier.
    pub(crate) fn add_session(&self) -> SessionId {
        let session_id = SessionId::random();

        {
            let mut sessions = self.inner.sessions.lock();

            let taken = sessions
                .values()
                .map(|s| s.name.as_str())
                .collect::<std::collections::HashSet<_>>();

            let name = next_name("session", &taken);

            sessions.insert(
                session_id,
                Session {
                    name,
                    style: Style::default(),
                },
            );
        }

        // Reported to whoever asked as well; see `notify_created`. Livemix picks
        // both the identifier and the name, so the requester has nothing of its
        // own for this to land on top of.
        self.notify_created(ClientEvent::SessionUpdated(session_id));

        for field in ConfigField::SESSION {
            self.notify_created(ClientEvent::SessionConfigChanged(session_id, field.key()));
        }

        session_id
    }

    /// Store one of a session's configuration values: its name or a colour.
    pub(crate) fn set_session_config(&self, session_id: SessionId, key: ConfigKey, value: Value) {
        {
            let mut sessions = self.inner.sessions.lock();

            let Some(session) = sessions.get_mut(&session_id) else {
                return;
            };

            if !session.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::SessionConfigChanged(session_id, key));
    }

    /// Remove a session and everything it was showing.
    pub(crate) fn remove_session(&self, session_id: SessionId) {
        if session_id.is_default() {
            return;
        }

        let removed = self.inner.sessions.lock().remove(&session_id).is_some();

        if !removed {
            return;
        }

        self.inner.session_config.lock().remove(&session_id);
        self.notify(ClientEvent::SessionRemoved(session_id));
    }

    /// Store one of a session's application-level JSON settings.
    pub(crate) fn set_session_setting(&self, session_id: SessionId, key: ConfigKey, value: Value) {
        {
            // A setting for a removed session has nowhere to go: the schema's
            // cascade has already taken its parent.
            if !self.inner.sessions.lock().contains_key(&session_id) {
                return;
            }

            let mut config = self.inner.session_config.lock();
            let settings = config.entry(session_id).or_default();

            if settings.get(&key) == Some(&value) {
                return;
            }

            settings.insert(key, value);
        }

        self.notify(ClientEvent::SessionSettingChanged(session_id, key));
    }

    /// Put one made thing — a mixer, a control surface — into a session, under
    /// an identifier that is free there.
    pub(crate) fn send_to_session(
        &self,
        session_id: SessionId,
        item: api::SessionItem,
        value: Value,
    ) -> Option<api::SessionItem> {
        // Refused rather than redrawn: an empty identifier names nothing, so one
        // that arrives is a bug rather than a clash.
        if item.is_empty() {
            return None;
        }

        let landed = {
            // Asked before a name is drawn, so a session removed a moment ago is
            // answered rather than written into. `set_session_setting` asks again,
            // which is the check that holds.
            if !self.inner.sessions.lock().contains_key(&session_id) {
                return None;
            }

            let config = self.inner.session_config.lock();
            let taken = config.get(&session_id);

            let mut landed = item;

            // Drawn again for as long as it clashes, which is the same loop
            // `MixConfigs::new_id` runs in the browser and for the same reason:
            // an identifier is drawn rather than counted, so the only way to
            // know one is free is to look.
            while taken.is_some_and(|settings| settings.contains_key(&landed.key())) {
                landed = landed.redrawn();
            }

            landed
        };

        self.set_session_setting(session_id, landed.key(), value);
        Some(landed)
    }

    /// How many clients are in each session, counting only those that have
    /// joined one: the audio backend and persistence never do.
    pub(crate) fn session_presence(&self) -> Vec<(SessionId, u32)> {
        let mut counts = BTreeMap::new();

        for inner in self.inner.live_clients() {
            let Some(session_id) = inner.session() else {
                continue;
            };

            *counts.entry(session_id).or_insert(0u32) += 1;
        }

        counts.into_iter().collect()
    }

    /// Tell every client that the population of the sessions has changed.
    #[inline]
    pub(crate) fn notify_session_presence(&self) {
        self.notify(ClientEvent::SessionPresenceChanged);
    }

    /// Replace the set of foreign links, notifying observers if it changed.
    /// Say what one machine is sharing, replacing whatever it said before.
    pub(crate) fn set_shared_devices(
        &self,
        machine: api::MachineId,
        devices: Vec<api::SharedDevice>,
    ) {
        {
            let mut held = self.inner.shared_devices.lock();

            let mut wanted = held
                .iter()
                .filter(|device| device.machine != machine)
                .cloned()
                .collect::<Vec<_>>();

            wanted.extend(devices);

            // Stable, so an unmoved set is one comparison and no event: the two
            // ends restate on a clock, and an event each time would redraw the
            // settings page under whoever is typing in it.
            wanted.sort_by_key(|shared| (shared.machine, shared.controller));

            if *held == wanted {
                return;
            }

            *held = wanted;
        }

        self.notify(ClientEvent::SharedDevicesChanged);
    }

    pub(crate) fn set_foreign_links(&self, links: Vec<api::ForeignLink>) {
        {
            let mut foreign_links = self.inner.foreign_links.lock();

            if *foreign_links == links {
                return;
            }

            *foreign_links = links;
        }

        self.notify(ClientEvent::ForeignLinksChanged);
    }

    /// Lock and return information on input ports.
    #[inline]
    pub(crate) fn shared_ports(&self) -> SharedPorts<'_> {
        let ports = self.inner.ports.lock();
        SharedPorts { ports }
    }

    /// Lock and return information on buses.
    #[inline]
    pub(crate) fn shared_buses(&self) -> SharedBuses<'_> {
        let buses = self.inner.buses.lock();
        SharedBuses { buses }
    }

    #[inline]
    pub(crate) fn update_client_samples<'s>(
        &self,
        samples: impl IntoIterator<Item = (&'s SampleTarget, MeterLevels)> + Clone,
    ) {
        for client in self.inner.live_clients() {
            client.update_samples(samples.clone());
        }
    }

    #[inline]
    pub(crate) fn update_client_spectra(&self, source: &SpectraFrame) {
        for client in self.inner.live_clients() {
            client.publish_spectra(source);
        }
    }

    #[inline]
    pub(crate) fn update_timings(&self, update: Timings) {
        if let Some(mut timings) = self.inner.timings.try_lock() {
            *timings = update;
        }

        // The window also joins the history the DSP chart is drawn from. A
        // separate lock and `try_lock`: this runs on the audio thread once a
        // second, so a reader holding either is a reason to skip a sample rather
        // than wait. Health is read *before* the history lock, which is the one
        // ordering that cannot deadlock against a reader going the other way.
        let devices = self.inner.device_health.try_lock().map(|open| open.clone());

        if let Some(mut history) = self.inner.timings_history.try_lock() {
            if history.samples.len() >= TIMINGS_HISTORY {
                history.samples.pop_front();
                history.first += 1;
            }

            // What went wrong under this window: the running totals against where
            // they stood at the end of the last. Only a delta merges, and merging
            // is what the chart's zoom is made of.
            let health = update.health.since(&history.health);
            history.health = update.health;

            // The same arithmetic per device, matched by name rather than
            // position: an endpoint opened or closed since the last window shifts
            // every entry after it. A device with no baseline was opened inside
            // this window; see `DeviceWindow::since`.
            let windows = devices
                .as_deref()
                .unwrap_or_default()
                .iter()
                .map(|device| {
                    let baseline = history
                        .devices
                        .iter()
                        .find(|was| was.device == device.device);

                    api::DeviceWindow::since(device, baseline)
                })
                .collect();

            if let Some(devices) = devices {
                history.devices = devices;
            }

            history.samples.push_back(api::TimingSample {
                sum: update.sum,
                sum_squares: update.sum_squares,
                count: update.count,
                min: update.min,
                max: update.max,
                health,
                devices: windows,
            });
        }
    }

    /// Every window still being kept, oldest first, and where the first of them
    /// sits.
    pub(crate) fn timings_history(&self) -> (u64, Vec<api::TimingSample>) {
        let history = self.inner.timings_history.lock();
        (history.first, history.samples.iter().cloned().collect())
    }

    /// The windows pushed since `seq`, and where the first of them sits.
    pub(crate) fn timings_since(&self, seq: u64) -> (u64, Vec<api::TimingSample>) {
        let history = self.inner.timings_history.lock();

        // Clamped both ways: to the oldest window still held, and to one past the
        // newest so an ask from ahead of the ring answers with nothing.
        let first = seq.clamp(history.first, history.next());
        let skip = (first - history.first) as usize;

        (first, history.samples.iter().skip(skip).cloned().collect())
    }

    /// Put back a history read out of the cache at startup, numbered as it was
    /// when it was written.
    pub(crate) fn restore_timings_history(&self, first: u64, samples: Vec<api::TimingSample>) {
        let mut history = self.inner.timings_history.lock();

        let total = samples.len() as u64;
        let mut restored = 0;

        for sample in samples.into_iter().rev() {
            if history.samples.len() >= TIMINGS_HISTORY {
                break;
            }

            history.samples.push_front(sample);
            restored += 1;
        }

        // Newest first, so running out of room drops the oldest and the front of
        // the ring is no longer the window `first` named.
        history.first = first + (total - restored);
    }

    /// Try to get timings, with the health counters as they read over the last
    /// [`api::HEALTH_WINDOW`] published windows.
    #[inline]
    pub(crate) fn get_timings(&self) -> Timings {
        let mut timings = *self.inner.timings.lock();
        timings.health = self.recent_health();
        timings
    }

    /// Say what each device the backend has open is doing.
    pub(crate) fn set_device_health(&self, devices: Vec<api::DeviceHealth>) {
        if let Some(mut health) = self.inner.device_health.try_lock() {
            *health = devices;
        }
    }

    /// What each device the backend has open is doing, as it last said.
    #[inline]
    pub(crate) fn device_health(&self) -> Vec<api::DeviceHealth> {
        self.inner.device_health.lock().clone()
    }

    /// What has gone wrong over the last [`api::HEALTH_WINDOW`] windows.
    fn recent_health(&self) -> Health {
        let history = self.inner.timings_history.lock();
        let skip = history.samples.len().saturating_sub(api::HEALTH_WINDOW);

        let mut health = Health::default();

        for sample in history.samples.iter().skip(skip) {
            health.merge(&sample.health);
        }

        health
    }

    /// Publish the graph's negotiated sample rate (Hz). Called by the audio
    /// backend each cycle; a relaxed store is enough as the value is advisory.
    #[inline]
    pub(crate) fn set_graph_rate(&self, rate: u32) {
        self.inner.graph_rate.store(rate, Ordering::Relaxed);
    }

    /// The graph's negotiated sample rate (Hz), or `0` before the graph has
    /// started.
    #[inline]
    pub(crate) fn graph_rate(&self) -> u32 {
        self.inner.graph_rate.load(Ordering::Relaxed)
    }

    /// Publish the frames per cycle the graph is running. See
    /// [`SharedState::set_graph_rate`].
    #[inline]
    pub(crate) fn set_graph_quantum(&self, quantum: u32) {
        self.inner.graph_quantum.store(quantum, Ordering::Relaxed);
    }

    /// Frames per cycle the graph is running, or `0` before the first cycle.
    #[inline]
    pub(crate) fn graph_quantum(&self) -> u32 {
        self.inner.graph_quantum.load(Ordering::Relaxed)
    }

    /// What livemix wants of the graph clock.
    #[inline]
    pub(crate) fn graph_config(&self) -> GraphConfig {
        *self.inner.graph_config.lock()
    }

    /// And what it wants of each device it opens, keyed by the name the device
    /// is published under.
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "read by the WASAPI backend alone")
    )]
    #[inline]
    pub(crate) fn device_periods(&self) -> api::DevicePeriods {
        self.inner.device_periods.lock().clone()
    }

    /// Publish something the audio backend has learned about the graph clock.
    #[inline]
    pub(crate) fn update_graph_clock(&self, f: impl FnOnce(&mut GraphClock)) {
        f(&mut self.inner.graph_clock.lock());
    }

    /// What is known about the graph clock.
    #[inline]
    /// What the graph is *actually* running at: the rate, and the frames in a
    /// cycle. Both as the last cycle reported them, not as the daemon prefers.
    pub(crate) fn graph_clock_rate(&self) -> (u32, u32) {
        (self.graph_rate(), self.graph_quantum())
    }

    pub(crate) fn graph_clock(&self) -> GraphClock {
        self.inner.graph_clock.lock().clone()
    }

    /// Whether livemix is asking for realtime, without waiting for anybody.
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "read by the MMCSS scheduler alone")
    )]
    #[inline]
    pub(crate) fn realtime_wanted(&self) -> Option<bool> {
        self.inner
            .graph_clock
            .try_lock()
            .map(|clock| clock.realtime_wanted)
    }

    /// Ask the audio backend to write the graph's forced quantum and rate once,
    /// now.
    #[inline]
    pub(crate) fn force_clock(&self, quantum: Option<u32>, rate: Option<u32>) {
        self.notify(ClientEvent::ForceQuantum { quantum, rate });
    }

    /// Tell every MIDI destination to stop.
    pub(crate) fn midi_panic(&self) {
        self.notify(ClientEvent::MidiPanic);
    }

    /// What one port carries, or `None` where there is no such port.
    fn port_signal(&self, port: PortId) -> Option<Signal> {
        self.inner.ports.lock().get(&port).map(|p| p.signal)
    }

    /// What one bus carries, or `None` where there is no such bus.
    fn bus_signal(&self, bus: BusId) -> Option<Signal> {
        self.inner.buses.lock().get(&bus).map(|b| b.signal)
    }

    /// Whether a route may join these two ends.
    fn signals_agree(&self, from: Option<Signal>, to: Option<Signal>) -> bool {
        matches!((from, to), (Some(from), Some(to)) if from == to)
    }

    /// Set the volume for a port.
    pub(crate) fn update_state(&self, target: ControlTarget, mut f: impl FnMut(&mut State)) {
        let mut changed = false;

        // Read before the state locks are taken: it has a lock of its own, and
        // holding four at once is how a deadlock is invented.
        let exclusive = self.solo_config().exclusive;

        {
            let mut ports = self.inner.ports.lock();
            let mut buses = self.inner.buses.lock();
            let mut dcas = self.inner.dcas.lock();

            // One target, and only ever one; a DCA is what fans out. Whether this
            // engaged solo is the only thing an exclusive solo acts on.
            let mut engaged = false;

            match target {
                ControlTarget::Port { id } => {
                    if let Some(port) = ports.get_mut(&id) {
                        f(&mut port.state);
                        // Mirror into the lock-free cell the audio backend
                        // polls each cycle. No event is queued for it.
                        port.control.store(port.state);
                        engaged = port.state.solo;
                        changed = true;
                    }
                }
                ControlTarget::BusInput { bus: id, port } => {
                    if let Some(bus) = buses.get_mut(&id)
                        && let Some(input) = bus.inputs.get_mut(&port)
                    {
                        f(&mut input.state);
                        input.control.store(input.state);
                        engaged = input.state.solo;
                        changed = true;
                    }
                }
                ControlTarget::Bus { id } => {
                    if let Some(bus) = buses.get_mut(&id) {
                        f(&mut bus.state);
                        bus.control.store(bus.state);
                        engaged = bus.state.solo;
                        changed = true;
                    }
                }
                // Mirrored like any other fader and nothing more: the strips under
                // it hold a clone of this handle, so the move reaches them all.
                ControlTarget::Dca { id } => {
                    if let Some(dca) = dcas.get_mut(&id) {
                        f(&mut dca.state);
                        dca.control.store(dca.state);
                        engaged = dca.state.solo;
                        changed = true;
                    }
                }
            }

            // An exclusive solo is one at a time, so engaging one clears the
            // switch on every other strip carrying one — the switch, not the
            // folded result, or clearing a strip soloed by a DCA would take every
            // other strip under that DCA with it. Each writes its lock-free
            // mirror; the dirty flag below keeps this to one broadcast.
            if exclusive && engaged {
                for port in ports.values_mut() {
                    let this = ControlTarget::Port { id: port.id };

                    if port.state.solo && this != target {
                        port.state.solo = false;
                        port.control.store(port.state);
                    }
                }

                for bus in buses.values_mut() {
                    let bus_id = bus.id;
                    let this = ControlTarget::Bus { id: bus_id };

                    if bus.state.solo && this != target {
                        bus.state.solo = false;
                        bus.control.store(bus.state);
                    }

                    for (&port, input) in bus.inputs.iter_mut() {
                        let this = ControlTarget::BusInput { bus: bus_id, port };

                        if input.state.solo && this != target {
                            input.state.solo = false;
                            input.control.store(input.state);
                        }
                    }
                }

                for dca in dcas.values_mut() {
                    let this = ControlTarget::Dca { id: dca.id };

                    if dca.state.solo && this != target {
                        dca.state.solo = false;
                        dca.control.store(dca.state);
                    }
                }
            }
        }

        // Coalesce observer notifications outside the state locks: a single
        // dirty flag per client instead of an event (and a locked broadcast /
        // DB write) per update. This keeps a rapid knob drag from starving the
        // task that also drives audio.
        if changed {
            self.mark_state_dirty();
        }
    }

    /// Add a port, named after the side it is on.
    pub(crate) fn add_port(&self, direction: api::Direction, kind: Kind, signal: Signal) -> PortId {
        let mut ports = self.inner.ports.lock();

        let taken = ports
            .values()
            .filter(|p| p.direction == direction)
            .map(|p| p.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name(direction.port_name(), &taken);

        let port_id = PortId::random();
        let order = ports.len() as u32;
        ports.insert(
            port_id,
            Port::new(
                direction,
                port_id,
                order,
                name,
                Channel::Mono,
                // A sequence has no channel layout, so a MIDI port is mono
                // whatever was asked for. Held to here rather than by the caller.
                if signal.is_midi() { Kind::Mono } else { kind },
                signal,
                // A colour of its own from the moment it exists, seeded off the
                // identifier so no second source of randomness is needed; see
                // `Style::seeded`.
                Style::seeded(port_id.get()),
            ),
        );

        drop(ports);

        // Reported to whoever asked as well; see `notify_created`. Livemix picks
        // the name as well as the identifier.
        self.notify_created(ClientEvent::PortUpdated(port_id));

        // Name, channel and colours are configuration rather than columns, so
        // they are stated as such.
        for field in ConfigField::PORT {
            self.notify_created(ClientEvent::PortConfigChanged(port_id, field.key()));
        }

        port_id
    }

    /// Add a port under an identifier the caller chose.
    pub(crate) fn add_port_with_id(
        &self,
        id: PortId,
        direction: api::Direction,
        signal: Signal,
    ) -> PortId {
        let mut ports = self.inner.ports.lock();

        let taken = ports
            .values()
            .filter(|p| p.direction == direction)
            .map(|p| p.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name(direction.port_name(), &taken);
        let order = ports.len() as u32;

        ports.insert(
            id,
            Port::new(
                direction,
                id,
                order,
                name,
                Channel::Mono,
                Kind::Mono,
                signal,
                // The same rule as every other port; see `add_port`. A
                // controller draws its ports under its own colour, but one with
                // no colour at all would be unreadable if it lost its owner.
                Style::seeded(id.get()),
            ),
        );

        drop(ports);
        self.notify_created(ClientEvent::PortUpdated(id));

        for field in ConfigField::PORT {
            self.notify_created(ClientEvent::PortConfigChanged(id, field.key()));
        }

        id
    }

    /// Store one of a port's configuration values.
    pub(crate) fn set_port_config(&self, port_id: PortId, key: ConfigKey, value: Value) {
        self.set_port_config_inner(port_id, key, value, self.origin);
    }

    /// Store one the desk decided on, and tell everybody; the port-shaped half of
    /// [`SharedState::restate_config`]. A controller's ports are named after it,
    /// and the browser that renamed it must not be the one place the name does
    /// not land.
    pub(crate) fn restate_port_config(&self, port_id: PortId, key: ConfigKey, value: Value) {
        self.set_port_config_inner(port_id, key, value, ChannelId::NONE);
    }

    fn set_port_config_inner(
        &self,
        port_id: PortId,
        key: ConfigKey,
        value: Value,
        origin: ChannelId,
    ) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if !port.set_config(key, &value) {
                return;
            }
        }

        self.inner
            .notify(origin, ClientEvent::PortConfigChanged(port_id, key));
    }

    /// Set a port's channel layout.
    pub(crate) fn set_port_kind(&self, port_id: PortId, kind: Kind) {
        self.update_port(port_id, |port| {
            if port.kind == kind {
                return false;
            }

            port.kind = kind;
            true
        });
    }

    /// Remove the given port, on behalf of the client that asked.
    ///
    /// A controller's port is not a client's to remove: nothing names it but the
    /// controller, so `reconcile_controller_ports` would draw another under a
    /// fresh identifier on the next pass. Refused rather than un-offered, the
    /// press being one of several.
    pub(crate) fn remove_port(&self, port_id: PortId) {
        if !self.controllers_of(port_id).is_empty() {
            return;
        }

        self.remove_port_inner(port_id, self.origin);
    }

    /// Remove a port the *desk* decided to remove, and tell everybody.
    pub(crate) fn retire_port(&self, port_id: PortId) {
        self.remove_port_inner(port_id, ChannelId::NONE);
    }

    fn remove_port_inner(&self, port_id: PortId, origin: ChannelId) {
        let mut ports = self.inner.ports.lock();

        if ports.remove(&port_id).is_some() {
            // And into every direct out aimed at it; the ones leaving went with
            // the port, being held on the source. Done under the lock the removal
            // already holds.
            for port in ports.values_mut() {
                port.outputs.remove(&port_id);
            }

            drop(ports);

            // A removed port stops being something the traffic window can
            // describe. Driven from the removal rather than the monitor's own
            // pass, since *removed* and *never a control port* are the same
            // absence and only this side knows which happened; see
            // `SharedState::forget_midi_source`. The ports lock is given up above
            // before the monitor's is taken here.
            self.forget_midi_source(port_id);

            self.restate_arrangement(&ClientEvent::PortRemoved(port_id));
            self.inner.notify(origin, ClientEvent::PortRemoved(port_id));

            // Drop any graph links that referenced this port, mirroring the
            // database cascade. Reported unattributed: the client asked for the
            // port, and which links go with it is livemix's answer — attributed,
            // the browser that asked is the one place it would never reach.
            let removed = {
                let mut graph_links = self.inner.graph_links.lock();
                let removed = graph_links
                    .iter()
                    .filter(|(_, gl)| gl.port == port_id)
                    .map(|(&id, _)| id)
                    .collect::<Vec<_>>();

                for id in &removed {
                    graph_links.remove(id);
                }

                removed
            };

            for id in removed {
                self.notify_created(ClientEvent::GraphLinkRemoved(port_id, id));
            }

            // Cascade into every bus that routed the port. Observers learn of it
            // from the port's own removal, which is what they key these on.
            {
                let mut buses = self.inner.buses.lock();

                for bus in buses.values_mut() {
                    bus.inputs.remove(&port_id);
                    bus.outputs.remove(&port_id);
                }
            }

            // And into every plugin delivering an output to it: a tap is a link
            // the port's foreign key takes with it. Chains hosted by the port go
            // whole, below.
            {
                let mut plugins = self.inner.plugins.lock();

                for chain in plugins.values_mut() {
                    for plugin in chain.iter_mut() {
                        plugin.taps.retain(|tap| tap.port != port_id);
                    }
                }
            }

            self.drop_dca_assignments(DcaTarget::Port { id: port_id });
            self.drop_tracks(TrackTarget::Port { id: port_id });
            self.drop_chain(ChainHost::Port { id: port_id });
        }
    }

    /// Drop a host's plugin chain, mirroring the database's cascade.
    fn drop_chain(&self, host: ChainHost) {
        self.inner.plugins.lock().remove(&host);
    }

    /// Edit a port, reporting it if the edit changed anything.
    pub(crate) fn update_port(&self, port_id: PortId, edit: impl FnOnce(&mut Port) -> bool) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if !edit(port) {
                return;
            }
        }

        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Enable or disable spectrum analysis for a port.
    pub(crate) fn set_port_analyze(&self, port_id: PortId, analyze: bool) {
        let mut ports = self.inner.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if port.analyze == analyze {
            return;
        }

        port.analyze = analyze;
        drop(ports);
        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Enable or disable spectrum analysis for one source feeding a bus.
    pub(crate) fn set_bus_input_analyze(&self, bus_id: BusId, port: PortId, analyze: bool) {
        let changed = {
            let buses = self.inner.buses.lock();

            buses
                .get(&bus_id)
                .and_then(|b| b.inputs.get(&port))
                .is_some_and(|bi| bi.analyze != analyze)
        };

        if !changed {
            return;
        }

        self.update_bus_input(bus_id, port, |l| l.analyze = analyze);
    }

    /// Enable or disable spectrum analysis for a bus.
    pub(crate) fn set_bus_analyze(&self, bus_id: BusId, analyze: bool) {
        let mut buses = self.inner.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        if bus.analyze == analyze {
            return;
        }

        bus.analyze = analyze;
        drop(buses);
        self.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Set where a port's meter (and analyzer) taps its signal.
    pub(crate) fn set_port_meter_insertion(&self, port_id: PortId, meter: Insertion) {
        let mut ports = self.inner.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if port.meter_insertion == meter {
            return;
        }

        port.meter_insertion = meter;
        drop(ports);
        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Set the input trim of a port.
    pub(crate) fn set_port_trim(&self, port_id: PortId, trim: f32) {
        let trim = api::clamp_trim(trim);

        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Input || port.trim == trim {
                return;
            }

            port.trim = trim;
            port.trim_control.store(trim);
        }

        self.mark_state_dirty();
    }

    /// Set which of a port's channels are inverted.
    pub(crate) fn set_port_polarity(&self, port_id: PortId, polarity: Polarity) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Input || port.polarity == polarity {
                return;
            }

            port.polarity = polarity;
            port.polarity_control.store(polarity);
        }

        self.mark_state_dirty();
    }

    /// Set the balance of a port.
    pub(crate) fn set_port_balance(&self, port_id: PortId, balance: f32) {
        let balance = api::clamp_balance(balance);

        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if !port.kind.is_stereo() || port.balance == balance {
                return;
            }

            port.balance = balance;
            port.balance_control.store(balance);
        }

        self.mark_state_dirty();
    }

    /// Set the balance of a bus, across its own channels.
    pub(crate) fn set_bus_balance(&self, bus_id: BusId, balance: f32) {
        let balance = api::clamp_balance(balance);

        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if !bus.kind.is_stereo() || bus.balance == balance {
                return;
            }

            bus.balance = balance;
            bus.balance_control.store(balance);
        }

        self.mark_state_dirty();
    }

    /// Set the balance of one source feeding a bus.
    pub(crate) fn set_bus_input_balance(&self, bus_id: BusId, port: PortId, balance: f32) {
        let balance = api::clamp_balance(balance);

        {
            let mut buses = self.inner.buses.lock();

            let Some(input) = buses.get_mut(&bus_id).and_then(|b| b.inputs.get_mut(&port)) else {
                return;
            };

            if input.balance == balance {
                return;
            }

            input.balance = balance;
            input.balance_control.store(balance);
        }

        self.mark_state_dirty();
    }

    /// Reorder the given port.
    ///
    /// A controller's ports are not in the run: they are not strips, and the delta
    /// arriving here was measured over the run the browser draws, which leaves
    /// them out.
    pub(crate) fn reorder_port(&self, port_id: PortId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        // Read before the ports are locked, since it takes the config lock and that
        // is the order every other pass takes the two in.
        let owned = self.controller_ports();

        let mut ports = self.inner.ports.lock();

        let Some(direction) = ports.get(&port_id).map(|p| p.direction) else {
            return;
        };

        let mut sort = ports
            .values()
            .filter(|p| p.direction == direction && !owned.contains(&p.id))
            .map(|p| (p.order, p.id))
            .collect::<Vec<_>>();

        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == port_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, (order, id)) in sort.into_iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(p) = ports.get_mut(&id)
            {
                p.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.notify(ClientEvent::PortsReordered);
        }
    }

    /// Set the volume for a port.
    pub(crate) fn add_bus(&self, kind: Kind, signal: Signal) {
        let mut buses = self.inner.buses.lock();

        let taken = buses
            .values()
            .map(|b| b.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name("bus", &taken);

        let bus_id = BusId::random();
        let order = buses.len() as u32;
        buses.insert(
            bus_id,
            // A sequence has no channel layout, so a MIDI bus is mono whatever was
            // asked for; the same rule `add_port` holds.
            Bus::new(
                bus_id,
                order,
                name,
                if signal.is_midi() { Kind::Mono } else { kind },
                signal,
            ),
        );

        drop(buses);

        // See `add_port`.
        self.notify_created(ClientEvent::BusUpdated(bus_id));

        for field in ConfigField::BUS {
            self.notify_created(ClientEvent::BusConfigChanged(bus_id, field.key()));
        }
    }

    /// Store one of a bus's configuration values.
    pub(crate) fn set_bus_config(&self, bus_id: BusId, key: ConfigKey, value: Value) {
        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if !bus.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::BusConfigChanged(bus_id, key));
    }

    /// Set a bus's channel layout: how wide the mix is.
    pub(crate) fn set_bus_kind(&self, bus_id: BusId, kind: Kind) {
        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            if bus.kind == kind {
                return;
            }

            bus.kind = kind;
        }

        self.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Remove the given bus.
    pub(crate) fn remove_bus(&self, bus_id: BusId) {
        let mut buses = self.inner.buses.lock();

        if buses.remove(&bus_id).is_some() {
            drop(buses);
            self.notify(ClientEvent::BusRemoved(bus_id));
            self.drop_dca_assignments(DcaTarget::Bus { id: bus_id });
            self.drop_tracks(TrackTarget::Bus { id: bus_id });
            self.drop_chain(ChainHost::Bus { id: bus_id });
        }
    }

    /// Reorder the given bus.
    pub(crate) fn reorder_bus(&self, bus_id: BusId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut buses = self.inner.buses.lock();

        let mut sort = buses.values().map(|p| (p.order, p.id)).collect::<Vec<_>>();
        sort.sort();

        // Get current defacto position and calculate the new position.
        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == bus_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, (order, id)) in sort.into_iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(p) = buses.get_mut(&id)
            {
                p.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.notify(ClientEvent::BusesReordered);
        }
    }

    /// Add a DCA, named after the lowest number not already spoken for.
    pub(crate) fn add_dca(&self) {
        let mut dcas = self.inner.dcas.lock();

        let taken = dcas
            .values()
            .map(|d| d.name.as_str())
            .collect::<std::collections::HashSet<_>>();

        let name = next_name("dca", &taken);

        let dca_id = DcaId::random();
        let order = dcas.len() as u32;
        dcas.insert(dca_id, Dca::new(dca_id, order, name));

        drop(dcas);

        // See `add_port`.
        self.notify_created(ClientEvent::DcaUpdated(dca_id));

        for field in ConfigField::DCA {
            self.notify_created(ClientEvent::DcaConfigChanged(dca_id, field.key()));
        }
    }

    /// Store one of a DCA's configuration values.
    pub(crate) fn set_dca_config(&self, dca_id: DcaId, key: ConfigKey, value: Value) {
        {
            let mut dcas = self.inner.dcas.lock();

            let Some(dca) = dcas.get_mut(&dca_id) else {
                return;
            };

            if !dca.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::DcaConfigChanged(dca_id, key));
    }

    /// Remove the given DCA.
    pub(crate) fn remove_dca(&self, dca_id: DcaId) {
        let mut dcas = self.inner.dcas.lock();

        if dcas.remove(&dca_id).is_some() {
            drop(dcas);
            self.notify(ClientEvent::DcaRemoved(dca_id));
        }
    }

    /// Reorder the given DCA.
    pub(crate) fn reorder_dca(&self, dca_id: DcaId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut dcas = self.inner.dcas.lock();

        let mut sort = dcas.values().map(|d| (d.order, d.id)).collect::<Vec<_>>();
        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == dca_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, (order, id)) in sort.into_iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(d) = dcas.get_mut(&id)
            {
                d.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.notify(ClientEvent::DcasReordered);
        }
    }

    /// Put a strip under a DCA, or take it back out.
    pub(crate) fn assign_dca(&self, dca_id: DcaId, target: DcaTarget, assigned: bool) {
        {
            let mut dcas = self.inner.dcas.lock();

            let Some(dca) = dcas.get_mut(&dca_id) else {
                return;
            };

            let changed = if assigned {
                dca.targets.insert(target)
            } else {
                dca.targets.remove(&target)
            };

            if !changed {
                return;
            }
        }

        self.notify(ClientEvent::DcaAssigned(dca_id, target, assigned));
    }

    /// Drop every DCA assignment naming a strip that has gone.
    fn drop_dca_assignments(&self, target: DcaTarget) {
        let mut dcas = self.inner.dcas.lock();

        for dca in dcas.values_mut() {
            dca.targets.remove(&target);
        }
    }

    /// Disconnect every lane tapping a strip that has gone.
    fn drop_tracks(&self, target: TrackTarget) {
        let detached = {
            let mut tracks = self.inner.tracks.lock();

            tracks
                .values_mut()
                .filter(|t| t.target == Some(target) || t.feed.is_some_and(|f| f.target == target))
                .map(|t| {
                    if t.target == Some(target) {
                        t.target = None;
                    }

                    // A feed that has gone falls back rather than detaching: the
                    // lane goes back to being heard where it is recorded.
                    if t.feed.is_some_and(|f| f.target == target) {
                        t.feed = None;
                    }

                    t.id
                })
                .collect::<Vec<_>>()
        };

        for id in detached {
            self.notify(ClientEvent::TrackUpdated(id));
        }
    }

    /// Designate an output port as somewhere the solo cue is heard, or stop it
    /// being one.
    pub(crate) fn set_port_monitor(&self, port_id: PortId, monitor: bool) {
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if port.direction != Direction::Output || port.monitor == monitor {
                return;
            }

            port.monitor = monitor;
        }

        self.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Arm a strip for recording, or disarm it.
    pub(crate) fn set_strip_record(&self, target: TrackTarget, record: bool) {
        let tracks: Vec<TrackId> = self
            .inner
            .tracks
            .lock()
            .values()
            .filter(|t| t.target == Some(target))
            .map(|t| t.id)
            .collect();

        for track_id in tracks {
            // Through the mutator so each lane is reported; the tracks window is
            // drawing these arms too.
            self.set_track_arm(track_id, record);
        }

        // Arming a strip with no lane makes one, which is what the button
        // promises: the press says "record this channel", and a channel with
        // nowhere to put a take cannot.
        if record
            && !self
                .inner
                .tracks
                .lock()
                .values()
                .any(|t| t.target == Some(target))
            && let Some(track_id) = self.add_track(Some(target), Insertion::Unknown)
        {
            self.set_track_arm(track_id, true);
        }

        self.write_strip_record(target, record);
    }

    /// Write the strip's own arm and report it.
    fn write_strip_record(&self, target: TrackTarget, record: bool) {
        let event = match target {
            TrackTarget::Port { id } => {
                let mut ports = self.inner.ports.lock();

                let Some(port) = ports.get_mut(&id) else {
                    return;
                };

                if port.record == record {
                    return;
                }

                port.record = record;
                ClientEvent::PortUpdated(id)
            }
            TrackTarget::Bus { id } => {
                let mut buses = self.inner.buses.lock();

                let Some(bus) = buses.get_mut(&id) else {
                    return;
                };

                if bus.record == record {
                    return;
                }

                bus.record = record;
                ClientEvent::BusUpdated(id)
            }
        };

        self.notify(event);
    }

    /// The lock-free arm of one strip, for a track bound to it to read.
    pub(crate) fn add_track(
        &self,
        target: Option<TrackTarget>,
        insertion: Insertion,
    ) -> Option<TrackId> {
        // A lane may be made with no tap at all, and pointed at something later.
        // A lane on a strip may only be made on one that exists.
        if let Some(target) = target {
            self.strip_name(target)?;
        }

        let track_id = TrackId::random();

        {
            let mut tracks = self.inner.tracks.lock();

            let order = tracks.len() as u32;

            // The sentinel means "never written", so a request that has not chosen
            // gets the default for its kind of strip; see [`default_insertion`].
            let insertion = match (insertion, target) {
                (Insertion::Unknown, Some(target)) => self.default_insertion(target),
                // A lane with nothing to tap has no strip to take a default from.
                (Insertion::Unknown, None) => Insertion::default(),
                (insertion, _) => insertion,
            };

            // Unnamed: empty means "whatever this records", resolved where it is
            // drawn. Copying the strip's name in would freeze it, and a rename
            // could not then be told from a deliberate one.
            tracks.insert(
                track_id,
                Track::new(track_id, order, String::new(), target, insertion),
            );
        }

        // Unattributed, like every creation: the server named it, so there is
        // nothing in the client's model to clobber. See `notify_created`.
        self.notify_created(ClientEvent::TrackUpdated(track_id));

        for field in ConfigField::TRACK {
            self.notify_created(ClientEvent::TrackConfigChanged(track_id, field.key()));
        }

        Some(track_id)
    }

    /// What a strip is called, or `None` if it is not there.
    fn strip_name(&self, target: TrackTarget) -> Option<String> {
        match target {
            TrackTarget::Port { id } => Some(self.inner.ports.lock().get(&id)?.name.clone()),
            TrackTarget::Bus { id } => Some(self.inner.buses.lock().get(&id)?.name.clone()),
        }
    }

    /// What a track is *called*: its own name, or the strip it records.
    pub(crate) fn track_name(&self, track_id: TrackId) -> Option<String> {
        let (name, target) = {
            let tracks = self.inner.tracks.lock();
            let track = tracks.get(&track_id)?;
            (track.name.clone(), track.target)
        };

        if !name.is_empty() {
            return Some(name);
        }

        // A lane with no tap has nothing to be named after, so the surface has to
        // supply the name.
        self.strip_name(target?)
    }

    /// Where a new track taps, when nothing has said.
    fn default_insertion(&self, target: TrackTarget) -> Insertion {
        match target {
            TrackTarget::Bus { .. } => Insertion::PreFader,
            TrackTarget::Port { id } => match self.inner.ports.lock().get(&id) {
                Some(port) if port.direction == api::Direction::Output => {
                    Insertion::PostFaderEffects
                }
                Some(_) => Insertion::PreFader,
                None => Insertion::default(),
            },
        }
    }

    /// Every track bound to one strip, in identifier order.
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn tracks_on(&self, target: TrackTarget) -> Vec<TrackId> {
        let tracks = self.inner.tracks.lock();

        let mut found = tracks
            .values()
            .filter(|t| t.target == Some(target))
            .map(|t| t.id)
            .collect::<Vec<_>>();

        found.sort_unstable();
        found
    }

    /// Store one of a track's configuration values.
    pub(crate) fn set_track_config(&self, track_id: TrackId, key: ConfigKey, value: Value) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if !track.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::TrackConfigChanged(track_id, key));
    }

    /// Point a track at a different strip, or a different point on one.
    pub(crate) fn set_track_tap(
        &self,
        track_id: TrackId,
        target: Option<TrackTarget>,
        insertion: Insertion,
        channels: ChannelMap,
    ) {
        // The strip it was on, so its button can be recomputed once the lane has
        // left. Both ends have to be told, or a repointed lane leaves the old
        // channel's button lit with nothing under it.
        let was = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.target == target && track.insertion == insertion && track.channels == channels
            {
                return;
            }

            let was = track.target;

            track.target = target;
            track.insertion = insertion;
            track.channels = channels;
            was
        };

        self.notify(ClientEvent::TrackUpdated(track_id));

        if was != target {
            if let Some(was) = was {
                self.sync_strip_record(was);
            }

            if let Some(target) = target {
                self.sync_strip_record(target);
            }
        }
    }

    /// Point a track's playback somewhere other than the strip it taps.
    pub(crate) fn set_track_feed(&self, track_id: TrackId, feed: Option<api::TrackFeed>) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.feed == feed {
                return;
            }

            track.feed = feed;
        }

        self.notify(ClientEvent::TrackUpdated(track_id));
    }

    /// Say what a track does with a take that does not fit where it feeds.
    pub(crate) fn set_track_fold(&self, track_id: TrackId, fold: api::Fold) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.fold == fold {
                return;
            }

            track.fold = fold;
        }

        self.notify(ClientEvent::TrackUpdated(track_id));
    }

    /// Arm a track, or disarm it.
    pub(crate) fn set_track_arm(&self, track_id: TrackId, armed: bool) {
        let target = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.state.armed == armed {
                return;
            }

            track.state.armed = armed;
            track.control.store(track.state);
            track.target
        };

        self.notify(ClientEvent::TrackUpdated(track_id));

        // The strip's switch stands for "anything on this channel is armed".
        // Recomputed rather than assumed: disarming one of two lanes leaves it
        // lit.
        if let Some(target) = target {
            self.sync_strip_record(target);
        }
    }

    /// Make the strip's record button agree with the lanes tapping it.
    fn sync_strip_record(&self, target: TrackTarget) {
        let armed = self
            .inner
            .tracks
            .lock()
            .values()
            .any(|t| t.target == Some(target) && t.state.armed);

        self.write_strip_record(target, armed);
    }

    /// Move a track's playback trim, mute it, or solo it.
    pub(crate) fn set_track_state(&self, track_id: TrackId, gain: f32, muted: bool, soloed: bool) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            let state = TrackState {
                armed: track.state.armed,
                gain,
                muted,
                soloed,
            };

            if track.state == state {
                return;
            }

            track.state = state;
            track.control.store(state);
        }

        self.mark_state_dirty();
    }

    /// Remove a track, and every take on it.
    pub(crate) fn remove_track(&self, track_id: TrackId) {
        let Some(track) = self.inner.tracks.lock().remove(&track_id) else {
            return;
        };

        // The whole lane, takes and all, which is the most expensive press in the
        // application and so the one that most needs a way back. The step holds
        // the lane whole, which is what keeps its files on disk; see `Undo` and
        // `SharedState::snippet_files`.
        self.remember(Undo::RestoreTrack {
            track: Box::new(StoredTrack::of(&track)),
        });

        // The snippets go with it by the same foreign key, so no removal is
        // reported for each. The files are not implied; see `drop_tracks`.
        self.notify(ClientEvent::TrackRemoved(track_id));

        // A strip with no lanes left is disarmed: a lit button over a channel
        // that would capture nothing would also arm the next lane made there.
        // Recomputed rather than assumed, asking the same question of what is
        // left.
        if let Some(target) = track.target {
            self.sync_strip_record(target);
        }
    }

    /// Reorder the given track.
    pub(crate) fn reorder_track(&self, track_id: TrackId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut tracks = self.inner.tracks.lock();

        let mut sort = tracks.values().map(|t| (t.order, t.id)).collect::<Vec<_>>();
        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == track_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, &(order, id)) in sort.iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(t) = tracks.get_mut(&id)
            {
                t.order = new_order;
                changed = true;
            }
        }

        drop(tracks);

        if changed {
            self.notify(ClientEvent::TracksReordered);
        }
    }

    /// Which track a snippet is on.
    fn track_of(tracks: &HashMap<TrackId, Track>, snippet_id: SnippetId) -> Option<TrackId> {
        tracks
            .values()
            .find(|t| t.snippets.contains_key(&snippet_id))
            .map(|t| t.id)
    }

    /// Start a recording, and the take that plays it.
    pub(crate) fn begin_recording(
        &self,
        track_id: TrackId,
        at: u64,
        rate: u32,
        channels: u8,
        started: u64,
    ) -> Option<(RecordingId, SnippetId)> {
        let recording_id = RecordingId::random();
        let snippet_id = SnippetId::random();

        {
            let mut tracks = self.inner.tracks.lock();
            let track = tracks.get_mut(&track_id)?;

            // On top of everything already on the lane: punching in over a passage
            // is meant to replace it.
            let ord = track
                .snippets
                .values()
                .map(|s| s.ord)
                .max()
                .map(|top| top.saturating_add(1))
                .unwrap_or(0);

            track.snippets.insert(
                snippet_id,
                Snippet::one(snippet_id, recording_id, at, 0, 0, ord, true),
            );
        }

        self.inner.recordings.lock().insert(
            recording_id,
            Recording {
                id: recording_id,
                // Named a moment later, once the caller has built the name from
                // the identifier this has just handed it.
                file: String::new(),
                rate,
                channels,
                // Everything livemix records is float at the graph's rate; only a
                // file it did not write is anything else.
                format: api::SampleFormat::Float32,
                frames: 0,
                started,
            },
        );

        // Unattributed, like every creation: nothing on a client can be a newer
        // edit to something that did not exist a moment ago. The recording first,
        // since the take refers to it.
        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
        Some((recording_id, snippet_id))
    }

    /// Take a file livemix did not record into a lane, as a finished take.
    pub(crate) fn import_recording(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        imported: &crate::tracks::import::Imported,
        started: u64,
    ) -> Option<SnippetId> {
        let snippet_id = SnippetId::random();

        {
            let mut tracks = self.inner.tracks.lock();
            let track = tracks.get_mut(&track_id)?;

            // On top of what is already on the lane, as a recorded take is.
            let ord = track
                .snippets
                .values()
                .map(|s| s.ord)
                .max()
                .map(|top| top.saturating_add(1))
                .unwrap_or(0);

            track.snippets.insert(
                snippet_id,
                Snippet::one(snippet_id, recording_id, at, 0, imported.frames, ord, false),
            );
        }

        self.inner.recordings.lock().insert(
            recording_id,
            Recording {
                id: recording_id,
                file: crate::tracks::file::wav_name(&crate::tracks::file::stem(
                    started,
                    recording_id,
                )),
                rate: imported.rate,
                channels: imported.channels,
                format: imported.format,
                frames: imported.frames,
                started,
            },
        );

        // The recording first, because the take refers to it and a client told
        // about a take whose recording it has never heard of has a take it
        // cannot draw.
        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
        Some(snippet_id)
    }

    /// Say which file a recording was written into.
    pub(crate) fn name_recording(&self, recording_id: RecordingId, file: String) {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return;
            };

            recording.file = file;
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
    }

    /// Say how much has been written, and whether it is still being written.
    pub(crate) fn extend_take(
        &self,
        recording_id: RecordingId,
        snippet_id: SnippetId,
        frames: u64,
        writing: bool,
    ) {
        let grew = {
            let mut recordings = self.inner.recordings.lock();

            match recordings.get_mut(&recording_id) {
                Some(recording) if recording.frames != frames => {
                    recording.frames = frames;
                    true
                }
                _ => false,
            }
        };

        if grew {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.len() == frames && snippet.recording == writing {
                return;
            }

            snippet.set_recorded_len(frames);
            snippet.recording = writing;
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Pull one edge of a take in or out.
    pub(crate) fn resize_snippet(&self, snippet_id: SnippetId, at: u64, offset: u64, len: u64) {
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            // A take still being written has no far edge yet to pull, and its
            // near one is where the frames reaching the disk belong.
            if snippet.recording {
                return;
            }

            let recording_id = snippet.recording_id();

            // The take's own numbers first, then clamped against the recording:
            // that lock is separate and nothing here may hold two at once.
            let (want_at, want_offset, want_len) = (at, offset, len);

            drop(tracks);

            let Some(frames) = self
                .inner
                .recordings
                .lock()
                .get(&recording_id)
                .map(|r| r.frames)
            else {
                return;
            };

            let offset = want_offset.min(frames);
            let len = want_len.min(frames.saturating_sub(offset));

            // A take of nothing is a take you cannot get hold of again, so a
            // drag that would close one up is refused rather than obeyed.
            if len == 0 {
                return;
            }

            let mut tracks = self.inner.tracks.lock();

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.at == want_at && snippet.offset() == offset && snippet.len() == len {
                return;
            }

            snippet.at = want_at;
            snippet.set_stretch(offset, len);
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));

        // **A resize does not join or part anything.** Growing a take into its
        // neighbour used to crossfade them and pulling it back out used to part
        // them again -- the overlap *being* the crossfade. Withdrawn 2026-08-31:
        // the commonest gesture on the lanes should not change what a take *is*,
        // and a person shortening a take was being asked to mean something by it.
        //
        // A crossfade is made by stacking takes and joining them from the menu,
        // and comes apart by Separate on the same menu. Both directions are a
        // press somebody chose.
    }

    /// Copy a take, leaving the audio alone.
    pub(crate) fn copy_snippet(
        &self,
        snippet_id: SnippetId,
        at: u64,
        to: Option<TrackId>,
    ) -> Option<SnippetId> {
        let copy_id = SnippetId::random();

        {
            let mut tracks = self.inner.tracks.lock();
            let track_id = Self::track_of(&tracks, snippet_id)?;

            // Where it lands: the lane it came from unless a paste aimed
            // somewhere, and the same fallback if that lane has gone.
            let to = to.filter(|to| tracks.contains_key(to)).unwrap_or(track_id);

            let snippet = tracks.get(&track_id)?.snippets.get(&snippet_id)?;

            // A take still being written is still moving, so a copy of it would
            // be a copy of a moment rather than of a take.
            if snippet.recording {
                return None;
            }

            let copy = Snippet {
                id: copy_id,
                at,
                // On top of the one it came from, where a copy dropped over
                // something is expected to be.
                ord: snippet.ord.saturating_add(1),
                recording: false,
                // A copy of a silenced take is silenced.
                muted: snippet.muted,
                // Everything it plays, fades and all: a copy of a crossfade is a
                // crossfade.
                parts: snippet.parts.clone(),
            };

            tracks.get_mut(&to)?.snippets.insert(copy_id, copy);
        }

        self.remember(Undo::DropSnippet {
            snippet_id: copy_id,
        });

        // Unattributed, like every creation: the server named it.
        self.notify_created(ClientEvent::SnippetUpdated(copy_id));
        Some(copy_id)
    }

    /// The history, encoded for the `cache` row it is stored in.
    pub(crate) fn history_blob(&self) -> Result<Vec<u8>> {
        Ok(musli::storage::to_vec(&*self.inner.undo.lock())?)
    }

    /// Put a stored history back.
    pub(crate) fn restore_history(&self, history: History) {
        *self.inner.undo.lock() = history;
    }

    /// Say the history moved, so it is written down.
    #[inline]
    fn mark_history_dirty(&self) {
        self.notify(ClientEvent::HistoryChanged);
    }

    /// Remember one step, and give up whatever was ahead.
    fn remember(&self, step: Undo) {
        {
            let mut undo = self.inner.undo.lock();

            // Everything ahead of the cursor goes: a new edit is a different
            // future, and redoing the old one no longer follows.
            let at = undo.at;
            undo.steps.truncate(at);
            undo.steps.push(step);

            if undo.steps.len() > UNDO_DEPTH {
                // **The oldest step falls off, and it may be the last name some
                // audio has.** A removed take is named by the step that could
                // restore it and by nothing else, so this is the moment its
                // recording becomes unreferenced -- and it happened silently,
                // which is the whole of why "my takes are gone and nobody can
                // say why" was a report anybody could make.
                //
                // Said here rather than fixed here: what *names* a recording is
                // a model question, and this is the moment worth knowing about
                // either way. The audio is not touched; the startup pass will
                // set it aside with a note.
                let dropped = undo.steps.remove(0);
                self.report_forgotten(&dropped);
            }

            undo.at = undo.steps.len();
        }

        self.mark_history_dirty();
    }

    /// **Name what a step falling out of the history takes with it.**
    ///
    /// Only a step that could have *restored* a take: everything else describes
    /// a take that is still on a lane and still names its own recording. A
    /// restore step is the last name a removed take has, so losing it is the
    /// moment that audio stops being referred to by anything.
    fn report_forgotten(&self, dropped: &Undo) {
        fn walk(step: &Undo, out: &mut Vec<(SnippetId, RecordingId)>) {
            match step {
                Undo::RestoreSnippet { snippet, .. } => {
                    for part in &snippet.parts {
                        out.push((snippet.id, part.recording_id));
                    }
                }
                Undo::Batch(steps) => {
                    for step in steps {
                        walk(step, out);
                    }
                }
                _ => {}
            }
        }

        let mut forgotten = Vec::new();
        walk(dropped, &mut forgotten);

        if forgotten.is_empty() {
            return;
        }

        // A recording some *other* take still plays is not forgotten at all,
        // which is the ordinary case for a copy or a split.
        let played = {
            let tracks = self.inner.tracks.lock();

            tracks
                .values()
                .flat_map(|track| track.snippets.values())
                .flat_map(|snippet| snippet.parts.iter().map(|part| part.recording_id))
                .collect::<HashSet<_>>()
        };

        for (snippet_id, recording_id) in forgotten {
            if played.contains(&recording_id) {
                continue;
            }

            tracing::warn!(
                ?snippet_id,
                ?recording_id,
                "The undo step that could have restored this take has fallen out \
                 of the history, so nothing names its recording any more. The \
                 audio is untouched; the next start will set it aside rather than \
                 delete it, and it will be listed under removed takes."
            );
        }
    }

    /// What a take is now, as the step that would put it back.
    fn placed(&self, snippet_id: SnippetId) -> Option<Undo> {
        let tracks = self.inner.tracks.lock();
        let track_id = Self::track_of(&tracks, snippet_id)?;
        let snippet = tracks.get(&track_id)?.snippets.get(&snippet_id)?;

        Some(Undo::PlaceSnippet {
            track_id,
            snippet_id,
            at: snippet.at,
            ord: snippet.ord,
            parts: snippet.parts.clone(),
            muted: snippet.muted,
        })
    }

    /// Take one step back, if there is one.
    pub(crate) fn undo(&self) -> bool {
        let Some((index, step)) = ({
            let undo = self.inner.undo.lock();

            undo.can_undo().then(|| {
                let index = undo.at - 1;
                (index, undo.steps[index].clone())
            })
        }) else {
            return false;
        };

        // Crossing a step replaces it with its own inverse, which is what makes
        // redo the same list read the other way. A step whose subject has gone
        // leaves the cursor put, or everything behind it is stranded.
        let Some(back) = self.apply_undo(step) else {
            return false;
        };

        {
            let mut undo = self.inner.undo.lock();
            undo.steps[index] = back;
            undo.at = index;
        }

        self.mark_history_dirty();
        true
    }

    /// Take one step forward, if one was given up.
    pub(crate) fn redo(&self) -> bool {
        let Some((index, step)) = ({
            let undo = self.inner.undo.lock();
            undo.can_redo()
                .then(|| (undo.at, undo.steps[undo.at].clone()))
        }) else {
            return false;
        };

        let Some(back) = self.apply_undo(step) else {
            return false;
        };

        // Written straight into the list rather than through `remember`, which
        // would discard the very steps this is walking towards.
        {
            let mut undo = self.inner.undo.lock();
            undo.steps[index] = back;
            undo.at = index + 1;
        }

        self.mark_history_dirty();
        true
    }

    /// Apply one step, and answer the step that would put *that* back.
    fn apply_undo(&self, step: Undo) -> Option<Undo> {
        match step {
            Undo::Batch(steps) => {
                // In reverse, since they were remembered in the order they
                // happened: undoing a cut restores before it removes.
                let mut back = Vec::with_capacity(steps.len());

                for step in steps.into_iter().rev() {
                    back.extend(self.apply_undo(step));
                }

                // Reversed again so the inverse reads in its own order.
                back.reverse();
                Some(Undo::Batch(back))
            }
            Undo::RestoreSnippet { track_id, snippet } => {
                let snippet_id = snippet.id;

                {
                    let mut tracks = self.inner.tracks.lock();

                    // The lane may have gone since, and inventing one for the take
                    // would be a lane nobody made.
                    let track = tracks.get_mut(&track_id)?;
                    track.snippets.insert(snippet_id, *snippet);
                }

                self.restate_lane(track_id);
                self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
                Some(Undo::DropSnippet { snippet_id })
            }
            Undo::PlaceSnippet {
                track_id,
                snippet_id,
                at,
                ord,
                parts,
                muted,
            } => {
                let back = self.placed(snippet_id)?;

                let from = {
                    let mut tracks = self.inner.tracks.lock();
                    let from = Self::track_of(&tracks, snippet_id)?;

                    let mut snippet = tracks.get_mut(&from)?.snippets.remove(&snippet_id)?;

                    snippet.at = at;
                    snippet.ord = ord;
                    snippet.parts = parts;
                    snippet.muted = muted;

                    // Back onto the lane it was on, which for a take dragged
                    // across lanes is not the one it is on now.
                    let onto = if tracks.contains_key(&track_id) {
                        track_id
                    } else {
                        from
                    };

                    if let Some(track) = tracks.get_mut(&onto) {
                        track.snippets.insert(snippet_id, snippet);
                    }

                    from
                };

                self.restate_lane(from);
                self.restate_lane(track_id);
                self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
                Some(back)
            }
            Undo::DropSnippet { snippet_id } => {
                let (track_id, snippet) = {
                    let mut tracks = self.inner.tracks.lock();
                    let track_id = Self::track_of(&tracks, snippet_id)?;
                    let snippet = tracks.get_mut(&track_id)?.snippets.remove(&snippet_id)?;
                    (track_id, snippet)
                };

                self.restate_lane(track_id);
                self.notify_created(ClientEvent::SnippetRemoved(track_id, snippet_id));

                Some(Undo::RestoreSnippet {
                    track_id,
                    snippet: Box::new(snippet),
                })
            }
            Undo::RestoreTrack { track } => {
                let track_id = track.id;
                let target = track.target;

                self.inner
                    .tracks
                    .lock()
                    .insert(track_id, track.into_track());
                self.restate_lane(track_id);
                self.notify_created(ClientEvent::TrackUpdated(track_id));

                for field in ConfigField::TRACK {
                    self.notify_created(ClientEvent::TrackConfigChanged(track_id, field.key()));
                }

                // Every take on it came back too, and each is its own row.
                let snippets = self
                    .inner
                    .tracks
                    .lock()
                    .get(&track_id)
                    .map(|t| t.snippets.keys().copied().collect::<Vec<_>>())
                    .unwrap_or_default();

                for snippet_id in snippets {
                    self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
                }

                if let Some(target) = target {
                    self.sync_strip_record(target);
                }

                Some(Undo::DropTrack { track_id })
            }
            Undo::DropTrack { track_id } => {
                let track = self.inner.tracks.lock().remove(&track_id)?;
                let target = track.target;

                self.notify_created(ClientEvent::TrackRemoved(track_id));

                if let Some(target) = target {
                    self.sync_strip_record(target);
                }

                Some(Undo::RestoreTrack {
                    track: Box::new(StoredTrack::of(&track)),
                })
            }
        }
    }

    /// Slide a take along its lane, and across to another.
    pub(crate) fn move_snippet(&self, snippet_id: SnippetId, at: u64, to: Option<TrackId>) {
        let step = self.placed(snippet_id);

        // The lane it came from, when it turns out to have left one.
        let mut crossed = None;

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            // A missing lane is not a refusal to move: the take still slides along
            // the one it is in.
            let to = to.filter(|to| tracks.contains_key(to)).unwrap_or(track_id);

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            // A take still being written cannot be moved: the frames reaching the
            // disk belong where it started. Nor change lanes — the ring feeding it
            // is the lane's.
            if snippet.recording || (snippet.at == at && to == track_id) {
                return;
            }

            snippet.at = at;

            if to != track_id {
                let Some(snippet) = tracks
                    .get_mut(&track_id)
                    .and_then(|t| t.snippets.remove(&snippet_id))
                else {
                    return;
                };

                let Some(track) = tracks.get_mut(&to) else {
                    return;
                };

                track.snippets.insert(snippet_id, snippet);
                crossed = Some(track_id);
            }
        }

        // The lane it left, said here because nothing else can:
        // `restate_arrangement` looks a take's lane up and so can only answer the
        // one it is now in, leaving the old lane's read-ahead audible.
        if let Some(from) = crossed {
            self.restate_lane(from);
        }

        // Remembered after the edit, so a press that changed nothing costs no
        // step.
        if let Some(step) = step {
            self.remember(step);
        }

        // One event, carrying the lane it is in now: downstream keys a take by
        // its own identifier, and a take arriving in one lane leaves every other.
        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Silence one take, or let it play again.
    pub(crate) fn set_snippet_mute(&self, snippet_id: SnippetId, muted: bool) {
        // **Silencing a take is an edit and steps back like one.** It was the
        // one thing you could do to a take that undo did not know about, which
        // is worse than no undo at all: a stack that covers most of what a
        // person does teaches them to trust it.
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.muted == muted {
                return;
            }

            snippet.muted = muted;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// **Join two takes into one, crossfading where they overlap.**
    ///
    /// The take that starts first keeps its identity and the other is consumed:
    /// afterwards there is one row, one context menu and one thing to drag,
    /// which is what "represented as a single take" means. What the two share
    /// becomes the crossfade, and its length is that overlap -- so a pair that
    /// only just touch get a crossfade of nothing, which is a join that changes
    /// what is heard not at all until somebody slides them together.
    ///
    /// Refused where the two are on different lanes or do not reach each other:
    /// a crossfade between takes with a gap between them would have to invent
    /// audio to fade across.
    /// **Join a run of takes into one, in a single pass.**
    ///
    /// Ordered by where each sits on the transport, and folded onto the survivor
    /// as it grows -- so a take that reaches the run only through the one before
    /// it still reaches. Sending a request per pair could not do that: each was
    /// judged against the take as it stood, in whatever order the wire delivered
    /// them. See [`api::JoinSnippetsRequest::snippets`].
    pub(crate) fn join_run(&self, snippets: &[SnippetId], shape: api::FadeShape) {
        let mut ordered = snippets.to_vec();

        ordered.sort_by_key(|id| {
            let tracks = self.inner.tracks.lock();

            let at = tracks
                .values()
                .find_map(|t| t.snippets.get(id))
                .map(|s| s.at);

            (at, *id)
        });

        let Some((&first, rest)) = ordered.split_first() else {
            return;
        };

        // Onto the survivor each time, which the desk chooses by which starts
        // first -- so folding in transport order names the same take throughout.
        for &next in rest {
            self.join_snippets(next, first, shape);
        }
    }

    pub(crate) fn join_snippets(
        &self,
        snippet_id: SnippetId,
        onto: SnippetId,
        shape: api::FadeShape,
    ) -> Option<SnippetId> {
        if snippet_id == onto {
            return None;
        }

        let steps = vec![self.placed(snippet_id)?, self.placed(onto)?];

        let (kept, dropped, track_id) = {
            let mut tracks = self.inner.tracks.lock();

            let track_id = Self::track_of(&tracks, snippet_id)?;

            // One lane. Two takes on different lanes are not overlapping, they
            // are two lanes' worth of audio playing at once.
            if Self::track_of(&tracks, onto)? != track_id {
                return None;
            }

            let track = tracks.get_mut(&track_id)?;

            let a = track.snippets.get(&snippet_id)?;
            let b = track.snippets.get(&onto)?;

            // A take still being written has no settled end to cross into.
            if a.recording || b.recording {
                return None;
            }

            // Whichever starts first keeps its identity, so the join reads the
            // same however the pair were picked.
            let (first, second) = match (a.at, a.id) <= (b.at, b.id) {
                true => (snippet_id, onto),
                false => (onto, snippet_id),
            };

            let taken = track.snippets.remove(&second)?;
            let kept = track.snippets.get_mut(&first)?;

            // Where the second take begins, counted from the first's start.
            // They have to reach each other: what they share is the crossfade,
            // and takes with a gap between them share nothing.
            let Some(start) = taken.at.checked_sub(kept.at) else {
                track.snippets.insert(second, taken);
                return None;
            };

            if start > kept.len() {
                track.snippets.insert(second, taken);
                return None;
            }

            // Every part of the take being consumed, carried across and placed
            // against the take that is keeping its identity. A join of two
            // crossfades is a chain of all their parts, which is what makes
            // three or more takes possible without a case of its own.
            //
            // The shape belongs to the part being crossed *into*, which is the
            // first one carried over; the rest keep the shapes they had, being
            // seams somebody has already shaped.
            for (at, mut part) in taken.parts.into_iter().enumerate() {
                part.start = part.start.saturating_add(start);
                part.fade_in = 0;

                if at == 0 {
                    part.shape = shape;
                }

                kept.parts.push(part);
            }

            kept.parts.sort_by_key(|part| part.start);
            (first, second, track_id)
        };

        self.remember(Undo::Batch(steps));
        self.restate_lane(track_id);

        // **Both halves of what happened are announced.** A join *removes* one
        // take and changes the other, and this said only the second -- so a
        // client that had not asked for the join went on drawing a take the desk
        // no longer holds.
        //
        // That was invisible while a join could only be made by a browser, which
        // had already taken the take off its own lane before sending the
        // request. It is not invisible now that a resize joins on the desk's own
        // initiative, and it was never right for a *second* browser watching the
        // first one work. `restate_lane` above is the audio thread's copy and
        // tells no client anything.
        // **Told to everybody, the asker included.** Reports are stamped with
        // the causing channel and a client drops its own, which is right for an
        // edit the browser has already made to its own model. A join is not
        // that: a *resize* now joins on the desk's own initiative, so the
        // browser that asked for the resize has no idea one take absorbed
        // another and would drop the only word it gets. `cut_snippet` says the
        // same thing about the half a cut creates.
        self.notify_created(ClientEvent::SnippetRemoved(track_id, dropped));
        self.notify_created(ClientEvent::SnippetUpdated(kept));
        Some(kept)
    }

    /// **Take a crossfaded take apart**, leaving one take where each part
    /// played. The take keeps its identity for its first part; the rest are
    /// minted, as a cut mints the half it makes.
    pub(crate) fn part_snippet(&self, snippet_id: SnippetId) -> Option<Vec<SnippetId>> {
        let step = self.placed(snippet_id)?;

        let (made, track_id) = {
            let mut tracks = self.inner.tracks.lock();
            let track_id = Self::track_of(&tracks, snippet_id)?;
            let track = tracks.get_mut(&track_id)?;
            let snippet = track.snippets.get_mut(&snippet_id)?;

            if snippet.parts.len() < 2 {
                return None;
            }

            let at = snippet.at;
            let ord = snippet.ord;
            let muted = snippet.muted;

            // The first stays where it is, and the rest become takes of their
            // own placed where they were playing.
            let rest = snippet.parts.split_off(1);

            if let Some(part) = snippet.parts.first_mut() {
                part.fade_out = 0;
            }

            let mut made = vec![snippet_id];

            for mut part in rest {
                let id = SnippetId::random();
                let start = part.start;

                part.start = 0;
                part.fade_in = 0;
                part.fade_out = 0;

                track.snippets.insert(
                    id,
                    Snippet {
                        id,
                        at: at.saturating_add(start),
                        ord,
                        recording: false,
                        muted,
                        parts: vec![part],
                    },
                );

                made.push(id);
            }

            (made, track_id)
        };

        self.remember(step);
        self.restate_lane(track_id);

        for id in &made {
            self.notify_created(ClientEvent::SnippetUpdated(*id));
        }

        Some(made)
    }

    /// How a fade travels, on one seam of one take.
    pub(crate) fn shape_snippet(
        &self,
        snippet_id: SnippetId,
        part: usize,
        shape: api::FadeShape,
        fade: bool,
    ) {
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(part) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .and_then(|s| s.parts.get_mut(part))
            else {
                return;
            };

            // Which of the part's two curves; see `api::SnippetPart::fade_shape`.
            let held = match fade {
                true => &mut part.fade_shape,
                false => &mut part.shape,
            };

            if *held == shape {
                return;
            }

            *held = shape;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// **How long the fade at one end of a take is.** Only for a fade with
    /// nothing to cross into; a crossfade takes its length from the overlap, and
    /// is changed by sliding the parts.
    pub(crate) fn fade_snippet(&self, snippet_id: SnippetId, part: usize, tail: bool, frames: u64) {
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(part) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .and_then(|s| s.parts.get_mut(part))
            else {
                return;
            };

            // Never longer than the audio it is fading, or the level would still
            // be climbing when the part ran out.
            let frames = frames.min(part.len);

            let was = match tail {
                true => &mut part.fade_out,
                false => &mut part.fade_in,
            };

            if *was == frames {
                return;
            }

            *was = frames;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// **Where one part sits inside its take**, which is what dragging a
    /// crossfade's control points moves: sliding the later part against the
    /// earlier is how the overlap, and so the crossfade, is lengthened.
    ///
    /// The first part cannot be slid -- it is what the take's own position
    /// means -- and no part may be slid past its neighbours, which would reorder
    /// what is played without saying so.
    pub(crate) fn slide_part(&self, snippet_id: SnippetId, part: usize, start: u64) {
        if part == 0 {
            return;
        }

        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            // Between where the part before it starts and where the one after it
            // does, so the parts keep their order.
            let after = snippet.parts.get(part.saturating_sub(1)).map(|p| p.start);
            let before = snippet.parts.get(part + 1).map(|p| p.start);

            let Some(held) = snippet.parts.get_mut(part) else {
                return;
            };

            let start = start
                .max(after.map(|at| at.saturating_add(1)).unwrap_or(0))
                .min(before.unwrap_or(u64::MAX));

            if held.start == start {
                return;
            }

            held.start = start;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));

        // **Sliding the seam does not part them either.** It moves the later
        // part against the earlier one, which is how long the crossfade is; a
        // slide that takes the overlap to nothing leaves a take of two parts
        // that butt together, not two takes. Separate on the menu is what parts
        // them, in one direction, on purpose.
    }

    /// Cut a take in two at a point on the transport.
    pub(crate) fn cut_snippet(&self, snippet_id: SnippetId, at: u64) -> Option<SnippetId> {
        let tail_id = SnippetId::random();
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();
            let track_id = Self::track_of(&tracks, snippet_id)?;
            let track = tracks.get_mut(&track_id)?;
            let snippet = track.snippets.get_mut(&snippet_id)?;

            // A take still being written has no end yet to cut before.
            if snippet.recording {
                return None;
            }

            // Half-open, so `at == snippet.at` is not a cut: it would leave the
            // head empty. `covers` is the same rule playback reads by.
            if !snippet.covers(at) || at == snippet.at {
                return None;
            }

            let head = at - snippet.at;

            // Both halves name the same recording at different offsets: a cut is
            // two rows where there was one, and the audio is untouched.
            let tail = Snippet {
                id: tail_id,
                at,
                // The half cut off keeps the stack position it came from: a cut
                // divides a take, it does not restack the lane.
                ord: snippet.ord,
                recording: false,
                // Both halves of a cut are the take that was cut, silenced or
                // not.
                muted: snippet.muted,
                // What is after the cut, which the head gives up in the same
                // pass; see `Snippet::split_parts`.
                parts: snippet.split_parts(head),
            };

            track.snippets.insert(tail_id, tail);
        }

        // The head is an ordinary edit and is attributed; the tail is a creation
        // and is not. One step, not two: a cut is one press, so undoing it puts
        // the shortened half back and takes the new one away.
        if let Some(step) = step {
            self.remember(Undo::Batch(vec![
                step,
                Undo::DropSnippet {
                    snippet_id: tail_id,
                },
            ]));
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
        self.notify_created(ClientEvent::SnippetUpdated(tail_id));
        Some(tail_id)
    }

    /// Remove a take.
    pub(crate) fn remove_snippet(&self, snippet_id: SnippetId) {
        let (track_id, removed) = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            // Not to be removed out from under the writer; stopping the transport
            // is how a take ends.
            match track.snippets.get(&snippet_id) {
                Some(snippet) if snippet.recording => return,
                Some(_) => {}
                None => return,
            }

            let Some(removed) = track.snippets.remove(&snippet_id) else {
                return;
            };

            (track_id, removed)
        };

        // The step that matters most: a recording nothing names is deleted, so
        // this is what stands between a misaimed press and the only copy of a
        // performance; see `Undo`.
        self.remember(Undo::RestoreSnippet {
            track_id,
            snippet: Box::new(removed),
        });

        self.notify(ClientEvent::SnippetRemoved(track_id, snippet_id));
    }

    /// Append what a take being written has added to its waveform.
    pub(crate) fn extend_peaks(
        &self,
        snippet_id: SnippetId,
        bucket: u32,
        channels: u8,
        min: &[f32],
        max: &[f32],
    ) {
        if min.is_empty() {
            return;
        }

        let mut live = self.inner.live_peaks.lock();

        let peaks = live
            .entry(snippet_id)
            .or_insert_with(|| crate::tracks::file::Peaks::new(bucket, channels));

        // A take long enough to be decimated restates the whole of itself, since
        // every column now stands for half of what it did; see
        // `file::LIVE_MAX_BUCKETS`. No append can say that.
        if peaks.bucket != bucket || peaks.channels != channels {
            *peaks = crate::tracks::file::Peaks::new(bucket, channels);
        }

        // Only the finest level: a coarse bucket is not final until every fine one
        // under it has closed, so the rest are folded on demand. See
        // `Peaks::fold_from`.
        if let Some(level) = peaks.levels.first_mut() {
            level.min.extend_from_slice(min);
            level.max.extend_from_slice(max);
        }
    }

    /// A stretch of the waveform of a take that is still being written, at
    /// whatever resolution the asker can use.
    pub(crate) fn live_peaks(
        &self,
        snippet_id: SnippetId,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<(u32, u8, Vec<f32>, Vec<f32>)> {
        let live = self.inner.live_peaks.lock();
        let peaks = live.get(&snippet_id)?;

        // Which level would be answered if the pyramid were built. It is not for a
        // take being written, so the choice is made against what the finest level
        // folds into.
        let level = crate::tracks::file::level_for(peaks.bucket, want);
        let (min, max) = peaks.fold_from(level, from, to);

        Some((peaks.bucket_at(level), peaks.channels, min, max))
    }

    /// Forget a take's live waveform, which the file beside it now holds.
    #[inline]
    pub(crate) fn forget_live_peaks(&self, snippet_id: SnippetId) {
        self.inner.live_peaks.lock().remove(&snippet_id);
    }

    /// Where a take sits in the recording it names, and whether it is still
    /// being written.
    /// **Where one recording's audio is, without asking any take about it.**
    ///
    /// A part *is* a recording and a stretch of it, and the lane knows both --
    /// so a waveform can be read off the disk without the desk having
    /// materialised the part the lane is asking about. Which matters because a
    /// join and the peaks asks that follow it are separate requests, handled a
    /// task each in no order anyone promised: the ask for the newest part can
    /// reach a desk that has not applied the join, and a part that is not there
    /// answered empty and drew flat.
    ///
    /// Only the disk. A take being written is the one case that genuinely needs
    /// the take, and one cannot be joined, so it never takes this path.
    pub(crate) fn recording_placement(
        &self,
        recording_id: RecordingId,
        offset: u64,
        len: u64,
    ) -> Option<Placement> {
        let recordings = self.inner.recordings.lock();
        let recording = recordings.get(&recording_id)?;

        Some(Placement {
            file: recording.file.clone(),
            format: recording.format,
            offset,
            len,
            recording: false,
        })
    }

    pub(crate) fn snippet_placement(
        &self,
        snippet_id: SnippetId,
        part: usize,
    ) -> Option<Placement> {
        let (recording_id, offset, len, writing) = {
            let tracks = self.inner.tracks.lock();
            let snippet = tracks.values().find_map(|t| t.snippets.get(&snippet_id))?;

            // **The part asked about, and not the take.** Each part plays a
            // recording of its own, so a waveform is a question about one of
            // them: asking about the take could only ever answer for the first.
            let held = snippet.parts.get(part)?;

            (held.recording_id, held.offset, held.len, snippet.recording)
        };

        // The file is the recording's, asked after the lock above is dropped.
        let (file, format) = {
            let recordings = self.inner.recordings.lock();
            let recording = recordings.get(&recording_id)?;
            (recording.file.clone(), recording.format)
        };

        Some(Placement {
            file,
            format,
            offset,
            len,
            recording: writing,
        })
    }

    /// Everything an export needs about one take: what to call it, and which
    /// stretch of which recording it is.
    pub(crate) fn snippet_export(
        &self,
        snippet_id: SnippetId,
    ) -> Option<(String, String, u64, u64, u32, u8, api::SampleFormat)> {
        let (track_id, index, recording_id, offset, len) = {
            let tracks = self.inner.tracks.lock();

            let (track, snippet) = tracks
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| (t, s)))?;

            if snippet.recording {
                return None;
            }

            // Counted in the order the takes sit rather than by identifier, which
            // is what the map is keyed by.
            let mut ordered = track.snippets.values().collect::<Vec<_>>();
            ordered.sort_by_key(|s| (s.at, s.id));

            let index = ordered
                .iter()
                .position(|s| s.id == snippet_id)
                .unwrap_or_default();

            (
                track.id,
                index,
                snippet.recording_id(),
                snippet.offset(),
                snippet.len(),
            )
        };

        // Both asked after the lock above is dropped; see [`Self::track_name`].
        let name = self.track_name(track_id)?;

        let (file, rate, channels, format) = {
            let recordings = self.inner.recordings.lock();
            let recording = recordings.get(&recording_id)?;

            (
                recording.file.clone(),
                recording.rate,
                recording.channels,
                recording.format,
            )
        };

        Some((
            format!("{name} {}", index + 1),
            file,
            offset,
            len,
            rate,
            channels,
            format,
        ))
    }

    /// Move a take up or down its lane's stack.
    pub(crate) fn reorder_snippet(&self, snippet_id: SnippetId, delta: i32) {
        let step = self.placed(snippet_id);

        let (track_id, restacked) = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks
                .values_mut()
                .find(|t| t.snippets.contains_key(&snippet_id))
            else {
                return;
            };

            // The order the lane draws and playback walks. Ties broken by where
            // the takes sit, so an unrestacked lane reads the way it looks.
            let mut order: Vec<SnippetId> = track.snippets.values().map(|s| s.id).collect();
            order.sort_by_key(|id| {
                track
                    .snippets
                    .get(id)
                    .map(|s| (s.ord, s.at, s.id))
                    .unwrap_or_default()
            });

            let Some(from) = order.iter().position(|id| *id == snippet_id) else {
                return;
            };

            let to = (from as i64 + i64::from(delta)).clamp(0, order.len() as i64 - 1) as usize;

            if to == from {
                return;
            }

            let moved = order.remove(from);
            order.insert(to, moved);

            // Which of them actually ended up somewhere else. Renumbering from
            // zero moves every take above a gap, so this is read off the write
            // rather than off the two positions.
            let mut restacked = Vec::with_capacity(order.len());

            for (ord, id) in order.into_iter().enumerate() {
                if let Some(snippet) = track.snippets.get_mut(&id) {
                    let ord = ord as u32;

                    if snippet.ord != ord {
                        snippet.ord = ord;
                        restacked.push(id);
                    }
                }
            }

            (track.id, restacked)
        };

        // The whole lane's stacking, since restacking one take renumbers all of
        // them.
        if let Some(step) = step {
            let mut steps = vec![step];

            steps.extend(
                self.inner
                    .tracks
                    .lock()
                    .get(&track_id)
                    .into_iter()
                    .flat_map(|t| t.snippets.values())
                    .filter(|s| s.id != snippet_id)
                    .map(|s| Undo::PlaceSnippet {
                        track_id,
                        snippet_id: s.id,
                        at: s.at,
                        ord: s.ord,
                        parts: s.parts.clone(),
                        muted: s.muted,
                    }),
            );

            self.remember(Undo::Batch(steps));
        }

        // Every take that moved, one event each, and not the lane:
        // `TrackUpdatedEvent` carries no takes, its drain writes the lane's row
        // rather than one `ord`, and `restate_arrangement` answers only to a
        // take's own event. Only the ones that moved.
        for snippet_id in restacked {
            self.notify(ClientEvent::SnippetUpdated(snippet_id));
        }
    }

    /// Whether any file under the tracks directory is still named by a take.
    pub(crate) fn snippet_files(&self) -> std::collections::HashSet<String> {
        // Read first and the lock let go, so the two are never held at once.
        let mut named: std::collections::HashSet<RecordingId> = {
            let tracks = self.inner.tracks.lock();

            tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .map(|s| s.recording_id())
                .collect()
        };

        // And whatever the history can still bring back: a reaper looking only at
        // the lanes would delete the audio between a removal and its undo. Both
        // directions, since an undone take can be redone.
        self.inner.undo.lock().recordings(&mut named);

        self.inner
            .recordings
            .lock()
            .values()
            .filter(|r| named.contains(&r.id))
            .map(|r| r.file.clone())
            .collect()
    }

    /// Every recording no take names any more, with the file each one is.
    pub(crate) fn orphaned_recordings(&self) -> Vec<(RecordingId, String)> {
        let mut named: std::collections::HashSet<RecordingId> = {
            let tracks = self.inner.tracks.lock();

            tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .map(|s| s.recording_id())
                .collect()
        };

        // And whatever the history can still bring back: a reaper looking only at
        // the lanes would delete the audio between a removal and its undo. Both
        // directions, since an undone take can be redone.
        self.inner.undo.lock().recordings(&mut named);

        self.inner
            .recordings
            .lock()
            .values()
            .filter(|r| !named.contains(&r.id) && !r.file.is_empty())
            .map(|r| (r.id, r.file.clone()))
            .collect()
    }

    /// Forget a recording, once nothing names it and its file has gone.
    pub(crate) fn remove_recording(&self, recording_id: RecordingId) {
        if self.inner.recordings.lock().remove(&recording_id).is_none() {
            return;
        }

        self.notify(ClientEvent::RecordingRemoved(recording_id));
    }

    /// What a recording is: its file, and what that file holds.
    pub(crate) fn recording(&self, recording_id: RecordingId) -> Option<Recording> {
        self.inner.recordings.lock().get(&recording_id).cloned()
    }

    /// Every recording, for a bulk re-sync and for persistence.
    pub(crate) fn recordings(&self) -> &Mutex<HashMap<RecordingId, Recording>> {
        &self.inner.recordings
    }

    /// The tracks settings, as stored.
    pub(crate) fn tracks_config(&self) -> api::TracksConfig {
        self.inner
            .config
            .lock()
            .get(&api::TracksConfig::KEY)
            .and_then(api::TracksConfig::decode)
            .unwrap_or_default()
    }

    /// Play, stop, record or seek.
    pub(crate) fn set_transport(&self, command: api::TransportCommand) {
        // One command at a time: every arm reads the transport, decides what the
        // press means against it and writes back, and two browsers pressing at
        // once interleave those. The flag word is a read-modify-write and is sound
        // without this; what is serialized is the decision. Control plane only —
        // the audio thread's `poll` is a pure reader.
        let _commanding = self.inner.commanding.lock();

        let transport = &self.inner.transport;
        let before = transport.load();

        match command {
            api::TransportCommand::Play => {
                // Where this pass began, so stopping can come back to it. Only on
                // the edge into rolling: play while already rolling is not a new
                // pass.
                if !before.playing {
                    transport.mark(before.position);
                }

                // Rolling records when the transport is armed, which is what makes
                // arming a mode.
                transport.set_running(true, before.armed);
            }
            api::TransportCommand::Stop => {
                // The arm is left alone: stopping ends the take, it does not
                // un-decide that the next pass is one.
                transport.set_running(false, false);

                // Return to start on stop, which makes rehearsing a passage one
                // press rather than two. A setting, since stopping to *find* a
                // moment wants the other reading; see
                // `api::TracksConfig::return_on_stop`. After the stop, so the take
                // is ended by the stop and not by the seek.
                if before.playing && self.tracks_config().return_on_stop {
                    transport.seek(transport.load().mark);
                }
            }
            api::TransportCommand::Record => {
                let armed = !before.armed;
                transport.set_armed(armed);

                // Armed while rolling is a punch-in; disarmed while rolling is a
                // punch-out. Neither moves the playhead.
                if before.playing {
                    transport.set_running(true, armed);
                }
            }
            api::TransportCommand::Seek { position } => {
                // A seek ends any take in progress: the frames either side are not
                // contiguous and one file cannot hold both. Dropping out of record
                // rather than refusing a gesture nothing on screen explains.
                if before.recording {
                    transport.set_running(before.playing, false);
                }

                transport.seek(position);

                // Moving the playhead chooses where the pass begins, so it is also
                // what stopping comes back to. Unconditional rather than only
                // while stopped: a seek during a pass is aiming the pass.
                transport.mark(position);
            }
        }

        let after = transport.load();

        if before != after {
            self.notify(ClientEvent::TransportChanged);
        }
    }

    /// Every strip the desktop is being offered, in the order the surface draws
    /// them, with what its fader is doing.
    pub(crate) fn desktop_controls(&self) -> Vec<DesktopControl> {
        let mut out = Vec::new();

        // Sorted within each kind and concatenated, never sorted whole: the three
        // number their `order` from zero independently. Ports, then buses, then
        // DCAs, as the surface is read. The identifier breaks a tie, or two strips
        // sharing an order would swap places between reads.
        fn group(out: &mut [DesktopControl]) {
            out.sort_by_key(|c| (c.order, c.target));
        }

        for port in self.inner.ports.lock().values().filter(|p| p.desktop) {
            out.push(DesktopControl {
                target: DesktopTarget::Port { id: port.id },
                order: port.order,
                name: port.name.clone(),
                state: port.state,
            });
        }

        let ports = out.len();
        group(&mut out[..]);

        for bus in self.inner.buses.lock().values().filter(|b| b.desktop) {
            out.push(DesktopControl {
                target: DesktopTarget::Bus { id: bus.id },
                order: bus.order,
                name: bus.name.clone(),
                state: bus.state,
            });
        }

        let buses = out.len();
        group(&mut out[ports..]);

        for dca in self.inner.dcas.lock().values().filter(|d| d.desktop) {
            out.push(DesktopControl {
                target: DesktopTarget::Dca { id: dca.id },
                order: dca.order,
                name: dca.name.clone(),
                state: dca.state,
            });
        }

        group(&mut out[buses..]);
        out
    }

    /// Exempt a strip from an in-place solo, or stop exempting it.
    pub(crate) fn set_solo_safe(&self, target: ControlTarget, solo_safe: bool) {
        /// Write the switch and the mirror it is read through, answering
        /// whether anything actually moved: restating a strip's existing
        /// setting must broadcast nothing and write nothing.
        fn apply(state: &mut State, control: &AtomicState, solo_safe: bool) -> bool {
            if state.solo_safe == solo_safe {
                return false;
            }

            state.solo_safe = solo_safe;
            control.store(*state);
            true
        }

        {
            let mut ports = self.inner.ports.lock();
            let mut buses = self.inner.buses.lock();
            let mut dcas = self.inner.dcas.lock();

            let changed = match target {
                ControlTarget::Port { id } => ports
                    .get_mut(&id)
                    .is_some_and(|p| apply(&mut p.state, &p.control, solo_safe)),
                ControlTarget::BusInput { bus: id, port } => buses
                    .get_mut(&id)
                    .and_then(|b| b.inputs.get_mut(&port))
                    .is_some_and(|i| apply(&mut i.state, &i.control, solo_safe)),
                ControlTarget::Bus { id } => buses
                    .get_mut(&id)
                    .is_some_and(|b| apply(&mut b.state, &b.control, solo_safe)),
                ControlTarget::Dca { id } => dcas
                    .get_mut(&id)
                    .is_some_and(|d| apply(&mut d.state, &d.control, solo_safe)),
            };

            if !changed {
                return;
            }
        }

        self.notify(match target {
            ControlTarget::Port { id } => ClientEvent::PortUpdated(id),
            ControlTarget::BusInput { bus, port } => ClientEvent::BusInputUpdated(bus, port),
            ControlTarget::Bus { id } => ClientEvent::BusUpdated(id),
            ControlTarget::Dca { id } => ClientEvent::DcaUpdated(id),
        });
    }

    /// Edit one source feeding a bus, creating it if this is the first thing
    /// said about it.
    pub(crate) fn update_bus_input(
        &self,
        bus_id: BusId,
        port: PortId,
        f: impl FnOnce(&mut BusInput),
    ) {
        let mut buses = self.buses().lock();

        let Some(entry) = buses.get_mut(&bus_id) else {
            return;
        };

        let data = match entry.inputs.entry(port) {
            Entry::Vacant(e) => e.insert(BusInput::default()),
            Entry::Occupied(e) => e.into_mut(),
        };

        f(data);
        // Keep the lock-free mirror consistent. This path also toggles `enabled`
        // (a routing change), so unlike `update_state` the audio backend still
        // needs the event: a full notify.
        data.control.store(data.state);

        self.notify(ClientEvent::BusInputUpdated(bus_id, port));
    }

    /// Set where a bus input's meter (and analyzer) taps its signal.
    pub(crate) fn set_bus_input_meter_insertion(
        &self,
        bus_id: BusId,
        port: PortId,
        meter: Insertion,
    ) {
        self.update_bus_input(bus_id, port, |l| l.meter_insertion = meter);
    }

    /// Set where a bus input reads the source signal, relative to the source
    /// fader.
    pub(crate) fn set_bus_input_insertion(
        &self,
        bus_id: BusId,
        port: PortId,
        insertion: Insertion,
    ) {
        self.update_bus_input(bus_id, port, |l| l.insertion = insertion);
    }

    /// Set which source channels feed which channels of the bus.
    pub(crate) fn set_bus_input_channels(&self, bus_id: BusId, port: PortId, channels: ChannelMap) {
        if !self.signals_agree(self.port_signal(port), self.bus_signal(bus_id)) {
            return;
        }

        // The map runs from the source port's channels to the bus's, which is
        // exactly the grid the input routing matrix presents.
        let from = self
            .inner
            .ports
            .lock()
            .get(&port)
            .map_or(1, |p| p.kind.channels());

        let to = self
            .inner
            .buses
            .lock()
            .get(&bus_id)
            .map_or(1, |b| b.kind.channels());

        self.update_bus_input(bus_id, port, |l| {
            l.channels = channels;
            // An unset map always routes something, so resolve it first.
            l.enabled = !channels.resolve(from, to).is_empty(from, to);
        });
    }

    /// Set which bus channels feed which channels of a destination port.
    pub(crate) fn set_bus_output_channels(
        &self,
        bus_id: BusId,
        port: PortId,
        channels: ChannelMap,
    ) {
        if !self.signals_agree(self.bus_signal(bus_id), self.port_signal(port)) {
            return;
        }

        {
            let mut buses = self.inner.buses.lock();

            let Some(bus) = buses.get_mut(&bus_id) else {
                return;
            };

            bus.outputs.insert(port, BusOutput { channels });
        }

        self.notify(ClientEvent::BusOutputUpdated(bus_id, port));
    }

    /// Set which source channels feed which channels of an output port
    /// directly, with no bus in between.
    pub(crate) fn set_port_output_channels(
        &self,
        from_port: PortId,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        // And both have to carry the same thing: a pairing the mixer could never
        // act on is refused rather than stored. See `signals_agree`.
        if !self.signals_agree(self.port_signal(from_port), self.port_signal(to_port)) {
            return;
        }

        {
            let mut ports = self.inner.ports.lock();

            if ports.get(&to_port).map(|p| p.direction) != Some(Direction::Output) {
                return;
            }

            let Some(from) = ports
                .get_mut(&from_port)
                .filter(|p| p.direction == Direction::Input)
            else {
                return;
            };

            from.outputs.entry(to_port).or_default().channels = channels;
        }

        self.notify(ClientEvent::PortOutputUpdated(from_port, to_port));
    }

    /// Set where a direct out reads the source strip.
    pub(crate) fn set_port_output_insertion(
        &self,
        from_port: PortId,
        to_port: PortId,
        insertion: Insertion,
    ) {
        {
            let mut ports = self.inner.ports.lock();

            if ports.get(&to_port).map(|p| p.direction) != Some(Direction::Output) {
                return;
            }

            let Some(from) = ports
                .get_mut(&from_port)
                .filter(|p| p.direction == Direction::Input)
            else {
                return;
            };

            // A row made by choosing a point assigns nothing, which is what keeps
            // choosing one from wiring the route: a direct out has no enabled flag,
            // and `ChannelMap`'s default would deliver the moment it existed.
            let output = from.outputs.entry(to_port).or_insert(PortOutput {
                channels: ChannelMap::NONE,
                insertion,
            });

            if output.insertion == insertion {
                return;
            }

            output.insertion = insertion;
        }

        self.notify(ClientEvent::PortOutputUpdated(from_port, to_port));
    }

    /// Set where a bus's meter (and analyzer) taps its signal.
    pub(crate) fn set_bus_meter_insertion(&self, bus_id: BusId, meter: Insertion) {
        let mut buses = self.inner.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        if bus.meter_insertion == meter {
            return;
        }

        bus.meter_insertion = meter;
        drop(buses);
        self.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Whether the port or bus a chain would hang off actually exists.
    fn host_exists(&self, host: ChainHost) -> bool {
        match host {
            ChainHost::Port { id } => self.inner.ports.lock().contains_key(&id),
            ChainHost::Bus { id } => self.inner.buses.lock().contains_key(&id),
        }
    }

    /// Instantiate a plugin in one of the visible gaps of a host's chain.
    pub(crate) fn add_plugin(
        &self,
        host: ChainHost,
        kind: PluginKind,
        insertion: Insertion,
        position: u32,
    ) {
        if !self.host_exists(host) {
            return;
        }

        let plugin_id = PluginId::random();

        let renumbered = {
            let mut plugins = self.inner.plugins.lock();
            let chain = plugins.entry(host).or_default();

            // Inserted where the gap is rather than appended and moved: the chain
            // is one run holding both sides of the fader, so an append would put a
            // pre-fader effect after every post-fader one. `api::attach_plugin`
            // resolves the gap the same way the requesting client opened it.
            let plugin = Plugin::new(plugin_id, kind, insertion, 0);
            let order = api::attach_plugin(chain, plugin, insertion, position);

            (order as usize) + 1 < chain.len()
        };

        // The one new plugin is the whole of the change to whoever asked; see
        // `ClientEvent::PluginAdded` for why they hear about it at all.
        self.notify_created(ClientEvent::PluginAdded(host, plugin_id));

        // Anything after it has been renumbered, so the rest of the chain is
        // restated to everyone else. Whoever asked already opened the gap in
        // their own copy, which is why they may drop this.
        if renumbered {
            self.notify(ClientEvent::PluginsChanged(host));
        }
    }

    /// Remove a plugin, and with it everything stored for it.
    pub(crate) fn remove_plugin(&self, host: ChainHost, plugin_id: PluginId) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(chain) = plugins.get_mut(&host) else {
                return;
            };

            let Some(position) = chain.iter().position(|p| p.id == plugin_id) else {
                return;
            };

            chain.remove(position);
            api::renumber_chain(chain);
        }

        // The removal has to land before the chain is re-stated, or persistence
        // would write the row back out after deleting it.
        self.notify(ClientEvent::PluginRemoved(host, plugin_id));
        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Place a plugin in an exact visible gap: across the fader, across hosts,
    /// or copied into either.
    pub(crate) fn place_plugin(
        &self,
        from: ChainHost,
        plugin_id: PluginId,
        to: ChainHost,
        insertion: Insertion,
        position: u32,
        transfer: api::Transfer,
    ) {
        if !self.host_exists(to) {
            return;
        }

        let insertion = insertion.to_chain();

        match transfer {
            // Within one chain this is a reorder and nothing leaves anything.
            api::Transfer::Move if from == to => {
                let changed = {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(chain) = plugins.get_mut(&from) else {
                        return;
                    };

                    api::place_plugin(chain, plugin_id, insertion, position)
                };

                if changed {
                    self.notify(ClientEvent::PluginsChanged(from));
                }
            }
            api::Transfer::Move => {
                {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(source) = plugins.get_mut(&from) else {
                        return;
                    };

                    let Some(mut plugin) = api::detach_plugin(source, plugin_id) else {
                        return;
                    };

                    // The whole instance travels, settings and lock-free cells
                    // alike: it is the same plugin on a different strip. Except a
                    // key it can no longer have — a detector may not read the very
                    // port it now sits on — and a tap into that port, which would
                    // be a feedback path.
                    plugin.sidechain = keyable(to, plugin.sidechain);
                    plugin.taps.retain(|tap| tappable(to, *tap));

                    let destination = plugins.entry(to).or_default();
                    api::attach_plugin(destination, plugin, insertion, position);
                }

                // The source loses its row before either chain is restated, or
                // persistence writes it back out after the delete, as in
                // `remove_plugin`. The identifier is kept, being unique within a
                // host rather than across the store.
                self.notify(ClientEvent::PluginRemoved(from, plugin_id));
                self.notify(ClientEvent::PluginsChanged(from));
                self.notify(ClientEvent::PluginsChanged(to));
            }
            api::Transfer::Copy => {
                let copy_id = PluginId::random();

                let renumbered = {
                    let mut plugins = self.inner.plugins.lock();

                    let Some(original) = plugins
                        .get(&from)
                        .and_then(|chain| chain.iter().find(|p| p.id == plugin_id))
                    else {
                        return;
                    };

                    // Everything the original is, under a new name and with its own
                    // lock-free cells.
                    let mut copy = original.duplicate(copy_id);
                    copy.sidechain = keyable(to, copy.sidechain);
                    copy.taps.retain(|tap| tappable(to, *tap));

                    let destination = plugins.entry(to).or_default();
                    let order = api::attach_plugin(destination, copy, insertion, position);

                    (order as usize) + 1 < destination.len()
                };

                // Unattributed: the server names the copy. See
                // `ClientEvent::PluginAdded`.
                self.notify_created(ClientEvent::PluginAdded(to, copy_id));

                if renumbered {
                    self.notify(ClientEvent::PluginsChanged(to));
                }
            }
        }
    }

    /// Bypass or engage a plugin, leaving it in its chain either way.
    pub(crate) fn set_plugin_enabled(&self, host: ChainHost, plugin_id: PluginId, enabled: bool) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.enabled == enabled {
                return;
            }

            plugin.enabled = enabled;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Key a plugin's detector off another port, or off its own input again.
    pub(crate) fn set_plugin_sidechain(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        sidechain: Sidechain,
    ) {
        let sidechain = keyable(host, sidechain);

        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            // Only a plugin declaring a sidechain input has anywhere to put one;
            // storing it anyway leaves a wire nothing reads and nothing shows.
            if dsp::descriptor(plugin.kind).inputs.len() <= dsp::INPUT_SIDECHAIN {
                return;
            }

            if plugin.sidechain == sidechain {
                return;
            }

            plugin.sidechain = sidechain;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Choose which of a plugin's outputs carries on down the chain it sits in.
    pub(crate) fn set_plugin_output(&self, host: ChainHost, plugin_id: PluginId, output: u8) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if !dsp::descriptor(plugin.kind).has_output(output as usize) {
                return;
            }

            if plugin.output == output {
                return;
            }

            plugin.output = output;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Say whether the chain carries on with what one plugin produced.
    pub(crate) fn set_plugin_in_chain(&self, host: ChainHost, plugin_id: PluginId, in_chain: bool) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.in_chain == in_chain {
                return;
            }

            plugin.in_chain = in_chain;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Deliver one of a plugin's outputs to an output port, or stop delivering
    /// it.
    pub(crate) fn set_plugin_tap(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        output: u8,
        port: PortId,
        channels: ChannelMap,
    ) {
        let tap = PluginTap::new(output, port, channels);

        if !tap.is_routed() || !tappable(host, tap) {
            return;
        }

        // A destination is an output port; anything else could never carry a
        // sample.
        if self.inner.ports.lock().get(&port).map(|p| p.direction) != Some(Direction::Output) {
            return;
        }

        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if !dsp::descriptor(plugin.kind).has_output(output as usize) {
                return;
            }

            match plugin
                .taps
                .iter_mut()
                .find(|t| t.output == output && t.port == port)
            {
                Some(existing) => {
                    if existing.channels == channels {
                        return;
                    }

                    existing.channels = channels;
                }
                None => plugin.taps.push(tap),
            }
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Move a plugin between a host's pre-fader and post-fader chains.
    pub(crate) fn set_plugin_insertion(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        insertion: Insertion,
    ) {
        {
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if plugin.insertion == insertion {
                return;
            }

            plugin.insertion = insertion;
        }

        self.notify(ClientEvent::PluginsChanged(host));
    }

    /// Set one of a plugin's settings.
    pub(crate) fn set_plugin_setting(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        key: &str,
        value: &Value,
    ) {
        let (key, value) = {
            let Ok(key) = key.parse::<crate::plugins::ConfigKey>() else {
                return;
            };
            let mut plugins = self.inner.plugins.lock();

            let Some(plugin) = plugins
                .get_mut(&host)
                .and_then(|c| c.iter_mut().find(|p| p.id == plugin_id))
            else {
                return;
            };

            if !plugin.set_setting(&key, value) {
                return;
            }
            let value = plugin
                .settings
                .get(&key)
                .cloned()
                .expect("setting was inserted");
            (key, value)
        };

        self.notify(ClientEvent::PluginSettingChanged {
            host,
            plugin_id,
            key,
            value,
        });
    }

    /// Set one normalized requirement for a rendered analyzer.
    pub(crate) fn set_analyzer_setting(
        &self,
        client_id: usize,
        view_id: u32,
        target: Option<SampleTarget>,
        insertion: Insertion,
        key: &str,
        value: &Value,
    ) {
        let Ok(key) = key.parse::<ConfigKey>() else {
            return;
        };
        let Some(value) = crate::spectrum::normalize_setting(&key, value) else {
            return;
        };

        {
            let mut views = self.inner.analyzer_views.lock();
            let view = views.entry((client_id, view_id)).or_default();

            if view.target == target
                && view.insertion == insertion
                && view.settings.get(&key) == Some(&value)
            {
                return;
            }

            view.target = target;
            view.insertion = insertion;
            view.settings.insert(key, value.clone());
        }

        self.notify(ClientEvent::AnalyzerSettingChanged {
            client_id,
            view_id,
            target,
            insertion,
            key,
            value,
        });
    }

    /// Stop considering one rendered analyzer's requirements.
    pub(crate) fn remove_analyzer_view(&self, client_id: usize, view_id: u32) {
        if self
            .inner
            .analyzer_views
            .lock()
            .remove(&(client_id, view_id))
            .is_none()
        {
            return;
        }

        self.notify(ClientEvent::AnalyzerViewRemoved { client_id, view_id });
    }

    /// Say which plugin one rendered view is reading the outputs of.
    pub(crate) fn set_plugin_out_view(
        &self,
        client_id: usize,
        view_id: u32,
        host: ChainHost,
        plugin_id: PluginId,
    ) {
        {
            let mut views = self.inner.plugin_out_views.lock();

            if views.insert((client_id, view_id), (host, plugin_id)) == Some((host, plugin_id)) {
                return;
            }
        }

        self.notify(ClientEvent::PluginOutViewChanged {
            client_id,
            view_id,
            host,
            plugin_id,
        });
    }

    /// Stop rendering outputs for one view's sake.
    pub(crate) fn remove_plugin_out_view(&self, client_id: usize, view_id: u32) {
        if self
            .inner
            .plugin_out_views
            .lock()
            .remove(&(client_id, view_id))
            .is_none()
        {
            return;
        }

        self.notify(ClientEvent::PluginOutViewRemoved { client_id, view_id });
    }

    /// Add a persistent link between a livemix port and an external port.
    pub(crate) fn add_graph_link(&self, port: PortId, channel: u32, rule: Rule) {
        let direction = {
            let ports = self.inner.ports.lock();

            let Some(p) = ports.get(&port) else {
                return;
            };

            // A link can only attach to a channel the port actually has, so a
            // stale request (e.g. the port was narrowed to mono meanwhile) is
            // dropped rather than left dangling.
            if channel as usize >= p.kind.channels() {
                return;
            }

            p.direction
        };

        let id = GraphLinkId::random();

        self.inner.graph_links.lock().insert(
            id,
            GraphLink {
                port,
                channel,
                direction,
                rule,
                enabled: true,
            },
        );

        // Reported to whoever asked as well; see `notify_created`. Livemix names
        // the link.
        self.notify_created(ClientEvent::GraphLinkUpdated(port, id));
    }

    /// Remove a persistent graph link.
    pub(crate) fn remove_graph_link(&self, id: GraphLinkId) {
        // The port is carried out with it: a link is a keyed row on one.
        let Some(gl) = self.inner.graph_links.lock().remove(&id) else {
            return;
        };

        self.notify(ClientEvent::GraphLinkRemoved(gl.port, id));
    }

    /// Change what a persistent graph link is looking for.
    pub(crate) fn set_graph_link_rule(&self, id: GraphLinkId, rule: Rule) {
        let moved = {
            let mut graph_links = self.inner.graph_links.lock();

            if let Some(gl) = graph_links.get_mut(&id) {
                let changed = gl.rule != rule;
                gl.rule = rule;
                changed.then_some(gl.port)
            } else {
                None
            }
        };

        if let Some(port) = moved {
            self.notify(ClientEvent::GraphLinkUpdated(port, id));
        }
    }

    /// Take down every link one rule made and ask for them again.
    pub(crate) fn reapply_graph_link(&self, id: GraphLinkId) {
        if !self.inner.graph_links.lock().contains_key(&id) {
            return;
        }

        self.notify_created(ClientEvent::GraphLinkReapplied(id));
    }

    /// Enable or disable a persistent graph link.
    pub(crate) fn set_graph_link_enabled(&self, id: GraphLinkId, enabled: bool) {
        let moved = {
            let mut graph_links = self.inner.graph_links.lock();

            if let Some(gl) = graph_links.get_mut(&id) {
                let changed = gl.enabled != enabled;
                gl.enabled = enabled;
                changed.then_some(gl.port)
            } else {
                None
            }
        };

        if let Some(port) = moved {
            self.notify(ClientEvent::GraphLinkUpdated(port, id));
        }
    }

    /// Record a node seen in the graph.
    pub(crate) fn upsert_graph_node(&self, node: api::GraphNode) {
        {
            let mut graph_nodes = self.inner.graph_nodes.lock();

            if graph_nodes.get(&node.id) == Some(&node) {
                return;
            }

            graph_nodes.insert(node.id, node.clone());
        }

        self.notify(ClientEvent::GraphNodeUpdated(node));
    }

    /// Record that a node left the graph. Its ports are removed first.
    pub(crate) fn remove_graph_node(&self, id: GlobalId) {
        if self.inner.graph_nodes.lock().remove(&id).is_some() {
            self.notify(ClientEvent::GraphNodeRemoved(id));
        }
    }

    /// Record a port seen in the graph. Its node is announced first.
    pub(crate) fn upsert_graph_port(&self, port: api::GraphPort) {
        {
            let mut graph_ports = self.inner.graph_ports.lock();

            if graph_ports.get(&port.id) == Some(&port) {
                return;
            }

            graph_ports.insert(port.id, port.clone());
        }

        self.notify(ClientEvent::GraphPortUpdated(port));
    }

    /// Record that a port left the graph.
    pub(crate) fn remove_graph_port(&self, id: GlobalId) {
        if self.inner.graph_ports.lock().remove(&id).is_some() {
            self.notify(ClientEvent::GraphPortRemoved(id));
        }
    }

    /// Forget the whole of the graph, because there is no longer anything
    /// looking at it.
    pub(crate) fn clear_graph(&self) {
        let ports = std::mem::take(&mut *self.inner.graph_ports.lock());

        for id in ports.into_keys() {
            self.notify(ClientEvent::GraphPortRemoved(id));
        }

        let nodes = std::mem::take(&mut *self.inner.graph_nodes.lock());

        for id in nodes.into_keys() {
            self.notify(ClientEvent::GraphNodeRemoved(id));
        }

        // The wiring went with the connection that could see it. Republished whole
        // rather than diffed.
        self.set_foreign_links(Vec::new());
    }
}

pub(super) struct Inner {
    midi_learn: Mutex<Option<super::midi::Learning>>,
    midi_grips: Mutex<HashMap<api::MidiBindingId, api::Grip>>,
    peers: Mutex<HashMap<api::PeerId, api::PeerState>>,
    timings: Mutex<Timings>,
    device_health: Mutex<Vec<api::DeviceHealth>>,
    timings_history: Mutex<TimingsHistory>,
    graph_rate: AtomicU32,
    graph_quantum: AtomicU32,
    graph_config: Mutex<GraphConfig>,
    device_periods: Mutex<api::DevicePeriods>,
    graph_clock: Mutex<GraphClock>,
    config: Mutex<BTreeMap<ConfigKey, Value>>,
    sessions: Mutex<BTreeMap<SessionId, Session>>,
    session_config: Mutex<BTreeMap<SessionId, BTreeMap<ConfigKey, Value>>>,
    ports: Mutex<HashMap<PortId, Port>>,
    buses: Mutex<HashMap<BusId, Bus>>,
    dcas: Mutex<HashMap<DcaId, Dca>>,
    solo_config: Mutex<api::SoloConfig>,
    graph_links: Mutex<HashMap<GraphLinkId, GraphLink>>,
    graph_nodes: Mutex<BTreeMap<GlobalId, api::GraphNode>>,
    graph_ports: Mutex<BTreeMap<GlobalId, api::GraphPort>>,
    foreign_links: Mutex<Vec<api::ForeignLink>>,
    shared_devices: Mutex<Vec<api::SharedDevice>>,
    fast: Mutex<HashSet<api::PeerId>>,
    faults: Mutex<HashMap<api::PeerId, api::PeerFaults>>,
    driving: Mutex<HashMap<api::ControllerId, api::MachineId>>,
    heard: broadcast::Sender<(api::ControllerId, Arc<[u8]>)>,
    telling: broadcast::Sender<(api::ControllerId, Arc<[u8]>)>,
    told: Mutex<Vec<(api::ControllerId, Vec<u8>)>>,
    monitor: Mutex<super::Monitor>,
    plugins: Mutex<HashMap<ChainHost, Vec<Plugin>>>,
    analyzer_views: Mutex<HashMap<(usize, u32), AnalyzerView>>,
    /// **The last configuration write applied for one client and one key.**
    ///
    /// A connection's requests are handled a task each and in no order anyone
    /// promised, so two writes to one key can be applied the wrong way round and
    /// leave the desk holding a value the browser has already moved past. A
    /// client numbers its own writes per key; anything arriving behind what is
    /// held here is one the client has already replaced.
    ///
    /// **Per client**, because two browsers writing one key are not racing --
    /// they are genuinely concurrent, and last arrival is the right answer
    /// there. One counter across all of them would let a busy client silence a
    /// quiet one. Pruned with the client, as the analyzer views above are.
    config_seq: Mutex<HashMap<(usize, api::ConfigScope, ConfigKey), u64>>,
    plugin_out_views: Mutex<HashMap<(usize, u32), (ChainHost, PluginId)>>,
    tracks: Mutex<HashMap<TrackId, Track>>,
    undo: Mutex<History>,
    recordings: Mutex<HashMap<RecordingId, Recording>>,
    transport: Arc<Transport>,
    exchange: Arc<crate::tracks::Exchange>,
    live_peaks: Mutex<HashMap<SnippetId, crate::tracks::file::Peaks>>,
    /// Serializes transport decisions; see `command`.
    commanding: Mutex<()>,
    tracks_directory: Mutex<std::path::PathBuf>,
    storage: Mutex<Arc<dyn crate::Storage>>,
    clients: Mutex<Slab<Weak<client::Inner>>>,
}

impl Inner {
    /// Every client that is still alive, upgraded, **with the lock released**.
    #[inline]
    fn live_clients(&self) -> Vec<Arc<client::Inner>> {
        let clients = self.clients.lock();
        clients.iter().filter_map(|(_, c)| c.upgrade()).collect()
    }

    /// Remove a client by id.
    #[inline]
    pub(super) fn remove_client(&self, index: usize) {
        self.clients.lock().remove(index);

        // What it had numbered goes with it: the counters are that client's own,
        // and an index the allocator hands out again would otherwise inherit
        // them and have its first writes read as stale.
        self.config_seq
            .lock()
            .retain(|(client, _, _), _| *client != index);

        let removed = {
            let mut views = self.analyzer_views.lock();
            let ids = views
                .keys()
                .filter_map(|&(client_id, view_id)| (client_id == index).then_some(view_id))
                .collect::<Vec<_>>();

            for view_id in &ids {
                views.remove(&(index, *view_id));
            }

            ids
        };

        // A client that has gone asked for none of this, so it is unattributed.
        for view_id in removed {
            self.notify(
                ChannelId::NONE,
                ClientEvent::AnalyzerViewRemoved {
                    client_id: index,
                    view_id,
                },
            );
        }

        // Its plugin-output views go the same way, or the audio thread renders
        // outputs for a meter nobody draws.
        let removed = {
            let mut views = self.plugin_out_views.lock();
            let ids = views
                .keys()
                .filter_map(|&(client_id, view_id)| (client_id == index).then_some(view_id))
                .collect::<Vec<_>>();

            for view_id in &ids {
                views.remove(&(index, *view_id));
            }

            ids
        };

        for view_id in removed {
            self.notify(
                ChannelId::NONE,
                ClientEvent::PluginOutViewRemoved {
                    client_id: index,
                    view_id,
                },
            );
        }
    }

    pub(super) fn notify(&self, origin: ChannelId, event: ClientEvent) {
        for inner in self.live_clients() {
            inner.send(origin, event.clone());
        }
    }

    /// Mark control state (gain/mute/solo) dirty on observer clients (web
    /// frontends and persistence), skipping the audio backend.
    pub(super) fn mark_observers_state_dirty(&self, origin: ChannelId) {
        for inner in self.live_clients() {
            if inner.is_audio_backend() {
                continue;
            }

            inner.mark_state_dirty(origin);
        }
    }
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    ports: MutexGuard<'a, HashMap<PortId, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub(crate) fn get(&self, port_id: PortId) -> Option<&Port> {
        self.ports.get(&port_id)
    }
}

/// Shared collection of buses.
pub struct SharedBuses<'a> {
    buses: MutexGuard<'a, HashMap<BusId, Bus>>,
}

impl SharedBuses<'_> {
    /// Get a reference to a bus.
    #[inline]
    pub(crate) fn get(&self, bus_id: &BusId) -> Option<&Bus> {
        self.buses.get(bus_id)
    }

    /// Iterate over buses.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &Bus> {
        self.buses.values()
    }
}

/// One source feeding a bus.
#[derive(Debug, Clone)]
pub struct BusInput {
    pub(crate) enabled: bool,
    pub(crate) state: State,
    pub(crate) balance: f32,
    pub(crate) analyze: bool,
    pub(crate) meter_insertion: Insertion,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl BusInput {
    /// Construct a bus input from its enabled flag and state, seeding the
    /// lock-free control mirror.
    #[inline]
    pub(crate) fn new(
        enabled: bool,
        state: State,
        balance: f32,
        analyze: bool,
        meter_insertion: Insertion,
        insertion: Insertion,
        channels: ChannelMap,
    ) -> Self {
        Self {
            enabled,
            analyze,
            meter_insertion,
            insertion,
            channels,
            control: AtomicState::shared(state),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
            state,
            balance,
        }
    }
}

impl Default for BusInput {
    #[inline]
    fn default() -> Self {
        Self::new(
            false,
            State::default(),
            0.0,
            false,
            Insertion::PostFaderEffects,
            // A route takes the source as it finally leaves the strip, past the
            // fader and everything shaping it; anything earlier is a pre-fader
            // send.
            Insertion::PostFaderEffects,
            ChannelMap::AUTO,
        )
    }
}

/// One strip as the desktop is offered it: a name, a fader and the two switches
/// beside it.
#[derive(Debug, Clone)]
pub struct DesktopControl {
    pub(crate) target: DesktopTarget,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) state: State,
}

/// One destination the bus mix is delivered to.
#[derive(Debug, Clone, Default)]
pub struct BusOutput {
    pub(crate) channels: ChannelMap,
}

/// One output port an input is delivered to directly, with no bus in between.
#[derive(Debug, Clone, Copy, Default)]
pub struct PortOutput {
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
}

/// One saved way of looking at the mixer.
#[derive(Debug, Clone)]
pub struct Session {
    pub(crate) name: String,
    pub(crate) style: Style,
}

impl Session {
    /// Store one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            // A session is a view rather than a place in the graph.
            _ => false,
        }
    }

    /// This session's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            _ => return None,
        };

        Some(Value::from(value))
    }
}

/// A bus: a mix of the sources routed into it, delivered to the ports routed out
/// of it.
pub struct Bus {
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) kind: Kind,
    pub(crate) signal: Signal,
    pub(crate) state: State,
    pub(crate) balance: f32,
    pub(crate) meter_insertion: Insertion,
    pub(crate) analyze: bool,
    pub(crate) desktop: bool,
    pub(crate) midi: MidiMeter,
    pub(crate) inputs: HashMap<PortId, BusInput>,
    pub(crate) outputs: HashMap<PortId, BusOutput>,
    pub(crate) record: bool,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl Bus {
    #[inline]
    fn new(id: BusId, order: u32, name: String, kind: Kind, signal: Signal) -> Self {
        Self::from_state(
            id,
            order,
            name,
            kind,
            signal,
            Style::default(),
            State::default(),
            0.0,
            Insertion::PostFaderEffects,
            false,
        )
    }

    #[inline]
    /// Store one configuration value, reporting whether it changed anything.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            ConfigField::Midi => set_midi(&mut self.midi, value),
            // A bus is a mix rather than a place in the graph, so it has no
            // channel.
            _ => false,
        }
    }

    /// This bus's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::Midi => return Some(Value::from(self.midi.to_stored())),
            _ => return None,
        };

        Some(Value::from(value))
    }

    // Every argument is a column of the row this is built from.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_state(
        id: BusId,
        order: u32,
        name: String,
        kind: Kind,
        signal: Signal,
        style: Style,
        state: State,
        balance: f32,
        meter_insertion: Insertion,
        analyze: bool,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            kind,
            signal,
            state,
            balance,
            meter_insertion,
            analyze,
            // Keyed rather than columned; see `Port::from_state`.
            desktop: false,
            midi: MidiMeter::Auto,
            // Derived from the lanes tapping this strip; see `Bus::record`.
            record: false,
            inputs: HashMap::new(),
            outputs: HashMap::new(),
            control: AtomicState::shared(state),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
        }
    }
}

/// A DCA: a fader that carries no signal, only the strips assigned to it.
pub struct Dca {
    pub(crate) id: DcaId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) state: State,
    pub(crate) desktop: bool,
    pub(crate) targets: BTreeSet<DcaTarget>,
    pub(crate) control: Arc<AtomicState>,
}

impl Dca {
    #[inline]
    fn new(id: DcaId, order: u32, name: String) -> Self {
        Self::from_state(
            id,
            order,
            name,
            Style::default(),
            State::default(),
            BTreeSet::new(),
        )
    }

    pub(crate) fn from_state(
        id: DcaId,
        order: u32,
        name: String,
        style: Style,
        state: State,
        targets: BTreeSet<DcaTarget>,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            state,
            // Keyed rather than columned; see `Port::from_state`.
            desktop: false,
            targets,
            control: AtomicState::shared(state),
        }
    }

    /// Store one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            // A DCA is a fader and nothing else: no channel, no layout.
            _ => false,
        }
    }

    /// This DCA's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            _ => return None,
        };

        Some(Value::from(value))
    }
}

/// The three things about a track the audio thread has to know, together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TrackState {
    pub(crate) armed: bool,
    pub(crate) gain: f32,
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
}

impl Default for TrackState {
    /// A track that has just been created: audible at unity, and not armed.
    #[inline]
    fn default() -> Self {
        Self {
            armed: false,
            gain: 1.0,
            muted: false,
            soloed: false,
        }
    }
}

/// What a lane plays, as one number.
fn arrangement_of(snippets: &BTreeMap<SnippetId, Snippet>) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    for snippet in snippets.values() {
        if snippet.recording {
            continue;
        }

        snippet.id.hash(&mut hasher);
        snippet.recording_id().hash(&mut hasher);
        snippet.at.hash(&mut hasher);
        snippet.offset().hash(&mut hasher);
        snippet.len().hash(&mut hasher);
        snippet.ord.hash(&mut hasher);
        // Silencing a take is an edit to what the lane plays, and the read-ahead
        // is from before it.
        snippet.muted.hash(&mut hasher);
    }

    hasher.finish()
}

/// One step through the history of take edits.
#[derive(Debug, Clone, Encode, Decode)]
#[musli(Text, tag = "type")]
pub(crate) enum Undo {
    RestoreSnippet {
        track_id: TrackId,
        snippet: Box<Snippet>,
    },
    /// Where a take was and what it played, which is one step for every edit
    /// that moves or changes a take.
    ///
    /// **The parts and not a length**: what a take plays is the thing an edit
    /// changes, and a join or a split changes nothing else. A step carrying an
    /// offset and a length could put a take back where it was and not put back
    /// what it was playing.
    PlaceSnippet {
        track_id: TrackId,
        snippet_id: SnippetId,
        at: u64,
        ord: u32,
        parts: Vec<Part>,
        /// **Whether it was silenced**, which is an edit like any other and had
        /// no step of its own: muting a take could not be undone at all.
        muted: bool,
    },
    DropSnippet {
        snippet_id: SnippetId,
    },
    RestoreTrack {
        track: Box<StoredTrack>,
    },
    DropTrack {
        track_id: TrackId,
    },
    Batch(Vec<Undo>),
}

/// How far back and forward the history goes.
const UNDO_DEPTH: usize = 64;

/// A lane as a step holds it: plain data, and everything needed to build it
/// back.
#[derive(Debug, Clone, Encode, Decode)]
pub(crate) struct StoredTrack {
    id: TrackId,
    order: u32,
    name: String,
    color: [u8; 4],
    text_color: [u8; 4],
    target: Option<TrackTarget>,
    insertion: Insertion,
    channels: ChannelMap,
    feed: Option<api::TrackFeed>,
    fold: api::Fold,
    armed: bool,
    gain: f32,
    muted: bool,
    soloed: bool,
    height: u32,
    snippets: Vec<Snippet>,
}

/// A colour as four bytes, and back.
#[inline]
fn colour_bytes(color: api::Color) -> [u8; 4] {
    [color.red(), color.green(), color.blue(), color.alpha()]
}

#[inline]
fn colour_of([r, g, b, a]: [u8; 4]) -> api::Color {
    api::Color::new(r, g, b, a)
}

impl StoredTrack {
    fn of(track: &Track) -> Self {
        Self {
            id: track.id,
            order: track.order,
            name: track.name.clone(),
            color: colour_bytes(track.style.color),
            text_color: colour_bytes(track.style.text_color),
            target: track.target,
            insertion: track.insertion,
            channels: track.channels,
            feed: track.feed,
            fold: track.fold,
            armed: track.state.armed,
            gain: track.state.gain,
            muted: track.state.muted,
            soloed: track.state.soloed,
            height: track.height,
            snippets: track.snippets.values().cloned().collect(),
        }
    }

    fn into_track(self) -> Track {
        Track::from_state(
            self.id,
            self.order,
            self.name,
            Style::new(colour_of(self.color), colour_of(self.text_color)),
            self.target,
            self.insertion,
            self.channels,
            self.feed,
            self.fold,
            TrackState {
                armed: self.armed,
                gain: self.gain,
                muted: self.muted,
                soloed: self.soloed,
            },
            self.height,
            self.snippets.into_iter().map(|s| (s.id, s)).collect(),
        )
    }
}

/// Where the history has got to.
#[derive(Debug, Default, Encode, Decode)]
pub(crate) struct History {
    steps: Vec<Undo>,
    at: usize,
}

impl History {
    /// Every recording the history could still bring back.
    fn recordings(&self, into: &mut std::collections::HashSet<RecordingId>) {
        fn walk(step: &Undo, into: &mut std::collections::HashSet<RecordingId>) {
            match step {
                Undo::RestoreSnippet { snippet, .. } => {
                    into.insert(snippet.recording_id());
                }
                Undo::Batch(steps) => {
                    for step in steps {
                        walk(step, into);
                    }
                }
                Undo::RestoreTrack { track } => {
                    for snippet in &track.snippets {
                        into.insert(snippet.recording_id());
                    }
                }
                Undo::PlaceSnippet { .. } | Undo::DropSnippet { .. } | Undo::DropTrack { .. } => {}
            }
        }

        for step in &self.steps {
            walk(step, into);
        }
    }

    /// Whether there is a step either way.
    #[inline]
    fn can_undo(&self) -> bool {
        self.at > 0
    }

    #[inline]
    fn can_redo(&self) -> bool {
        self.at < self.steps.len()
    }
}

/// One recording track: somewhere to put a take of one strip, and somewhere to
/// hear it back from.
#[derive(Debug, Clone)]
pub struct Track {
    pub(crate) id: TrackId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) target: Option<TrackTarget>,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
    pub(crate) state: TrackState,
    pub(crate) height: u32,
    pub(crate) snippets: BTreeMap<SnippetId, Snippet>,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) arrangement: Arc<AtomicU64>,
}

impl Track {
    /// A track that has just been created, taking the default state.
    #[inline]
    pub(crate) fn new(
        id: TrackId,
        order: u32,
        name: String,
        target: Option<TrackTarget>,
        insertion: Insertion,
    ) -> Self {
        Self::from_state(
            id,
            order,
            name,
            Style::default(),
            target,
            insertion,
            ChannelMap::AUTO,
            // Heard where it is recorded, until somebody says otherwise.
            None,
            api::Fold::default(),
            TrackState::default(),
            // Never set, so the lane takes whatever the window ships with.
            0,
            BTreeMap::new(),
        )
    }

    // Every argument is a column of the row this is built from; see
    // [`Port::from_state`].
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(crate) fn from_state(
        id: TrackId,
        order: u32,
        name: String,
        style: Style,
        target: Option<TrackTarget>,
        insertion: Insertion,
        channels: ChannelMap,
        feed: Option<api::TrackFeed>,
        fold: api::Fold,
        state: TrackState,
        height: u32,
        snippets: BTreeMap<SnippetId, Snippet>,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            target,
            insertion,
            channels,
            feed,
            fold,
            state,
            height,
            control: AtomicTrack::shared(state),
            // Seeded from what the lane holds, so a freshly loaded mixer is not
            // one edit behind itself.
            arrangement: Arc::new(AtomicU64::new(arrangement_of(&snippets))),
            snippets,
        }
    }

    /// Store one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            // Zero is "never set": a stored zero and an absent row have to mean
            // the same thing, or a lane collapses the first time it is dragged to
            // the top.
            ConfigField::Height => match value.as_i64() {
                Some(height) => {
                    let height = height.clamp(0, i64::from(u32::MAX)) as u32;

                    if height == self.height {
                        return false;
                    }

                    self.height = height;
                    true
                }
                None => false,
            },
            // A track's width is whatever it taps.
            _ => false,
        }
    }

    /// This track's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        // Not text, unlike the three beside it: the table's `value` is `ANY` so a
        // row's type follows its key. Never written when nothing has been set.
        if let ConfigField::Height = field {
            return (self.height > 0).then(|| Value::i64(i64::from(self.height)));
        }

        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            _ => return None,
        };

        Some(Value::from(value))
    }

    /// Where this lane's playback is summed in: its feed, or its tap.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }

    /// Where this track's takes end on the transport, in frames.
    pub(crate) fn end(&self) -> u64 {
        self.snippets
            .values()
            .map(|s| s.at.saturating_add(s.len()))
            .max()
            .unwrap_or(0)
    }
}

/// **One stretch of one recording, inside a take.**
///
/// The wire's own type, used here rather than mirrored: the browser applies an
/// edit the moment a hand finishes it and this side applies the same edit when
/// it hears about it, so a second definition would be a second thing to keep in
/// step. What a part means, and every edit that moves one, is in [`api::parts`].
pub use api::SnippetPart as Part;

/// One take, or one piece of one.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Snippet {
    pub(crate) id: SnippetId,
    pub(crate) at: u64,
    pub(crate) ord: u32,
    pub(crate) recording: bool,
    pub(crate) muted: bool,
    /// **What this take plays, in the order it plays it.** Never empty: a take
    /// with nothing to play is not a take, which is why every path that could
    /// empty it removes it instead.
    pub(crate) parts: Vec<Part>,
}

/// One recording: a file on the disk, and what it holds.
#[derive(Debug, Clone)]
pub struct Recording {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) started: u64,
}

impl Snippet {
    /// One take of one recording, which is what everything that is not a
    /// crossfade makes.
    pub(crate) fn one(
        id: SnippetId,
        recording_id: RecordingId,
        at: u64,
        offset: u64,
        len: u64,
        ord: u32,
        recording: bool,
    ) -> Self {
        Self {
            id,
            at,
            ord,
            recording,
            muted: false,
            parts: vec![api::parts::whole(recording_id, offset, len)],
        }
    }

    /// **How long the take is**, which is how far its longest part reaches.
    /// Derived rather than kept: a length stored beside the parts is a length
    /// that can disagree with them, and a crossfade moves parts about.
    #[inline]
    pub(crate) fn len(&self) -> u64 {
        api::parts::len(&self.parts)
    }

    /// The recording this take plays, where it plays only one. The first part's
    /// otherwise, which is what names a take that has been crossfaded: it is the
    /// one the take begins in.
    #[inline]
    pub(crate) fn recording_id(&self) -> RecordingId {
        self.parts
            .first()
            .map(|part| part.recording_id)
            .unwrap_or_default()
    }

    /// Where the take begins inside the recording it begins in.
    #[inline]
    pub(crate) fn offset(&self) -> u64 {
        self.parts.first().map(|part| part.offset).unwrap_or(0)
    }

    /// Where this take ends on the transport, in frames.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.at.saturating_add(self.len())
    }

    /// Whether this take covers `position` on the transport.
    #[inline]
    pub(crate) fn covers(&self, position: u64) -> bool {
        position >= self.at && position < self.end()
    }

    /// **How long the take being written has got to.** A take is one part while
    /// it is being recorded -- there is nothing to cross it with until it has
    /// stopped -- so this is that part's length and nothing else's.
    pub(crate) fn set_recorded_len(&mut self, frames: u64) {
        if let Some(part) = self.parts.first_mut() {
            part.len = frames;
        }
    }

    /// **Divide what the take plays at `at` frames from its start**, keeping the
    /// head and answering what the tail plays.
    ///
    /// A part the cut falls inside is divided in two; the parts either side of
    /// it go whole to one half or the other. So a razor through the middle of a
    /// crossfade leaves the crossfade on whichever side still holds both of its
    /// parts, and the other side keeps what is left.
    ///
    /// **The cut is a hard edge.** The head gives up its closing fade and the
    /// tail its opening one: a fade is a way of arriving at or leaving audio,
    /// and there is none at a cut -- what is on the other side is the same
    /// waveform, sample for sample.
    pub(crate) fn split_parts(&mut self, at: u64) -> Vec<Part> {
        api::parts::split(&mut self.parts, at)
    }

    /// **What the take plays, moved and trimmed as one.** The head part gives up
    /// or takes back frames of its own recording and the tail part's length
    /// follows, so a crossfade in the middle keeps its overlap and the parts
    /// stay in step with each other.
    pub(crate) fn set_stretch(&mut self, offset: u64, len: u64) {
        api::parts::set_stretch(&mut self.parts, offset, len);
    }
}

/// Where a take sits in the recording it names.
pub(crate) struct Placement {
    pub(crate) file: String,
    pub(crate) format: api::SampleFormat,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) recording: bool,
}

/// One instantiated plugin in a chain.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    settings: BTreeMap<ConfigKey, Value>,
    pub(crate) sidechain: Sidechain,
    pub(crate) output: u8,
    pub(crate) in_chain: bool,
    pub(crate) taps: Vec<PluginTap>,
    pub(crate) levels: Arc<AtomicPluginLevels>,
    pub(crate) meters: Arc<AtomicPluginMeters>,
    pub(crate) spectrum: Arc<AtomicSpectrum>,
}

impl Plugin {
    /// Instantiate a plugin with every parameter at its default.
    pub(crate) fn new(id: PluginId, kind: PluginKind, insertion: Insertion, order: u32) -> Self {
        Self::from_state(
            id,
            kind,
            insertion,
            order,
            true,
            BTreeMap::new(),
            Sidechain::NONE,
            dsp::OUTPUT_MAIN as u8,
            true,
            Vec::new(),
        )
    }

    /// Another plugin exactly like this one, under a new name.
    pub(crate) fn duplicate(&self, id: PluginId) -> Self {
        Self {
            id,
            kind: self.kind,
            insertion: self.insertion,
            order: self.order,
            enabled: self.enabled,
            settings: self.settings.clone(),
            sidechain: self.sidechain,
            output: self.output,
            in_chain: self.in_chain,
            taps: self.taps.clone(),
            levels: AtomicPluginLevels::shared(),
            meters: AtomicPluginMeters::shared(),
            spectrum: AtomicSpectrum::shared(),
        }
    }

    // Every argument is a column of the row this is built from.
    #[allow(clippy::too_many_arguments)]
    /// Rebuild a plugin from what was stored for it.
    pub(crate) fn from_state(
        id: PluginId,
        kind: PluginKind,
        insertion: Insertion,
        order: u32,
        enabled: bool,
        mut settings: BTreeMap<ConfigKey, Value>,
        sidechain: Sidechain,
        output: u8,
        in_chain: bool,
        mut taps: Vec<PluginTap>,
    ) -> Self {
        let descriptor = dsp::descriptor(kind);
        for param in descriptor.params {
            // A key that was never stored takes the default and is recorded, so
            // what is stored always describes the whole instance.
            let key = param
                .key
                .parse::<ConfigKey>()
                .expect("descriptor parameter key must be valid");
            settings
                .entry(key)
                .or_insert_with(|| param.encoded_default());
        }

        // Unrecognized keys are dropped: they cannot reach the audio thread, and
        // keeping them would make the stored form disagree with the plugin.
        settings.retain(|key, _| descriptor.params.iter().any(|param| key.matches(param.key)));

        // An output this build does not declare is dropped for the same reason,
        // and unlike a port it cannot come back. A chain pointed at one would read
        // a block nothing renders.
        taps.retain(|tap| descriptor.has_output(tap.output as usize));

        let output = if descriptor.has_output(output as usize) {
            output
        } else {
            dsp::OUTPUT_MAIN as u8
        };

        Self {
            id,
            kind,
            insertion,
            order,
            enabled,
            settings,
            // A source naming a port that has gone is answered as absent when the
            // chain is attached rather than scrubbed here: the port may come back.
            sidechain,
            output,
            in_chain,
            taps,
            levels: AtomicPluginLevels::shared(),
            meters: AtomicPluginMeters::shared(),
            spectrum: AtomicSpectrum::shared(),
        }
    }

    /// Every setting stored for this plugin.
    #[inline]
    pub(crate) fn settings(&self) -> impl Iterator<Item = (&ConfigKey, &Value)> {
        self.settings.iter()
    }

    /// One setting as it now stands, or nothing where it has never been written.
    #[inline]
    pub(crate) fn setting(&self, key: &ConfigKey) -> Option<&Value> {
        self.settings.get(key)
    }

    /// Set one setting, returning whether it changed anything.
    pub(crate) fn set_setting(&mut self, key: &ConfigKey, value: &Value) -> bool {
        let descriptor = dsp::descriptor(self.kind);

        let Some(index) = descriptor
            .params
            .iter()
            .position(|param| key.matches(param.key))
        else {
            return false;
        };

        let Some(param) = descriptor.param(index) else {
            return false;
        };

        let decoded = param.decode(value);
        let stored = param.encode(decoded);

        if self.settings.get(key) == Some(&stored) {
            return false;
        }

        self.settings.insert(*key, stored);
        true
    }
}

/// The state of a target, such as a [`Port`] or a [`BusInput`].
#[derive(Debug, Clone, Copy)]
pub struct State {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
    pub(crate) solo_safe: bool,
}

impl Default for State {
    /// A strip that has just come into existence: unity, and every switch off.
    #[inline]
    fn default() -> Self {
        Self {
            gain: 1.0,
            mute: false,
            solo: false,
            solo_safe: false,
        }
    }
}

const MUTE_BIT: u64 = 1 << 32;
const SOLO_BIT: u64 = 1 << 33;
const SOLO_SAFE_BIT: u64 = 1 << 34;

/// A lock-free mirror of a [`State`].
#[derive(Debug)]
pub struct AtomicState {
    bits: AtomicU64,
}

impl AtomicState {
    #[inline]
    fn pack(state: State) -> u64 {
        let mut bits = u64::from(state.gain.to_bits());

        if state.mute {
            bits |= MUTE_BIT;
        }

        if state.solo {
            bits |= SOLO_BIT;
        }

        if state.solo_safe {
            bits |= SOLO_SAFE_BIT;
        }

        bits
    }

    /// Create a new shared atomic mirror seeded with `state`.
    #[inline]
    pub(crate) fn shared(state: State) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(state)),
        })
    }

    /// Store the latest state.
    #[inline]
    pub(crate) fn store(&self, state: State) {
        self.bits.store(Self::pack(state), Ordering::Relaxed);
    }

    /// Load the latest state.
    #[inline]
    pub(crate) fn load(&self) -> State {
        let bits = self.bits.load(Ordering::Relaxed);

        State {
            gain: f32::from_bits(bits as u32),
            mute: bits & MUTE_BIT != 0,
            solo: bits & SOLO_BIT != 0,
            solo_safe: bits & SOLO_SAFE_BIT != 0,
        }
    }
}

const ARMED_BIT: u64 = 1 << 32;
const TRACK_MUTED_BIT: u64 = 1 << 33;
const TRACK_SOLOED_BIT: u64 = 1 << 34;

/// A lock-free mirror of a [`TrackState`].
#[derive(Debug)]
pub struct AtomicTrack {
    bits: AtomicU64,
}

impl AtomicTrack {
    #[inline]
    fn pack(state: TrackState) -> u64 {
        let mut bits = u64::from(state.gain.to_bits());

        if state.armed {
            bits |= ARMED_BIT;
        }

        if state.muted {
            bits |= TRACK_MUTED_BIT;
        }

        if state.soloed {
            bits |= TRACK_SOLOED_BIT;
        }

        bits
    }

    /// Create a new shared mirror seeded with `state`.
    #[inline]
    pub(crate) fn shared(state: TrackState) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(state)),
        })
    }

    /// Store the latest state.
    #[inline]
    pub(crate) fn store(&self, state: TrackState) {
        self.bits.store(Self::pack(state), Ordering::Relaxed);
    }

    /// Load the latest state.
    #[inline]
    pub(crate) fn load(&self) -> TrackState {
        let bits = self.bits.load(Ordering::Relaxed);

        TrackState {
            gain: f32::from_bits(bits as u32),
            armed: bits & ARMED_BIT != 0,
            muted: bits & TRACK_MUTED_BIT != 0,
            soloed: bits & TRACK_SOLOED_BIT != 0,
        }
    }
}

/// A lock-free mirror of an input port's trim.
#[derive(Debug)]
pub struct AtomicValue {
    bits: AtomicU32,
}

impl AtomicValue {
    /// Create a new shared trim cell seeded with `trim`.
    #[inline]
    pub(crate) fn shared(trim: f32) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU32::new(trim.to_bits()),
        })
    }

    /// Store the latest trim.
    #[inline]
    pub(crate) fn store(&self, trim: f32) {
        self.bits.store(trim.to_bits(), Ordering::Relaxed);
    }

    /// Load the latest trim.
    #[inline]
    pub(crate) fn load(&self) -> f32 {
        f32::from_bits(self.bits.load(Ordering::Relaxed))
    }
}

/// A lock-free mirror of an input port's polarity.
#[derive(Debug)]
pub struct AtomicPolarity {
    bits: AtomicU32,
}

impl AtomicPolarity {
    /// Create a new shared polarity cell seeded with `polarity`.
    #[inline]
    pub(crate) fn shared(polarity: Polarity) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU32::new(polarity.to_bits()),
        })
    }

    /// Store the latest polarity.
    #[inline]
    pub(crate) fn store(&self, polarity: Polarity) {
        self.bits.store(polarity.to_bits(), Ordering::Relaxed);
    }

    /// Load the latest polarity.
    #[inline]
    pub(crate) fn load(&self) -> Polarity {
        Polarity::from_bits(self.bits.load(Ordering::Relaxed))
    }
}

/// What one plugin is doing, for its meters and its transfer curve.
#[derive(Debug)]
pub struct AtomicPluginLevels {
    bits: AtomicU64,
}

impl AtomicPluginLevels {
    /// Create a new cell, at silence.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(
                dsp::SILENCE_DB,
                dsp::SILENCE_DB,
                dsp::SILENCE_DB,
                dsp::SILENCE_DB,
            )),
        })
    }

    /// One decibel figure as hundredths, saturating rather than wrapping: a
    /// level past the end of the scale is pinned to it, never folded to the
    /// other end of the meter.
    #[inline]
    fn to_centi(db: f32) -> i64 {
        let centi = (db * 100.0).round();

        if !centi.is_finite() {
            return i64::from(i16::MIN);
        }

        (centi as i64).clamp(i64::from(i16::MIN), i64::from(i16::MAX))
    }

    #[inline]
    fn from_centi(bits: u64, slot: u32) -> f32 {
        f32::from((bits >> (slot * 16)) as u16 as i16) / 100.0
    }

    #[inline]
    fn pack(input: f32, output: f32, detector: f32, curve_out: f32) -> u64 {
        let field = |db: f32, slot: u32| ((Self::to_centi(db) as i16) as u16 as u64) << (slot * 16);

        field(input, 0) | field(output, 1) | field(detector, 2) | field(curve_out, 3)
    }

    /// Store the latest reading, in dBFS.
    #[inline]
    pub(crate) fn store(&self, input: f32, output: f32, detector: f32, curve_out: f32) {
        self.bits.store(
            Self::pack(input, output, detector, curve_out),
            Ordering::Relaxed,
        );
    }

    /// Load the latest reading.
    #[inline]
    pub(crate) fn load(&self) -> api::PluginLevels {
        let bits = self.bits.load(Ordering::Relaxed);

        let detector = Self::from_centi(bits, 2);
        let curve_out = Self::from_centi(bits, 3);

        api::PluginLevels {
            input: Self::from_centi(bits, 0),
            output: Self::from_centi(bits, 1),
            detector,
            reduction: curve_out - detector,
        }
    }
}

/// A near-lock-free store of the latest spectrum magnitudes for a single
/// target.
pub struct AtomicSpectrum {
    inner: Mutex<Spectra>,
}

/// The latest magnitudes for one target, one channel's bins after another.
struct Spectra {
    data: Box<[f32]>,
    channels: usize,
    bands: usize,
}

impl std::fmt::Debug for AtomicSpectrum {
    #[inline]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AtomicSpectrum").finish_non_exhaustive()
    }
}

impl AtomicSpectrum {
    /// Create a new shared spectrum cell, sized for every channel a target can
    /// have and initialized to silence.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Spectra {
                data: vec![0.0; api::MAX_CHANNELS * crate::spectrum::BINS].into_boxed_slice(),
                channels: 0,
                bands: 0,
            }),
        })
    }

    /// Store the latest magnitudes for `channels` channels, laid out one
    /// channel's bins after another. Skips the update if the reader currently
    /// holds the lock, so the audio thread never blocks on it.
    #[inline]
    pub(crate) fn store(&self, mags: &[f32], channels: usize, bands: usize) {
        if let Some(mut inner) = self.inner.try_lock() {
            let n = inner.data.len().min(mags.len());
            inner.data[..n].copy_from_slice(&mags[..n]);
            inner.channels = channels.min(api::MAX_CHANNELS);
            inner.bands = bands.min(crate::spectrum::BINS);
        }
    }

    /// Append the latest magnitudes onto `out`, returning how many values were
    /// appended and over how many channels they are spread.
    #[inline]
    pub(crate) fn extend_into(&self, out: &mut Vec<f32>) -> (usize, usize, usize) {
        let inner = self.inner.lock();
        let len = (inner.channels * inner.bands).min(inner.data.len());
        out.extend_from_slice(&inner.data[..len]);
        (len, inner.channels, inner.bands)
    }
}

/// A lock-free meter level for a single target, one per channel.
#[derive(Debug)]
pub struct AtomicPluginMeters {
    outputs: [AtomicMeter; dsp::MAX_OUTPUTS],
}

impl AtomicPluginMeters {
    /// A fresh set, all silent.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            outputs: std::array::from_fn(|_| AtomicMeter {
                bits: AtomicU64::new(AtomicMeter::pack(MeterLevels::default())),
                midi: AtomicU32::new(0f32.to_bits()),
            }),
        })
    }

    /// The level one output is producing.
    #[inline]
    pub(crate) fn load(&self, output: usize) -> MeterLevels {
        match self.outputs.get(output) {
            Some(meter) => meter.load(),
            None => MeterLevels::default(),
        }
    }

    /// Store the latest level for one output.
    #[inline]
    pub(crate) fn store(&self, output: usize, levels: MeterLevels) {
        if let Some(meter) = self.outputs.get(output) {
            meter.store(levels);
        }
    }
}

#[derive(Debug)]
pub struct AtomicMeter {
    bits: AtomicU64,
    midi: AtomicU32,
}

impl AtomicMeter {
    #[inline]
    fn pack(levels: MeterLevels) -> u64 {
        u64::from(levels.left.to_bits()) | (u64::from(levels.right.to_bits()) << 32)
    }

    /// Create a new shared meter cell seeded with `levels`.
    #[inline]
    pub(crate) fn shared(levels: MeterLevels) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(levels)),
            midi: AtomicU32::new(levels.midi.to_bits()),
        })
    }

    /// Store the latest meter levels.
    #[inline]
    pub(crate) fn store(&self, levels: MeterLevels) {
        self.bits.store(Self::pack(levels), Ordering::Relaxed);
        self.midi.store(levels.midi.to_bits(), Ordering::Relaxed);
    }

    /// Load the latest meter levels.
    #[inline]
    pub(crate) fn load(&self) -> MeterLevels {
        let bits = self.bits.load(Ordering::Relaxed);

        MeterLevels {
            left: f32::from_bits(bits as u32),
            right: f32::from_bits((bits >> 32) as u32),
            midi: f32::from_bits(self.midi.load(Ordering::Relaxed)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Port {
    pub(crate) direction: Direction,
    pub(crate) id: PortId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) kind: Kind,
    pub(crate) signal: Signal,
    pub(crate) style: Style,
    pub(crate) state: State,
    pub(crate) trim: f32,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) analyze: bool,
    pub(crate) meter_insertion: Insertion,
    pub(crate) monitor: bool,
    pub(crate) desktop: bool,
    pub(crate) device: bool,
    pub(crate) midi: MidiMeter,
    pub(crate) outputs: HashMap<PortId, PortOutput>,
    pub(crate) record: bool,
    pub(crate) control: Arc<AtomicState>,
    pub(crate) trim_control: Arc<AtomicValue>,
    pub(crate) polarity_control: Arc<AtomicPolarity>,
    pub(crate) balance_control: Arc<AtomicValue>,
    pub(crate) meter: Arc<AtomicMeter>,
    pub(crate) spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

impl Port {
    #[inline]
    fn new(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        kind: Kind,
        signal: Signal,
        style: Style,
    ) -> Self {
        Self::from_state(
            direction,
            id,
            order,
            name,
            channel,
            kind,
            signal,
            style,
            State::default(),
            1.0,
            Polarity::FLAT,
            0.0,
            false,
            Insertion::PostFaderEffects,
            false,
        )
    }

    // Every argument is a column of the row this is built from.
    #[allow(clippy::too_many_arguments)]
    /// Construct a port from an explicit state, seeding the lock-free control
    /// mirror. Used when building the shared state from persisted config.
    #[inline]
    pub(crate) fn from_state(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        kind: Kind,
        signal: Signal,
        style: Style,
        state: State,
        trim: f32,
        polarity: Polarity,
        balance: f32,
        analyze: bool,
        meter_insertion: Insertion,
        monitor: bool,
    ) -> Self {
        Self {
            direction,
            id,
            order,
            name,
            channel,
            kind,
            signal,
            style,
            analyze,
            meter_insertion,
            monitor,
            // Keyed rather than columned; these arrive through `set_config`.
            desktop: false,
            device: false,
            midi: MidiMeter::Auto,
            outputs: HashMap::new(),
            // Derived from the lanes tapping this strip; see `Port::record`.
            record: false,
            control: AtomicState::shared(state),
            trim_control: AtomicValue::shared(trim),
            polarity_control: AtomicPolarity::shared(polarity),
            balance_control: AtomicValue::shared(balance),
            meter: AtomicMeter::shared(MeterLevels::default()),
            spectra: std::array::from_fn(|_| AtomicSpectrum::shared()),
            state,
            trim,
            polarity,
            balance,
        }
    }

    /// Store one configuration value, reporting whether it changed anything.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Channel => match value.decode::<Channel>() {
                Some(channel) if channel != self.channel => {
                    self.channel = channel;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set_flag(&mut self.desktop, value),
            // Both are ways of meeting the desktop, which deals in audio: a MIDI
            // port has neither a media class nor a gain to offer, so either flag
            // is read as off rather than describing a node it cannot be.
            ConfigField::Device if self.signal.is_midi() => false,
            ConfigField::Device => set_flag(&mut self.device, value),
            ConfigField::Midi => set_midi(&mut self.midi, value),
            // Anything else is not a port's configuration.
            _ => false,
        }
    }

    /// This port's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Channel => self.channel.as_prop_value().into_owned(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Desktop => return flag_config(self.desktop),
            ConfigField::Device => return flag_config(self.device),
            ConfigField::Midi => return Some(Value::from(self.midi.to_stored())),
            _ => return None,
        };

        Some(Value::from(value))
    }
}

/// Apply a stored on-or-off value, answering whether it moved.
fn set_midi(current: &mut MidiMeter, value: &Value) -> bool {
    match value.as_i64().map(MidiMeter::from_stored) {
        Some(midi) if midi != *current => {
            *current = midi;
            true
        }
        _ => false,
    }
}

fn set_flag(current: &mut bool, value: &Value) -> bool {
    match value.as_bool() {
        Some(flag) if flag != *current => {
            *current = flag;
            true
        }
        _ => false,
    }
}

/// How such a flag is stored: an integer, present either way.
fn flag_config(flag: bool) -> Option<Value> {
    Some(Value::i64(i64::from(flag)))
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    pub(crate) port: PortId,
    pub(crate) channel: u32,
    pub(crate) direction: Direction,
    pub(crate) rule: Rule,
    pub(crate) enabled: bool,
}

/// What the driver says about its clock, as the backend last reported it.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ClockSettings {
    pub(crate) rate: Option<u32>,
    pub(crate) force_rate: Option<u32>,
    pub(crate) quantum: Option<u32>,
    pub(crate) force_quantum: Option<u32>,
    pub(crate) min_quantum: Option<u32>,
    pub(crate) max_quantum: Option<u32>,
    pub(crate) quantum_limit: Option<u32>,
}

impl ClockSettings {
    /// The quantum the graph is being forced to, if it is being forced at all.
    #[inline]
    pub(crate) fn forced_quantum(&self) -> Option<u32> {
        self.force_quantum.filter(|&q| q != 0)
    }

    /// The rate the graph is being forced to, if any. See
    /// [`ClockSettings::forced_quantum`].
    #[inline]
    pub(crate) fn forced_rate(&self) -> Option<u32> {
        self.force_rate.filter(|&r| r != 0)
    }
}

/// What is known about the graph clock, beyond what the last cycle saw.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GraphClock {
    pub(crate) settings: ClockSettings,
    pub(crate) writable: bool,
    pub(crate) format: Option<&'static str>,
    pub(crate) realtime_wanted: bool,
    pub(crate) realtime: api::Realtime,
    pub(crate) backend_wanted: Option<api::AudioBackendKind>,
    pub(crate) backend: Option<api::AudioBackendKind>,
}

/// How many published windows are kept.
pub(crate) const TIMINGS_HISTORY: usize = 60 * 60;

/// The published windows, where they sit, and the point the next one's glitch
/// count is measured from.
pub(crate) struct TimingsHistory {
    samples: VecDeque<api::TimingSample>,
    first: u64,
    health: Health,
    devices: Vec<api::DeviceHealth>,
}

impl TimingsHistory {
    fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(TIMINGS_HISTORY),
            first: 0,
            health: Health::default(),
            devices: Vec::new(),
        }
    }

    /// The sequence the next window pushed will take, which is also one past
    /// the newest one held.
    fn next(&self) -> u64 {
        self.first + self.samples.len() as u64
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Timings {
    pub(crate) sum: u64,
    pub(crate) sum_squares: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
    pub(crate) health: Health,
}

/// DSP health counters. Any non-zero value is an audible glitch.
pub(crate) type Health = api::HealthEvent;

#[cfg(test)]
mod tests {
    use api::{
        ChainHost, ChannelMap, Insertion, MeterLevels, PluginId, PluginKind, PluginTap, PortId,
        Value, place_plugin,
    };

    use super::{AtomicMeter, AtomicState, Plugin, State};
    use crate::plugins::ConfigKey;

    /// **A take whose last name falls out of the history is named as it goes.**
    ///
    /// A removed take is named by the undo step that could restore it and by
    /// nothing else, and the ring is 64 deep -- so 64 further edits make its
    /// audio unreferenced. That happened silently, which is most of why "my
    /// takes are gone and nobody can say why" was a report anybody could make.
    ///
    /// This asserts the ring still bounds itself and that the step which falls
    /// off is the oldest -- the part `report_forgotten` is handed. What it says
    /// is a log line, which a test cannot read; what is checkable is that it is
    /// reached with the right step at the right moment.
    #[test]
    fn the_history_gives_up_its_oldest_step_first() {
        let config = crate::config::Config::new();
        let shared = std::sync::Arc::new(super::Shared::from_config(&config).unwrap());
        let state = shared.shared();

        // More steps than the ring holds, each one telling itself apart.
        let ids = (0..super::UNDO_DEPTH + 8)
            .map(|_| api::TrackId::random())
            .collect::<Vec<_>>();

        for &track_id in &ids {
            state.remember(super::Undo::DropTrack { track_id });
        }

        let held = {
            let undo = state.inner.undo.lock();

            assert_eq!(
                undo.steps.len(),
                super::UNDO_DEPTH,
                "the history grew past its depth"
            );

            undo.steps
                .iter()
                .filter_map(|step| match step {
                    super::Undo::DropTrack { track_id } => Some(*track_id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        // The last `UNDO_DEPTH` of them, in order: the oldest is what gave way.
        assert_eq!(
            held,
            ids[ids.len() - super::UNDO_DEPTH..],
            "the history gave up something other than its oldest step"
        );
    }

    /// **A settings write that arrives behind one already taken is dropped**,
    /// which is what keeps two writes to one key from being applied the wrong
    /// way round when they are handled a task each.
    ///
    /// And what is counted is one client's own writes to one key in one scope:
    /// two browsers moving the same fader are not racing, and a counter they
    /// shared would let a busy one silence a quiet one.
    #[test]
    fn a_settings_write_the_client_has_moved_past_is_dropped() {
        use api::ConfigScope::{Global, Session};

        let config = crate::config::Config::new();
        let shared = std::sync::Arc::new(super::Shared::from_config(&config).unwrap());
        let state = shared.shared();

        let one = shared.notify_client();
        let two = shared.notify_client();
        let (a, b) = (one.index(), two.index());

        let key = ConfigKey::field(api::ConfigField::Trim);

        assert!(state.config_write_is_current(a, Global, key, 1));
        assert!(state.config_write_is_current(a, Global, key, 2));

        // The one that was overtaken, arriving late.
        assert!(!state.config_write_is_current(a, Global, key, 1));

        // Nor is a number taken twice: a repeat is not a later write.
        assert!(!state.config_write_is_current(a, Global, key, 2));
        assert!(state.config_write_is_current(a, Global, key, 3));

        // A second client counts from its own one, and is not behind anybody.
        assert!(state.config_write_is_current(b, Global, key, 1));

        // As does the same key in the other scope, which is a different row.
        assert!(state.config_write_is_current(a, Session, key, 1));

        // And another key of the same client, so that a setting nobody is
        // racing on never waits on one that is.
        assert!(state.config_write_is_current(
            a,
            Global,
            ConfigKey::field(api::ConfigField::Balance),
            1
        ));

        // What a client had counted goes when it does, or an index handed out
        // again would inherit it and have its first writes read as stale.
        drop(one);
        assert!(state.config_write_is_current(a, Global, key, 1));
        assert!(
            !state.config_write_is_current(b, Global, key, 1),
            "kept 2's"
        );
    }

    /// **A client walk must not be holding the slab when a handle it upgraded
    /// goes.**
    #[test]
    fn a_client_may_be_dropped_by_whoever_is_walking_it() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::thread;
        use std::time::{Duration, Instant};

        let config = crate::config::Config::new();
        let shared = Arc::new(super::Shared::from_config(&config).unwrap());

        // One client that outlives the run, so the walk always has something to
        // upgrade even between rounds.
        let _resident = shared.notify_client();

        let stop = Arc::new(AtomicBool::new(false));

        // The walker, standing in for the meter sampler that runs sixty times a
        // second and so held the lock.
        let walker = thread::spawn({
            let shared = shared.clone();
            let stop = stop.clone();

            move || {
                while !stop.load(Ordering::Relaxed) {
                    shared
                        .shared()
                        .update_client_samples(
                            std::iter::empty::<(&api::SampleTarget, MeterLevels)>(),
                        );
                    shared.shared().session_presence();
                }
            }
        });

        // And the churn of one `livemixctl`. Bounded by a deadline rather than a
        // count: what is hunted is a race.
        let deadline = Instant::now() + Duration::from_secs(2);

        while Instant::now() < deadline {
            drop(shared.notify_client());
        }

        stop.store(true, Ordering::Relaxed);
        walker.join().expect("the walker deadlocked on the slab");
    }

    /// **The button on a strip works the lanes recording it.**
    #[test]
    fn arming_a_strip_arms_the_lanes_on_it() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        // Arming a channel with no lane makes one.
        state.set_strip_record(target, true);

        let tracks = state.tracks_on(target);
        assert_eq!(tracks.len(), 1, "a lane was made for it");

        let armed = |id| {
            state
                .tracks()
                .lock()
                .get(&id)
                .map(|t| t.state.armed)
                .unwrap()
        };

        assert!(armed(tracks[0]));

        // A second lane on the same channel, armed by the same press.
        let second = state.add_track(Some(target), Insertion::PostFader).unwrap();
        state.set_strip_record(target, true);
        assert!(armed(second));

        state.set_strip_record(target, false);
        assert!(!armed(tracks[0]));
        assert!(!armed(second));
    }

    /// **What the desktop is offered is a keyed setting**, so it is written and
    /// read through the same door the name and the colours are, and off is a
    /// stored `0` rather than a missing row.

    #[test]
    fn a_strip_is_offered_to_the_desktop_by_a_keyed_setting() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let key = api::ConfigField::Desktop.key();

        let stored = || {
            state
                .buses()
                .lock()
                .get(&bus_id)
                .and_then(|b| b.config(api::ConfigField::Desktop))
        };

        // livemix ships the main bus offered.
        assert_eq!(stored(), Some(api::Value::i64(1)));

        let offered = || {
            state
                .desktop_controls()
                .into_iter()
                .map(|c| c.target)
                .collect::<Vec<_>>()
        };

        assert_eq!(offered(), vec![api::DesktopTarget::Bus { id: bus_id }]);

        state.set_bus_config(bus_id, key, api::Value::i64(0));

        assert_eq!(offered(), Vec::new());
        assert_eq!(
            stored(),
            Some(api::Value::i64(0)),
            "off is written down; a missing row would leave the stored 1 standing"
        );

        // A value of the wrong shape leaves the strip as it was.
        state.set_bus_config(bus_id, key, api::Value::from(String::from("yes")));
        assert_eq!(offered(), Vec::new());
    }

    /// The strip's own switch is the answer to "is anything here armed", and is
    /// recomputed from the lanes rather than set beside them.
    #[test]
    fn a_strip_is_lit_while_any_lane_on_it_is_armed() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let lit = || state.buses().lock().get(&bus_id).map(|b| b.record).unwrap();

        let first = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let second = state.add_track(Some(target), Insertion::PostFader).unwrap();

        assert!(!lit(), "nothing armed yet");

        state.set_track_arm(first, true);
        assert!(lit(), "arming a lane lights the channel");

        state.set_track_arm(second, true);
        state.set_track_arm(first, false);
        assert!(lit(), "one of two still armed");

        state.set_track_arm(second, false);
        assert!(!lit(), "and out again when the last one goes");
    }

    /// **Removing the last lane on a channel disarms it**, because there is
    /// nothing left for it to record into.
    #[test]
    fn removing_the_last_lane_disarms_the_strip() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let lit = || state.buses().lock().get(&bus_id).map(|b| b.record).unwrap();

        state.set_strip_record(target, true);
        let tracks = state.tracks_on(target);
        assert!(lit());

        // A second lane, so the first removal is not the last.
        let second = state.add_track(Some(target), Insertion::PostFader).unwrap();
        state.set_track_arm(second, true);

        state.remove_track(tracks[0]);
        assert!(lit(), "one lane left, still armed");

        state.remove_track(second);
        assert!(!lit(), "nothing left to record into");
    }

    /// **Arming the transport is a mode.** It survives stopping, which is what
    /// makes "arm once and work" possible: a second pass needs one press, not
    /// two.
    #[test]
    fn the_transport_arm_survives_a_stop() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let t = || state.transport().load();

        state.set_transport(api::TransportCommand::Record);
        assert!(t().armed, "armed");
        assert!(!t().playing, "and not rolling: arming is not a start");

        state.set_transport(api::TransportCommand::Play);
        assert!(t().playing && t().recording, "rolling, and recording");

        state.set_transport(api::TransportCommand::Stop);
        assert!(!t().playing && !t().recording);
        assert!(t().armed, "the arm is still set");

        // Which is the point: one press rolls a second take.
        state.set_transport(api::TransportCommand::Play);
        assert!(t().recording);
    }

    /// Arming *while already rolling* is a punch-in, and disarming is a punch
    /// out. Neither moves the playhead.
    #[test]
    fn arming_while_rolling_punches_in_and_out() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let t = || state.transport().load();

        state.set_transport(api::TransportCommand::Play);
        assert!(t().playing && !t().recording);

        state.set_transport(api::TransportCommand::Record);
        assert!(t().playing, "still rolling");
        assert!(t().recording, "and now capturing");

        state.set_transport(api::TransportCommand::Record);
        assert!(t().playing, "still rolling");
        assert!(!t().recording, "punched out");
    }

    /// **Retapping a lane tells the strip it left, not only the one it joins.**
    #[test]
    fn retapping_a_lane_disarms_the_strip_it_left() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let bus = api::TrackTarget::Bus { id: bus_id };

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port_id = *state.ports().lock().keys().next().unwrap();
        let port = api::TrackTarget::Port { id: port_id };

        let lit = |target| match target {
            api::TrackTarget::Bus { id } => state.buses().lock().get(&id).map(|b| b.record),
            api::TrackTarget::Port { id } => state.ports().lock().get(&id).map(|p| p.record),
        };

        // Armed through the strip, which is the press on the mixer.
        state.set_strip_record(bus, true);
        assert_eq!(lit(bus), Some(true));

        let track_id = *state.tracks().lock().keys().next().unwrap();

        state.set_track_tap(track_id, Some(port), Insertion::PostFader, ChannelMap::AUTO);

        assert_eq!(lit(bus), Some(false), "the channel it left goes out");
        assert_eq!(lit(port), Some(true), "and the one it joined lights up");
    }

    /// A lane pointed at nothing arms nothing.
    #[test]
    fn disconnecting_a_lane_disarms_the_strip_it_was_on() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let bus = api::TrackTarget::Bus { id: bus_id };

        state.set_strip_record(bus, true);
        let track_id = *state.tracks().lock().keys().next().unwrap();

        state.set_track_tap(track_id, None, Insertion::PostFader, ChannelMap::AUTO);

        assert!(!state.buses().lock().get(&bus_id).unwrap().record);

        assert_eq!(
            state.tracks().lock().get(&track_id).map(|t| t.target),
            Some(None),
            "and the lane is still there, holding whatever is on it"
        );
    }

    /// **Narrowing a port keeps the rules on the channel it loses.**
    #[test]
    fn a_narrowed_port_keeps_the_rules_on_the_channel_it_lost() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Stereo, api::Signal::Audio);
        let port_id = *state.ports().lock().keys().next().unwrap();

        state.add_graph_link(port_id, 0, api::Rule::All { rules: Vec::new() });
        state.add_graph_link(port_id, 1, api::Rule::All { rules: Vec::new() });

        let channels = |state: &super::SharedState| {
            let links = state.graph_links().lock();
            let mut channels = links
                .values()
                .filter(|gl| gl.port == port_id)
                .map(|gl| gl.channel)
                .collect::<Vec<_>>();
            channels.sort_unstable();
            channels
        };

        assert_eq!(channels(&state), [0, 1]);

        state.set_port_kind(port_id, api::Kind::Mono);
        assert_eq!(channels(&state), [0, 1], "the rule survives the narrowing");

        state.set_port_kind(port_id, api::Kind::Stereo);
        assert_eq!(channels(&state), [0, 1], "and is there when it comes back");
    }

    /// **A strip going away detaches its lanes rather than taking them with
    /// it.**
    #[test]
    fn removing_a_strip_detaches_its_lanes_and_keeps_their_takes() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        let port_id = *state.ports().lock().keys().next().unwrap();
        let target = api::TrackTarget::Port { id: port_id };

        let track_id = state.add_track(Some(target), Insertion::PreFader).unwrap();
        let (_, snippet_id) = state.begin_recording(track_id, 0, 48_000, 1, 0).unwrap();

        state.remove_port(port_id);

        let tracks = state.tracks().lock();
        let track = tracks.get(&track_id).expect("the lane outlived the port");

        assert_eq!(track.target, None, "with nothing to tap");
        assert!(track.snippets.contains_key(&snippet_id), "and its take");
    }

    /// **A strip going away takes the feed pointed at it and nothing else.**
    #[test]
    fn a_strip_going_away_takes_the_feed_and_leaves_the_tap() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        state.add_port(
            api::Direction::Output,
            api::Kind::Stereo,
            api::Signal::Audio,
        );

        let mut ports = state.ports().lock().keys().copied().collect::<Vec<_>>();
        ports.sort();
        let (tap, feed) = (ports[0], ports[1]);

        let target = api::TrackTarget::Port { id: tap };
        let track_id = state.add_track(Some(target), Insertion::PreFader).unwrap();

        state.set_track_feed(
            track_id,
            Some(api::TrackFeed {
                target: api::TrackTarget::Port { id: feed },
                insertion: Insertion::PostFaderEffects,
            }),
        );

        state.remove_port(feed);

        {
            let tracks = state.tracks().lock();
            let track = tracks.get(&track_id).expect("the lane is still here");

            assert_eq!(track.target, Some(target), "still recording what it did");
            assert_eq!(track.feed, None, "and heard where it is recorded again");
            assert_eq!(
                track.feeds(),
                Some((target, Insertion::PreFader)),
                "which is the tap, at the tap's own point"
            );
        }

        // And the other way round: losing the tap leaves the lane with nothing to
        // record from.
        state.set_track_feed(
            track_id,
            Some(api::TrackFeed {
                target,
                insertion: Insertion::PostFader,
            }),
        );

        state.remove_port(tap);

        let tracks = state.tracks().lock();
        let track = tracks.get(&track_id).expect("the lane outlived the port");

        assert_eq!(track.target, None, "with nothing to tap");
        assert_eq!(track.feed, None, "and nothing to be heard through");
        assert_eq!(track.feeds(), None, "so nowhere to play at all");
    }

    /// **A strip's arm is worked out from its lanes at load, never read back.**
    #[test]
    fn a_strips_arm_is_derived_from_its_lanes_at_load() {
        let config = crate::config::Config::new();
        let bus_id = *config.buses.keys().next().unwrap();

        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        assert!(
            !state.buses().lock().get(&bus_id).unwrap().record,
            "no lane on it, so nothing is armed however the row read"
        );
    }

    /// **A removed take comes back, whole.**
    #[test]
    fn undo_brings_a_removed_take_back() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 1_000, 48_000, 2, 0)
            .unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let take = |state: &super::SharedState<'_>| {
            state
                .tracks()
                .lock()
                .get(&track_id)
                .and_then(|t| t.snippets.get(&snippet_id).cloned())
        };

        let was = take(&state).expect("a take");

        state.remove_snippet(snippet_id);
        assert!(take(&state).is_none(), "gone");

        assert!(state.undo(), "and there was a step to take");

        let back = take(&state).expect("back");
        assert_eq!(back.at, was.at);
        assert_eq!(back.offset(), was.offset());
        assert_eq!(back.len(), was.len());
        assert_eq!(back.recording_id(), was.recording_id());

        // And forward again, because a redo is the same list read the other way.
        assert!(state.redo());
        assert!(take(&state).is_none(), "removed again");
    }

    /// **A step is a gesture.** Moving a take is one press, so one press takes
    /// it back — and back to the lane it was on, not only the place.
    #[test]
    fn undo_puts_a_moved_take_back_where_and_where_it_was() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let first = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let second = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(first, 500, 48_000, 2, 0).unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let lane = || super::SharedState::track_of(&state.tracks().lock(), snippet_id);
        let at = || {
            state
                .tracks()
                .lock()
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.at))
        };

        state.move_snippet(snippet_id, 9_000, Some(second));
        assert_eq!(lane(), Some(second));
        assert_eq!(at(), Some(9_000));

        assert!(state.undo());
        assert_eq!(lane(), Some(first), "back on the lane it was on");
        assert_eq!(at(), Some(500), "and where it was");

        assert!(state.redo());
        assert_eq!(lane(), Some(second));
        assert_eq!(at(), Some(9_000));
    }

    /// **A cut is one step, not two.**
    #[test]
    fn undo_takes_a_cut_back_in_one_press() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let takes = || state.tracks().lock().get(&track_id).unwrap().snippets.len();

        assert_eq!(takes(), 1);
        state.cut_snippet(snippet_id, 2_000).expect("a cut");
        assert_eq!(takes(), 2, "two halves over one recording");

        assert!(state.undo());
        assert_eq!(takes(), 1, "one press puts both back");

        let whole = state.tracks().lock().get(&track_id).unwrap().snippets[&snippet_id].clone();
        assert_eq!(whole.len(), 4_800, "at its full length");
    }

    /// **A removed lane comes back with everything on it.**
    #[test]
    fn undo_brings_a_removed_lane_back_with_its_takes() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PreFader).unwrap();
        state.set_track_config(
            track_id,
            "name".parse().unwrap(),
            api::Value::from(String::from("Vocal")),
        );

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.remove_track(track_id);
        assert!(state.tracks().lock().get(&track_id).is_none());

        assert!(state.undo());

        let tracks = state.tracks().lock();
        let track = tracks.get(&track_id).expect("the lane came back");

        assert_eq!(track.name, "Vocal", "with what it was called");
        assert_eq!(track.target, Some(target), "and what it taps");
        assert_eq!(track.insertion, Insertion::PreFader);
        assert!(track.snippets.contains_key(&snippet_id), "and its takes");
    }

    /// **The history holds a recording on the disk.**
    #[test]
    fn a_history_holds_a_recording_on_the_disk() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
        state.name_recording(recording_id, "take.wav".to_string());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        assert!(state.snippet_files().contains("take.wav"), "on a lane");

        state.remove_snippet(snippet_id);

        assert!(
            state.snippet_files().contains("take.wav"),
            "and still, because a step can bring it back"
        );

        // Undone, so the take is back on the lane and the step ahead of the cursor
        // would remove it.
        assert!(state.undo());
        assert!(state.snippet_files().contains("take.wav"));
    }

    /// A new edit gives up whatever was ahead: a redo after it would be redoing
    /// something that no longer follows from where the model is.
    #[test]
    fn an_edit_discards_the_steps_ahead_of_it() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(track_id, 0, 48_000, 2, 0).unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.move_snippet(snippet_id, 1_000, None);
        assert!(state.undo(), "back to zero");
        assert!(state.redo(), "and forward again");
        assert!(state.undo(), "back once more");

        // A different edit from here.
        state.move_snippet(snippet_id, 7_000, None);
        assert!(!state.redo(), "nothing to go forward to");
    }

    /// **A take dragged across lanes leaves the one it was in.**
    #[test]
    fn a_take_moved_across_lanes_is_in_exactly_one() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let from = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let to = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(from, 0, 48_000, 2, 0).unwrap();

        let lane = || super::SharedState::track_of(&state.tracks().lock(), snippet_id);

        // A take still being written cannot travel: its ring belongs to the lane
        // it started in.
        state.move_snippet(snippet_id, 100, Some(to));
        assert_eq!(lane(), Some(from), "still open");

        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.move_snippet(snippet_id, 100, Some(to));
        assert_eq!(lane(), Some(to));

        let tracks = state.tracks().lock();
        assert!(!tracks[&from].snippets.contains_key(&snippet_id), "left");
        assert_eq!(tracks[&to].snippets[&snippet_id].at, 100, "and slid too");
    }

    /// A paste aimed at a lane lands there, and one aimed at a lane that has
    /// gone falls back to the lane the take was copied from rather than being
    /// swallowed.
    #[test]
    fn a_copy_lands_in_the_lane_it_is_aimed_at() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let from = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let to = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state.begin_recording(from, 0, 48_000, 2, 0).unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let lane = |id| super::SharedState::track_of(&state.tracks().lock(), id);

        let aimed = state.copy_snippet(snippet_id, 500, Some(to)).unwrap();
        assert_eq!(lane(aimed), Some(to));

        let gone = state
            .copy_snippet(snippet_id, 900, Some(api::TrackId::random()))
            .unwrap();

        assert_eq!(
            lane(gone),
            Some(from),
            "a lane that is not there is not a reason to lose the paste"
        );
    }

    #[test]
    fn plugin_setting_reports_only_real_value_changes() {
        let mut plugin = Plugin::new(PluginId::random(), PluginKind::Eq, Insertion::PreFader, 0);
        let key = "band[0].gain".parse::<ConfigKey>().unwrap();

        assert!(!plugin.set_setting(&key, &Value::f64(0.0)));
        assert!(plugin.set_setting(&key, &Value::f64(6.0)));
        assert!(!plugin.set_setting(&key, &Value::f64(6.0)));
    }

    /// A plugin carried onto a port it was already delivering to loses that tap,
    /// and only that one.
    #[test]
    fn a_tap_into_the_port_a_plugin_lands_on_is_dropped() {
        let elsewhere = PortId::new(20);
        let landing = PortId::new(21);

        let mut plugin = Plugin::new(
            PluginId::random(),
            PluginKind::Reverb,
            Insertion::PreFader,
            0,
        );
        plugin.taps = vec![
            PluginTap::new(1, elsewhere, ChannelMap::AUTO),
            PluginTap::new(2, landing, ChannelMap::AUTO),
        ];

        let to = ChainHost::Port { id: landing };
        plugin.taps.retain(|tap| super::tappable(to, *tap));

        assert_eq!(
            plugin.taps,
            [PluginTap::new(1, elsewhere, ChannelMap::AUTO)]
        );

        // A bus is not a port, so nothing it delivers can arrive back at itself.
        let mut plugin = Plugin::new(
            PluginId::random(),
            PluginKind::Reverb,
            Insertion::PreFader,
            0,
        );
        plugin.taps = vec![PluginTap::new(2, landing, ChannelMap::AUTO)];

        let to = ChainHost::Bus {
            id: api::BusId::new(1),
        };
        plugin.taps.retain(|tap| super::tappable(to, *tap));

        assert_eq!(plugin.taps.len(), 1);
    }

    /// A plugin is built from what was stored for it, and what was stored may
    /// name an output this build no longer has.
    #[test]
    fn an_output_this_build_does_not_have_is_dropped() {
        let port = PortId::new(20);

        let plugin = Plugin::from_state(
            PluginId::random(),
            // An equalizer declares its main output and nothing else.
            PluginKind::Eq,
            Insertion::PreFader,
            0,
            true,
            Default::default(),
            api::Sidechain::NONE,
            7,
            true,
            vec![
                PluginTap::new(0, port, ChannelMap::AUTO),
                PluginTap::new(7, port, ChannelMap::AUTO),
            ],
        );

        assert_eq!(plugin.output, 0);
        assert_eq!(plugin.taps, [PluginTap::new(0, port, ChannelMap::AUTO)]);
    }

    #[test]
    fn plugin_drop_gaps_reorder_and_cross_the_fader() {
        let [a, b, c, d] = std::array::from_fn(|_| PluginId::random());
        let mut chain = vec![
            Plugin::new(a, PluginKind::Eq, Insertion::PreFader, 0),
            Plugin::new(b, PluginKind::Compressor, Insertion::PreFader, 1),
            Plugin::new(c, PluginKind::Expander, Insertion::PostFader, 2),
            Plugin::new(d, PluginKind::Eq, Insertion::PostFader, 3),
        ];

        // The position names the visible gap before the dragged plugin is
        // removed, so gap 2 moves the first pre-fader effect after the second.
        assert!(place_plugin(&mut chain, a, Insertion::PreFader, 2));
        assert_eq!(
            chain
                .iter()
                .filter(|plugin| !plugin.insertion.is_post_fader())
                .map(|plugin| plugin.id)
                .collect::<Vec<_>>(),
            [b, a]
        );

        // Crossing the fader places the effect at the exact destination gap.
        assert!(place_plugin(&mut chain, b, Insertion::PostFader, 1));
        assert_eq!(
            chain
                .iter()
                .filter(|plugin| plugin.insertion.is_post_fader())
                .map(|plugin| plugin.id)
                .collect::<Vec<_>>(),
            [c, b, d]
        );
        assert_eq!(
            chain.iter().map(|plugin| plugin.order).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );

        // Either gap touching the dragged effect means it stays in place.
        assert!(!place_plugin(&mut chain, b, Insertion::PostFader, 1));
        assert!(!place_plugin(&mut chain, b, Insertion::PostFader, 2));
    }

    #[test]
    fn atomic_meter_round_trips() {
        const LEVELS: &[f32] = &[0.0, 0.5, 1.0, 2.5, f32::MIN_POSITIVE, f32::MAX];

        // Both channels pack into one word with the MIDI reading beside it, so the
        // third must not disturb the pair it rides with.
        for &left in LEVELS {
            for &right in LEVELS {
                let midi = right;
                let levels = MeterLevels { left, right, midi };

                let cell = AtomicMeter::shared(levels);
                assert_eq!(cell.load().left.to_bits(), left.to_bits());
                assert_eq!(cell.load().right.to_bits(), right.to_bits());
                assert_eq!(cell.load().midi.to_bits(), midi.to_bits());

                let cell = AtomicMeter::shared(MeterLevels::default());
                cell.store(levels);
                assert_eq!(cell.load().left.to_bits(), left.to_bits());
                assert_eq!(cell.load().right.to_bits(), right.to_bits());
                assert_eq!(cell.load().midi.to_bits(), midi.to_bits());
            }
        }
    }

    fn assert_round_trip(state: State) {
        let cell = AtomicState::shared(state);
        let got = cell.load();
        assert_eq!(got.gain.to_bits(), state.gain.to_bits());
        assert_eq!(got.mute, state.mute);
        assert_eq!(got.solo, state.solo);
        assert_eq!(got.solo_safe, state.solo_safe);

        // Also exercise the store path with a fresh cell.
        let cell = AtomicState::shared(State::default());
        cell.store(state);
        let got = cell.load();
        assert_eq!(got.gain.to_bits(), state.gain.to_bits());
        assert_eq!(got.mute, state.mute);
        assert_eq!(got.solo, state.solo);
        assert_eq!(got.solo_safe, state.solo_safe);
    }

    #[test]
    fn atomic_state_round_trips_all_flag_combinations() {
        for mute in [false, true] {
            for solo in [false, true] {
                for solo_safe in [false, true] {
                    assert_round_trip(State {
                        gain: 0.5,
                        mute,
                        solo,
                        solo_safe,
                    });
                }
            }
        }
    }

    #[test]
    fn atomic_state_round_trips_gain_values() {
        for &gain in &[0.0f32, 1.0, 0.333, 2.5, f32::MIN_POSITIVE, f32::MAX] {
            assert_round_trip(State {
                gain,
                mute: true,
                ..State::default()
            });
        }
    }

    #[test]
    fn atomic_state_flags_do_not_corrupt_gain() {
        // The flag bits live above the 32-bit gain, so setting them must never
        // alter the recovered gain.
        let base = State {
            gain: 0.75,
            ..State::default()
        };

        let both = State {
            gain: 0.75,
            mute: true,
            solo: true,
            solo_safe: true,
        };

        assert_eq!(
            AtomicState::shared(base).load().gain.to_bits(),
            AtomicState::shared(both).load().gain.to_bits()
        );
    }
}

#[cfg(test)]
mod plugin_levels_tests {
    use super::AtomicPluginLevels;

    /// The four figures survive being packed together and come back apart in the
    /// right order.
    #[test]
    fn every_figure_round_trips_into_its_own_slot() {
        let cell = AtomicPluginLevels::shared();

        // Deliberately all different, and in an order that would be caught if
        // any two slots were swapped.
        cell.store(-6.0, -9.5, -3.25, -21.75);

        let levels = cell.load();

        assert!((levels.input - -6.0).abs() < 0.01, "input {}", levels.input);
        assert!(
            (levels.output - -9.5).abs() < 0.01,
            "output {}",
            levels.output
        );
        assert!(
            (levels.detector - -3.25).abs() < 0.01,
            "detector {}",
            levels.detector
        );

        // Reduction is the difference the curve makes at the detector, derived
        // rather than stored so it cannot disagree with the point it is drawn
        // between.
        assert!(
            (levels.reduction - (-21.75 - -3.25)).abs() < 0.02,
            "reduction {}",
            levels.reduction
        );
    }

    /// A level past the end of the scale is pinned to it rather than folded to
    /// the other end, which is what wrapping would do to a meter.
    #[test]
    fn a_level_off_the_scale_is_pinned_rather_than_wrapped() {
        let cell = AtomicPluginLevels::shared();

        cell.store(f32::NEG_INFINITY, 1.0e9, f32::NAN, dsp::SILENCE_DB);

        let levels = cell.load();

        assert!(levels.input < 0.0, "input wrapped to {}", levels.input);
        assert!(levels.output > 0.0, "output wrapped to {}", levels.output);
        assert!(
            levels.detector < 0.0,
            "detector wrapped to {}",
            levels.detector
        );
    }

    /// **A route between a MIDI end and an audio one is refused, not stored.**
    #[test]
    fn a_route_between_the_two_signals_is_refused() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        state.add_port(api::Direction::Output, api::Kind::Mono, api::Signal::Midi);
        state.add_bus(api::Kind::Mono, api::Signal::Midi);

        // The shipped desk is all audio, so the two added above are found by
        // what they are rather than by position.
        let (audio_in, midi_out) = {
            let ports = state.ports().lock();

            let audio_in = ports
                .values()
                .find(|p| p.direction == api::Direction::Input && !p.signal.is_midi())
                .map(|p| p.id)
                .unwrap();

            let midi_out = ports
                .values()
                .find(|p| p.signal.is_midi())
                .map(|p| p.id)
                .unwrap();

            (audio_in, midi_out)
        };

        let midi_bus = *state
            .buses()
            .lock()
            .iter()
            .find(|(_, b)| b.signal.is_midi())
            .map(|(id, _)| id)
            .unwrap();

        // An audio input into a MIDI bus, and an audio input straight to a MIDI
        // output: neither is a route.
        state.set_bus_input_channels(midi_bus, audio_in, api::ChannelMap::AUTO);
        state.set_port_output_channels(audio_in, midi_out, api::ChannelMap::AUTO);

        assert!(
            state
                .buses()
                .lock()
                .get(&midi_bus)
                .is_none_or(|b| b.inputs.is_empty()),
            "an audio source was stored as a send into a MIDI bus"
        );

        assert!(
            state
                .ports()
                .lock()
                .get(&audio_in)
                .is_none_or(|p| p.outputs.is_empty()),
            "an audio source was stored as a direct out into a MIDI port"
        );

        // And the MIDI bus into the MIDI port is, which is what makes the two
        // above a refusal rather than everything being refused.
        state.set_bus_output_channels(midi_bus, midi_out, api::ChannelMap::AUTO);

        assert!(
            state
                .buses()
                .lock()
                .get(&midi_bus)
                .is_some_and(|b| b.outputs.contains_key(&midi_out)),
            "a MIDI bus could not reach a MIDI port"
        );
    }
}
