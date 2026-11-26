use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::mem;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{
    BusId, Carries, ChainHost, ChainPorts, Channel, ChannelMap, ConfigField, ConfigKey,
    ControlTarget, DcaId, DcaTarget, DesktopTarget, Direction, GlobalId, GraphConfig, GraphLinkId,
    Insertion, KeySource, Kind, MeterLevels, MeterTaps, PluginId, PluginKey, PluginKind, PluginTap,
    PluginWidth, Polarity, PortId, ProjectId, RecordingId, Rule, SampleTarget, SessionId,
    SnippetId, Style, TapTarget, TrackId, TrackTarget, Value, ValueExt,
};
use musli::{Decode, Encode};
use musli_web::api::ChannelId;
use parking_lot::{Mutex, MutexGuard};
use slab::Slab;

fn read_latency_config(value: Option<&Value>) -> api::LatencyConfig {
    let Some(value) = value else {
        return api::LatencyConfig::default();
    };
    match api::LatencyConfig::decode(value) {
        Some(config) => config,
        None => {
            tracing::warn!("Ignoring unsupported latency configuration");
            api::LatencyConfig::default()
        }
    }
}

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
fn keyable(host: ChainHost, source: KeySource) -> KeySource {
    match host {
        ChainHost::Port { id } if id == source.port => KeySource::NONE,
        _ if !source.is_keyed() => KeySource::NONE,
        _ => source,
    }
}

/// Reject feedback into the host port. Only input-port chains may tap buses:
/// bus mixing follows input processing, and later chains have no buffered block
/// to deliver in the same cycle. Read `hosted_on` before acquiring the plugins
/// lock to preserve lock order.
fn tappable(host: ChainHost, tap: PluginTap, hosted_on: Option<Direction>) -> bool {
    match tap.to {
        TapTarget::Port { id } => !matches!(host, ChainHost::Port { id: on } if on == id),
        TapTarget::Bus { .. } => {
            matches!(host, ChainHost::Port { .. }) && hosted_on == Some(Direction::Input)
        }
    }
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
    pub(super) fn from_inner(inner: Arc<Inner>) -> Self {
        Self { inner }
    }

    #[cfg(test)]
    pub(crate) fn from_config(config: &Config, storage: Arc<dyn crate::Storage>) -> Result<Self> {
        Self::for_fixture(config, storage, crate::testing::PEAKS.into())
    }

    pub(crate) fn for_fixture(
        config: &Config,
        storage: Arc<dyn crate::Storage>,
        peaks_directory: std::path::PathBuf,
    ) -> Result<Self> {
        Self::from_config_with_logging(
            config,
            storage,
            peaks_directory,
            Arc::new(logging::Memory::new()),
        )
    }

    /// Construct shared state with explicit take storage and client-visible logs.
    pub(crate) fn from_config_with_logging(
        config: &Config,
        storage: Arc<dyn crate::Storage>,
        peaks_directory: std::path::PathBuf,
        logging: Arc<dyn logging::Log>,
    ) -> Result<Self> {
        logging.set_level(
            config
                .config
                .get(&api::ServerConfig::KEY)
                .and_then(api::ServerConfig::decode)
                .and_then(|config| config.level),
        );

        let stored_tracks = config
            .config
            .get(&api::TracksConfig::KEY)
            .and_then(api::TracksConfig::decode);

        let peaks_folder = crate::tracks::PeaksFolder {
            pinned: None,
            fallback: peaks_directory,
        };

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
            let mut bus = b.to_shared();

            for (&port, data) in &b.inputs {
                bus.inputs.insert(port, data.to_shared());
            }

            for (&port, data) in &b.outputs {
                bus.outputs.insert(port, data.to_shared());
            }

            buses.insert(bus.id, bus);
        }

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

        let this = Self {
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
                persist_problem: Mutex::new(None),
                graph_rate: AtomicU32::new(0),
                graph_quantum: AtomicU32::new(0),
                graph_config: Mutex::new(
                    config
                        .config
                        .get(&GraphConfig::KEY)
                        .and_then(GraphConfig::decode)
                        .unwrap_or_default(),
                ),
                latency_config: Mutex::new(read_latency_config(
                    config.config.get(&api::LatencyConfig::KEY),
                )),
                device_periods: Mutex::new(
                    config
                        .config
                        .get(&api::DevicePeriods::KEY)
                        .and_then(api::DevicePeriods::decode)
                        .unwrap_or_default(),
                ),
                graph_clock: Mutex::new(GraphClock::default()),
                port_latency: Mutex::new(Vec::new()),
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
                heard: broadcast::Sender::new(256),
                telling: broadcast::Sender::new(256),
                told: Mutex::new(Vec::new()),
                monitor: Mutex::new(super::Monitor::new()),
                virtual_inject: Mutex::new(super::virtual_instrument::Inject::default()),
                auditions: Mutex::new(Vec::new()),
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
                retired_take_players: Mutex::new(Vec::new()),
                undo: Mutex::new(History::default()),
                recordings: Mutex::new(
                    config
                        .recordings
                        .values()
                        .map(|r| (r.id, r.to_shared()))
                        .collect(),
                ),
                projects: Mutex::new(
                    config
                        .projects
                        .values()
                        .map(|p| (p.id, p.to_shared()))
                        .collect(),
                ),
                project_folders: Mutex::new(config.project_folders.clone()),
                library_folders: Mutex::new(config.library_folders.clone()),
                // Only a project the desk still has: one removed while this was
                // down is nothing to name, and dropping it here keeps that out
                // of every reader rather than in each one.
                current_project: Mutex::new(
                    config
                        .config
                        .get(&api::CurrentProjectConfig::KEY)
                        .and_then(api::CurrentProjectConfig::decode)
                        .map(|stored| stored.project)
                        .filter(|id| config.projects.contains_key(id)),
                ),
                recording_problems: Mutex::new(HashMap::new()),
                note_revision: AtomicU64::new(0),
                note_work: tokio::sync::Mutex::new(()),
                stepping: tokio::sync::Mutex::new(()),
                transport: Arc::new(Transport::default()),
                exchange: Arc::new(crate::tracks::Exchange::default()),
                live_peaks: Mutex::new(HashMap::new()),
                compressions: Mutex::new(Vec::new()),
                recording_operations: Arc::default(),
                commanding: Mutex::new(()),
                tracks_directory: Mutex::new(std::path::PathBuf::new()),
                tracks_pinned: std::sync::atomic::AtomicBool::new(false),
                peaks_directory: Mutex::new(peaks_folder.resolve(stored_tracks.as_ref())),
                peaks_folder: Mutex::new(peaks_folder),
                library_work: crate::tracks::library_files::Work::default(),
                storage: Mutex::new(storage),
                logging,
                db: Mutex::new(None),
                clients: Mutex::new(Slab::new()),
            }),
        };

        this.shared().publish_virtual_instrument();

        Ok(this)
    }

    /// Get a reference to the shared state, for a change livemix is making by
    /// itself. See [`SharedClient::shared`].
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState::new(&self.inner, ChannelId::NONE)
    }

    /// Attribute background work to its original request without owning a client.
    pub(crate) fn shared_from(&self, origin: ChannelId) -> SharedState<'_> {
        SharedState::new(&self.inner, origin)
    }

    /// Where the audio thread and the disk side hand each other ring buffers.
    #[inline]
    pub(crate) fn exchange(&self) -> Arc<crate::tracks::Exchange> {
        self.inner.exchange.clone()
    }

    /// Wire up the database, once it and this both exist. See
    /// [`SharedState::db`].
    #[inline]
    pub(crate) fn set_db(&self, db: crate::Db) {
        *self.inner.db.lock() = Some(db);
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
    /// Take detached players so the track worker can release those no backend
    /// playback cursor still holds.
    pub(crate) fn take_retired_take_players(&self) -> Vec<Arc<crate::tracks::player::Player>> {
        mem::take(&mut *self.inner.retired_take_players.lock())
    }

    /// Keep a detached player until a later track-worker pass sees that all
    /// backend playback cursors have gone away.
    pub(crate) fn retain_retired_take_players(
        &self,
        players: impl IntoIterator<Item = Arc<crate::tracks::player::Player>>,
    ) {
        self.inner.retired_take_players.lock().extend(players);
    }

    /// **Whether a configuration write is the newest this client has sent for
    /// this key**, recording it where it is.
    pub(crate) fn config_write_is_current(
        &self,
        client: usize,
        scope: api::ConfigScope,
        key: ConfigKey,
        seq: u64,
    ) -> bool {
        let mut held = self.inner.config_seq.lock();

        match held.get(&(client, scope, key)) {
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
        self.stage_for(&event);
        self.inner.notify(self.origin, event);
    }

    /// Stage what the audio thread will adopt on hearing `event`, if it is
    /// about a chain. See [`SharedState::stage_chain`].
    fn stage_for(&self, event: &ClientEvent) {
        if let ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) = *event {
            self.stage_chain(host);
        }
    }

    /// Report a change to the web frontends and to persistence, but not to the
    /// audio backend. For something the backend itself worked out and is only
    /// reporting, which telling it again would ask it to work out once more.
    #[inline]
    pub(super) fn notify_observers(&self, event: ClientEvent) {
        self.restate_arrangement(&event);
        self.inner.notify_observers(self.origin, event);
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
        let notes = self.inner.note_revision.load(Ordering::Relaxed);
        let tracks = self.inner.tracks.lock();

        let Some(track) = tracks.get(&track_id) else {
            return;
        };

        track
            .arrangement
            .store(arrangement_of(&track.snippets, notes), Ordering::Relaxed);
    }

    /// Publish what every lane plays, which is what a note edit asks for: the
    /// same recording can be on more than one lane, and each of them is now
    /// playing something else.
    pub(crate) fn restate_lanes(&self) {
        let notes = self.inner.note_revision.load(Ordering::Relaxed);
        let tracks = self.inner.tracks.lock();

        for track in tracks.values() {
            track
                .arrangement
                .store(arrangement_of(&track.snippets, notes), Ordering::Relaxed);
        }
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
        self.stage_for(&event);
        self.inner.notify(ChannelId::NONE, event);
    }

    /// **The same state, reporting as the desk rather than as whoever asked.**
    /// A browser drops any event stamped with its own channel, because it has
    /// already drawn what it asked for - so a change it did *not* predict has
    /// to come back unattributed or it never arrives at all. Reach for this
    /// where one request makes the desk decide something else.
    #[inline]
    pub(crate) fn as_desk(&self) -> SharedState<'_> {
        SharedState::new(self.inner, ChannelId::NONE)
    }

    /// **[`as_desk`] when a request left the answer to the desk, and whoever
    /// asked otherwise.** A write that named its own value is already on the
    /// asking client's screen and stays attributed, so its echo goes on being
    /// suppressed; a sentinel is the one the client held back, so the point
    /// resolved for it has to arrive as the desk's.
    ///
    /// [`as_desk`]: SharedState::as_desk
    #[inline]
    pub(crate) fn answering(&self, resolved: bool) -> SharedState<'_> {
        let origin = if resolved {
            ChannelId::NONE
        } else {
            self.origin
        };

        SharedState::new(self.inner, origin)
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

    /// Both ends of the queue a strike on the virtual instrument is written
    /// into and a cycle reads out of; see [`super::virtual_instrument`].
    #[inline]
    pub(crate) fn inner_virtual_inject(&self) -> &Mutex<super::virtual_instrument::Inject> {
        &self.inner.virtual_inject
    }

    /// Pass one message on to whatever links are listening.
    #[inline]
    pub(crate) fn heard(&self, controller: api::ControllerId, data: &[u8]) {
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

    /// Set one application-level JSON configuration value.
    pub(crate) fn set_config(&self, key: ConfigKey, value: Value) {
        self.set_config_inner(key, value, self.origin);
    }

    fn set_config_inner(&self, key: ConfigKey, value: Value, origin: ChannelId) {
        let mut moved_peaks = false;

        {
            let mut config = self.inner.config.lock();

            if config.get(&key) == Some(&value) {
                return;
            }

            if key == GraphConfig::KEY {
                *self.inner.graph_config.lock() = GraphConfig::decode(&value).unwrap_or_default();
            }

            if key == api::LatencyConfig::KEY {
                *self.inner.latency_config.lock() = read_latency_config(Some(&value));
            }

            if key == api::DevicePeriods::KEY {
                *self.inner.device_periods.lock() =
                    api::DevicePeriods::decode(&value).unwrap_or_default();
            }

            if key == api::SoloConfig::KEY {
                *self.inner.solo_config.lock() =
                    api::SoloConfig::decode(&value).unwrap_or_default();
            }

            if key == api::ServerConfig::KEY {
                self.inner
                    .logging
                    .set_level(api::ServerConfig::decode(&value).and_then(|config| config.level));
            }

            if key == api::TracksConfig::KEY {
                moved_peaks = self.resolve_peaks_directory(api::TracksConfig::decode(&value));
            }

            config.insert(key, value);
        }

        self.inner.notify(origin, ClientEvent::ConfigChanged(key));

        // Told with no origin: the client that changed the setting cannot
        // work out the folder by itself, so it must not skip this as its own.
        if moved_peaks {
            self.inner
                .notify(ChannelId::NONE, ClientEvent::TransportChanged);
        }
    }

    /// Forget one application-level configuration value.
    pub(crate) fn remove_config(&self, key: ConfigKey) {
        let mut moved_peaks = false;

        {
            let mut config = self.inner.config.lock();
            if config.remove(&key).is_none() {
                return;
            }
            if key == api::LatencyConfig::KEY {
                *self.inner.latency_config.lock() = api::LatencyConfig::default();
            }
            if key == api::ServerConfig::KEY {
                self.inner.logging.set_level(None);
            }
            if key == api::TracksConfig::KEY {
                moved_peaks = self.resolve_peaks_directory(None);
            }
        }

        self.notify(ClientEvent::ConfigRemoved(key));

        // Told with no origin: the client that changed the setting cannot
        // work out the folder by itself, so it must not skip this as its own.
        if moved_peaks {
            self.inner
                .notify(ChannelId::NONE, ClientEvent::TransportChanged);
        }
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

    #[inline]
    pub(crate) fn update_client_samples<'s>(
        &self,
        samples: impl IntoIterator<Item = (&'s SampleTarget, MeterLevels)> + Clone,
    ) {
        self.inner
            .each_live_client(|client| client.update_samples(samples.clone()));
    }

    #[inline]
    pub(crate) fn update_client_spectra(&self, source: &SpectraFrame) {
        self.inner
            .each_live_client(|client| client.publish_spectra(source));
    }

    #[inline]
    pub(crate) fn update_timings(&self, update: Timings) {
        if let Some(mut timings) = self.inner.timings.try_lock() {
            *timings = update;
        }

        let devices = self.inner.device_health.try_lock().map(|open| open.clone());

        if let Some(mut history) = self.inner.timings_history.try_lock() {
            if history.samples.len() >= TIMINGS_HISTORY {
                history.samples.pop_front();
                history.first += 1;
            }

            let health = update.health.since(&history.health);
            history.health = update.health;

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

    /// Say whether saving configuration to disk is currently failing, and
    /// roughly why. `None` once a save has succeeded again. Answers with
    /// whatever this replaced, so a caller can tell a fresh problem, or one
    /// that changed kind, from a retry repeating what it already said.
    #[inline]
    pub(crate) fn set_persist_problem(
        &self,
        problem: Option<api::PersistProblem>,
    ) -> Option<api::PersistProblem> {
        mem::replace(&mut *self.inner.persist_problem.lock(), problem)
    }

    /// Whether saving configuration to disk is currently failing, and
    /// roughly why, as it last said.
    #[inline]
    pub(crate) fn persist_problem(&self) -> Option<api::PersistProblem> {
        *self.inner.persist_problem.lock()
    }

    /// **Mark `recording_id` broken because a live take's own start, write,
    /// or finish just failed** -- disk full, EIO, permission, anything the
    /// disk side of recording can hit that a cheap file-exists check would
    /// not catch. Answers with whatever this replaces, the same way
    /// [`Self::set_persist_problem`] does, so a caller can tell a fresh
    /// failure from a retry still failing the same way.
    #[inline]
    pub(crate) fn set_recording_problem(
        &self,
        recording_id: RecordingId,
        problem: Option<api::ActionRefusal>,
    ) -> Option<api::ActionRefusal> {
        match problem {
            Some(problem) => self
                .inner
                .recording_problems
                .lock()
                .insert(recording_id, problem),
            None => self.inner.recording_problems.lock().remove(&recording_id),
        }
    }

    /// Whatever [`Self::set_recording_problem`] last recorded for
    /// `recording_id`, checked whenever it syncs -- see
    /// `crate::web::recording_event`.
    #[inline]
    pub(crate) fn recording_problem(
        &self,
        recording_id: RecordingId,
    ) -> Option<api::ActionRefusal> {
        self.inner
            .recording_problems
            .lock()
            .get(&recording_id)
            .copied()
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

    pub(crate) fn latency_config(&self) -> api::LatencyConfig {
        self.inner.latency_config.lock().clone()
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
        *self.inner.graph_clock.lock()
    }

    /// Publish what the audio backend has worked out about every port's
    /// latency.
    #[inline]
    pub(crate) fn set_port_latency(&self, latency: Vec<api::PortLatency>) {
        *self.inner.port_latency.lock() = latency;
    }

    /// What the audio backend last worked out about every port's latency.
    #[inline]
    pub(crate) fn port_latency(&self) -> Vec<api::PortLatency> {
        self.inner.port_latency.lock().clone()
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

    /// Which signals a port can accept, independent of its current sources.
    fn port_offers(&self, port: PortId) -> Option<Carries> {
        self.inner
            .ports
            .lock()
            .get(&port)
            .map(|p| Carries::configured(p.kind, p.midi_enabled))
    }

    /// A direct route needs at least one signal both existing ends support.
    fn wires_agree(&self, from: PortId, to: PortId) -> bool {
        matches!(
            (self.port_offers(from), self.port_offers(to)),
            (Some(from), Some(to)) if from.audio && to.audio || from.events && to.events
        )
    }

    /// Set the volume for a port.
    pub(crate) fn update_state(&self, target: ControlTarget, mut f: impl FnMut(&mut State)) {
        let mut changed = false;

        let exclusive = self.solo_config().exclusive;

        {
            let mut ports = self.inner.ports.lock();
            let mut buses = self.inner.buses.lock();
            let mut dcas = self.inner.dcas.lock();

            let mut engaged = false;

            match target {
                ControlTarget::Port { id } => {
                    if let Some(port) = ports.get_mut(&id) {
                        f(&mut port.state);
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
                ControlTarget::Dca { id } => {
                    if let Some(dca) = dcas.get_mut(&id) {
                        f(&mut dca.state);
                        dca.control.store(dca.state);
                        engaged = dca.state.solo;
                        changed = true;
                    }
                }
            }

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

        if changed {
            self.mark_state_dirty();
        }
    }

    /// Every strip the desktop is being offered, in the order the surface draws
    /// them, with what its fader is doing.
    ///
    /// **A port of notes is never one of them**, whatever its row says. What
    /// the desktop is handed is a volume slider, and a MIDI port has no level
    /// for one to move - which is why the strip's dialog draws no switch for
    /// it. A desk that stored the flag before there was a MIDI axis at all
    /// would otherwise keep the port in the panel with nowhere left to take it
    /// out. A bus is not asked: it takes whichever half a source gives it, so
    /// one made for notes may be carrying samples by the time the panel opens.
    pub(crate) fn desktop_controls(&self) -> Vec<DesktopControl> {
        let mut out = Vec::new();

        fn group(out: &mut [DesktopControl]) {
            out.sort_by_key(|c| (c.order, c.target));
        }

        for port in self
            .inner
            .ports
            .lock()
            .values()
            .filter(|p| p.desktop && p.kind.channels() != 0)
        {
            out.push(DesktopControl {
                target: DesktopTarget::Port { id: port.id },
                order: port.order,
                name: port.name.clone(),
                state: port.state,
                direction: Some(port.direction),
                disconnectable: port.disconnectable,
                connected: port.connected,
            });
        }

        // Inputs before outputs, each in its own order: an input and an output
        // may share a name, and a panel lists them under separate headings.
        let ports = out.len();
        out.sort_by_key(|c| {
            (
                c.direction != Some(api::Direction::Input),
                c.order,
                c.target,
            )
        });

        for bus in self.inner.buses.lock().values().filter(|b| b.desktop) {
            out.push(DesktopControl {
                target: DesktopTarget::Bus { id: bus.id },
                order: bus.order,
                name: bus.name.clone(),
                state: bus.state,
                direction: None,
                disconnectable: false,
                connected: true,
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
                direction: None,
                disconnectable: false,
                connected: true,
            });
        }

        group(&mut out[buses..]);
        out
    }

    /// Add a port rule wiring one channel of a livemix port to whatever the
    /// rule names out in the graph.
    pub(crate) fn add_graph_link(&self, port: PortId, channel: u32, rule: Rule) {
        self.add_graph_link_target(port, api::LinkTarget::Port { channel }, rule);
    }

    /// Add a persistent link between a livemix port and what a rule names out
    /// in the graph: a port rule on one channel, or a device rule over the
    /// strip's audio.
    pub(crate) fn add_graph_link_target(
        &self,
        port: PortId,
        target: api::LinkTarget,
        rule: Rule,
    ) -> Option<GraphLinkId> {
        let id = GraphLinkId::random();
        {
            let ports = self.inner.ports.lock();

            let Some(p) = ports.get(&port) else {
                tracing::warn!(
                    ?port,
                    "Asked for a persistent link on a port that does not exist"
                );
                return None;
            };

            match target {
                api::LinkTarget::Port { channel } => {
                    if channel as usize >= p.kind.channels() + usize::from(p.midi_enabled) {
                        tracing::warn!(
                            ?port,
                            channel,
                            "Asked for a persistent link on a channel the port does not have"
                        );
                        return None;
                    }
                }
                api::LinkTarget::Node { .. } => {
                    if p.kind.channels() == 0 {
                        tracing::warn!(?port, "Asked for a device rule on a strip without audio");
                        return None;
                    }
                }
            }

            self.inner.graph_links.lock().insert(
                id,
                GraphLink {
                    port,
                    target,
                    direction: p.direction,
                    rule,
                    enabled: true,
                    exclusive: false,
                    failed: false,
                    links_itself: false,
                    also_linked: Vec::new(),
                },
            );
        }

        self.notify_created(ClientEvent::GraphLinkUpdated(port, id));
        Some(id)
    }

    /// Change how a device rule spreads its devices over its strip.
    pub(crate) fn set_graph_link_layout(&self, id: GraphLinkId, layout: api::Layout) {
        let moved = {
            let mut graph_links = self.inner.graph_links.lock();

            let Some(gl) = graph_links.get_mut(&id) else {
                return;
            };

            let api::LinkTarget::Node { layout: current } = &mut gl.target else {
                tracing::warn!(?id, "Asked to lay out a port rule");
                return;
            };

            (*current != layout).then(|| {
                *current = layout;
                gl.port
            })
        };

        if let Some(port) = moved {
            self.notify(ClientEvent::GraphLinkUpdated(port, id));
        }
    }

    /// **Turn what a device rule wires for one device into port rules**,
    /// toggling the `(strip channel, device port)` wires named on the way.
    /// The port rules take the device over on this strip; the device rule is
    /// removed where it named this device and nothing else, and otherwise
    /// stays for the devices it still reaches. Refused where the device is not
    /// there, or where a wider rule would be left with nothing written. Every
    /// change is reported as the desk's: the browser that asked could not
    /// have drawn any of it ahead of time.
    pub(crate) fn remap_graph_link(
        &self,
        id: GraphLinkId,
        node: GlobalId,
        toggle: &[(u32, GlobalId)],
    ) {
        let (graph_node, node_ports) = {
            let graph_ports = self.inner.graph_ports.lock();
            let graph_nodes = self.inner.graph_nodes.lock();

            let Some(graph_node) = graph_nodes.get(&node).cloned() else {
                tracing::warn!(
                    ?id,
                    ?node,
                    "Asked to remap a rule onto a device that is not there"
                );
                return;
            };

            let node_ports = graph_ports
                .values()
                .filter(|p| p.node == node)
                .cloned()
                .collect::<Vec<_>>();

            (graph_node, node_ports)
        };

        let Some(node_name) = graph_node.name().map(str::to_owned) else {
            return;
        };

        let node_ports = node_ports.iter().collect::<Vec<_>>();

        let (port, written, removed) = {
            let ports = self.inner.ports.lock();
            let mut graph_links = self.inner.graph_links.lock();

            let Some(gl) = graph_links.get(&id) else {
                return;
            };

            let api::LinkTarget::Node { .. } = gl.target else {
                tracing::warn!(?id, "Asked to remap a port rule");
                return;
            };

            let port = gl.port;
            let direction = gl.direction;
            let exact = gl.rule == Rule::equals("node.name", node_name.as_str());

            let Some(width) = ports.get(&port).map(|p| p.kind.channels()) else {
                return;
            };

            let mut ordered = graph_links.iter().collect::<Vec<_>>();
            ordered.sort_by_key(|(id, _)| **id);
            let links = ordered
                .iter()
                .map(|(id, gl)| gl.crossing(**id))
                .collect::<Vec<_>>();

            let mut wired =
                api::crossing::device_wires(&links, port, width, &graph_node, &node_ports)
                    .into_iter()
                    .filter(|wire| wire.link == id)
                    .map(|wire| (wire.channel, wire.ext))
                    .collect::<Vec<_>>();

            let facing = api::crossing::device_channels(&node_ports, direction);

            for &(channel, ext) in toggle {
                if channel as usize >= width || !facing.iter().any(|p| p.id == ext) {
                    continue;
                }

                if let Some(at) = wired.iter().position(|w| *w == (channel, ext)) {
                    wired.remove(at);
                } else {
                    wired.push((channel, ext));
                }
            }

            if wired.is_empty() && !exact {
                tracing::warn!(
                    ?id,
                    ?node,
                    "Refused a remap that would leave nothing written"
                );
                return;
            }

            let mut written = Vec::new();

            for (channel, ext) in wired {
                let Some(name) = facing.iter().find(|p| p.id == ext).and_then(|p| p.name()) else {
                    continue;
                };

                let new = GraphLinkId::random();
                graph_links.insert(
                    new,
                    GraphLink {
                        port,
                        target: api::LinkTarget::Port { channel },
                        direction,
                        rule: Rule::all([
                            Rule::equals("node.name", node_name.as_str()),
                            Rule::equals("port.name", name),
                        ]),
                        enabled: true,
                        exclusive: false,
                        failed: false,
                        links_itself: false,
                        also_linked: Vec::new(),
                    },
                );
                written.push(new);
            }

            let removed = exact && graph_links.remove(&id).is_some();

            if removed {
                self.discard_unrouted_virtual_inject(&ports, &graph_links);
            }

            (port, written, removed)
        };

        for new in written {
            self.notify_created(ClientEvent::GraphLinkUpdated(port, new));
        }

        if removed {
            self.notify_created(ClientEvent::GraphLinkRemoved(port, id));
        }
    }

    /// Remove a persistent graph link.
    pub(crate) fn remove_graph_link(&self, id: GraphLinkId) {
        self.remove_graph_link_with(id, || {});
    }

    // The callback lets the concurrency guard pause at the actual mutation,
    // before retiring its source, without a global test hook or timed race.
    pub(super) fn remove_graph_link_with(&self, id: GraphLinkId, changed: impl FnOnce()) {
        let gl = {
            let ports = self.inner.ports.lock();
            let mut links = self.inner.graph_links.lock();
            let Some(gl) = links.remove(&id) else {
                return;
            };
            changed();
            self.discard_unrouted_virtual_inject(&ports, &links);
            gl
        };
        self.notify(ClientEvent::GraphLinkRemoved(gl.port, id));
    }

    /// Change what a persistent graph link is looking for.
    pub(crate) fn set_graph_link_rule(&self, id: GraphLinkId, rule: Rule) {
        let moved = {
            let ports = self.inner.ports.lock();
            let mut graph_links = self.inner.graph_links.lock();

            let moved = if let Some(gl) = graph_links.get_mut(&id) {
                let changed = gl.rule != rule;
                gl.rule = rule;
                changed.then_some(gl.port)
            } else {
                None
            };
            if moved.is_some() {
                self.discard_unrouted_virtual_inject(&ports, &graph_links);
            }
            moved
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
            let ports = self.inner.ports.lock();
            let mut graph_links = self.inner.graph_links.lock();

            let moved = if let Some(gl) = graph_links.get_mut(&id) {
                let changed = gl.enabled != enabled;
                gl.enabled = enabled;
                changed.then_some(gl.port)
            } else {
                None
            };
            if moved.is_some() {
                self.discard_unrouted_virtual_inject(&ports, &graph_links);
            }
            moved
        };

        if let Some(port) = moved {
            self.notify(ClientEvent::GraphLinkUpdated(port, id));
        }
    }

    /// Make a persistent graph link exclusive, or not.
    pub(crate) fn set_graph_link_exclusive(&self, id: GraphLinkId, exclusive: bool) {
        let port = {
            let mut graph_links = self.inner.graph_links.lock();

            let Some(gl) = graph_links.get_mut(&id) else {
                return;
            };

            if gl.exclusive == exclusive {
                return;
            }

            gl.exclusive = exclusive;
            gl.port
        };

        self.notify(ClientEvent::GraphLinkUpdated(port, id));
    }

    /// Record whether the daemon is currently refusing a persistent link, so
    /// the UI can show it rather than only a log line. Returns whether this
    /// is a change from what was last recorded, so a caller can warn once per
    /// problem rather than once per retry.
    pub(crate) fn set_graph_link_failed(&self, id: GraphLinkId, failed: bool) -> bool {
        let port = {
            let mut graph_links = self.inner.graph_links.lock();

            let Some(gl) = graph_links.get_mut(&id) else {
                return false;
            };

            if gl.failed == failed {
                return false;
            }

            gl.failed = failed;
            gl.port
        };

        self.notify(ClientEvent::GraphLinkUpdated(port, id));
        true
    }

    /// Record whether the app at the other end of a persistent link links
    /// there on its own, so the UI can say the rule is not needed.
    pub(crate) fn set_graph_link_links_itself(&self, id: GraphLinkId, links_itself: bool) {
        let port = {
            let mut graph_links = self.inner.graph_links.lock();

            let Some(gl) = graph_links.get_mut(&id) else {
                return;
            };

            if gl.links_itself == links_itself {
                return;
            }

            gl.links_itself = links_itself;
            gl.port
        };

        self.notify(ClientEvent::GraphLinkUpdated(port, id));
    }

    /// Record which nodes a persistent link matches that are linked
    /// somewhere besides its strip, so the UI can say where.
    pub(crate) fn set_graph_link_also_linked(&self, id: GraphLinkId, also: Vec<api::AlsoLinked>) {
        let port = {
            let mut graph_links = self.inner.graph_links.lock();

            let Some(gl) = graph_links.get_mut(&id) else {
                return;
            };

            if gl.also_linked == also {
                return;
            }

            gl.also_linked = also;
            gl.port
        };

        self.notify(ClientEvent::GraphLinkUpdated(port, id));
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

        self.set_foreign_links(Vec::new());

        // Nothing else puts a synthesised device back: the daemon and the peers
        // republish what they are showing, and this desk is the only thing that
        // knows the instrument was on.
        self.publish_virtual_instrument();
    }
}

mod state;
pub(crate) use self::state::*;

pub(super) struct Inner {
    midi_learn: Mutex<Option<super::midi::Learning>>,
    midi_grips: Mutex<HashMap<api::MidiBindingId, api::Grip>>,
    peers: Mutex<HashMap<api::PeerId, api::PeerState>>,
    timings: Mutex<Timings>,
    device_health: Mutex<Vec<api::DeviceHealth>>,
    persist_problem: Mutex<Option<api::PersistProblem>>,
    timings_history: Mutex<TimingsHistory>,
    graph_rate: AtomicU32,
    graph_quantum: AtomicU32,
    graph_config: Mutex<GraphConfig>,
    latency_config: Mutex<api::LatencyConfig>,
    device_periods: Mutex<api::DevicePeriods>,
    graph_clock: Mutex<GraphClock>,
    port_latency: Mutex<Vec<api::PortLatency>>,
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
    virtual_inject: Mutex<super::virtual_instrument::Inject>,
    /// Pitches pressed in the piano roll, waiting for the audio pass to play
    /// them where their lane plays back, in the order the hand played them.
    /// Each carries the connection that asked. See
    /// [`SharedState::audition_note`] and [`Auditioned`].
    auditions: Mutex<Vec<Auditioned>>,
    plugins: Mutex<HashMap<ChainHost, Vec<Plugin>>>,
    analyzer_views: Mutex<HashMap<(usize, u32), AnalyzerView>>,
    config_seq: Mutex<HashMap<(usize, api::ConfigScope, ConfigKey), u64>>,
    plugin_out_views: Mutex<HashMap<(usize, u32), PluginView>>,
    tracks: Mutex<HashMap<TrackId, Track>>,
    /// Players detached from the model, held until the track worker observes
    /// that every backend has let go of its playback cursor.
    retired_take_players: Mutex<Vec<Arc<crate::tracks::player::Player>>>,
    undo: Mutex<History>,
    recordings: Mutex<HashMap<RecordingId, Recording>>,
    /// Every saved project, by identifier. Held beside the live tracks rather
    /// than inside them: a project is a copy of that state and never a part of
    /// it.
    projects: Mutex<BTreeMap<ProjectId, Project>>,
    /// **Every folder projects are filed under**, the ones nothing is filed
    /// in among them.
    ///
    /// A folder is kept in its own right rather than read back off the
    /// projects filed in it, because the two folders worth having are the
    /// ones that would not survive that: one made to file something into
    /// later, and one whose last project has just been filed elsewhere.
    project_folders: Mutex<BTreeSet<String>>,
    /// The Library's folders kept on their own, whether or not anything is
    /// filed in them, each under the project that owns it or `None` for the
    /// unowned recordings' Library.
    library_folders: Mutex<BTreeSet<(Option<ProjectId>, String)>>,
    /// **Which project the timeline came from**, so the desk can say where it
    /// is and save back over it without being told a name.
    ///
    /// Runtime state rather than stored state: it says where the live tables
    /// were last loaded from or written to, and a desk that has just started
    /// has not opened anything yet. `None` is the ordinary answer on a fresh
    /// desk, and the answer again once the open project is removed.
    current_project: Mutex<Option<ProjectId>>,
    /// Set by [`SharedState::set_recording_problem`] the moment a live
    /// take's own start, write, or finish fails, and read by
    /// [`SharedState::recording_problem`] whenever that recording syncs.
    recording_problems: Mutex<HashMap<RecordingId, api::ActionRefusal>>,
    note_revision: AtomicU64,
    note_work: tokio::sync::Mutex<()>,
    stepping: tokio::sync::Mutex<()>,
    transport: Arc<Transport>,
    exchange: Arc<crate::tracks::Exchange>,
    live_peaks: Mutex<HashMap<SnippetId, crate::tracks::file::Peaks>>,
    /// Takes finished since the track worker last looked, to be compressed
    /// to FLAC; see [`crate::tracks::compress`].
    compressions: Mutex<Vec<RecordingId>>,
    /// The file work running on recordings, which every page is shown.
    recording_operations: Arc<crate::tracks::operations::Operations>,
    commanding: Mutex<()>,
    tracks_directory: Mutex<std::path::PathBuf>,
    /// Whether the command line fixed `tracks_directory`, so the setting is not
    /// what decides it.
    tracks_pinned: std::sync::atomic::AtomicBool,
    /// Where waveform summaries are kept, resolved from `peaks_folder` and the
    /// stored tracks settings whenever either changes.
    peaks_directory: Mutex<std::path::PathBuf>,
    peaks_folder: Mutex<crate::tracks::PeaksFolder>,
    /// This desk's admission to changing the Library and the takes folder.
    library_work: crate::tracks::library_files::Work,
    /// The look through the takes folder for recordings nothing names.
    storage: Mutex<Arc<dyn crate::Storage>>,
    logging: Arc<dyn logging::Log>,
    /// Where retirement records are written, once wired up. `None` for every
    /// `Shared` a test builds directly; production sets it right after
    /// opening the database. See [`Shared::set_db`] and
    /// [`crate::tracks::retired`].
    db: Mutex<Option<crate::Db>>,
    clients: Mutex<Slab<Weak<client::Inner>>>,
}

thread_local! {
    static LIVE_CLIENTS: Cell<Vec<Arc<client::Inner>>> = const { Cell::new(Vec::new()) };
}

impl Inner {
    pub(super) fn logging_source(&self) -> Arc<dyn logging::Log> {
        self.logging.clone()
    }

    /// Call `f` with every client that is still alive, **with the lock
    /// released**: dropping the last handle on a client notifies again.
    ///
    /// They are gathered into a list this thread keeps, so that telling them
    /// allocates nothing once it has grown to the number of clients. A
    /// notification from inside `f` or from such a drop finds it taken and
    /// gathers into one of its own.
    fn each_live_client(&self, mut f: impl FnMut(&client::Inner)) {
        let mut live = LIVE_CLIENTS.try_with(Cell::take).unwrap_or_default();
        live.extend(self.clients.lock().iter().filter_map(|(_, c)| c.upgrade()));

        for inner in live.drain(..) {
            f(&inner);
        }

        let _ = LIVE_CLIENTS.try_with(move |cell| cell.set(live));
    }

    /// Remove a client by id.
    #[inline]
    pub(super) fn remove_client(&self, index: usize) {
        self.clients.lock().remove(index);

        // **A connection that goes while a key is down owes the release.** It
        // cannot send one for itself - it is gone - and what is still sounding
        // is known only to the audio pass, so the loss is queued for the pass
        // to answer rather than the note-offs being worked out here.
        //
        // Presses of its own that no pass has played yet go with it rather than
        // being played and released: a strike nothing has heard has nothing to
        // let go of. That sweep is also what bounds this. It takes the previous
        // loss at the same index with it, and the index is a slab key that is
        // handed out again, so a queue nobody is draining holds at most one of
        // these per connection that has ever been open at once - which is why
        // this is not held to [`AUDITIONS`] the way a press is. A release
        // dropped for want of room is the stuck note it exists to prevent.
        {
            let mut queued = self.auditions.lock();
            queued.retain(|auditioned| auditioned.owner() != index);
            queued.push(Auditioned::Gone { owner: index });
        }

        self.notify(ChannelId::NONE, ClientEvent::AuditionReady);

        // **A key held down on the virtual instrument is the same debt**, owed
        // on the device's own queue rather than through the audio pass. What is
        // down there is written by this side and so is known here, which is why
        // the note-offs are put in the queue directly instead of being asked
        // for; see [`super::virtual_instrument::Inject::release`]. No wake goes
        // with them, because the queue they join is one a cycle is already
        // draining - it is a strike arriving that a backend has to be told
        // about, not the bytes after it.
        self.virtual_inject.lock().release(index);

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

        for view_id in removed {
            self.notify(
                ChannelId::NONE,
                ClientEvent::AnalyzerViewRemoved {
                    client_id: index,
                    view_id,
                },
            );
        }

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
        self.each_live_client(|inner| inner.send(origin, event.clone()));
    }

    /// Report a change to every client but the audio backend; see
    /// [`SharedState::notify_observers`].
    pub(super) fn notify_observers(&self, origin: ChannelId, event: ClientEvent) {
        self.each_live_client(|inner| {
            if !inner.is_audio_backend() {
                inner.send(origin, event.clone());
            }
        });
    }

    /// Mark control state (gain/mute/solo) dirty on observer clients (web
    /// frontends and persistence), skipping the audio backend.
    pub(super) fn mark_observers_state_dirty(&self, origin: ChannelId) {
        self.each_live_client(|inner| {
            if !inner.is_audio_backend() {
                inner.mark_state_dirty(origin);
            }
        });
    }
}

/// One strip as the desktop is offered it: a name, a fader and the mute switch
/// beside it.
#[derive(Debug, Clone)]
pub struct DesktopControl {
    pub(crate) target: DesktopTarget,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) state: State,
    /// Which side a port strip is on; none for a bus or DCA.
    pub(crate) direction: Option<api::Direction>,
    /// Whether a port strip offers to be disconnected at all.
    pub(crate) disconnectable: bool,
    /// Whether a port strip makes its connections; a bus or DCA has none to
    /// make and reads `true`.
    pub(crate) connected: bool,
}

/// How far back and forward the history goes.
const UNDO_DEPTH: usize = 64;

/// The state of a target, such as a [`Port`] or a [`BusInput`].
#[derive(Debug, Clone, Copy)]
pub struct State {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

impl Default for State {
    /// A strip that has just come into existence: unity, and every switch off.
    #[inline]
    fn default() -> Self {
        Self {
            gain: 1.0,
            mute: false,
            solo: false,
        }
    }
}

const MUTE_BIT: u64 = 1 << 32;
const SOLO_BIT: u64 = 1 << 33;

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

#[derive(Debug)]
pub struct AtomicMeter {
    bits: AtomicU64,
    midi: AtomicU32,
    message: AtomicU32,
}

impl AtomicMeter {
    #[inline]
    fn pack(levels: MeterLevels) -> u64 {
        u64::from(levels.left.to_bits()) | (u64::from(levels.right.to_bits()) << 32)
    }

    /// One cell reading nothing at all.
    #[inline]
    pub(crate) fn silent() -> Self {
        Self {
            bits: AtomicU64::new(Self::pack(MeterLevels::default())),
            midi: AtomicU32::new(0f32.to_bits()),
            message: AtomicU32::new(0),
        }
    }

    /// Create a new shared meter cell seeded with `levels`.
    #[inline]
    pub(crate) fn shared(levels: MeterLevels) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(levels)),
            midi: AtomicU32::new(levels.midi.to_bits()),
            message: AtomicU32::new(levels.message.bits()),
        })
    }

    /// Store the latest meter levels.
    #[inline]
    pub(crate) fn store(&self, levels: MeterLevels) {
        self.bits.store(Self::pack(levels), Ordering::Relaxed);
        self.midi.store(levels.midi.to_bits(), Ordering::Relaxed);
        self.message.store(levels.message.bits(), Ordering::Relaxed);
    }

    /// Load the latest meter levels.
    #[inline]
    pub(crate) fn load(&self) -> MeterLevels {
        let bits = self.bits.load(Ordering::Relaxed);

        MeterLevels {
            left: f32::from_bits(bits as u32),
            right: f32::from_bits((bits >> 32) as u32),
            midi: f32::from_bits(self.midi.load(Ordering::Relaxed)),
            message: api::MeterMessage::from_bits(self.message.load(Ordering::Relaxed)),
        }
    }
}

/// **The two ends of one strip's chain**, as the audio thread publishes them
/// and a client reads them. Both insert points of a host fold into the one
/// pair: the matrix draws a single chain end per strip, so a desk with a
/// pre-fader chain and a post-fader chain reads the louder boundary of the two.
#[derive(Debug)]
pub struct AtomicChainMeters {
    input: AtomicMeter,
    output: AtomicMeter,
}

impl AtomicChainMeters {
    /// A fresh pair, both silent.
    #[inline]
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self {
            input: AtomicMeter::silent(),
            output: AtomicMeter::silent(),
        })
    }

    /// What one end of the chain is carrying.
    #[inline]
    pub(crate) fn load(&self, side: Direction) -> MeterLevels {
        self.side(side).load()
    }

    /// Store the latest level for one end.
    #[inline]
    pub(crate) fn store(&self, side: Direction, levels: MeterLevels) {
        self.side(side).store(levels);
    }

    #[inline]
    fn side(&self, side: Direction) -> &AtomicMeter {
        match side {
            Direction::Input => &self.input,
            Direction::Output => &self.output,
        }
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

/// Forget a colour or a strip layout, the settings a strip may simply not
/// have, reporting whether there was anything to forget.
fn forget_style(style: &mut Style, layout: &mut Option<Value>, field: ConfigField) -> bool {
    match field {
        ConfigField::Color | ConfigField::TextColor => style.forget(field),
        ConfigField::StripLayout => layout.take().is_some(),
        _ => false,
    }
}

/// How such a flag is stored: a boolean, present either way.
fn flag_config(flag: bool) -> Option<Value> {
    Some(Value::from(flag))
}

/// A strip's width, which is only ever a count of units and is clamped to a
/// range a strip is still usable across. See [`api::clamp_strip_units`].
fn set_units(current: &mut u32, value: &Value) -> bool {
    let Some(units) = value.to_i64() else {
        return false;
    };

    let units = api::clamp_strip_units(u32::try_from(units).unwrap_or(api::STRIP_UNITS));

    if units == *current {
        return false;
    }

    *current = units;
    true
}

fn units_config(units: u32) -> Option<Value> {
    Some(Value::i64(i64::from(units)))
}

/// A strip's layout, which the desk carries and never reads: which parts a
/// strip draws and where is the browser's own vocabulary, so the row crosses
/// whole. Told apart by the JSON it writes rather than by comparing two
/// [`Value`]s, which musli-json is free to give different number kinds.
fn set_layout(current: &mut Option<Value>, value: &Value) -> bool {
    if current.as_ref().and_then(ValueExt::to_json) == value.to_json() {
        return false;
    }

    *current = Some(value.clone());
    true
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    pub(crate) port: PortId,
    pub(crate) target: api::LinkTarget,
    pub(crate) direction: Direction,
    pub(crate) rule: Rule,
    pub(crate) enabled: bool,
    pub(crate) exclusive: bool,
    /// Whether the daemon is currently refusing the link this rule asks for.
    /// Cleared once the link binds; retried automatically whenever the graph
    /// moves.
    pub(crate) failed: bool,
    /// Whether the app at the other end links there on its own, so the rule
    /// is not needed.
    pub(crate) links_itself: bool,
    /// The nodes the rule matches that are linked somewhere besides its
    /// strip.
    pub(crate) also_linked: Vec<api::AlsoLinked>,
}

impl GraphLink {
    /// This link, as the matrix and the resolver read it.
    pub(crate) fn crossing(&self, id: GraphLinkId) -> api::crossing::Link<'_> {
        api::crossing::Link {
            id,
            port: self.port,
            target: self.target,
            direction: self.direction,
            rule: &self.rule,
            enabled: self.enabled,
        }
    }

    /// The strip channel a port rule is wired to; a device rule has none.
    #[inline]
    pub(crate) fn channel(&self) -> Option<u32> {
        self.target.channel()
    }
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

    use super::{AtomicMeter, AtomicState, Plugin, State, StoredPlugin};
    use crate::plugins::ConfigKey;

    #[test]
    fn server_log_level_binds_only_its_injected_source() {
        use logging::Memory as LogMemory;

        let mut config = crate::config::Config::new();
        config.config.insert(
            api::ServerConfig::KEY,
            api::ServerConfig {
                level: Some(api::LogLevel::Warn),
                ..Default::default()
            }
            .encode()
            .expect("stored server config"),
        );
        let first = std::sync::Arc::new(LogMemory::new());
        let second = std::sync::Arc::new(LogMemory::new());
        let shared = super::Shared::from_config_with_logging(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
            crate::testing::PEAKS.into(),
            first.clone(),
        )
        .expect("shared state");

        assert_eq!(first.record(api::LogLevel::Info, "test", "hidden"), None);
        assert_eq!(second.record(api::LogLevel::Info, "test", "kept"), Some(1));

        shared.shared().set_config(
            api::ServerConfig::KEY,
            api::ServerConfig {
                level: Some(api::LogLevel::Trace),
                ..Default::default()
            }
            .encode()
            .expect("stored server config"),
        );
        assert_eq!(first.record(api::LogLevel::Debug, "test", "shown"), Some(1));
        assert_eq!(
            second.record(api::LogLevel::Trace, "test", "still hidden"),
            None
        );

        shared.shared().remove_config(api::ServerConfig::KEY);
        assert_eq!(first.record(api::LogLevel::Info, "test", "reset"), Some(2));
        assert_eq!(first.record(api::LogLevel::Debug, "test", "reset"), None);
    }

    /// **A take whose last name falls out of the history is named as it goes.**
    #[test]
    fn the_history_gives_up_its_oldest_step_first() {
        let config = crate::config::Config::new();
        let shared = std::sync::Arc::new(
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap(),
        );
        let state = shared.shared();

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

        assert_eq!(
            held,
            ids[ids.len() - super::UNDO_DEPTH..],
            "the history gave up something other than its oldest step"
        );
    }

    /// **A deleted take's audio stays when its undo step falls out of the
    /// history.** Nothing sets a recording aside by itself: it stays in the
    /// Library, as not used, until somebody removes it there.
    #[tokio::test]
    async fn a_take_evicted_from_undo_keeps_its_audio() {
        use crate::Storage;
        use crate::storage::Memory;

        let config = crate::config::Config::new();
        let storage = std::sync::Arc::new(Memory::new());
        let shared =
            std::sync::Arc::new(super::Shared::from_config(&config, storage.clone()).unwrap());
        let state = shared.shared();

        let tracks = std::path::PathBuf::from("/tracks");
        state.set_tracks_directory(tracks.clone());

        let track_id = state.add_track(None, Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();

        let stem = crate::tracks::file::stem(0, recording_id);
        let name = crate::tracks::file::wav_name(&stem);
        state.name_recording(recording_id, name.clone());
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let path = crate::tracks::file::wav_path(&tracks, &stem);
        storage.write(&path, b"audio").expect("a write");

        state.remove_snippet(snippet_id);

        for _ in 0..super::UNDO_DEPTH {
            state.remember(super::Undo::DropTrack {
                track_id: api::TrackId::random(),
            });
        }

        tokio::task::yield_now().await;

        assert_eq!(
            storage.read(&path).expect("the audio"),
            b"audio",
            "the take's audio left the takes folder"
        );

        assert!(
            crate::tracks::retired::list(&*storage, &tracks, &crate::tracks::retired::Known::new())
                .expect("a listing")
                .is_empty(),
            "nothing should have been set aside"
        );

        assert!(
            state.recording(recording_id).is_some(),
            "and the Library still lists the recording"
        );
    }

    /// **A settings write that arrives behind one already taken is dropped**,
    /// which is what keeps two writes to one key from being applied the wrong
    /// way round when they are handled a task each.
    #[test]
    fn a_settings_write_the_client_has_moved_past_is_dropped() {
        use api::ConfigScope::{Global, Session};

        let config = crate::config::Config::new();
        let shared = std::sync::Arc::new(
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap(),
        );
        let state = shared.shared();

        let one = shared.notify_client();
        let two = shared.notify_client();
        let (a, b) = (one.index(), two.index());

        let key = ConfigKey::field(api::ConfigField::Trim);

        assert!(state.config_write_is_current(a, Global, key, 1));
        assert!(state.config_write_is_current(a, Global, key, 2));

        assert!(!state.config_write_is_current(a, Global, key, 1));

        assert!(!state.config_write_is_current(a, Global, key, 2));
        assert!(state.config_write_is_current(a, Global, key, 3));

        assert!(state.config_write_is_current(b, Global, key, 1));

        assert!(state.config_write_is_current(a, Session, key, 1));

        assert!(state.config_write_is_current(
            a,
            Global,
            ConfigKey::field(api::ConfigField::Balance),
            1
        ));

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
        let shared = Arc::new(
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap(),
        );

        let _resident = shared.notify_client();

        let stop = Arc::new(AtomicBool::new(false));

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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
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

        assert_eq!(stored(), Some(api::Value::from(true)));

        let offered = || {
            state
                .desktop_controls()
                .into_iter()
                .map(|c| c.target)
                .collect::<Vec<_>>()
        };

        assert_eq!(offered(), vec![api::DesktopTarget::Bus { id: bus_id }]);

        state.set_bus_config(bus_id, key, api::Value::from(false));

        assert_eq!(offered(), Vec::new());
        assert_eq!(
            stored(),
            Some(api::Value::from(false)),
            "off is written down; a missing row would leave the stored true standing"
        );

        state.set_bus_config(bus_id, key, api::Value::from(String::from("yes")));
        assert_eq!(offered(), Vec::new());

        state.set_bus_config(bus_id, key, api::Value::i64(1));
        assert_eq!(offered(), Vec::new(), "a number is not a switch");
    }

    /// **A port of notes is never in the desktop's panel, however its row got
    /// there.** The strip's dialog draws no switch for one - a MIDI port has no
    /// level for a volume slider to move - so a desk that stored the flag
    /// before there was a MIDI axis would keep the port in the panel with
    /// nowhere left to take it out.
    #[test]
    fn a_port_of_notes_is_never_offered_to_the_desktop() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let key = api::ConfigField::Desktop.key();

        let audio = state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let notes = state.add_port(api::Direction::Input, api::Kind::None, true);

        let offered = || {
            state
                .desktop_controls()
                .into_iter()
                .filter_map(|c| match c.target {
                    api::DesktopTarget::Port { id } => Some(id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        state.set_port_config(audio, key, Value::from(true));
        state.set_port_config(notes, key, Value::from(true));

        let stored = |id| {
            state
                .ports()
                .lock()
                .get(&id)
                .map(|p| p.desktop)
                .unwrap_or_default()
        };

        assert!(
            stored(notes),
            "the row still says what it said; this is about what is read off it"
        );

        assert_eq!(offered(), vec![audio]);
    }

    /// The strip's own switch is the answer to "is anything here armed", and is
    /// recomputed from the lanes rather than set beside them.
    #[test]
    fn a_strip_is_lit_while_any_lane_on_it_is_armed() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let lit = || state.buses().lock().get(&bus_id).map(|b| b.record).unwrap();

        state.set_strip_record(target, true);
        let tracks = state.tracks_on(target);
        assert!(lit());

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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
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

        state.set_transport(api::TransportCommand::Play);
        assert!(t().recording);
    }

    /// Arming *while already rolling* is a punch-in, and disarming is a punch
    /// out. Neither moves the playhead.
    #[test]
    fn arming_while_rolling_punches_in_and_out() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let bus = api::TrackTarget::Bus { id: bus_id };

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port_id = *state.ports().lock().keys().next().unwrap();
        let port = api::TrackTarget::Port { id: port_id };

        let lit = |target| match target {
            api::TrackTarget::Bus { id } => state.buses().lock().get(&id).map(|b| b.record),
            api::TrackTarget::Port { id } => state.ports().lock().get(&id).map(|p| p.record),
        };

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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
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

    #[test]
    fn a_narrowed_port_drops_audio_rules_that_would_become_midi() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Stereo, false);
        let port_id = *state.ports().lock().keys().next().unwrap();

        state.add_graph_link(port_id, 0, api::Rule::All { rules: Vec::new() });
        state.add_graph_link(port_id, 1, api::Rule::All { rules: Vec::new() });

        let channels = |state: &super::SharedState| {
            let links = state.graph_links().lock();
            let mut channels = links
                .values()
                .filter(|gl| gl.port == port_id)
                .filter_map(|gl| gl.channel())
                .collect::<Vec<_>>();
            channels.sort_unstable();
            channels
        };

        assert_eq!(channels(&state), [0, 1]);

        state.set_port_kind(port_id, api::Kind::Mono);
        assert_eq!(
            channels(&state),
            [0],
            "the removed audio channel cannot become MIDI"
        );

        state.set_port_kind(port_id, api::Kind::Stereo);
        assert_eq!(
            channels(&state),
            [0],
            "a removed rule is not restored by widening"
        );
    }

    /// A desk with one stereo input strip, seeing a stereo interface and a
    /// mono mic out in the graph.
    fn device_desk() -> (super::Shared, PortId) {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        let port = state.add_port(api::Direction::Input, api::Kind::Stereo, false);

        let mut next = 100;

        for (name, ports) in [
            (
                "interface",
                &[("capture_FL", "FL"), ("capture_FR", "FR")][..],
            ),
            ("mic", &[("capture_MONO", "MONO")][..]),
        ] {
            let node = api::GlobalId::new(next);
            next += 1;
            state.upsert_graph_node(api::GraphNode {
                id: node,
                props: [("node.name", name)].into_iter().collect(),
            });

            for (port, position) in ports {
                let id = api::GlobalId::new(next);
                next += 1;
                state.upsert_graph_port(api::GraphPort {
                    id,
                    node,
                    direction: api::Direction::Output,
                    props: [
                        ("port.name", *port),
                        ("audio.channel", *position),
                        ("format.dsp", "32 bit float mono audio"),
                    ]
                    .into_iter()
                    .collect(),
                });
            }
        }

        (shared, port)
    }

    const AUTO: api::LinkTarget = api::LinkTarget::Node {
        layout: api::Layout::Auto,
    };

    /// Every port rule on the desk, as `(channel, rule)` in channel order.
    fn port_rules(state: &super::SharedState) -> Vec<(u32, String)> {
        let mut out = state
            .graph_links()
            .lock()
            .values()
            .filter_map(|gl| Some((gl.channel()?, gl.rule.to_string())))
            .collect::<Vec<_>>();
        out.sort();
        out
    }

    #[test]
    fn remap_replaces_an_exact_device_rule_with_its_port_rules() {
        let (shared, port) = device_desk();
        let state = shared.shared();
        let id = state
            .add_graph_link_target(port, AUTO, api::Rule::equals("node.name", "interface"))
            .unwrap();

        state.remap_graph_link(id, api::GlobalId::new(100), &[(1, api::GlobalId::new(102))]);

        assert!(!state.graph_links().lock().contains_key(&id));
        assert_eq!(
            port_rules(&state),
            [(
                0,
                api::Rule::all([
                    api::Rule::equals("node.name", "interface"),
                    api::Rule::equals("port.name", "capture_FL"),
                ])
                .to_string()
            )]
        );
    }

    #[test]
    fn remap_keeps_a_broad_device_rule_for_other_devices() {
        let (shared, port) = device_desk();
        let state = shared.shared();
        let id = state
            .add_graph_link_target(port, AUTO, api::Rule::set("node.name"))
            .unwrap();

        state.remap_graph_link(id, api::GlobalId::new(100), &[]);

        assert!(state.graph_links().lock().contains_key(&id));
        assert_eq!(port_rules(&state).len(), 2);

        let before = state.graph_links().lock().len();
        state.remap_graph_link(
            id,
            api::GlobalId::new(103),
            &[(0, api::GlobalId::new(104)), (1, api::GlobalId::new(104))],
        );
        assert_eq!(
            state.graph_links().lock().len(),
            before,
            "nothing left written under a broad rule is refused"
        );

        state.remap_graph_link(id, api::GlobalId::new(999), &[]);
        assert_eq!(state.graph_links().lock().len(), before, "an absent device");
    }

    #[test]
    fn pressing_one_channel_of_a_pressed_device_leaves_port_rules() {
        let (shared, port) = device_desk();
        let state = shared.shared();
        let route = |row| api::ControlAddress::Route {
            route: api::RouteAddress::Link {
                row,
                port,
                channel: None,
            },
        };

        state.apply_control(
            route(api::Endpoints::Node {
                id: api::GlobalId::new(100),
            }),
            1,
        );
        assert_eq!(state.graph_links().lock().len(), 1);
        assert!(port_rules(&state).is_empty());

        state.apply_control(
            route(api::Endpoints::Port {
                id: api::GlobalId::new(102),
            }),
            0,
        );

        let links = state.graph_links().lock();
        assert!(links.values().all(|gl| !gl.target.is_node()), "{links:?}");
        drop(links);
        assert_eq!(port_rules(&state).len(), 1);
    }

    #[test]
    fn a_device_rule_needs_an_audio_channel() {
        let (shared, _) = device_desk();
        let state = shared.shared();
        let none = state.add_port(api::Direction::Input, api::Kind::None, true);

        assert!(
            state
                .add_graph_link_target(none, AUTO, api::Rule::always())
                .is_none()
        );
        assert!(state.graph_links().lock().is_empty());
    }

    /// **A strip going away detaches its lanes rather than taking them with
    /// it.**
    #[test]
    fn removing_a_strip_detaches_its_lanes_and_keeps_their_takes() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let port_id = *state.ports().lock().keys().next().unwrap();
        let target = api::TrackTarget::Port { id: port_id };

        let track_id = state.add_track(Some(target), Insertion::PreFader).unwrap();
        let (_, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 0)
            .unwrap();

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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        state.add_port(api::Direction::Output, api::Kind::Stereo, false);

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

        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        assert!(
            !state.buses().lock().get(&bus_id).unwrap().record,
            "no lane on it, so nothing is armed however the row read"
        );
    }

    /// **A removed take comes back, whole.**
    #[tokio::test]
    async fn undo_brings_a_removed_take_back() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 1_000, 48_000, api::Signal::Audio, 2, 0)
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

        assert!(state.undo().await, "and there was a step to take");

        let back = take(&state).expect("back");
        assert_eq!(back.at, was.at);
        assert_eq!(back.offset(), was.offset());
        assert_eq!(back.len(), was.len());
        assert_eq!(back.recording_id(), was.recording_id());

        assert!(state.redo().await);
        assert!(take(&state).is_none(), "removed again");
    }

    /// **A step is a gesture.** Moving a take is one press, so one press takes
    /// it back — and back to the lane it was on, not only the place.
    #[tokio::test]
    async fn undo_puts_a_moved_take_back_where_and_where_it_was() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let first = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let second = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(first, 500, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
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

        assert!(state.undo().await);
        assert_eq!(lane(), Some(first), "back on the lane it was on");
        assert_eq!(at(), Some(500), "and where it was");

        assert!(state.redo().await);
        assert_eq!(lane(), Some(second));
        assert_eq!(at(), Some(9_000));
    }

    /// **A cut is one step, not two.**
    #[tokio::test]
    async fn undo_takes_a_cut_back_in_one_press() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let takes = || state.tracks().lock().get(&track_id).unwrap().snippets.len();

        assert_eq!(takes(), 1);
        state.cut_snippet(snippet_id, 2_000).expect("a cut");
        assert_eq!(takes(), 2, "two halves over one recording");

        assert!(state.undo().await);
        assert_eq!(takes(), 1, "one press puts both back");

        let whole = state.tracks().lock().get(&track_id).unwrap().snippets[&snippet_id].clone();
        assert_eq!(whole.len(), 4_800, "at its full length");
    }

    /// Separating a joined take and undoing it leaves one take: `part_snippet`
    /// mints a snippet per part, so the step it remembers has to drop each one.
    #[tokio::test]
    async fn undo_takes_a_separation_back_without_leaving_a_take() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        let takes = || state.tracks().lock().get(&track_id).unwrap().snippets.len();

        let tail = state.cut_snippet(snippet_id, 2_000).expect("a cut");
        assert_eq!(takes(), 2, "two halves over one recording");

        let joined = state
            .join_snippets(tail, snippet_id, api::FadeShape::default())
            .expect("the halves to join");

        assert_eq!(takes(), 1, "one take carrying two parts");

        let made = state.part_snippet(joined).expect("a separation");

        assert_eq!(made.len(), 2, "a take where each part played");
        assert_eq!(takes(), 2);

        assert!(state.undo().await, "the separation was not undoable");
        assert_eq!(takes(), 1, "the take it minted is still on the lane");
    }

    /// **A removed lane comes back with everything on it.**
    #[tokio::test]
    async fn undo_brings_a_removed_lane_back_with_its_takes() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PreFader).unwrap();
        state.set_track_config(
            track_id,
            "name".parse().unwrap(),
            api::Value::from(String::from("Vocal")),
        );

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.remove_track(track_id);
        assert!(state.tracks().lock().get(&track_id).is_none());

        assert!(state.undo().await);

        let tracks = state.tracks().lock();
        let track = tracks.get(&track_id).expect("the lane came back");

        assert_eq!(track.name, "Vocal", "with what it was called");
        assert_eq!(track.target, Some(target), "and what it taps");
        assert_eq!(track.insertion, Insertion::PreFader);
        assert!(track.snippets.contains_key(&snippet_id), "and its takes");
    }

    /// A new edit gives up whatever was ahead: a redo after it would be redoing
    /// something that no longer follows from where the model is.
    #[tokio::test]
    async fn an_edit_discards_the_steps_ahead_of_it() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };
        let track_id = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
        state.extend_take(recording_id, snippet_id, 4_800, false);

        state.move_snippet(snippet_id, 1_000, None);
        assert!(state.undo().await, "back to zero");
        assert!(state.redo().await, "and forward again");
        assert!(state.undo().await, "back once more");

        state.move_snippet(snippet_id, 7_000, None);
        assert!(!state.redo().await, "nothing to go forward to");
    }

    /// **A take dragged across lanes leaves the one it was in.**
    #[test]
    fn a_take_moved_across_lanes_is_in_exactly_one() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let from = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let to = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(from, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();

        let lane = || super::SharedState::track_of(&state.tracks().lock(), snippet_id);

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
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        let from = state.add_track(Some(target), Insertion::PostFader).unwrap();
        let to = state.add_track(Some(target), Insertion::PostFader).unwrap();

        let (recording_id, snippet_id) = state
            .begin_recording(from, 0, 48_000, api::Signal::Audio, 2, 0)
            .unwrap();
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

    /// A plugin only just placed in a chain carries on that chain: the switch
    /// is off only when somebody has turned it off.
    #[test]
    fn a_freshly_added_plugin_is_in_the_chain() {
        let config = crate::config::Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };

        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();
        state.add_plugin(host, PluginKind::Eq, Insertion::PreFader, 0);

        let plugins = state.plugins().lock();
        let plugin = plugins.get(&host).and_then(|chain| chain.first()).unwrap();

        assert_eq!(plugin.ports, api::ChainPorts::DEFAULT.trim(1, 1));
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
            PluginTap::to_port(1, elsewhere, ChannelMap::AUTO),
            PluginTap::to_port(2, landing, ChannelMap::AUTO),
        ];

        let to = ChainHost::Port { id: landing };
        plugin
            .taps
            .retain(|tap| super::tappable(to, *tap, Some(api::Direction::Output)));

        assert_eq!(
            plugin.taps,
            [PluginTap::to_port(1, elsewhere, ChannelMap::AUTO)]
        );

        let mut plugin = Plugin::new(
            PluginId::random(),
            PluginKind::Reverb,
            Insertion::PreFader,
            0,
        );
        plugin.taps = vec![PluginTap::to_port(2, landing, ChannelMap::AUTO)];

        let to = ChainHost::Bus {
            id: api::BusId::new(1),
        };
        plugin.taps.retain(|tap| super::tappable(to, *tap, None));

        assert_eq!(plugin.taps.len(), 1);
    }

    /// A plugin is built from what was stored for it, and what was stored may
    /// name a port this build no longer has.
    #[test]
    fn a_port_this_build_does_not_have_is_dropped() {
        let port = PortId::new(20);

        let plugin = Plugin::from_state(
            PluginId::random(),
            PluginKind::Eq,
            StoredPlugin {
                insertion: Insertion::PreFader,
                keys: vec![
                    api::PluginKey::new(0, port, Insertion::PostFader, ChannelMap::AUTO),
                    api::PluginKey::new(7, port, Insertion::PostFader, ChannelMap::AUTO),
                ],
                ports: api::ChainPorts {
                    inputs: 0b111,
                    outputs: 0b111,
                    ..api::ChainPorts::DEFAULT
                },
                taps: vec![
                    PluginTap::to_port(0, port, ChannelMap::AUTO),
                    PluginTap::to_port(7, port, ChannelMap::AUTO),
                ],
                ..StoredPlugin::new(Insertion::PreFader, 0)
            },
        );

        assert_eq!(
            plugin.ports,
            api::ChainPorts {
                inputs: 0b1,
                outputs: 0b1,
                ..api::ChainPorts::DEFAULT
            }
        );
        assert_eq!(plugin.taps, [PluginTap::to_port(0, port, ChannelMap::AUTO)]);
        assert_eq!(
            plugin.keys,
            [api::PluginKey::new(
                0,
                port,
                Insertion::PostFader,
                ChannelMap::AUTO
            )]
        );
    }

    /// **A key off another plugin is taken only from one that runs before
    /// the plugin listening**, it stays written when its source moves after,
    /// and it does not follow its plugin to another strip.
    #[test]
    fn a_plugin_key_is_taken_only_from_an_earlier_plugin() {
        let mut config = crate::config::Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };
        let mut second = config.buses[&bus_id].clone();
        second.id = api::BusId::new(77);
        config.buses.insert(second.id, second);
        let other = ChainHost::Bus {
            id: api::BusId::new(77),
        };

        let [a, b, c] = [PluginId::new(1), PluginId::new(2), PluginId::new(3)];

        let stored = |id, insertion, order| crate::config::Plugin {
            id,
            kind: PluginKind::Compressor,
            name: String::new(),
            insertion,
            order,
            enabled: true,
            width: api::PluginWidth::FOLLOW,
            settings: std::collections::BTreeMap::new(),
            keys: Vec::new(),
            ports: api::ChainPorts::DEFAULT,
            taps: Vec::new(),
        };

        config.plugins.insert(
            host,
            vec![
                stored(a, Insertion::PreFader, 0),
                stored(b, Insertion::PreFader, 1),
                stored(c, Insertion::PostFader, 2),
            ],
        );

        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let keys = |id: PluginId| {
            state.inner.plugins.lock()[&host]
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.keys.clone())
                .unwrap_or_default()
        };

        let key = |source| api::PluginKey::from_plugin(1, source, ChannelMap::AUTO);

        state.set_plugin_key(host, a, key(b));
        assert!(keys(a).is_empty(), "a later plugin is refused");

        state.set_plugin_key(host, c, key(a));
        assert!(keys(c).is_empty(), "a plugin across the fader is refused");

        state.set_plugin_key(host, b, key(b));
        assert!(keys(b).is_empty(), "a plugin is never its own key");

        state.set_plugin_key(host, b, key(a));
        assert_eq!(keys(b), vec![key(a)]);

        state.place_plugin(host, b, other, Insertion::PreFader, 0, api::Transfer::Copy);

        let copied = state.inner.plugins.lock()[&other][0].keys.clone();
        assert!(copied.is_empty(), "a key off a plugin stays in its chain");

        state.place_plugin(host, a, host, Insertion::PreFader, 2, api::Transfer::Move);
        assert!(
            keys(b).is_empty(),
            "a reorder drops a key off a plugin now after it"
        );
    }

    /// **A feed off one of a plugin's declared outputs is taken only forward
    /// and only off an output the source has**, and a reorder or a removal that
    /// leaves it unheard drops it and gives the input back to the chain.
    #[test]
    fn a_feed_off_a_plugin_output_holds_only_forward() {
        let mut config = crate::config::Config::new();
        let bus_id = *config.buses.keys().next().unwrap();
        let host = ChainHost::Bus { id: bus_id };

        let [reverb, x, y] = [PluginId::new(1), PluginId::new(2), PluginId::new(3)];

        let stored = |id, kind, order| crate::config::Plugin {
            id,
            kind,
            name: String::new(),
            insertion: Insertion::PreFader,
            order,
            enabled: true,
            width: api::PluginWidth::FOLLOW,
            settings: std::collections::BTreeMap::new(),
            keys: Vec::new(),
            ports: api::ChainPorts::DEFAULT,
            taps: Vec::new(),
        };

        config.plugins.insert(
            host,
            vec![
                stored(reverb, PluginKind::Reverb, 0),
                stored(x, PluginKind::Compressor, 1),
                stored(y, PluginKind::Compressor, 2),
            ],
        );

        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let plugin = |id: PluginId| {
            state.inner.plugins.lock()[&host]
                .iter()
                .find(|p| p.id == id)
                .map(|p| (p.keys.clone(), p.ports))
        };

        let keys = |id: PluginId| plugin(id).map(|(keys, _)| keys).unwrap_or_default();

        let key_joined = |id: PluginId| {
            plugin(id).is_some_and(|(_, ports)| ports.joined(api::Direction::Input, dsp::INPUT_KEY))
        };

        let feed = |source, output| {
            api::PluginKey::from_output(dsp::INPUT_KEY as u8, source, output, ChannelMap::AUTO)
        };

        let wet = feed(reverb, dsp::OUTPUT_WET as u8);

        state.set_plugin_key(host, x, wet);
        assert_eq!(keys(x), vec![wet], "a later plugin is fed forward");
        assert!(!key_joined(x), "the fed input leaves the chain");

        state.set_plugin_key(host, y, feed(x, 1));
        assert!(keys(y).is_empty(), "an output the source lacks is refused");

        state.set_plugin_key(host, x, feed(x, 0));
        assert_eq!(keys(x), vec![wet], "a plugin is never fed by itself");

        state.set_plugin_key(host, x, feed(y, 0));
        assert_eq!(
            keys(x),
            vec![wet],
            "a later plugin never feeds an earlier one"
        );

        state.set_plugin_key(host, y, feed(x, 0));
        assert_eq!(keys(y), vec![feed(x, 0)]);

        state.place_plugin(
            host,
            reverb,
            host,
            Insertion::PreFader,
            2,
            api::Transfer::Move,
        );
        assert!(keys(x).is_empty(), "a reorder drops a feed now backward");
        assert!(key_joined(x), "the dropped input goes back to the chain");
        assert_eq!(keys(y), vec![feed(x, 0)], "a feed still forward stays");

        state.remove_plugin(host, x);
        assert!(keys(y).is_empty(), "removing the source drops the feed");
        assert!(key_joined(y));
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

        assert!(place_plugin(&mut chain, a, Insertion::PreFader, 2));
        assert_eq!(
            chain
                .iter()
                .filter(|plugin| !plugin.insertion.is_post_fader())
                .map(|plugin| plugin.id)
                .collect::<Vec<_>>(),
            [b, a]
        );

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

        assert!(!place_plugin(&mut chain, b, Insertion::PostFader, 1));
        assert!(!place_plugin(&mut chain, b, Insertion::PostFader, 2));
    }

    #[test]
    fn atomic_meter_round_trips() {
        const LEVELS: &[f32] = &[0.0, 0.5, 1.0, 2.5, f32::MIN_POSITIVE, f32::MAX];

        for &left in LEVELS {
            for &right in LEVELS {
                let midi = right;
                let message = api::MeterMessage::of(&[0x92, 60, 96]);

                let levels = MeterLevels {
                    left,
                    right,
                    midi,
                    message,
                };

                let cell = AtomicMeter::shared(levels);
                assert_eq!(cell.load().left.to_bits(), left.to_bits());
                assert_eq!(cell.load().right.to_bits(), right.to_bits());
                assert_eq!(cell.load().midi.to_bits(), midi.to_bits());
                assert_eq!(cell.load().message, message);

                let cell = AtomicMeter::shared(MeterLevels::default());
                assert!(cell.load().message.is_empty());

                cell.store(levels);
                assert_eq!(cell.load().left.to_bits(), left.to_bits());
                assert_eq!(cell.load().right.to_bits(), right.to_bits());
                assert_eq!(cell.load().midi.to_bits(), midi.to_bits());
                assert_eq!(cell.load().message, message);
            }
        }
    }

    fn assert_round_trip(state: State) {
        let cell = AtomicState::shared(state);
        let got = cell.load();
        assert_eq!(got.gain.to_bits(), state.gain.to_bits());
        assert_eq!(got.mute, state.mute);
        assert_eq!(got.solo, state.solo);

        let cell = AtomicState::shared(State::default());
        cell.store(state);
        let got = cell.load();
        assert_eq!(got.gain.to_bits(), state.gain.to_bits());
        assert_eq!(got.mute, state.mute);
        assert_eq!(got.solo, state.solo);
    }

    #[test]
    fn atomic_state_round_trips_all_flag_combinations() {
        for mute in [false, true] {
            for solo in [false, true] {
                assert_round_trip(State {
                    gain: 0.5,
                    mute,
                    solo,
                });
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
        let base = State {
            gain: 0.75,
            ..State::default()
        };

        let both = State {
            gain: 0.75,
            mute: true,
            solo: true,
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

    /// **A bus crosses the signals; a direct out does not.** Which is the whole
    /// of the rule and both halves matter. A bus is livemix's own summing point
    /// rather than a wire with a negotiated format, so it holds samples and
    /// events side by side and a send into one or a delivery out of one may
    /// cross - that is what lets a MIDI channel reach a desk whose buses were
    /// all made as audio. A direct out has no bus in between: two ports, each
    /// carrying the one thing its format was negotiated for, and nothing to hold
    /// the other. So that one is still refused rather than stored.
    /// **A bus link naming a port that is gone is refused, not stored.**
    /// `a12d8ec5` dropped the signal test and the existence test in one go,
    /// because `signals_agree` answered `None` for both and only the first was
    /// meant to go. What made that costly rather than untidy is the disk:
    /// `bus_output_links.to_port` is `REFERENCES ports (id)` under
    /// `PRAGMA foreign_keys = ON`, the failed insert rolls back the whole batch,
    /// and the flush is behind a `?` in the main loop - so a browser one flush
    /// interval stale, clicking a cell for a port the desk has already dropped,
    /// took the daemon down and live audio with it.
    #[test]
    fn a_bus_link_to_a_port_that_is_gone_is_refused() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        let source = state.add_port(api::Direction::Input, api::Kind::Mono, false);
        let sink = state.add_port(api::Direction::Output, api::Kind::Mono, false);
        state.add_bus(api::Kind::Mono, false);

        let bus = *state
            .buses()
            .lock()
            .keys()
            .next()
            .expect("the bus this test made");

        state.set_bus_input_channels(bus, source, api::ChannelMap::AUTO);
        state.set_bus_output_channels(bus, sink, api::ChannelMap::AUTO);

        let ends = || {
            let buses = state.buses().lock();

            buses
                .get(&bus)
                .map(|b| {
                    (
                        b.inputs.contains_key(&source),
                        b.outputs.contains_key(&sink),
                    )
                })
                .unwrap_or_default()
        };

        assert_eq!(
            ends(),
            (true, true),
            "the links were not made in the first place"
        );

        state.remove_port(source);
        state.remove_port(sink);

        assert_eq!(
            ends(),
            (false, false),
            "removing a port left its bus link behind"
        );

        state.set_bus_input_channels(bus, source, api::ChannelMap::AUTO);
        state.set_bus_output_channels(bus, sink, api::ChannelMap::AUTO);

        assert_eq!(
            ends(),
            (false, false),
            "a bus link was stored against a port that no longer exists, which is \
             the row that fails its foreign key and exits the daemon"
        );
    }

    #[test]
    fn a_bus_crosses_the_signals_where_a_direct_out_does_not() {
        let config = crate::config::Config::new();
        let shared =
            super::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .unwrap();
        let state = shared.shared();

        state.add_port(api::Direction::Input, api::Kind::Mono, false);
        state.add_port(api::Direction::Input, api::Kind::None, true);
        state.add_port(api::Direction::Output, api::Kind::Mono, false);
        state.add_port(api::Direction::Output, api::Kind::None, true);
        state.add_bus(api::Kind::None, true);

        let port = |direction, signal: api::Signal| {
            state
                .ports()
                .lock()
                .values()
                .find(|p| p.direction == direction && p.midi_enabled == signal.is_midi())
                .map(|p| p.id)
                .unwrap()
        };

        let bus = |signal: api::Signal| {
            *state
                .buses()
                .lock()
                .iter()
                .find(|(_, b)| b.midi_enabled == signal.is_midi())
                .map(|(id, _)| id)
                .unwrap()
        };

        let audio_in = port(api::Direction::Input, api::Signal::Audio);
        let midi_in = port(api::Direction::Input, api::Signal::Midi);
        let audio_out = port(api::Direction::Output, api::Signal::Audio);
        let midi_out = port(api::Direction::Output, api::Signal::Midi);

        let audio_bus = bus(api::Signal::Audio);
        let midi_bus = bus(api::Signal::Midi);

        state.set_bus_input_channels(midi_bus, audio_in, api::ChannelMap::AUTO);
        state.set_bus_input_channels(audio_bus, midi_in, api::ChannelMap::AUTO);
        state.set_bus_output_channels(midi_bus, audio_out, api::ChannelMap::AUTO);
        state.set_bus_output_channels(audio_bus, midi_out, api::ChannelMap::AUTO);

        assert!(
            state
                .buses()
                .lock()
                .get(&midi_bus)
                .is_some_and(|b| b.inputs.contains_key(&audio_in)),
            "an audio source could not be sent into a MIDI bus"
        );

        assert!(
            state
                .buses()
                .lock()
                .get(&audio_bus)
                .is_some_and(|b| b.inputs.contains_key(&midi_in)),
            "a MIDI source could not be sent into an audio bus"
        );

        assert!(
            state
                .buses()
                .lock()
                .get(&midi_bus)
                .is_some_and(|b| b.outputs.contains_key(&audio_out)),
            "a MIDI bus could not reach an audio port"
        );

        assert!(
            state
                .buses()
                .lock()
                .get(&audio_bus)
                .is_some_and(|b| b.outputs.contains_key(&midi_out)),
            "an audio bus could not reach a MIDI port"
        );

        state.set_port_output_channels(audio_in, midi_out, api::ChannelMap::AUTO);
        state.set_port_output_channels(midi_in, audio_out, api::ChannelMap::AUTO);

        assert!(
            state
                .ports()
                .lock()
                .get(&audio_in)
                .is_none_or(|p| p.outputs.is_empty()),
            "an audio source was stored as a direct out into a MIDI port"
        );

        assert!(
            state
                .ports()
                .lock()
                .get(&midi_in)
                .is_none_or(|p| p.outputs.is_empty()),
            "a MIDI source was stored as a direct out into an audio port"
        );

        state.set_port_output_channels(midi_in, midi_out, api::ChannelMap::AUTO);

        assert!(
            state
                .ports()
                .lock()
                .get(&midi_in)
                .is_some_and(|p| p.outputs.contains_key(&midi_out)),
            "a MIDI source could not reach a MIDI port directly"
        );
    }
}
