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
///
/// The kind's own word and the lowest number not already spoken for, so adding
/// one after removing another does not collide with what is left. Chosen here
/// rather than by the client because this is what knows the whole set.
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
///
/// A plugin may not be keyed off the port it is running on. That is not a
/// feedback path (the tap is taken ahead of the chain, so it would resolve
/// perfectly well); it is simply a longer way of writing what the detector
/// already does, and offering two ways to say the same thing means one of them
/// is eventually read as meaning something else.
///
/// Broken here rather than the request being rejected, and in one place rather
/// than at each of the ways a plugin can come to be on a host: it is asked when
/// a key is *set*, and again when a plugin is carried or copied onto the very
/// strip it was reading.
fn keyable(host: ChainHost, sidechain: Sidechain) -> Sidechain {
    match host {
        ChainHost::Port { id } if id == sidechain.port => Sidechain::NONE,
        _ if !sidechain.is_keyed() => Sidechain::NONE,
        _ => sidechain,
    }
}

/// Whether `host` may deliver a tap to the port `tap` names.
///
/// A plugin may not tap into the port it is running on, and here that *is* a
/// feedback path rather than a longer way of saying nothing: the opposite of
/// what [`keyable`] refuses. An output port's chains run after everything has
/// been mixed into it, so a tap out of one is delivered on the following cycle
/// and summed back into the very block that produced it: a loop with a block of
/// delay in it and no gain anywhere to hold it down.
///
/// Asked in one place for the same reason a key is, and at the same three
/// moments: when a tap is set, and when a plugin is carried or copied onto the
/// port it was already delivering to.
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
///
/// Arranging one is `api::place_plugin` rather than anything here, because the
/// frontend rearranges its own copy of a chain by the same rules as it sends a
/// move; see `api::ChainPlugin`.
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
    /// Where on that target this view reads.
    ///
    /// The view's own rather than the strip's: a plugin's analyzer has to read
    /// where the plugin sits, which is neither where the strip's meter reads nor
    /// something that should follow it when it moves.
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
        // **A strip's arm is derived, so it is derived here too rather than
        // read back.**
        //
        // The button on a strip stands for "anything on this channel is armed";
        // it is written whenever a lane's arm moves and it is a column in the
        // database only so that it survives a restart. That makes it a *cache*,
        // and a cache read as though it were the answer is one that can be
        // wrong — a row saying a channel is armed with no armed lane under it,
        // or the reverse, with nothing on either surface saying which of the two
        // is lying. Recomputed at load it cannot be either.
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
            // The bus itself is the config model's own answer; what is added
            // here is the links, which name ports and so belong to whoever has
            // both to hand.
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
        // the *lanes'*, and reading it back off a column would be reading a
        // cache that can disagree with what it caches.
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
                // Deep enough for a chord and a fader sweep between two wakeups
                // of a link, and small enough that a link nobody is using costs
                // nothing to have.
                heard: broadcast::Sender::new(256),
                telling: broadcast::Sender::new(256),
                told: Mutex::new(Vec::new()),
                monitor: Mutex::new(super::Monitor::new()),
                plugins: Mutex::new(plugins),
                analyzer_views: Mutex::new(HashMap::new()),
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
                // Empty until the server resolves it, which it can only do once
                // it has read the setting and asked the platform for its data
                // directory. A track that tried to record before then would have
                // nowhere to write, which is what an empty path says.
                tracks_directory: Mutex::new(std::path::PathBuf::new()),
                // The filesystem unless the server says otherwise, which is
                // what a mixer somebody is actually using has.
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
    ///
    /// Cloned out rather than borrowed, because the disk side holds it across
    /// awaits and the borrow would be tied to a temporary `SharedState`.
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
    /// The channel whose request is being acted on, or [`ChannelId::NONE`] for a
    /// change livemix is making by itself. Every event this reports carries it.
    origin: ChannelId,
}

impl<'a> SharedState<'a> {
    #[inline]
    pub(super) fn new(inner: &'a Inner, origin: ChannelId) -> Self {
        Self { inner, origin }
    }

    /// Report a change to every client, attributed to whoever asked for it.
    ///
    /// The one way anything in here reports a change, so that attribution is not
    /// something a mutator can forget: the origin is decided once, where the
    /// state was reached for, rather than passed down through fifty callers.
    #[inline]
    pub(super) fn notify(&self, event: ClientEvent) {
        self.restate_arrangement(&event);
        self.inner.notify(self.origin, event);
    }

    /// Republish what a lane plays, if the event is about a take.
    ///
    /// **Here rather than in each mutator**, because there are eight of them and
    /// the ninth is the one that would be missed — and a missed one is not a
    /// visible bug but audio that goes on playing the way it used to for as long
    /// as the read-ahead lasts. Every snippet change reports itself through one
    /// of the two notify funnels, so asking here is asking once.
    ///
    /// The answer is a hash, so restating it costs nothing when nothing that is
    /// heard has changed; see [`Track::arrangement`].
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
    ///
    /// The coalescing counterpart of [`Self::notify`], and attributed for
    /// exactly the same reason: a fader drag is the one change most likely to
    /// have moved again before the report of it goes out, so a re-sync that
    /// arrives back at the surface that caused it is a fader jumping backwards
    /// under the hand still moving it. Here rather than on `Inner` so that a
    /// mutator cannot mark state dirty without saying whose change it was.
    #[inline]
    fn mark_state_dirty(&self) {
        self.inner.mark_observers_state_dirty(self.origin);
    }

    /// Report a change to every client, including whoever asked for it.
    ///
    /// For the part of a request livemix decides by itself: the identity it
    /// gives a thing that has just been created. Nobody can be holding a newer
    /// copy of that, so there is nothing for the report to arrive over the top
    /// of, and the client that asked has no other way of learning it.
    ///
    /// **And for a cascade**, which is the same thing said about a removal: a
    /// client that narrows a port asks for the *port*, and what goes with it is
    /// livemix's own answer to that. Attributed, the browser that asked is the
    /// one place the removal never reaches — so it keeps a link the server no
    /// longer has, offers it for editing, and every edit lands on
    /// `set_graph_link_rule` finding nothing and reporting nothing. A rule that
    /// is on screen and does nothing whatsoever.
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
    ///
    /// Ordered by identifier rather than by however the map happens to iterate,
    /// so a membership that has not changed produces the same list twice and the
    /// audio backend can tell one from the other by comparing them. What the
    /// order *is* does not matter (the gains multiply), only that it is stable.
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
    pub(crate) fn inner_driving(&self) -> &Mutex<HashMap<api::PortId, api::MachineId>> {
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
    ///
    /// One per link, so each subscriber filters the same stream against what it
    /// asked for; see the field's own docs.
    #[inline]
    pub(crate) fn on_heard(&self) -> broadcast::Receiver<(api::PortId, Arc<[u8]>)> {
        self.inner.heard.subscribe()
    }

    /// Everything this desk's devices have said; see `super::monitor`.
    #[inline]
    pub(crate) fn inner_monitor(&self) -> &Mutex<super::Monitor> {
        &self.inner.monitor
    }

    /// Pass one message on to whatever links are listening.
    ///
    /// Answers nothing: a send with no receivers is not a failure, it is a desk
    /// nobody has joined.
    #[inline]
    pub(crate) fn heard(&self, port: api::PortId, data: &[u8]) {
        // **Asked before it is copied.** This runs on the audio thread, once per
        // message a surface sends, and the copy is an allocation — so a desk
        // with no links on it would be allocating for every knob turn to feed a
        // broadcast nobody is subscribed to.
        if self.inner.heard.receiver_count() == 0 {
            return;
        }

        let _ = self.inner.heard.send((port, Arc::from(data)));
    }

    /// Take a copy of everything this desk tells devices on other machines.
    #[inline]
    pub(crate) fn on_telling(&self) -> broadcast::Receiver<(api::PortId, Arc<[u8]>)> {
        self.inner.telling.subscribe()
    }

    /// Tell a device on another machine where one of its controls is.
    ///
    /// By what *this* desk knows it as; the link turns that into the name the
    /// machine holding the hardware uses, since it is the one that knows which
    /// machine that is.
    #[inline]
    pub(crate) fn tell_shared(&self, port: api::PortId, data: &[u8]) {
        // Asked before it is copied, for the reason [`SharedState::heard`] is.
        if self.inner.telling.receiver_count() == 0 {
            return;
        }

        let _ = self.inner.telling.send((port, Arc::from(data)));
    }

    /// How many messages wait for the audio thread before the oldest are let go.
    ///
    /// A fader sweep is a hundred and twenty messages and a link wakes every two
    /// milliseconds, so this is more than a burst and small enough that a desk
    /// with no audio thread cannot grow one of these without bound.
    const TOLD_LIMIT: usize = 512;

    /// Hold one message for a device of this desk, from a machine driving it.
    pub(crate) fn tell_device(&self, port: api::PortId, data: &[u8]) {
        let mut told = self.inner.told.lock();

        // The oldest goes, which is the honest one to lose: it is telling a
        // fader where it was, and the newer message says where it is.
        if told.len() >= Self::TOLD_LIMIT {
            told.remove(0);
        }

        told.push((port, data.to_vec()));
    }

    /// Take everything waiting to be passed on to this desk's own devices.
    ///
    /// Drained into the caller's buffer, which is reused across passes: this
    /// runs on the audio thread's control plane, where allocating once per
    /// wakeup for a link nobody is driving is exactly the work to avoid.
    pub(crate) fn take_told(&self, out: &mut Vec<(api::PortId, Vec<u8>)>) {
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
    ///
    /// Cloned rather than borrowed, because every caller is about to build a
    /// path from it and holding the lock across a filesystem call is exactly the
    /// thing this layer never does.
    #[inline]
    pub(crate) fn tracks_directory(&self) -> std::path::PathBuf {
        self.inner.tracks_directory.lock().clone()
    }

    /// Say where takes are written, once the server has worked it out.
    ///
    /// Called once, before anything can record. Not a setting being applied —
    /// that is the `tracks` config row — but the *resolution* of it, which only
    /// the server can do because an absent setting means whatever data directory
    /// this platform hands out.
    #[inline]
    pub(crate) fn set_tracks_directory(&self, directory: std::path::PathBuf) {
        *self.inner.tracks_directory.lock() = directory;
    }

    /// Where recordings are kept: the directory a take is named in, and what
    /// that name means.
    ///
    /// The pair, because every caller wants both — it builds a path and then
    /// does something with it — and because asking for them separately is two
    /// chances to hold one and forget the other. Cloned rather than borrowed for
    /// the reason each half is: the caller is about to do IO, and no lock this
    /// layer holds is ever held across that.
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
        {
            let mut config = self.inner.config.lock();

            if config.get(&key) == Some(&value) {
                return;
            }

            // The keys the server acts on rather than merely stores are decoded
            // here, where they are written, so that everything downstream,
            // including the audio backend's control plane, reads a typed value.
            // A payload this build cannot read falls back to the default, which
            // for the graph means wanting nothing and leaving it alone, for the
            // device periods means asking every device for the same size, and
            // for solo means the tap it ships with.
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

            // The one key acted on outside this struct, because what it moves is
            // the process's subscriber and there is no second copy of that to
            // keep. A payload this build cannot read means nobody has said,
            // which hands the run back to `RUST_LOG` — the same answer an
            // absent field gives, and the safe one: it cannot leave a mixer
            // logging at `trace` because a row was half understood.
            //
            // Applied here rather than where the row is stored so that it lands
            // the moment a browser writes it. That is the whole feature: the run
            // worth turning up is the one already going wrong, and a level that
            // waited for a restart would be answered by throwing away the run
            // that raised the question. See `crate::logging::set_level`.
            if key == api::ServerConfig::KEY {
                crate::logging::set_level(
                    api::ServerConfig::decode(&value).and_then(|config| config.level),
                );
            }

            config.insert(key, value);
        }

        self.notify(ClientEvent::ConfigChanged(key));
    }

    /// Forget one application-level configuration value.
    ///
    /// The two the server acts on are not decoded back to their defaults here.
    /// Nothing removes them (they are seeded by the schema and only ever
    /// written), so a removal reaching one would be a client asking for
    /// something it has no way to ask for, and answering it would mean deciding
    /// what "no graph setting at all" means to a running audio thread.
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
    ///
    /// A session starts out showing nothing in particular: it has no settings
    /// of its own until whoever joins it arranges something, at which point
    /// every default they left alone is simply absent.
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
        // both the identifier and the name, so the client that asked has nothing
        // it could have put in its own model and nothing newer for this to land
        // on top of. Attributed, this was the one creation in livemix its
        // requester never heard about: the picker went on offering the sessions
        // it already knew, and the window that opens to name the new one had no
        // session to draw and came up blank.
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
    ///
    /// The default session is refused rather than reported: it is what clients
    /// in a removed session fall back to, so there has to be one left.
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
            // A setting for a session that has since been removed has nowhere
            // to go: writing it would leave a row the schema's cascade has
            // already taken the parent of.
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
    ///
    /// **The identifier the sender asks for is a preference.** Every session
    /// that has ever drawn its shipped mixer has written `mix[0x1]`, so the
    /// commonest send of all is one whose name is already taken at the other
    /// end; keeping it would write over somebody's arrangement rather than
    /// arriving beside it. Kept where it is free, because a mixer that lands
    /// under the name it left with is one the two sessions can be talked about
    /// in the same words.
    ///
    /// Answers where it landed, or `None` when there is no such session any
    /// more. That answer is what a *move* waits for: the sender unmakes its own
    /// copy only once this one exists, or a session removed between the press
    /// and this would take the arrangement with it.
    pub(crate) fn send_to_session(
        &self,
        session_id: SessionId,
        item: api::SessionItem,
        value: Value,
    ) -> Option<api::SessionItem> {
        // Refused rather than redrawn: an empty identifier names nothing
        // everywhere else here, and one that arrives is a sender with a bug
        // rather than a clash to settle.
        if item.is_empty() {
            return None;
        }

        let landed = {
            // Asked before a name is drawn, so that a session removed a moment
            // ago is answered rather than written into. `set_session_setting`
            // asks again, which is the check that actually holds — this one is
            // what makes the answer honest.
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
    ///
    /// Counted from the live client set rather than kept as a tally, so a
    /// client that disappears without saying so cannot leave one behind.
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
    ///
    /// **Per machine and restated whole**, which is what arrives: a machine that
    /// is sharing nothing says so with an empty list, and one whose link has
    /// gone is taken out by the link. Everything else is left exactly as it is,
    /// because what another machine shares is none of this one's business.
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
            // ends restate on a clock, and a browser told about it every time
            // would redraw the settings page while somebody was typing in it.
            wanted.sort_by_key(|shared| (shared.machine, shared.port));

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

        // The window also joins the history, which is what the DSP chart is
        // drawn from and what is written to the cache on the way out.
        //
        // A separate lock from the one above, and a separate `try_lock`: this is
        // reached from the audio thread once a second, and a reader holding
        // either of them is a reason to skip a sample rather than to wait. The
        // ring is allocated to its full length at startup and never grows, so
        // pushing into it costs the window's own device list and nothing else;
        // see `TIMINGS_HISTORY`.
        //
        // Read **before** the history lock is taken, and read at all only
        // because the backend has just written it: `set_device_health` is the
        // line above this one on the audio thread's own tick, so what is here is
        // this window's totals rather than the last one's. Taking the two locks
        // the other way round is the one ordering that could deadlock against a
        // reader holding `device_health` and asking for the history.
        let devices = self.inner.device_health.try_lock().map(|open| open.clone());

        if let Some(mut history) = self.inner.timings_history.try_lock() {
            if history.samples.len() >= TIMINGS_HISTORY {
                history.samples.pop_front();
                history.first += 1;
            }

            // What went wrong *under this window*, which is the running totals
            // now against where they stood at the end of the last one. Only a
            // delta merges, and merging is what the chart's zoom is made of.
            let health = update.health.since(&history.health);
            history.health = update.health;

            // The same arithmetic per device, matched by name rather than by
            // position: an endpoint that was opened or closed since the last
            // window moves every entry after it, and a baseline read by position
            // would then difference one device against another's totals — which
            // saturates to zero one way and to a burst of invented faults the
            // other.
            //
            // A device with no baseline is one opened inside this window, and
            // its totals are already the window's own; see `DeviceWindow::since`.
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
    ///
    /// Handed out whole because that is how a client is given the chart when it
    /// connects; after that it is sent only what has been pushed since, which is
    /// what the sequence is for.
    pub(crate) fn timings_history(&self) -> (u64, Vec<api::TimingSample>) {
        let history = self.inner.timings_history.lock();
        (history.first, history.samples.iter().cloned().collect())
    }

    /// The windows pushed since `seq`, and where the first of them sits.
    ///
    /// Clamped to what is still held rather than reporting a gap: a client this
    /// far behind has lost windows the server no longer has, and the honest
    /// answer is the oldest one it does. In practice the socket asks once a
    /// second and the audio thread publishes once a second, so this is one
    /// window, occasionally two, and regularly none, which is exactly why the
    /// windows are asked for by sequence and not taken from the live reading.
    pub(crate) fn timings_since(&self, seq: u64) -> (u64, Vec<api::TimingSample>) {
        let history = self.inner.timings_history.lock();

        // Clamped both ways: up to the oldest window still held, since a client
        // further behind than that has lost windows nobody has any more, and
        // down to one past the newest, so that an ask from ahead of the ring is
        // answered with nothing rather than with a sequence that runs past it.
        let first = seq.clamp(history.first, history.next());
        let skip = (first - history.first) as usize;

        (first, history.samples.iter().skip(skip).cloned().collect())
    }

    /// Put back a history read out of the cache at startup, numbered as it was
    /// when it was written.
    ///
    /// Put *ahead* of whatever has been measured since rather than replacing it:
    /// the audio thread may well have published a window already by the time the
    /// database has been read, and a restored hour must not discard the first
    /// seconds of the run it is being restored into. Those few windows are then
    /// renumbered to follow the restored ones, which is where they belong: they
    /// came after.
    ///
    /// Renumbering is only safe because this runs before the server accepts a
    /// connection, so nobody has been told the old numbers. That is also the
    /// whole reason to do it: a browser records the stretch of chart it is
    /// looking at by these numbers, and starting each run from zero would leave
    /// it frozen on some unrelated minute after a restart.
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

        // Newest first, so running out of room drops the *oldest* of them and
        // the front of the ring is no longer the window `first` named. What is
        // left still carries its own numbers, and this is which one it starts at.
        history.first = first + (total - restored);
    }

    /// Try to get timings, with the health counters as they read over the last
    /// [`api::HEALTH_WINDOW`] published windows.
    ///
    /// The rolling count is worked out here rather than by each reader, because
    /// the tray and the browsers disagreeing about how many glitches there have
    /// been would leave the one that is watching when nothing else is telling a
    /// different story, and there is nowhere else both of them pass through.
    #[inline]
    pub(crate) fn get_timings(&self) -> Timings {
        let mut timings = *self.inner.timings.lock();
        timings.health = self.recent_health();
        timings
    }

    /// Say what each device the backend has open is doing.
    ///
    /// **`try_lock`, and a skipped write where somebody is reading**, for the
    /// same reason [`SharedState::update_timings`] does it: this is reached from
    /// the audio thread once a second, and a reader holding the lock is a reason
    /// to miss one publish rather than to make the mixer wait on a browser.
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
    ///
    /// Summed out of the history rather than kept as a running total with a
    /// baseline moved under it by hand. A total only ever goes up, so it had to
    /// be cleared to stay useful, and until somebody cleared it the tray went on
    /// warning about a fault from an hour ago, which is a tray that has to be
    /// ignored to be used. This falls back to zero on its own, and answers the
    /// question both readers are actually consulted for: is it glitching *now*.
    ///
    /// The windows carry per-window deltas already ([`api::TimingSample::
    /// health`]), so this is a sum and not a difference, and it is the same
    /// arithmetic the chart does when it merges a column.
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
    ///
    /// Cloned rather than borrowed: `bind` asks it once per endpoint while
    /// opening them, and holding the lock across that would be holding it across
    /// COM calls. It is a handful of short strings.
    ///
    /// **Dead on every platform but one, by construction.** The only reader is
    /// the WASAPI backend, and a backend that opens its own devices is the only
    /// kind that has a period to ask per device — so the `expect` says which
    /// platform this is for rather than leaving a warning that is always there
    /// and therefore never read.
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "read by the WASAPI backend alone")
    )]
    #[inline]
    pub(crate) fn device_periods(&self) -> api::DevicePeriods {
        self.inner.device_periods.lock().clone()
    }

    /// Publish something the audio backend has learned about the graph clock.
    ///
    /// Read-modify-write because the parts arrive separately: the daemon's
    /// settings when it reports them, the negotiated format when a port finishes
    /// negotiating.
    #[inline]
    pub(crate) fn update_graph_clock(&self, f: impl FnOnce(&mut GraphClock)) {
        f(&mut self.inner.graph_clock.lock());
    }

    /// What is known about the graph clock.
    #[inline]
    /// What the graph is *actually* running at: the rate, and the frames in a
    /// cycle. Both as the last cycle reported them, not as the daemon prefers.
    ///
    /// Zero and zero before a cycle has run, which is a graph that has not said
    /// yet — deliberately not a guess, because what an offer made against a
    /// guessed rate buys is a far end that refuses it and has to be told again.
    ///
    pub(crate) fn graph_clock_rate(&self) -> (u32, u32) {
        (self.graph_rate(), self.graph_quantum())
    }

    pub(crate) fn graph_clock(&self) -> GraphClock {
        self.inner.graph_clock.lock().clone()
    }

    /// Whether livemix is asking for realtime, without waiting for anybody.
    ///
    /// **`try_lock`, and `None` where somebody is reading**, for the reason
    /// [`SharedState::set_device_health`] gives: this is asked from the audio
    /// thread once a second, and a browser holding the clock is a reason to
    /// ask again next second rather than to make the mixer wait on it. The
    /// one field, rather than a clone of the clock with its list and its
    /// string in it, because one field is all that thread reads.
    ///
    /// **Dead on every platform but one, by construction**, exactly as
    /// [`SharedState::device_periods`] is: the only reader is
    /// `windows::Scheduling`, because MMCSS registers whoever *calls* it and so
    /// is the one grant a thread has to take for itself. Everywhere else the
    /// control plane promotes the tid it was handed and this is never asked. So
    /// the `expect` says which platform it is for rather than leaving a warning
    /// that is always there and therefore never read.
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
    ///
    /// A command rather than a setting: nothing about it is stored, and it is
    /// answered even when enforcement is off, which is the whole point of the
    /// button behind it. `None` releases the graph, per field.
    #[inline]
    pub(crate) fn force_clock(&self, quantum: Option<u32>, rate: Option<u32>) {
        self.notify(ClientEvent::ForceQuantum { quantum, rate });
    }

    /// Tell every MIDI destination to stop.
    ///
    /// Nothing is stored and nothing changes here: the event is the whole of it,
    /// and the cycle that picks it up is what does the work. See
    /// [`api::MidiPanicRequest`].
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
    ///
    /// **The server's own copy of the rule the matrix draws** (`Crossing::of`),
    /// and it is deliberately a second copy rather than a shared one: what a
    /// browser does not draw and what a server will not store are two different
    /// promises, and the second has to hold for a client that was never told —
    /// an older build, a hand-made request, a session that had the port when it
    /// pressed.
    ///
    /// An end that is not there answers `false`: a route naming something that
    /// has gone is not one to make, whatever the other end carries.
    fn signals_agree(&self, from: Option<Signal>, to: Option<Signal>) -> bool {
        matches!((from, to), (Some(from), Some(to)) if from == to)
    }

    /// Set the volume for a port.
    pub(crate) fn update_state(&self, target: ControlTarget, mut f: impl FnMut(&mut State)) {
        let mut changed = false;

        // Whether pressing solo here clears it everywhere else. Read before the
        // state locks are taken, because it lives behind a lock of its own and
        // holding four at once is how a deadlock is invented.
        let exclusive = self.solo_config().exclusive;

        {
            let mut ports = self.inner.ports.lock();
            let mut buses = self.inner.buses.lock();
            let mut dcas = self.inner.dcas.lock();

            // One target, and only ever one. This used to fan out across every
            // strip sharing a control group, which is the thing a DCA does
            // better: a group moved each member's own fader, so a strip could
            // not be read on its own afterwards, while a DCA leaves every fader
            // where its hand left it.
            // Whether this update engaged solo, which is the only thing an
            // exclusive solo acts on: clearing one, or moving a fader, leaves
            // every other strip exactly where it is.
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
                // A DCA is mirrored exactly as every other fader is, and
                // nothing else happens here: the strips under it hold a
                // clone of this same handle, so the move reaches all of them
                // the moment it lands rather than being fanned out.
                ControlTarget::Dca { id } => {
                    if let Some(dca) = dcas.get_mut(&id) {
                        f(&mut dca.state);
                        dca.control.store(dca.state);
                        engaged = dca.state.solo;
                        changed = true;
                    }
                }
            }

            // An exclusive solo is one at a time, so engaging one here clears
            // the switch on every other strip that carries one.
            //
            // The *switch*, and not the folded result: a strip that reads as
            // soloed only because a DCA riding it is has nothing of its own to
            // clear, and clearing the DCA on its behalf would take every other
            // strip under that DCA out too. Clearing the DCA's own switch is
            // what stands for that, and it is in this same walk.
            //
            // Every one of these writes its lock-free mirror, exactly as the
            // strip that was pressed did. The single dirty flag below is what
            // tells the observers, so this stays one broadcast however many
            // strips it touched.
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
    ///
    /// The name is chosen here rather than by the caller because this is what
    /// knows which names are already taken. Everything else about the port is
    /// configured afterwards, from its own strip.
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
                // whatever was asked for and nothing downstream reads it. Held
                // to here rather than left to the caller, since this is what
                // decides the rest of the row too.
                if signal.is_midi() { Kind::Mono } else { kind },
                signal,
                Style::default(),
            ),
        );

        drop(ports);

        // Reported to whoever asked as well; see `notify_created`. The name is
        // as much livemix's to decide as the identifier, so a client cannot have
        // put this strip on screen for itself.
        self.notify_created(ClientEvent::PortUpdated(port_id));

        // The name, channel and colours are configuration rather than columns,
        // so they are stated as such, the same way a later edit to any of them
        // will be.
        for field in ConfigField::PORT {
            self.notify_created(ClientEvent::PortConfigChanged(port_id, field.key()));
        }

        port_id
    }

    /// Add a **control port** on the input side, or a **feedback port** on the
    /// output side: the two halves of how a control surface meets this desk.
    ///
    /// One call rather than an add followed by a setting, because the two are
    /// one gesture wherever a person makes one — the routing matrix offers them
    /// as things to add — and a port that was a control port a moment *after*
    /// it appeared would be one the mixer briefly read as a channel.
    pub(crate) fn add_control_port(&self, direction: api::Direction) -> PortId {
        let port_id = self.add_port(direction, Kind::Mono, Signal::Midi);
        self.set_port_config(port_id, ConfigField::Control.key(), Value::i64(1));
        port_id
    }

    /// Add a port under an identifier the caller chose.
    ///
    /// **For a test that runs the model and the mixer as two models**, which is
    /// what the control-plane tests deliberately do: the rig hands out port
    /// identifiers of its own, and a message crossing between the two is only
    /// the same port if both sides agree on what it is called. Nothing in the
    /// running desk names a port before it exists — an identifier is livemix's
    /// to draw (see [`SharedState::add_port`]) precisely so that no client can
    /// have put a strip on screen for itself.
    #[cfg(test)]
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
                Style::default(),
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
        {
            let mut ports = self.inner.ports.lock();

            let Some(port) = ports.get_mut(&port_id) else {
                return;
            };

            if !port.set_config(key, &value) {
                return;
            }
        }

        self.notify(ClientEvent::PortConfigChanged(port_id, key));
    }

    /// Set a port's channel layout.
    ///
    /// Widening or narrowing a port changes how much of the graph it occupies,
    /// so this goes through [`Self::update_port`], which cascades the graph
    /// links a narrowed port leaves behind.
    pub(crate) fn set_port_kind(&self, port_id: PortId, kind: Kind) {
        self.update_port(port_id, |port| {
            if port.kind == kind {
                return false;
            }

            port.kind = kind;
            true
        });
    }

    /// Remove the given port.
    pub(crate) fn remove_port(&self, port_id: PortId) {
        let mut ports = self.inner.ports.lock();

        if ports.remove(&port_id).is_some() {
            // And into every direct out aimed at it. The ones *leaving* it went
            // with the port itself, since they are held on the source; these are
            // the other end, and the database's own foreign key takes them the
            // same way. Done under the lock the removal already holds, before it
            // is given up.
            for port in ports.values_mut() {
                port.outputs.remove(&port_id);
            }

            drop(ports);

            // **A removed port stops being something the traffic window can
            // describe, so what it said goes with it.** Driven from the removal
            // rather than from the monitor's own pass because *removed* and
            // *never a control port* are the same absence from the desk and
            // only this side knows which of them happened; see
            // `SharedState::forget_midi_source` for why that distinction is the
            // whole of it.
            //
            // The ports lock is given up above, before the monitor's is taken
            // here — nothing takes those two in the other order, and it is a
            // map removal with no IO, so nothing is held across an await.
            self.forget_midi_source(port_id);

            self.notify(ClientEvent::PortRemoved(port_id));

            // Cascade: drop any graph links that referenced this port so shared
            // state stays consistent with the database cascade.
            //
            // **Reported unattributed**, like a creation and for the same
            // reason: the client asked for the *port*, and which links go with
            // it is livemix's own answer. Attributed, the browser that asked is
            // the one place the removal never reaches — so it keeps links
            // pointing at a port it has already dropped, and a rules window
            // named after one of them can never be pruned.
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

            // Cascade into every bus that routed the port, mirroring the
            // database's foreign keys. Observers learn of it from the port's own
            // removal, which is what they key these links on.
            {
                let mut buses = self.inner.buses.lock();

                for bus in buses.values_mut() {
                    bus.inputs.remove(&port_id);
                    bus.outputs.remove(&port_id);
                }
            }

            // And into every plugin that was delivering an output to it, for
            // exactly the same reason: a tap is a link the port's own foreign
            // key takes with it, so leaving it here would be shared state
            // outliving the row that backs it. Chains hosted *by* the port go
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
    ///
    /// No event is emitted: the rows are already gone from the database by the
    /// same foreign key that removed the host, and observers learn the chain is
    /// gone from the host's own removal.
    fn drop_chain(&self, host: ChainHost) {
        self.inner.plugins.lock().remove(&host);
    }

    /// Edit a port, reporting it if the edit changed anything.
    ///
    /// **Narrowing a port keeps the rules on the channel it loses.** It used to
    /// delete them — a stereo port taken to mono lost its right-hand rules
    /// outright — which is the opposite of what the rules window says about a
    /// channel that is not there (`rules-channel-absent`: *these rules are kept,
    /// and take effect again if it comes back*), and it is the wrong answer for
    /// the same reason a rule may name a device that is unplugged: a rule is
    /// written against a graph that moves, and a port going mono for an
    /// afternoon is exactly that.
    ///
    /// Nothing has to be torn down here for that to be safe. A rule's own end is
    /// resolved per channel (`Bridge::strip_endpoint`), so a rule naming a
    /// channel the port has not got resolves to nothing, and
    /// `reconcile_graph_links` takes its links down and puts them back when the
    /// channel returns — the same path an unplugged device already takes.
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
    ///
    /// Reuses the `PortUpdated` event so the change reaches the audio backend
    /// (which toggles its analyzer), the web observers and persistence alike.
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
    ///
    /// Reuses the `BusInputUpdated` event so the change reaches the audio
    /// backend, the web observers and persistence alike, the same way a port's
    /// own toggle rides `PortUpdated`.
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
    ///
    /// Reuses `PortUpdated` so the change reaches the audio backend, the web
    /// observers and persistence alike.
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
    ///
    /// Trim is a knob like any other, so it takes the same coalescing path as
    /// gain: the value is mirrored into the lock-free cell the audio backend
    /// polls, and observers are marked dirty rather than sent an event per
    /// change. Only an input port has a trim; setting one on an output port
    /// would apply nowhere, so it is ignored.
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
    ///
    /// Takes the same coalescing path as [`Self::set_port_trim`], and for the
    /// same reason: it is applied at the same point, and the audio backend polls
    /// it from a cell rather than being woken. A press rather than a drag, so
    /// there is nothing to coalesce, but a flip that arrived by one road while
    /// the trim beside it arrived by another would be two answers to "what is
    /// the head of this strip doing".
    ///
    /// Only an input port has anything ahead of its fader to invert; setting one
    /// on an output port would apply nowhere, so it is ignored.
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
    ///
    /// Takes the same coalescing path as [`Self::set_port_trim`]. Only a stereo
    /// port has sides to balance, so a mono port ignores it.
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
    ///
    /// Takes the same coalescing path as [`Self::set_port_balance`], and for the
    /// same reason: it is a knob. Only a stereo bus has sides to balance, so a
    /// mono bus ignores it.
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
    ///
    /// Takes the same coalescing path as [`Self::set_port_balance`]. Whether a
    /// source has sides to sit between is decided by the bus it is delivered
    /// into, which the mix already resolves per bus channel, so no layout is
    /// checked here.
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
    pub(crate) fn reorder_port(&self, port_id: PortId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut ports = self.inner.ports.lock();

        let Some(direction) = ports.get(&port_id).map(|p| p.direction) else {
            return;
        };

        let mut sort = ports
            .values()
            .filter(|p| p.direction == direction)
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
            // A sequence has no channel layout, so a MIDI bus is mono whatever
            // was asked for — the same rule `add_port` holds a MIDI port to, and
            // for the same reason.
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
    ///
    /// Every strip it was riding goes back to its own fader, so the removal has
    /// to reach the audio backend as a change to those strips and not only as
    /// the DCA's disappearance. `DcaRemoved` is that change: the backend
    /// rebuilds every strip's list of DCAs from what is left.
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
    ///
    /// Stating the membership rather than toggling it, so the request is
    /// idempotent and two surfaces pressing the same button cannot undo each
    /// other.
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
    ///
    /// Mirrors the database's cascade. No event per assignment: observers key
    /// these on the strip, which they have already been told is gone, so the
    /// only client that has to hear about it is the audio backend, and it
    /// rebuilds from the strip's own removal.
    fn drop_dca_assignments(&self, target: DcaTarget) {
        let mut dcas = self.inner.dcas.lock();

        for dca in dcas.values_mut() {
            dca.targets.remove(&target);
        }
    }

    /// Disconnect every lane tapping a strip that has gone.
    ///
    /// **Detached, not removed.** A lane holds takes, and a take is the one
    /// thing in this model that cannot be made again — where a port, a bus and
    /// everything on them can. Losing a port happens whenever a device is
    /// unplugged, which is not a reason to throw a recording away, so the lane
    /// stays and says it has no tap until it is pointed at something else.
    ///
    /// It records nothing and plays nothing while it is detached: the mixer is
    /// never told about a lane with no target at all (`refresh_tracks`), which
    /// is also why nothing on the audio side has to know that being detached is
    /// a state.
    ///
    /// The strip's own record button goes out with it, because that button is
    /// only ever "anything on this channel is armed" and there is no longer a
    /// channel; the row goes with the strip's, and nothing here has to say so.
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

                    // **A feed that has gone falls back rather than detaching.**
                    // The lane still knows where it records from, and a strip
                    // being unplugged is no reason to make it forget — so it goes
                    // back to being heard where it is recorded, which is what
                    // every lane does until it is told otherwise.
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
    ///
    /// Reuses `PortUpdated` so the change reaches the audio backend, the web
    /// observers and persistence alike. Only an output port can be a monitor: a
    /// monitor is somewhere a signal leaves for, and an input port is not.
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
    ///
    /// Half of what decides whether a take is captured; every track pointed at
    /// this strip carries the other half. The audio thread reads both cells and
    /// ands them, which is what keeps the two surfaces from having to know about
    /// each other.
    ///
    /// The lock-free mirror is written here and the event queued as well, unlike
    /// a fader: arming is a press rather than a drag, so there is no burst to
    /// coalesce, and the tracks window has to redraw which lanes would capture.
    /// Arm or disarm every lane recording this strip.
    ///
    /// **The button on a strip works the lanes**, rather than being a second
    /// switch that has to agree with them. It was the other half of an AND — the
    /// strip armed *and* the track armed — which meant a channel could be armed
    /// with every lane on it disarmed, and the button lit while nothing would be
    /// captured. There is one question, "is this channel going to tape", and it
    /// is answered where the take actually comes from.
    ///
    /// What the strip carries is kept as the answer to that question, which is
    /// what the mixer draws, what the audio thread reads, and what is written
    /// down; see [`Self::sync_strip_record`].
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
            // Goes through the mutator so each lane is reported: the tracks
            // window is drawing these arms too, and it hears about them the way
            // it hears about everything else.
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
    ///
    /// Split out because it is reached two ways — a press on the strip, and a
    /// lane's arm moving underneath it — and both have to write the same three
    /// things: the field the database reads, the lock-free cell the audio thread
    /// reads, and the event every browser reads.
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
    ///
    /// `None` is a strip that is not there, which is a track whose target has
    /// gone: it captures nothing, which is what an absent handle has to mean at
    /// every reader. Answering a fresh `AtomicBool` set to `false` instead would
    /// be indistinguishable from a strip that is simply disarmed, and would keep
    /// Add a recording track bound to one strip.
    ///
    /// Named after the strip it taps rather than `track1`, because a track
    /// exists to hold a take of *that channel* and the name is the only thing on
    /// the lane that says which. A second track on the same strip takes the
    /// lowest number not already spoken for, exactly as a port or a bus does —
    /// the shared name is the point, so numbering is what tells them apart.
    ///
    /// Answers the identifier so that a caller which created the track in order
    /// to arm it can go on and do so. Everything else learns of it from the
    /// unattributed report.
    pub(crate) fn add_track(
        &self,
        target: Option<TrackTarget>,
        insertion: Insertion,
    ) -> Option<TrackId> {
        // A lane may be made with no tap at all — somewhere to put takes that
        // is pointed at something later, which is the same state a lane is left
        // in when its strip goes away. A lane *on* a strip may only be made on
        // one that exists, and this is what says whether it does.
        if let Some(target) = target {
            self.strip_name(target)?;
        }

        let track_id = TrackId::random();

        {
            let mut tracks = self.inner.tracks.lock();

            let order = tracks.len() as u32;

            // The sentinel means "never written" rather than a point that was
            // chosen, so a request that has not chosen gets the default for the
            // kind of strip it is on; see [`default_insertion`].
            let insertion = match (insertion, target) {
                (Insertion::Unknown, Some(target)) => self.default_insertion(target),
                // A lane with nothing to tap has no strip to take a default
                // from; it gets one when it is pointed at something.
                (Insertion::Unknown, None) => Insertion::default(),
                (insertion, _) => insertion,
            };

            // **Unnamed.** A track with no name of its own is drawn as the thing
            // it records, which is what a lane is for — so copying the strip's
            // name in at creation would freeze it: rename the channel and the
            // lane goes on saying what it used to be called, and there is no way
            // to tell that from a lane somebody deliberately named after it.
            // Empty means "whatever this records", and the one place that has to
            // resolve it is the one place that draws it.
            tracks.insert(
                track_id,
                Track::new(track_id, order, String::new(), target, insertion),
            );
        }

        // Unattributed, like every creation: the server named it, so the client
        // that asked has nothing in its model to clobber and this is the only
        // announcement the track will ever get. See `notify_created`.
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
    ///
    /// A track is created unnamed, so this is the resolution every reader has to
    /// make and it is made once here. The two locks are taken one after another
    /// rather than one inside the other — the tracks lock is dropped before the
    /// strip is asked — because holding two of them at once is how a lock order
    /// comes to exist and then to be inverted somewhere else.
    pub(crate) fn track_name(&self, track_id: TrackId) -> Option<String> {
        let (name, target) = {
            let tracks = self.inner.tracks.lock();
            let track = tracks.get(&track_id)?;
            (track.name.clone(), track.target)
        };

        if !name.is_empty() {
            return Some(name);
        }

        // A lane with no tap has nothing to be named after, which is a name the
        // surface has to supply rather than one this can.
        self.strip_name(target?)
    }

    /// Where a new track taps, when nothing has said.
    ///
    /// **The point where the strip is the thing you meant to record.** On an
    /// input and on a bus that is the head of it: an input is a microphone, and
    /// what you want on tape is the microphone rather than the microphone as it
    /// happens to be set in today's mix — the fader will be moved, and a take
    /// with a fader move recorded into it cannot be un-moved. On an **output**
    /// the opposite holds, and for the same reason: an output *is* the mix, so
    /// the only interesting point on it is the very end, after everything that
    /// shapes it.
    ///
    /// A track on a strip that is no longer there keeps the general default;
    /// there is nothing to ask.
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
    ///
    /// Kept for the tests: `set_strip_record` walks the lanes itself now, so
    /// nothing in the application asks this any more.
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
    ///
    /// Takes already recorded are left exactly where they are. What was captured
    /// was captured somewhere, and rewriting a take's provenance is the one
    /// thing this feature never does; they go on playing back into wherever the
    /// track now points, which is what repointing a lane asks for.
    pub(crate) fn set_track_tap(
        &self,
        track_id: TrackId,
        target: Option<TrackTarget>,
        insertion: Insertion,
        channels: ChannelMap,
    ) {
        // The strip it was on, so its button can be recomputed once the lane has
        // left it. **Both ends have to be told**: a lane repointed away from the
        // last armed lane on a channel leaves that channel's button lit with
        // nothing under it, which is the button saying a take will be made where
        // none can be.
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
    ///
    /// Nothing about what it *records* moves, which is the whole of what a feed
    /// is: the tap is untouched, so a take still comes off the channel it always
    /// did and only where it is heard has changed.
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

        // The strip's own switch is what the mixer draws, and it stands for
        // "anything on this channel is armed" — so arming a lane over here lights
        // the button over there. Recomputed rather than assumed, because
        // disarming one of two lanes on a channel must leave it lit.
        if let Some(target) = target {
            self.sync_strip_record(target);
        }
    }

    /// Make the strip's record button agree with the lanes tapping it.
    ///
    /// The button on a strip and the arms on the lanes it feeds are one fact
    /// asked in two places, so one of them has to be derived — and it is this
    /// one, because a lane is where a take actually comes from. What the strip
    /// carries is the answer, kept up to date here so that the mixer, the audio
    /// thread and the database all read the same thing.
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
    ///
    /// The three together for the reason [`Self::update_state`] takes them
    /// together: they are one control read as one snapshot, and a mute that
    /// arrived without the gain beside it would restate the gain from before
    /// the drag that is still in progress.
    ///
    /// **A lane's mute and solo are the lane's own**, not the tapped strip's.
    /// See [`api::SetTrackStateRequest`] for the distinction, and
    /// `mixer::Playbacks::poll` for where soloing is resolved into muting every
    /// other lane.
    ///
    /// Knob-rate, so it writes the lock-free mirror and sets the coalescing
    /// flag rather than queueing an event each: a drag is one batched write and
    /// one re-broadcast per burst, exactly as every other fader here is.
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

        // **The whole lane, takes and all.** This is the most expensive press in
        // the application — every recording on the lane stops being named and
        // becomes reapable — so it is the one that most needs a way back. The
        // step holds the lane whole, which is also what keeps its files on the
        // disk; see `Undo` and `SharedState::snippet_files`.
        self.remember(Undo::RestoreTrack {
            track: Box::new(StoredTrack::of(&track)),
        });

        // The snippets go with it, by the same foreign key that takes them out
        // of the database, so no removal is reported for each: a client keys
        // them on the track and learns they are gone from the track's own
        // removal. What is *not* implied is the files, which nothing here
        // deletes; see `drop_tracks`.
        self.notify(ClientEvent::TrackRemoved(track_id));

        // **A strip with no lanes left is disarmed**, because there is nothing
        // for it to record into. The button stands for "anything on this channel
        // is going to tape", and the last lane going means the answer is now no
        // — a lit button over a channel that would capture nothing is the button
        // lying about itself, and it would arm the *next* lane made there
        // without anybody asking.
        //
        // Recomputed rather than assumed, exactly as arming one lane of two
        // leaves the strip lit: this asks the same question of what is left.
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
    ///
    /// A scan across the tracks rather than an index: snippets are held inside
    /// the lane they belong to, because nothing ever wants one without wanting
    /// to know which lane it is in, and a second map keyed the other way would
    /// be a thing to keep in step for the sake of a walk over a handful of
    /// tracks.
    fn track_of(tracks: &HashMap<TrackId, Track>, snippet_id: SnippetId) -> Option<TrackId> {
        tracks
            .values()
            .find(|t| t.snippets.contains_key(&snippet_id))
            .map(|t| t.id)
    }

    /// Start a recording, and the take that plays it.
    ///
    /// **Both at once, because a recording exists to be played and a take being
    /// written has to have something to write into.** They are separate rows so
    /// that a cut, a copy or a resize can add and change takes without touching
    /// the audio — but the one moment they are made is the same moment.
    ///
    /// Announced immediately rather than when the take finishes, so the lane
    /// draws it as it grows. `len` is nothing yet, and `recording` says the rest
    /// is still coming.
    ///
    /// The identifiers are the server's, and the recording's travels into the
    /// filename, which is why the caller is handed both back: one is what the
    /// writer opens, the other is what it extends.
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

            // On top of everything already on the lane, which is what a new take
            // is for: you punch in over a passage to replace it, so the thing
            // just recorded is the thing that should be heard.
            let ord = track
                .snippets
                .values()
                .map(|s| s.ord)
                .max()
                .map(|top| top.saturating_add(1))
                .unwrap_or(0);

            track.snippets.insert(
                snippet_id,
                Snippet {
                    id: snippet_id,
                    recording_id,
                    at,
                    offset: 0,
                    len: 0,
                    ord,
                    recording: true,
                    muted: false,
                },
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
                // Everything livemix records itself is float at the graph's
                // rate; the format is only ever something else on a file it did
                // not write.
                format: api::SampleFormat::Float32,
                frames: 0,
                started,
            },
        );

        // Unattributed, like every creation: nothing on any client can be a
        // newer edit to something that did not exist a moment ago, and the
        // browser that pressed record has to hear about what it asked for.
        //
        // The recording first, because the take refers to it and a client told
        // about a take whose recording it has never heard of would have a take
        // it cannot draw.
        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
        Some((recording_id, snippet_id))
    }

    /// Take a file livemix did not record into a lane, as a finished take.
    ///
    /// **The other way a take comes to exist**, and the differences from
    /// [`Self::begin_recording`] are the whole of why it is its own path rather
    /// than a flag on that one:
    ///
    /// - The identifier is the *caller's*, because the file is named after it
    ///   and the file goes down before any of this runs. See the
    ///   `/tracks/import` route for why that order is not negotiable.
    /// - It arrives complete — named, sized, and not `recording` — so there is
    ///   never a moment where a client is told about a take whose audio is not
    ///   there yet.
    /// - It carries a format, because a file livemix did not write is whatever
    ///   the machine that made it produced.
    ///
    /// `None` for a lane that has gone, which is the ordinary race: the file was
    /// being written while somebody removed the lane it was aimed at.
    ///
    /// Unattributed, like every creation: the browser that imported has nothing
    /// in its model to clobber and this is the only announcement it will get.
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

            // On top of what is already on the lane, exactly as a take being
            // recorded is: an import dropped over a passage is meant to be heard
            // over it.
            let ord = track
                .snippets
                .values()
                .map(|s| s.ord)
                .max()
                .map(|top| top.saturating_add(1))
                .unwrap_or(0);

            track.snippets.insert(
                snippet_id,
                Snippet {
                    id: snippet_id,
                    recording_id,
                    at,
                    offset: 0,
                    len: imported.frames,
                    ord,
                    recording: false,
                    muted: false,
                },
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
    ///
    /// Separate from [`Self::begin_recording`] because the name is built from
    /// the identifier, and the identifier is this layer's to give: the recording
    /// has to exist before it can be named after itself.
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
    ///
    /// Called as the writer flushes rather than per block: a lane redrawn per
    /// audio cycle would be sixty-odd events a second per armed track, all
    /// saying the same thing a little further along.
    ///
    /// **Both rows move together.** The recording grows because that is how much
    /// audio there is, and the take grows because a take being written plays all
    /// of what it has captured — they part company the moment anything is cut or
    /// resized, and until then they are the same number said twice.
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

            if snippet.len == frames && snippet.recording == writing {
                return;
            }

            snippet.len = frames;
            snippet.recording = writing;
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Pull one edge of a take in or out.
    ///
    /// **Bounded by the recording**, which is the whole reason it is a row of
    /// its own: a take may be pulled out to the whole of what was captured and
    /// no further, and before the split there was nothing to ask short of
    /// opening the file.
    ///
    /// Both edges through one call because they are one edit. Pulling the left
    /// edge moves `at` and `offset` *together* — the audio stays where it is and
    /// less of it is played — and a request that moved one without the other
    /// would slide the take's audio along the timeline, which is the one thing
    /// this feature never does.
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

            let recording_id = snippet.recording_id;

            // The take's own numbers first, then clamped against the recording
            // below — read in that order because the recording is behind a
            // different lock and nothing here may hold two at once.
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

            if snippet.at == want_at && snippet.offset == offset && snippet.len == len {
                return;
            }

            snippet.at = want_at;
            snippet.offset = offset;
            snippet.len = len;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Copy a take, leaving the audio alone.
    ///
    /// The copy names the same recording and plays the same stretch of it; all
    /// that differs is where it sits. **Nothing is written to the disk**, which
    /// is what the two rows are for: a copy is a row, exactly as a cut is a
    /// second row and a resize is three numbers.
    ///
    /// On the lane it came from, because that is where its recording was
    /// captured — a take is a stretch of a particular channel's audio, and a
    /// copy of it on another lane would be that lane playing back something it
    /// never recorded. It lands where it is asked to, which the surface makes
    /// the playhead.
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

            // Where it lands, which is the lane it came from unless a paste
            // aimed somewhere. A lane that has gone since the copy was taken
            // falls back the same way, so a paste is never simply swallowed.
            let to = to.filter(|to| tracks.contains_key(to)).unwrap_or(track_id);

            let snippet = tracks.get(&track_id)?.snippets.get(&snippet_id)?;

            // A take still being written is still moving, so a copy of it would
            // be a copy of a moment rather than of a take.
            if snippet.recording {
                return None;
            }

            let copy = Snippet {
                id: copy_id,
                recording_id: snippet.recording_id,
                at,
                offset: snippet.offset,
                len: snippet.len,
                // On top of the one it came from, which is where a copy dropped
                // over something is expected to be: you copy a passage in *over*
                // what is there.
                ord: snippet.ord.saturating_add(1),
                recording: false,
                // A copy of a silenced take is silenced: what is copied is the
                // take, and whether it is being listened to is part of it.
                muted: snippet.muted,
            };

            tracks.get_mut(&to)?.snippets.insert(copy_id, copy);
        }

        self.remember(Undo::DropSnippet {
            snippet_id: copy_id,
        });

        // Unattributed, like every creation: the server named it, so the browser
        // that asked has nothing in its model to clobber and this is the only
        // announcement the copy will ever get.
        self.notify_created(ClientEvent::SnippetUpdated(copy_id));
        Some(copy_id)
    }

    /// The history, encoded for the `cache` row it is stored in.
    ///
    /// `musli::storage` for the reason the timings row uses it: compact,
    /// positional, and only this build ever reads it back. Positional means an
    /// older build's bytes will not survive a field being added to a step — and
    /// that is fine, and is what the load does with it: a history that cannot be
    /// read is a history to discard, never a startup to abort.
    pub(crate) fn history_blob(&self) -> Result<Vec<u8>> {
        Ok(musli::storage::to_vec(&*self.inner.undo.lock())?)
    }

    /// Put a stored history back.
    pub(crate) fn restore_history(&self, history: History) {
        *self.inner.undo.lock() = history;
    }

    /// Say the history moved, so it is written down.
    ///
    /// Its own key rather than a queued event, for the reason knob-rate changes
    /// have one: a burst of edits moves it many times and what is stored is the
    /// whole of it either way, so one write per flush is the whole cost. It is
    /// reported to nobody — a browser cannot act on the history, only ask it to
    /// step — so this wakes persistence and nothing else.
    #[inline]
    fn mark_history_dirty(&self) {
        self.notify(ClientEvent::HistoryChanged);
    }

    /// Remember one step, and give up whatever was ahead.
    ///
    /// Pushed *before* the edit, because what it holds is what was there. The
    /// forward stack goes because a new edit is a different future: keeping it
    /// would offer to redo something that no longer follows from where the model
    /// now is. The oldest step is dropped when the history is full, and with it
    /// whatever hold it had on a recording; see [`Undo`].
    fn remember(&self, step: Undo) {
        {
            let mut undo = self.inner.undo.lock();

            // Everything ahead of the cursor goes, because a new edit is a
            // different future: keeping it would offer to redo something that no
            // longer follows from where the model now is.
            let at = undo.at;
            undo.steps.truncate(at);
            undo.steps.push(step);

            if undo.steps.len() > UNDO_DEPTH {
                undo.steps.remove(0);
            }

            undo.at = undo.steps.len();
        }

        self.mark_history_dirty();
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
            offset: snippet.offset,
            len: snippet.len,
            ord: snippet.ord,
        })
    }

    /// Take one step back, if there is one.
    ///
    /// **Everything it does is reported unattributed.** A client cannot work out
    /// what a step will do — that is the whole point of the server holding the
    /// history — so it has nothing in its model to clobber and this is the only
    /// announcement it will get. The same rule, and the same reason, as a
    /// creation; see [`Self::notify_created`].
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

        // **Crossing a step replaces it with its own inverse**, which is what
        // makes redo the same list read the other way. A step whose subject has
        // gone leaves the cursor where it is: there is nothing to go back to,
        // and moving past it would strand every step behind it.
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
    ///
    /// **Every step has an inverse of the same shape**, which is what makes redo
    /// the same machinery read the other way rather than a second history. A
    /// step whose subject has gone answers `None`: there is nothing to go back
    /// to, and offering to redo it would be offering to undo something that did
    /// not happen.
    fn apply_undo(&self, step: Undo) -> Option<Undo> {
        match step {
            Undo::Batch(steps) => {
                // In reverse, because they were remembered in the order they
                // happened: undoing a cut has to put the first half back before
                // the second half is taken away, or the lane momentarily holds
                // neither.
                let mut back = Vec::with_capacity(steps.len());

                for step in steps.into_iter().rev() {
                    back.extend(self.apply_undo(step));
                }

                // Reversed again so the inverse reads in the order *it*
                // happened, and the same rule applies to it.
                back.reverse();
                Some(Undo::Batch(back))
            }
            Undo::RestoreSnippet { track_id, snippet } => {
                let snippet_id = snippet.id;

                {
                    let mut tracks = self.inner.tracks.lock();

                    // The lane may have gone since. Restoring a take onto
                    // nothing is not possible, and neither is inventing a lane
                    // for it: what came back would be a lane nobody made,
                    // tapping whatever the old one did.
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
                offset,
                len,
                ord,
            } => {
                let back = self.placed(snippet_id)?;

                let from = {
                    let mut tracks = self.inner.tracks.lock();
                    let from = Self::track_of(&tracks, snippet_id)?;

                    let mut snippet = tracks.get_mut(&from)?.snippets.remove(&snippet_id)?;

                    snippet.at = at;
                    snippet.offset = offset;
                    snippet.len = len;
                    snippet.ord = ord;

                    // Back onto the lane it was on, which for a take that was
                    // dragged across lanes is not the one it is on now. A lane
                    // that has gone leaves it where it is rather than losing it.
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
    ///
    /// `to` is where it should end up, or `None` to leave it where it is. A take
    /// carries nothing about the lane it is in beyond sitting in it, so crossing
    /// is a removal and an insertion and no rewriting of anything: the recording
    /// it plays, the stretch of it and where it sits in the stack all mean the
    /// same in either lane.
    pub(crate) fn move_snippet(&self, snippet_id: SnippetId, at: u64, to: Option<TrackId>) {
        let step = self.placed(snippet_id);

        // The lane it came from, when it turns out to have left one.
        let mut crossed = None;

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            // A lane that is not there is not a refusal to move: the take is
            // slid along the one it is in, which is the rest of the gesture and
            // the half that is never in doubt.
            let to = to.filter(|to| tracks.contains_key(to)).unwrap_or(track_id);

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            // A take still being written cannot be moved: where it started is
            // where the frames reaching the disk belong, and sliding it would
            // put the rest of the take somewhere its beginning is not. Nor can
            // it change lanes — the ring feeding it is the *lane's*.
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

        // **The lane it left, said here because nothing else can say it.**
        //
        // `restate_arrangement` resolves a take's lane by looking it up, so for
        // a move it can only ever answer the lane the take is *now* in — and
        // the one it came from is the one holding audio it no longer has, read
        // ahead and still on its way to the speakers. Left unsaid, a take
        // dragged to another lane went on being heard from the old one for as
        // long as the read-ahead lasted, at the old strip's tap point.
        if let Some(from) = crossed {
            self.restate_lane(from);
        }

        // Remembered here rather than before the edit, so a press that changed
        // nothing does not cost a step: everything above returns early.
        if let Some(step) = step {
            self.remember(step);
        }

        // One event, carrying the lane it is in now. Everything downstream keys
        // a take by its own identifier and reads the lane off the event, so a
        // second event for the lane it has left would be saying the same move
        // twice — see the apply arm in the frontend, which is what makes a take
        // arriving in one lane leave every other.
        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Silence one take, or let it play again.
    ///
    /// **Not remembered.** Every other edit here goes through [`Self::placed`]
    /// and the history, because a take that has been moved, cut or removed
    /// cannot be put back by looking at the lane. A mute can: the way back from
    /// a switch is to press it again, and a step for it would put a press
    /// between the hand and the edit it actually wanted undone.
    ///
    /// The lane is restated through the ordinary funnel, which is what tells
    /// the disk side that the audio it has read ahead is from an arrangement
    /// this take was in; see [`Self::restate_arrangement`].
    pub(crate) fn set_snippet_mute(&self, snippet_id: SnippetId, muted: bool) {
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

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Cut a take in two at a point on the transport.
    ///
    /// Both halves go on naming the same file at different offsets: nothing is
    /// rewritten, so a cut costs one row. A cut outside the take, or exactly at
    /// either edge, does nothing rather than producing an empty half.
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
            // head empty. `covers` is the same rule playback reads by, asked
            // once so a cut cannot land where nothing plays.
            if !snippet.covers(at) || at == snippet.at {
                return None;
            }

            let head = at - snippet.at;

            // Both halves name the same recording, at different offsets into
            // it. **Nothing is written, copied or trimmed**: a cut is two rows
            // where there was one, and the audio is untouched — which is what
            // makes it free, and undoable by hand.
            let tail = Snippet {
                id: tail_id,
                recording_id: snippet.recording_id,
                at,
                offset: snippet.offset.saturating_add(head),
                len: snippet.len.saturating_sub(head),
                // The half that was cut off keeps the stack position of the
                // take it came from: a cut divides a take, it does not restack
                // the lane.
                ord: snippet.ord,
                recording: false,
                // Both halves of a cut are the take that was cut, silenced or
                // not.
                muted: snippet.muted,
            };

            snippet.len = head;
            track.snippets.insert(tail_id, tail);
        }

        // The head is an ordinary edit and is attributed; the tail is a creation
        // and is not, for the reason every creation is unattributed. The browser
        // that cut needs to be told what the new half is called, and it cannot
        // have a newer opinion about something that did not exist.
        // **One step, not two.** A cut is one press, so undoing it is one press:
        // the half that was shortened goes back to its full length and the half
        // that was made goes away, in that order. A step is a gesture.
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

            // A take still being written is not something to remove out from
            // under the writer. Stopping the transport is how a take ends.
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

        // **The step that matters most.** A take removed is a recording that
        // nothing names, and a recording nothing names is deleted — so this is
        // what stands between a press aimed at the wrong thing and the only copy
        // of a performance; see `Undo`.
        self.remember(Undo::RestoreSnippet {
            track_id,
            snippet: Box::new(removed),
        });

        self.notify(ClientEvent::SnippetRemoved(track_id, snippet_id));
    }

    /// Append what a take being written has added to its waveform.
    ///
    /// A run of appends rather than a summary restated, which is what makes a
    /// long take affordable to watch: the writer remembers how much it has
    /// published, so a tick costs the buckets that closed during it rather than
    /// a copy of everything so far.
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

        // **A take long enough to be decimated restates the whole of itself**,
        // because every column it had now stands for half of what it does; see
        // `file::LIVE_MAX_BUCKETS`. There is no append that can say that, so the
        // writer sends the lot again and this drops what it held.
        if peaks.bucket != bucket || peaks.channels != channels {
            *peaks = crate::tracks::file::Peaks::new(bucket, channels);
        }

        // Only the finest level, which is the whole of what a take being written
        // holds: a coarse bucket is not final until every fine one under it has
        // closed, and the coarse levels are folded out of this on demand. See
        // `Peaks::fold_from`.
        if let Some(level) = peaks.levels.first_mut() {
            level.min.extend_from_slice(min);
            level.max.extend_from_slice(max);
        }
    }

    /// A stretch of the waveform of a take that is still being written, at
    /// whatever resolution the asker can use.
    ///
    /// `None` for a take that is finished, or was never recorded by this run:
    /// its summary is beside the recording, and that is where it is read from.
    /// Answers only the buckets from `from` onwards, so watching a take grow
    /// costs a tail rather than a copy — and `from` is counted in buckets of the
    /// level being answered, not of the one being held.
    ///
    /// `want` is the coarsest bucket the asker can draw with, in frames; the
    /// answer says which it actually got.
    pub(crate) fn live_peaks(
        &self,
        snippet_id: SnippetId,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<(u32, u8, Vec<f32>, Vec<f32>)> {
        let live = self.inner.live_peaks.lock();
        let peaks = live.get(&snippet_id)?;

        // Which level *would* be answered if the pyramid were built, which for a
        // take being written it is not: the levels are folded here instead, so
        // the choice is made against what the finest level can be folded into
        // rather than against what is held.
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
    ///
    /// The three things a waveform request needs together, read under one lock:
    /// which file, which stretch of it this take plays, and whether to look in
    /// the file at all. After a cut two takes name one recording at different
    /// offsets, so the stretch is what keeps each of them drawn from its own
    /// audio.
    pub(crate) fn snippet_placement(&self, snippet_id: SnippetId) -> Option<Placement> {
        let (recording_id, offset, len, writing) = {
            let tracks = self.inner.tracks.lock();
            let snippet = tracks.values().find_map(|t| t.snippets.get(&snippet_id))?;

            (
                snippet.recording_id,
                snippet.offset,
                snippet.len,
                snippet.recording,
            )
        };

        // The file is the *recording's*, asked after the lock above is dropped:
        // the two are separate rows precisely so that this is the only thing
        // that knows the name.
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
    ///
    /// The name is the *lane's*, numbered by where the take sits on it, because
    /// that is what identifies a take to whoever asked for it — the file on disk
    /// is named after the instant it started and a random identifier, which is
    /// right for a directory listing and useless in a downloads folder.
    ///
    /// `None` for a take still being written: what it plays is still moving, so
    /// a copy of it is a copy of a moment rather than of a take.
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

            // Which take on the lane this is, counted in the order they sit
            // rather than by identifier: a lane's takes are a `BTreeMap` keyed
            // by id, so the number a listing shows has to come from the
            // timeline.
            let mut ordered = track.snippets.values().collect::<Vec<_>>();
            ordered.sort_by_key(|s| (s.at, s.id));

            let index = ordered
                .iter()
                .position(|s| s.id == snippet_id)
                .unwrap_or_default();

            (
                track.id,
                index,
                snippet.recording_id,
                snippet.offset,
                snippet.len,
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
    ///
    /// `delta` is a number of places, so the surface says "raise this" and not
    /// "put this at four" — which is the same reason a strip's reorder is a step
    /// rather than an index, and the same reason it cannot go wrong when two
    /// browsers press it at once.
    ///
    /// The whole lane is renumbered from zero afterwards, so the stack stays a
    /// run with no gaps however many moves and removals it has been through. A
    /// take that would go past either end simply stays where it is.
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

            // The stack as it stands, which is the order the lane draws and the
            // order playback walks. Ties broken by where the takes sit, so a
            // lane nobody has restacked reads the way it looks.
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

            // Which of them actually ended up somewhere else, which is what is
            // reported below. Renumbering from zero moves every take that was
            // above a gap even when nothing was dragged past it, so this is read
            // off the write rather than off the two positions.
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
        // them: a step that restored only the one pressed would put it back
        // among numbers that had moved under it.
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
                        offset: s.offset,
                        len: s.len,
                        ord: s.ord,
                    }),
            );

            self.remember(Undo::Batch(steps));
        }

        // **Every take that moved, one event each, and not the lane.**
        //
        // It used to be `TrackUpdated`, on the argument that restacking one take
        // renumbers the lane — which is true and is not what that event says.
        // Three things go through a take's own event and none of them went
        // through that one: `TrackUpdatedEvent` carries no takes, so no other
        // browser ever learned the new order; the drain keys it as
        // `Key::Track`, which writes the lane's row and not one `ord`, so a
        // restack was never stored and came back undone after a restart; and
        // `restate_arrangement` answers only to a take's own event, so the disk
        // side went on playing the stack it had already read ahead — for the
        // rest of the read-ahead, and then for ever, since `lane.played` still
        // matched the hash nothing had recomputed.
        //
        // Only the ones that moved. A press that shuffles the top two of six
        // says two takes, not six.
        for snippet_id in restacked {
            self.notify(ClientEvent::SnippetUpdated(snippet_id));
        }
    }

    /// Whether any file under the tracks directory is still named by a take.
    ///
    /// What decides that a recording can be deleted, asked in one place so that
    /// every path which drops a snippet — a cut whose half was removed, a track
    /// removed, a strip unplugged — arrives at the same answer. A file is kept
    /// while anything names it, which after a cut is two things.
    pub(crate) fn snippet_files(&self) -> std::collections::HashSet<String> {
        // Which recordings are still played by something. Read first and the
        // lock let go, so the two are never held at once.
        let mut named: std::collections::HashSet<RecordingId> = {
            let tracks = self.inner.tracks.lock();

            tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .map(|s| s.recording_id)
                .collect()
        };

        // **And whatever the history can still bring back.** A removed take is
        // one step from returning, and a reaper that only looked at what is on
        // the lanes would delete the audio between the press and the undo — so
        // undo would restore a row naming a file that was no longer there. Both
        // directions, since a take that has been undone can be redone.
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
    ///
    /// **What a reap actually removes.** A file going is a recording going, and
    /// a recording is a row: leaving it behind would be a row naming a file that
    /// is not there, which is exactly the state the two-table split exists to
    /// make impossible.
    pub(crate) fn orphaned_recordings(&self) -> Vec<(RecordingId, String)> {
        let mut named: std::collections::HashSet<RecordingId> = {
            let tracks = self.inner.tracks.lock();

            tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .map(|s| s.recording_id)
                .collect()
        };

        // **And whatever the history can still bring back.** A removed take is
        // one step from returning, and a reaper that only looked at what is on
        // the lanes would delete the audio between the press and the undo — so
        // undo would restore a row naming a file that was no longer there. Both
        // directions, since a take that has been undone can be redone.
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
    ///
    /// Decoded on the spot rather than kept, which is what every reader of a
    /// config row here does: there is one copy of the payload and no second one
    /// to go stale. It is read on a press of stop, which is a thing a hand does.
    fn tracks_config(&self) -> api::TracksConfig {
        self.inner
            .config
            .lock()
            .get(&api::TracksConfig::KEY)
            .and_then(api::TracksConfig::decode)
            .unwrap_or_default()
    }

    /// Play, stop, record or seek.
    ///
    /// What a command *means* is decided here and nowhere else: the lock-free
    /// cell takes flags, and a second opinion about which flags a press implies
    /// would be a rule that could disagree with this one.
    pub(crate) fn set_transport(&self, command: api::TransportCommand) {
        // **One command at a time.** Every arm below reads the transport,
        // decides what the press means against it, and writes back — and this is
        // called from every websocket task on a multithreaded runtime, so two
        // browsers pressing at the same instant are two of those interleaving.
        // Two Plays both see `!before.playing` and both take the mark, which
        // moves the place stopping comes back to; a Stop reading a transport a
        // Seek has already moved returns to a mark that is no longer the one it
        // decided against.
        //
        // The flag word itself is a read-modify-write (`Transport::update`) and
        // is sound without this; what this serializes is the *decision*, which
        // no atomic can. Control plane only: the audio thread's `poll` is a pure
        // reader and never touches this.
        let _commanding = self.inner.commanding.lock();

        let transport = &self.inner.transport;
        let before = transport.load();

        match command {
            api::TransportCommand::Play => {
                // Where this pass began, kept so that stopping can come back to
                // it. Noted only on the edge into rolling: pressing play while
                // already rolling is not a new pass, and taking the mark again
                // would move the place you are trying to get back to.
                if !before.playing {
                    transport.mark(before.position);
                }

                // Rolling records when the transport is armed, which is what
                // makes arming a mode: one press starts the pass, and whether
                // that pass is a take was decided beforehand.
                transport.set_running(true, before.armed);
            }
            api::TransportCommand::Stop => {
                // The arm is deliberately left alone. Stopping ends the take;
                // it does not un-decide that the next pass is one, which is the
                // whole of what "arm once and work" means.
                transport.set_running(false, false);

                // **Return to start position on stop**, which is what makes
                // rehearsing a passage one press rather than two: without it
                // every pass ends where the last one left off and the beginning
                // has to be found again by hand. A setting, because the other
                // reading — stopping to *find* a moment — is what somebody
                // editing wants; see `api::TracksConfig::return_on_stop`.
                //
                // After the stop rather than before it, so the take that was
                // being recorded is ended by the stop and not by the seek: a
                // seek ends a take too, and the two orders differ in which of
                // them the recording is attributed to.
                if before.playing && self.tracks_config().return_on_stop {
                    transport.seek(transport.load().mark);
                }
            }
            api::TransportCommand::Record => {
                let armed = !before.armed;
                transport.set_armed(armed);

                // Armed while already rolling is a punch-in and starts capturing
                // at once; disarmed while rolling ends the take and keeps
                // rolling, which is how a punch-*out* is spelled. Neither starts
                // or stops the playhead: that is the other button.
                if before.playing {
                    transport.set_running(true, armed);
                }
            }
            api::TransportCommand::Seek { position } => {
                // A seek ends any take in progress: the frames either side of it
                // are not contiguous, and one file cannot hold both. Dropping
                // out of record rather than refusing the seek, because the
                // gesture is unambiguous and refusing it would be a playhead
                // that will not move for a reason nothing on screen states.
                if before.recording {
                    transport.set_running(before.playing, false);
                }

                transport.seek(position);

                // **Moving the playhead is choosing where the pass begins**, so
                // it is also what stopping comes back to. Left where it was,
                // "return on stop" took you back to the start of the pass
                // *before* the one you had just aimed: the playhead moved, and
                // the one setting that is about where the playhead goes did not
                // notice.
                //
                // Unconditional rather than only while stopped. A seek during a
                // pass is aiming the pass — it is how you drop back and go again
                // — and coming back afterwards to somewhere the hand has since
                // moved away from is the mark answering a question nobody asked.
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
    ///
    /// **Read whole, once a second, rather than announced on a change.** The
    /// panel is not a mixing surface: what it is asked for is where the slider
    /// is *now*, and a gain being dragged in a browser moves faster than a panel
    /// can be told. It is the same clock, and the same argument, that the tray's
    /// own status rides.
    pub(crate) fn desktop_controls(&self) -> Vec<DesktopControl> {
        let mut out = Vec::new();

        // **Sorted within each kind and concatenated, never sorted whole.** The
        // three kinds number their `order` from zero independently, so one sort
        // across the lot would interleave the ports, the buses and the DCAs by
        // numbers that mean nothing to each other. Ports, then buses, then DCAs
        // is the order the surface itself is read in.
        //
        // The identifier breaks a tie, which is what keeps two strips sharing an
        // order from swapping places between reads: these come out of a
        // `HashMap`, so without it the panel would appear to shuffle itself once
        // a second.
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
    ///
    /// One mutator for all four kinds of strip, because [`ControlTarget`] names
    /// exactly the things that carry a solo switch. Unlike the fader beside it,
    /// this is *not* knob-rate: it reuses each entity's own `…Updated` event so
    /// the change reaches persistence and every observer the way `monitor` and
    /// `analyze` do, rather than riding the coalesced state flag.
    ///
    /// The lock-free mirror still has to be written, because that is where the
    /// audio thread reads it from; see [`State::solo_safe`].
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
    ///
    /// The route is enabled exactly while the map assigns something: ticking the
    /// first channel of an unused route brings it into the mix, and unticking
    /// its last one takes it back out. That keeps a mono route (a single cell)
    /// behaving as the plain on/off toggle it has always been.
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
    ///
    /// The output side of a bus carries no fader, so unlike an input this is the
    /// whole of what a destination is: a row that assigns nothing delivers
    /// nothing, exactly as unticking the last cell of an input route does.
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
    ///
    /// The whole of making and breaking a direct out: a row that assigns nothing
    /// delivers nothing, exactly as a bus output link does.
    ///
    /// **Both ends have to exist and be the right way round.** A direct out
    /// leaves an input and arrives at an output; a pairing that is neither is a
    /// row nothing in the mixer could ever act on, and the audio thread would
    /// silently drop it — which looks exactly like a route that does not work.
    pub(crate) fn set_port_output_channels(
        &self,
        from_port: PortId,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        // And both have to carry the same thing, which is the rule above said
        // once more: a pairing the mixer could never act on is one to refuse
        // rather than store. See `signals_agree`.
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
    ///
    /// The same question [`Self::set_bus_input_insertion`] asks of a send, asked
    /// of the link with no bus in it. It **makes** the row if there is none, for
    /// the reason the channel assignment beside it does: a tap chosen on a route
    /// that is not wired yet is what it will read the moment it is.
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

            // **A row made by choosing a point assigns nothing**, which is what
            // keeps choosing one from wiring the route. A direct out has no
            // enabled flag — an empty assignment is what unwired *means* here —
            // and `ChannelMap`'s own default is the natural fold, so a defaulted
            // row would deliver the moment it existed.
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
    ///
    /// A chain on a host that is gone could never be reached, never edited and
    /// never cascaded away, so it is refused rather than created.
    fn host_exists(&self, host: ChainHost) -> bool {
        match host {
            ChainHost::Port { id } => self.inner.ports.lock().contains_key(&id),
            ChainHost::Bus { id } => self.inner.buses.lock().contains_key(&id),
        }
    }

    /// Instantiate a plugin in one of the visible gaps of a host's chain.
    ///
    /// `position` addresses that gap exactly as a drop does, so an add and a
    /// move name a place the same way; past the end of the side being aimed at
    /// it appends, which is what a request with no particular gap in mind sends.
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

            // Inserted where the gap is rather than appended and then moved:
            // the chain is one run holding both sides of the fader, so an
            // append puts a pre-fader effect after every post-fader one and
            // leaves the run out of signal order. `api::attach_plugin` resolves
            // the gap with the same function the requesting client opened it
            // with, which is what makes the number this plugin comes back
            // holding the number that client left free for it.
            let plugin = Plugin::new(plugin_id, kind, insertion, 0);
            let order = api::attach_plugin(chain, plugin, insertion, position);

            (order as usize) + 1 < chain.len()
        };

        // The one new plugin is the whole of the change to whoever asked; see
        // `ClientEvent::PluginAdded` for why they hear about it at all.
        self.notify_created(ClientEvent::PluginAdded(host, plugin_id));

        // Anything after it has been renumbered, which an append at the very
        // end does not do, so the rest of the chain is restated to everyone
        // else. Whoever asked opened the gap in their own copy as they sent it,
        // which is that same renumbering, and is why they may drop this.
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
    ///
    /// Every drop there is arrives here, because a drop is one gesture; see
    /// [`api::PlacePluginRequest`]. What differs is only which chains end up
    /// restated.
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
            // Within one chain this is a reorder and nothing leaves anything,
            // so it stays the single-chain edit it always was.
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

                    // The whole instance travels: settings, and the lock-free
                    // cells the audio thread publishes its levels and spectrum
                    // into. It is the same plugin, on a different strip.
                    //
                    // Except for a key it can no longer have: landing on the
                    // very port it was reading is the one thing a detector may
                    // not do, and it has just been carried there. A tap into
                    // the port it has just landed on goes for the other
                    // reason: that one really is a feedback path.
                    plugin.sidechain = keyable(to, plugin.sidechain);
                    plugin.taps.retain(|tap| tappable(to, *tap));

                    let destination = plugins.entry(to).or_default();
                    api::attach_plugin(destination, plugin, insertion, position);
                }

                // The source loses a row, and it has to lose it before either
                // chain is restated: persistence would otherwise write the row
                // back out after deleting it, exactly as in `remove_plugin`.
                // The identifier is the same on both sides, and that is safe
                // because a plugin identifier is unique within its host's own
                // table rather than across the store.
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

                    // Everything the original *is*, under a new name and with
                    // its own lock-free cells: two plugins publishing into one
                    // set of meters is two readings of one signal.
                    let mut copy = original.duplicate(copy_id);
                    copy.sidechain = keyable(to, copy.sidechain);
                    copy.taps.retain(|tap| tappable(to, *tap));

                    let destination = plugins.entry(to).or_default();
                    let order = api::attach_plugin(destination, copy, insertion, position);

                    (order as usize) + 1 < destination.len()
                };

                // Unattributed, because the copy is a thing the server named and
                // the client asking has nothing to put in its model until it is
                // told what it is called. See `ClientEvent::PluginAdded`.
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
    ///
    /// A plugin may not be keyed off the port it is running on. That is not a
    /// feedback path (the tap is taken ahead of the chain, so it would resolve
    /// perfectly well); it is simply a longer way of writing what the detector
    /// already does, and offering two ways to say the same thing means one of
    /// them is eventually read as meaning something else.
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

            // Only a plugin that declares a sidechain input has anywhere to put
            // one. Storing it anyway would leave a routing edge that nothing
            // reads and that the editor never shows, which is how a stale wire
            // outlives the thing that wanted it.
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
    ///
    /// An index the plugin does not declare is refused rather than clamped: a
    /// chain pointed at an output nothing renders is silence from that slot
    /// onward, and a request that asked for it has already been misunderstood by
    /// whatever sent it.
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
    ///
    /// Not a bypass: the plugin runs either way, its detector reads, its taps
    /// deliver and its analyzer draws. What this decides is the one thing it
    /// names — see [`api::SetPluginInChainRequest`].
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
    ///
    /// The link exists once it has been named and what decides whether anything
    /// reaches the destination is the map, exactly as on the output side of a
    /// bus: the row is where the channel assignment is edited, so removing it
    /// the moment it assigns nothing would take the grid being edited away with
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

        // A destination is an output port. Anything else is wiring that could
        // never carry a sample, and it would sit in the grid claiming otherwise.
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
    ///
    /// The normalized value is sent to persistence, the audio backend, and web
    /// observers through the same event.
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
    ///
    /// Like plugin settings, invalid keys and values stop at this boundary and
    /// unchanged values do not wake the audio backend.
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
    ///
    /// The same transient, per-view shape as an analyzer requirement, for the
    /// same reason: what it asks of the audio thread lasts exactly as long as
    /// the view asking, and nothing about it is anybody's setting.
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
        // the link, so the client that asked for one has nothing to put in its
        // own model until it is told what the link is called.
        self.notify_created(ClientEvent::GraphLinkUpdated(port, id));
    }

    /// Remove a persistent graph link.
    pub(crate) fn remove_graph_link(&self, id: GraphLinkId) {
        // The port is carried out with it: a link is a keyed row on one, and
        // once it is gone there is nothing left to ask which.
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
    ///
    /// **Nothing is stored and nothing is changed**, which is why this is an
    /// event of its own rather than a restatement: a `GraphLinkUpdated` re-reads
    /// the rule and asks the reconciler to look again, and looking again is
    /// exactly what does not help when the reconciler already believes it made
    /// the link. What has to go is the belief. See
    /// [`api::ReapplyGraphLinkRequest`].
    ///
    /// Reported unattributed, like a creation and for the same reason: what
    /// comes of it is livemix's own answer rather than the asking client's, and
    /// the links that appear are for every browser to see.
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
    ///
    /// A node is announced before any of its ports, and nothing is said twice:
    /// the reconcile pass hands over what it saw, and an object whose properties
    /// have not moved is not re-reported.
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
    ///
    /// **What the patchbay shows is what livemix can *see*, and a backend that
    /// has gone can see nothing.** The alternative is a page listing the devices
    /// of a daemon that is no longer running, with rules that appear to match
    /// them — and then, when a backend comes back, a second copy of every node
    /// beside the first, since the pass that publishes them diffs against a
    /// snapshot the new backend has not got. It reports itself from nothing, the
    /// same way a fresh start does.
    ///
    /// Ports first, then nodes, which is the order everything downstream is
    /// built on: a port names a node, and a port whose node has gone is half a
    /// row.
    pub(crate) fn clear_graph(&self) {
        let ports = std::mem::take(&mut *self.inner.graph_ports.lock());

        for id in ports.into_keys() {
            self.notify(ClientEvent::GraphPortRemoved(id));
        }

        let nodes = std::mem::take(&mut *self.inner.graph_nodes.lock());

        for id in nodes.into_keys() {
            self.notify(ClientEvent::GraphNodeRemoved(id));
        }

        // The wiring livemix could see went with the connection that could see
        // it. Republished whole rather than diffed, so an empty list is the
        // whole of saying so.
        self.set_foreign_links(Vec::new());
    }
}

pub(super) struct Inner {
    // What livemix is waiting to hear from a control surface, and until when.
    //
    // A mode the *server* is in rather than a browser: a mapping is a stored
    // fact about the desk, and two browsers each watching for a message would be
    // two of them writing the same row. See `super::midi`.
    midi_learn: Mutex<Option<super::midi::Learning>>,
    // Whether each mapping's control has caught up with the hardware yet.
    //
    // Runtime rather than stored: it is a fact about a *gesture* in progress,
    // and a desk that came back believing a fader was already driving would
    // throw that fader wherever the hardware happened to be left. Starting loose
    // every time is the safe direction. See `api::midi_binding::Grip`.
    midi_grips: Mutex<HashMap<api::MidiBindingId, api::Grip>>,
    // Where each configured link to another livemix stands.
    //
    // Runtime and not stored, for the reason a grip is: it is a fact about right
    // now, and a desk that came back up claiming a link it has not made yet
    // would be a routing matrix drawing cells as live before anything had
    // answered. A peer with no entry is one nothing has tried yet, which reads
    // as `Connecting` — the state a link starts in.
    peers: Mutex<HashMap<api::PeerId, api::PeerState>>,
    timings: Mutex<Timings>,
    // What each device the audio backend has open has had to put up with, and
    // put the desk through. Written by the audio thread on its publish tick and
    // polled by the web layer on its own, exactly as the timings beside it are:
    // one clock per side, and neither waiting on the other.
    //
    // Empty for a backend with one clock for the whole of itself, which has
    // nothing per device to say.
    device_health: Mutex<Vec<api::DeviceHealth>>,
    // Every published window still being kept, and what is needed to say where
    // each of them sits and what happened under it. Where `timings` above is the
    // last second, this is the last hour of them.
    timings_history: Mutex<TimingsHistory>,
    // The graph's negotiated sample rate in Hz, published by the audio backend
    // each cycle. Zero until the graph has started. Read by the web layer so the
    // UI can label spectrum frequencies.
    graph_rate: AtomicU32,
    // Frames per cycle the graph is running, published the same way and for the
    // same reason: it is what the last cycle actually saw, not what anything was
    // configured to want.
    graph_quantum: AtomicU32,
    // What livemix wants of the graph clock, kept typed beside the JSON it is
    // stored as. Decoded once where it is written so the audio backend never has
    // to parse anything to find out what it is enforcing.
    graph_config: Mutex<GraphConfig>,
    // And what it wants of each device it opens, where a backend opens its own.
    // Kept typed beside `graph_config` for the same reason and read in the same
    // breath: `bind` asks both while working out what to open every endpoint at.
    device_periods: Mutex<api::DevicePeriods>,
    // What the daemon says about the graph clock, and what livemix negotiated
    // within it. Written by the audio backend from the control plane only, so a
    // plain mutex is no risk to a cycle.
    graph_clock: Mutex<GraphClock>,
    // Application-level JSON configuration, persisted by key.
    config: Mutex<BTreeMap<ConfigKey, Value>>,
    // The saved ways of looking at the mixer. Always holds
    // `SessionId::DEFAULT`, which is what a client falls back to.
    sessions: Mutex<BTreeMap<SessionId, Session>>,
    // The same shape as `config`, one set per session: what a surface is
    // showing, as opposed to what livemix is doing.
    session_config: Mutex<BTreeMap<SessionId, BTreeMap<ConfigKey, Value>>>,
    ports: Mutex<HashMap<PortId, Port>>,
    buses: Mutex<HashMap<BusId, Bus>>,
    // Faders that carry no signal, only the strips assigned to them.
    dcas: Mutex<HashMap<DcaId, Dca>>,
    // How soloing listens, kept typed beside the JSON it is stored as for the
    // same reason `graph_config` is: the audio backend reads it every time it
    // reconciles, and should never have to parse anything to do so.
    solo_config: Mutex<api::SoloConfig>,
    // Control groups.
    // Persistent links to external PipeWire ports.
    graph_links: Mutex<HashMap<GraphLinkId, GraphLink>>,
    // Live, non-persisted model of the PipeWire graph around us, exactly as it
    // is sent on: these are observations, so there is nothing for a load-time
    // form to convert and nothing for this layer to add.
    //
    // Ordered by id so a fresh client is told about the graph in the order the
    // daemon built it, and so two runs of the same reconcile produce the same
    // sequence of events.
    graph_nodes: Mutex<BTreeMap<GlobalId, api::GraphNode>>,
    graph_ports: Mutex<BTreeMap<GlobalId, api::GraphPort>>,
    // Links somebody else made onto livemix's ports. Live and non-persisted:
    // what is stored is the rule, and this is the wiring a rule was not asked
    // for.
    foreign_links: Mutex<Vec<api::ForeignLink>>,
    /// What every joined machine is currently sharing.
    ///
    /// **Live rather than stored**, which is what tells it apart from the
    /// `shared[…]` rows beside it: this is what the far ends said while their
    /// links were up, and it goes when they do. What survives is the
    /// subscription. See `api::SharedDevice`.
    shared_devices: Mutex<Vec<api::SharedDevice>>,
    /// Which configured links are carrying over datagrams.
    ///
    /// Beside where each link stands rather than folded into it, because they
    /// are two questions: see `SharedState::set_peer_fast`.
    fast: Mutex<HashSet<api::PeerId>>,
    /// What each configured link has failed to carry, for the links that have
    /// failed to carry anything.
    ///
    /// Absent rather than zero for a link that is carrying perfectly, which is
    /// nearly all of them: see `SharedState::set_peer_faults`.
    faults: Mutex<HashMap<api::PeerId, api::PeerFaults>>,
    /// Which machine currently drives each of *this* desk's shared devices.
    ///
    /// Live, and this end's to decide: only one subscriber may drive a device,
    /// and every subscriber is told which by what this machine shares. A claim
    /// is held rather than granted, so a link going away releases it — see
    /// `SharedState::set_driving`.
    driving: Mutex<HashMap<api::PortId, api::MachineId>>,
    /// Everything this desk's own devices have said, for the links to pass on.
    ///
    /// **A broadcast, because sharing is one-to-many**: every link that has
    /// subscribers takes its own copy and filters it against what that
    /// subscriber asked for, which is the fan-out an advertisement is. A
    /// subscriber that fell behind loses messages rather than holding the desk
    /// up, which is the only thing a control surface's traffic may do.
    ///
    /// Sent for every message rather than only for a shared device: the check is
    /// a config read, and doing one per MIDI message on a busy surface would
    /// cost more than the send it saves — a broadcast nobody is listening to
    /// does nothing at all.
    heard: broadcast::Sender<(api::PortId, Arc<[u8]>)>,
    /// What this desk is telling devices on *other* machines.
    ///
    /// The mirror of `heard` and a broadcast for the same reason: this desk may
    /// drive devices on several machines at once, and each link filters the
    /// stream against the ones it holds a claim on.
    telling: broadcast::Sender<(api::PortId, Arc<[u8]>)>,
    /// What machines driving *this* desk's devices have told them, waiting for
    /// the audio thread to pass it on.
    ///
    /// A queue rather than a broadcast, because it has exactly one reader: the
    /// pass that owns the mouths. Bounded, and the oldest goes first — a link
    /// that got ahead of the desk is telling a fader where it *was*.
    told: Mutex<Vec<(api::PortId, Vec<u8>)>>,
    /// Everything this desk's devices have said, kept for somebody to look at.
    ///
    /// Not part of the model and never persisted — it is a *record of a run*,
    /// like the log's ring, and a desk that came back believing a knob was
    /// still where it was left would be inventing hardware. See
    /// `super::monitor`.
    monitor: Mutex<super::Monitor>,
    // Plugin chains, keyed by what they are attached to. Each host's chain is
    // kept in processing order.
    plugins: Mutex<HashMap<ChainHost, Vec<Plugin>>>,
    // Non-persistent analyzer requirements, one settings map per rendered view.
    analyzer_views: Mutex<HashMap<(usize, u32), AnalyzerView>>,
    // Non-persistent plugin-output requirements: which plugin's outputs each
    // rendered view is reading, so the audio thread renders them while — and
    // only while — a meter somewhere is drawing them.
    plugin_out_views: Mutex<HashMap<(usize, u32), (ChainHost, PluginId)>>,
    // Recording tracks, each holding the takes on it. Global rather than
    // session-scoped, like every other part of the model except a view: everyone
    // connected is looking at the same tape.
    tracks: Mutex<HashMap<TrackId, Track>>,
    // The recordings on the disk, and what each of them holds.
    //
    // Apart from the takes that play them, because one recording may be played
    // by several: a cut leaves two takes over one recording and a copy makes a
    // third, and neither touches a byte of audio. Keeping them apart is also the
    // only thing that can say how *long* a recording is, which is what a take
    // being resized is bounded by.
    /// Steps back and forward over take edits; see [`Undo`].
    undo: Mutex<History>,
    recordings: Mutex<HashMap<RecordingId, Recording>>,
    // The playhead every track shares. Not a mutex and not persisted: see
    // `shared::transport`.
    //
    // An `Arc` because the audio thread holds a handle on it and polls it once
    // per cycle, exactly as it holds one on every fader's `AtomicState`.
    transport: Arc<Transport>,
    // Where the audio thread and the disk side hand each other the ring buffers
    // a track records and plays through. Here rather than owned by either,
    // because neither exists when the other needs its half; see
    // `tracks::Exchange`.
    exchange: Arc<crate::tracks::Exchange>,
    // The waveform of every take *currently being written*, as it accumulates.
    //
    // Live rather than persisted, and held apart from the take's own row for the
    // reason the timings are held apart from the mix: it is a reading that grows
    // several times a second, and a client asks for the part of it it has not
    // got. Once a take finishes this is dropped and its summary is read from the
    // file beside the recording instead, which is where it lives from then on.
    //
    // The alternative was to keep rewriting that file as the take grew, which is
    // quadratic in the length of the take — and pointless, since a summary is
    // rebuildable from the audio and so a crash mid-take loses nothing.
    live_peaks: Mutex<HashMap<SnippetId, crate::tracks::file::Peaks>>,
    /// Serializes the *decision* a transport command makes; see
    /// [`SharedState::set_transport`]. Held for the length of one command and
    /// never across anything that waits.
    commanding: Mutex<()>,
    // Where takes are written, as the server resolved it. Fixed for the life of
    // the process once the setting has been read, which is why it is a plain
    // path and not a cell: changing where recordings go while some are being
    // written would leave a take split across two directories.
    tracks_directory: Mutex<std::path::PathBuf>,
    // How those takes are actually kept. Set once alongside the directory above,
    // and beside it because the pair is one answer: a name, and somewhere the
    // name means something. See `crate::storage`.
    storage: Mutex<Arc<dyn crate::Storage>>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<client::Inner>>>,
}

impl Inner {
    /// Every client that is still alive, upgraded, **with the lock released**.
    ///
    /// **An upgraded handle must never be dropped while `clients` is held.** The
    /// slab holds `Weak`s, so a walk that upgraded in place and let the handle go
    /// at the end of the iteration was one drop away from re-entering this very
    /// lock: [`client::Inner::drop`] calls [`Self::remove_client`], which takes
    /// `clients`, and `parking_lot::Mutex` is not reentrant. The thread wedged
    /// holding the lock, and then every other thread that touched shared state
    /// wedged behind it — the whole control plane, the websockets with it, while
    /// the audio thread read its lock-free mirrors and played on.
    ///
    /// It needs a race to happen at all: `upgrade` only succeeds while somebody
    /// else holds a strong reference, so the walker becomes the last owner only
    /// if that somebody lets go in the window between the upgrade and the drop.
    /// A browser holds its client for as long as the tab is open and never
    /// offered the window; `livemixctl` connects, reads the burst and closes, so
    /// a few invocations in a row against a mixer whose samplers are walking this
    /// list sixty times a second is exactly the shape that finds it.
    ///
    /// Collected rather than deferred one at a time, because the drop that is
    /// dangerous cannot be told apart from the ones that are not: reading a
    /// strong count says what was true a moment ago, and this is a race about
    /// exactly that moment. One `Vec` per pass, on the control plane, where the
    /// callers are already locking maps and pushing into buffers.
    #[inline]
    fn live_clients(&self) -> Vec<Arc<client::Inner>> {
        let clients = self.clients.lock();
        clients.iter().filter_map(|(_, c)| c.upgrade()).collect()
    }

    /// Remove a client by id.
    #[inline]
    pub(super) fn remove_client(&self, index: usize) {
        self.clients.lock().remove(index);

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

        // A client that has gone asked for none of this, so it is attributed to
        // nobody and everyone still here is told.
        for view_id in removed {
            self.notify(
                ChannelId::NONE,
                ClientEvent::AnalyzerViewRemoved {
                    client_id: index,
                    view_id,
                },
            );
        }

        // Its plugin-output views go the same way, or the audio thread would go
        // on rendering outputs for a meter nobody is drawing any more.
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
    ///
    /// The audio backend reads control state straight from the [`AtomicState`]
    /// mirror each process cycle, so it needs no notification at all. Observers
    /// only need to know *that* something changed (a single coalescing flag
    /// rather than a queued event per change) and then re-sync current state.
    ///
    /// `origin` travels with the flag for the same reason it travels with a
    /// queued event: the re-sync is a report of somebody's change, and one that
    /// arrives back at the surface that made it lands on top of wherever the
    /// hand has moved the control since.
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
    /// If the link is enabled.
    pub(crate) enabled: bool,
    /// The state of the link's own fader.
    pub(crate) state: State,
    /// How this source sits between the bus channels it is delivered into, from
    /// -1 (fully left) through 0 (centred) to +1 (fully right). Balance lives on
    /// the link rather than the bus: a bus sums sources that each have a fader
    /// of their own, and balance belongs beside a fader.
    pub(crate) balance: f32,
    /// Whether frequency-domain analysis is enabled for this link. Each source
    /// carries its own, so one route through a bus can be examined without
    /// every other route (and the bus itself) drawing a trace beside it.
    pub(crate) analyze: bool,
    /// Where this link's meter (and analyzer) taps its signal.
    pub(crate) meter_insertion: Insertion,
    /// Where this route reads the source signal, relative to the source fader.
    pub(crate) insertion: Insertion,
    /// Which source channels feed which channels of the bus.
    pub(crate) channels: ChannelMap,
    /// Lock-free mirror of `state` read by the audio backend.
    pub(crate) control: Arc<AtomicState>,
    /// Lock-free mirror of `balance` read by the audio backend.
    pub(crate) balance_control: Arc<AtomicValue>,
    /// Lock-free meter level written by the audio backend.
    pub(crate) meter: Arc<AtomicMeter>,
    /// Latest spectrum magnitudes written by the audio backend when this link
    /// has analysis enabled.
    /// Where each of the four tap points publishes its magnitudes.
    ///
    /// One per point rather than one per target: a strip can be analysed at its
    /// meter's point and at a plugin's at the same time, and those are different
    /// spectra of the same signal.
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
            // A route takes the source as it finally leaves the strip: past the
            // fader and past everything shaping it. Anything earlier is a
            // deliberate choice (a pre-fader send) rather than what routing a
            // channel somewhere ordinarily means.
            Insertion::PostFaderEffects,
            ChannelMap::AUTO,
        )
    }
}

/// One strip as the desktop is offered it: a name, a fader and the two switches
/// beside it.
///
/// A flattened reading rather than a borrow of the strip, because it crosses two
/// boundaries that a borrow cannot: it is taken under three locks at once, and
/// what consumes it is the tray, on another thread, a moment later. There is
/// nothing here the panel does not draw — no meter, no channel layout, no
/// identity beyond the one string that names the strip over D-Bus.
#[derive(Debug, Clone)]
pub struct DesktopControl {
    /// Which strip, and what names it over the bus.
    pub(crate) target: DesktopTarget,
    /// Where the surface puts it, which is what the panel is ordered by.
    pub(crate) order: u32,
    /// What the strip is called.
    pub(crate) name: String,
    /// The fader, its mute and its solo, exactly as every other strip carries
    /// them.
    pub(crate) state: State,
}

/// One destination the bus mix is delivered to.
///
/// The mix has already passed the bus fader and both of its chains by the
/// time it reaches here, so a destination is nothing but a channel assignment:
/// no fader, no meter, no analyzer of its own.
#[derive(Debug, Clone, Default)]
pub struct BusOutput {
    /// Which bus channels feed which channels of the destination.
    pub(crate) channels: ChannelMap,
}

/// One output port an input is delivered to directly, with no bus in between.
///
/// **A direct out is a bus destination with a tap**, and that one extra field is
/// the whole difference: a bus's destination takes the finished mix, while this
/// is taken off a *strip*, and every strip here has four points to take it from.
/// It carries no fader for the same reason a bus destination does not — what
/// rides it is the source strip's own; see [`api::DIRECT_OUT_INSERTION`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PortOutput {
    /// Which source channels feed which channels of the destination.
    pub(crate) channels: ChannelMap,
    /// Where on the source strip the signal is taken. The never-written
    /// sentinel reads as [`api::DIRECT_OUT_INSERTION`]; resolve it with
    /// [`Insertion::direct_out`] rather than by hand, so both ends agree.
    pub(crate) insertion: Insertion,
}

/// One saved way of looking at the mixer.
///
/// Everything a session holds is a view: what it is called, the colours the
/// picker draws it in, and (kept beside it, keyed like every other application
/// setting) what its surface is showing. Nothing here reaches the audio thread,
/// so a session has no lock-free mirror of anything.
#[derive(Debug, Clone)]
pub struct Session {
    /// The name the picker lists it under.
    pub(crate) name: String,
    /// The colours it is drawn with, the same pair a mixer strip carries.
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
    /// The identifier of the bus.
    pub(crate) id: BusId,
    /// The order of the bus.
    pub(crate) order: u32,
    /// The name of the bus.
    pub(crate) name: String,
    /// The colours the bus is drawn with.
    pub(crate) style: Style,
    /// The channel layout of the bus: how wide its mix is, and the default
    /// routing the links on either side of it take. A link with an explicit
    /// channel map overrides it.
    pub(crate) kind: Kind,
    /// What the bus carries. Fixed when it was made; see [`api::Signal`]. A
    /// MIDI bus is a merge point, which is what a bus already is with the
    /// summing taken out.
    pub(crate) signal: Signal,
    /// The state of the bus: the gain applied to every route through it,
    /// plus its mute and solo. A bus is a fader like any other, so it
    /// carries the same [`State`] a port or a route does.
    pub(crate) state: State,
    /// How the finished mix sits between the bus's channels, from -1 (fully
    /// left) through 0 (centred) to +1 (fully right). Applied with the bus
    /// fader, over the summed signal, the same place an output port applies
    /// its own. Only a stereo bus has sides to balance.
    pub(crate) balance: f32,
    /// Where the bus's meter (and analyzer) taps its signal.
    pub(crate) meter_insertion: Insertion,
    /// Whether frequency-domain analysis is enabled for this bus's links.
    pub(crate) analyze: bool,
    /// Whether the desktop offers this strip as a volume control. See
    /// [`api::DesktopTarget`].
    pub(crate) desktop: bool,
    /// Whether this strip draws a MIDI meter beside its audio one. See
    /// [`api::MidiMeter`].
    pub(crate) midi: MidiMeter,
    /// The sources feeding the bus, keyed by input port.
    pub(crate) inputs: HashMap<PortId, BusInput>,
    /// The destinations the mix is delivered to, keyed by output port.
    pub(crate) outputs: HashMap<PortId, BusOutput>,
    /// Whether this strip is armed for recording. See [`Port::record`].
    pub(crate) record: bool,
    /// Lock-free mirror of `state` read by the audio backend.
    pub(crate) control: Arc<AtomicState>,
    /// Lock-free mirror of `record` read by the audio backend. See
    /// Lock-free mirror of `balance` read by the audio backend.
    pub(crate) balance_control: Arc<AtomicValue>,
    /// Lock-free meter level written by the audio backend.
    pub(crate) meter: Arc<AtomicMeter>,
    /// Latest spectrum magnitudes written by the audio backend when analysis is
    /// enabled.
    /// Where each of the four tap points publishes its magnitudes.
    ///
    /// One per point rather than one per target: a strip can be analysed at its
    /// meter's point and at a plugin's at the same time, and those are different
    /// spectra of the same signal.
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
    ///
    /// A key this build has no field for, or a value of the wrong shape for the
    /// field it names, leaves the bus as it was. The stored row is still kept,
    /// so nothing is lost by a build that does not understand it.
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
            // channel; anything else is not its configuration at all.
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

    // Every argument is a column of the row this is built from, so the width
    // here is the width of what is stored. Bundling them into a struct would
    // be the same list under another name, one more type to keep in step with
    // the schema.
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
            // Derived from the lanes tapping this strip, never given: see
            // `Bus::record` and `SharedState::sync_strip_record`.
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
///
/// Its gain multiplies theirs, its mute is theirs, and soloing it is the same as
/// soloing each of them, which is the whole of what a DCA is. Nothing passes
/// through it, so it has no channel layout, no meter, no analyzer and no plugin
/// chain: the audio thread never sees a DCA as a stage, only as one more
/// [`AtomicState`] folded into the fader of each strip under it.
pub struct Dca {
    /// The identifier of the DCA.
    pub(crate) id: DcaId,
    /// The order of the DCA.
    pub(crate) order: u32,
    /// The name of the DCA.
    pub(crate) name: String,
    /// The colours the DCA is drawn with.
    pub(crate) style: Style,
    /// The state of the DCA: the gain every strip under it is scaled by, plus
    /// its mute and solo. A DCA is a fader like any other, so it carries the
    /// same [`State`] a port or a bus does.
    pub(crate) state: State,
    /// Whether the desktop offers this strip as a volume control. See
    /// [`api::DesktopTarget`].
    pub(crate) desktop: bool,
    /// The strips under it.
    pub(crate) targets: BTreeSet<DcaTarget>,
    /// Lock-free mirror of `state` read by the audio backend.
    ///
    /// Every strip under this DCA holds a clone of this one handle, so a DCA
    /// fader move is a single store no matter how many strips it rides, and
    /// costs each of them one relaxed load per cycle.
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
///
/// Together because they are read as one snapshot from one atomic, exactly as
/// [`State`] is: a gain that arrived without the mute beside it would be a track
/// briefly playing at the level it was about to be muted from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TrackState {
    /// Whether this track is armed, which is the whole of what decides whether
    /// a take is captured.
    pub(crate) armed: bool,
    /// A trim on playback, and the only level a lane carries.
    pub(crate) gain: f32,
    /// Whether this lane's playback is silenced.
    ///
    /// **The lane's own, not the tapped strip's.** Silencing a channel takes
    /// what is live on it away with the takes; silencing a lane is about which
    /// of the takes are being listened to. Applied at the lane's fader, which
    /// is why it is here rather than folded into the strip's [`State`].
    pub(crate) muted: bool,
    /// Whether this lane is soloed among the lanes.
    ///
    /// **Soloing a lane is muting the others, and it stops there.** The desk's
    /// own solo ([`api::SoloConfig`]) is a question asked across every strip and
    /// carries dim, cue and solo safe with it; this is asked among lanes and
    /// resolved where they are polled. Two things called solo, kept apart
    /// deliberately.
    pub(crate) soloed: bool,
}

impl Default for TrackState {
    /// A track that has just been created: audible at unity, and not armed.
    ///
    /// Not armed even though creating one is almost always something a press on
    /// the record button did, because arming is the strip's answer and this is
    /// the track's: a new track that armed itself would start capturing the
    /// moment the transport rolled, which is not what adding a lane asks for.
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
///
/// Every field a take is *heard* by, and deliberately nothing else: a name, a
/// colour or a lane's height changing is not a reason to throw away audio that
/// has already been read.
///
/// **A take still being written is not in it.** It contributes nothing to
/// playback until it is finished — `Store::play` skips it for exactly that
/// reason — so a recording lane restating its length four times a second must
/// not read as the arrangement moving under it. That exclusion is what lets
/// this be recomputed on every snippet event rather than at the handful of call
/// sites somebody would otherwise have to remember.
fn arrangement_of(snippets: &BTreeMap<SnippetId, Snippet>) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    for snippet in snippets.values() {
        if snippet.recording {
            continue;
        }

        snippet.id.hash(&mut hasher);
        snippet.recording_id.hash(&mut hasher);
        snippet.at.hash(&mut hasher);
        snippet.offset.hash(&mut hasher);
        snippet.len.hash(&mut hasher);
        snippet.ord.hash(&mut hasher);
        // A take silenced is a take the disk side stops reading, which is an
        // edit to what the lane plays like any other — and the read-ahead is
        // from before it.
        snippet.muted.hash(&mut hasher);
    }

    hasher.finish()
}

/// One step through the history of take edits.
///
/// **What the model was, expressed as the edit that puts it back.** Takes are
/// rows over files that are never rewritten, so stepping either way is always a
/// matter of restoring numbers — which is what makes a history here cheap enough
/// to keep and exact rather than approximate.
///
/// It lives on the server rather than in a browser, and that is not a
/// convenience. A recording nothing names is deleted (`tracks::store::reap`), so
/// a history held in a browser could offer to bring back a take whose audio had
/// already gone — and it would be the *only* copy, since nothing here rewrites a
/// file. Held here, the history is one more thing that names a recording, so the
/// reaper leaves it alone for exactly as long as it can still be brought back.
/// It is also then everyone's: a take removed on one screen is undone from any.
#[derive(Debug, Clone, Encode, Decode)]
#[musli(Text, tag = "type")]
pub(crate) enum Undo {
    /// Put a take back on the lane it was on, exactly as it was.
    RestoreSnippet {
        track_id: TrackId,
        snippet: Box<Snippet>,
    },
    /// Put a take back where it was, and on the lane it was on.
    ///
    /// One variant for moving, resizing, cutting and restacking, because all
    /// four of them are the same four numbers written differently — and a step
    /// that restated only the numbers the edit had touched would be one that had
    /// to be right about which those were.
    PlaceSnippet {
        track_id: TrackId,
        snippet_id: SnippetId,
        at: u64,
        offset: u64,
        len: u64,
        ord: u32,
    },
    /// Take back a take that was created — the second half of a cut, a copy, a
    /// paste.
    DropSnippet { snippet_id: SnippetId },
    /// Put a lane back, with everything that was on it.
    RestoreTrack { track: Box<StoredTrack> },
    /// Take back a lane that was put back.
    DropTrack { track_id: TrackId },
    /// Several of the above as one step.
    ///
    /// What makes a cut one press to undo rather than two, and a paste of six
    /// takes one rather than six: a step is a *gesture*, not a row.
    Batch(Vec<Undo>),
}

/// How far back and forward the history goes.
///
/// Bounded because each step may be the only thing keeping a recording on the
/// disk, and an unbounded history is a disk that never gets any emptier. Deep
/// enough that the mistake this exists for — a take removed by a press aimed at
/// something else — is always still in it.
const UNDO_DEPTH: usize = 64;

/// A lane as a step holds it: plain data, and everything needed to build it
/// back.
///
/// Not [`Track`] itself, which carries the lock-free cells the audio thread
/// reads — those are handles rather than values, and a step that held one would
/// be a step that could not be written down. This is the same list of fields
/// `Track::from_state` takes, which is what makes restoring one the same
/// construction the load does.
#[derive(Debug, Clone, Encode, Decode)]
pub(crate) struct StoredTrack {
    id: TrackId,
    order: u32,
    name: String,
    /// The colour pair, as bytes rather than as a `Style`: a step is written
    /// down, and the wire types it is built from are not all storable in the
    /// encoding the history is kept in.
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
///
/// **One list and a cursor, not two stacks.** Every entry is the step that
/// crosses one edit, and which *way* it crosses depends on which side of the
/// cursor it is on: behind it, it undoes; ahead of it, it redoes. Crossing an
/// entry replaces it with its own inverse, so the list is always the same length
/// and the cursor is the whole of "where you are".
///
/// That is also the form it is stored in — a run of steps and one number — which
/// is what lets a redo survive a restart. Two stacks would have to be written as
/// two lists and read back as a division nothing recorded.
#[derive(Debug, Default, Encode, Decode)]
pub(crate) struct History {
    steps: Vec<Undo>,
    /// How many steps are behind the cursor.
    at: usize,
}

impl History {
    /// Every recording the history could still bring back.
    ///
    /// **Both sides of the cursor**, because a take that has been undone is one
    /// a redo can restore, and a reaper that only looked backwards would delete
    /// the audio of a take you had just taken away and could still ask for
    /// again.
    fn recordings(&self, into: &mut std::collections::HashSet<RecordingId>) {
        fn walk(step: &Undo, into: &mut std::collections::HashSet<RecordingId>) {
            match step {
                Undo::RestoreSnippet { snippet, .. } => {
                    into.insert(snippet.recording_id);
                }
                Undo::Batch(steps) => {
                    for step in steps {
                        walk(step, into);
                    }
                }
                Undo::RestoreTrack { track } => {
                    for snippet in &track.snippets {
                        into.insert(snippet.recording_id);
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
    /// The strip it taps, and plays back into, or `None` for a lane with no
    /// tap at all.
    ///
    /// **A lane outlives the strip it was recording.** Removing a port or a bus
    /// detaches every lane on it rather than taking them with it, because the
    /// takes on a lane are the one thing here that cannot be made again. A
    /// detached lane records nothing and plays nothing — the mixer never hears
    /// about it at all, since `refresh_tracks` has no strip to point it at —
    /// and it is waiting to be pointed at something else.
    pub(crate) target: Option<TrackTarget>,
    /// Where on that strip. The same point answers both directions, which is
    /// what makes a take play back through exactly what it was recorded
    /// through.
    pub(crate) insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    pub(crate) channels: ChannelMap,
    /// Where it plays back, or `None` for its own tap.
    ///
    /// **The tap answers where a take comes from; this answers where it goes.**
    /// They are the same place until somebody says otherwise, which is what
    /// makes a take heard through exactly what it was recorded through. See
    /// [`api::TrackFeed`] for why a lane needs to be able to say otherwise, and
    /// [`Track::feeds`] for the one place the fallback is resolved.
    pub(crate) feed: Option<api::TrackFeed>,
    /// What it does with a take that does not fit where it feeds.
    pub(crate) fold: api::Fold,
    /// Arm, playback gain and mute.
    pub(crate) state: TrackState,
    /// How tall the lane is drawn, in pixels. Zero is "never set", and takes
    /// whatever the window ships with.
    pub(crate) height: u32,
    /// The takes on it.
    pub(crate) snippets: BTreeMap<SnippetId, Snippet>,
    /// Lock-free mirror of `state` read by the audio backend.
    pub(crate) control: Arc<AtomicTrack>,
    /// **What this lane plays, as one number.**
    ///
    /// Both halves of playback read ahead: the disk side fills a ring seconds
    /// before the playhead reaches it, and the audio thread drains it. So an
    /// edit to a lane is an edit to audio that has *already been read* — a take
    /// moved, cut, resized or restacked went on playing the way it used to for
    /// as long as the read-ahead lasted, and the take it became was heard
    /// partly, late, or on the lane it had left.
    ///
    /// A seek was the only thing that invalidated any of this
    /// (`TransportState::generation`), and this is the same mechanism for the
    /// other reason the audio ahead of the playhead stops being what is wanted.
    /// Both sides hold their own copy and compare, and neither has to be told.
    ///
    /// It is a *hash of the arrangement* rather than a counter, which is what
    /// makes it safe to restate on every snippet event: a take being recorded
    /// says so four times a second and none of those change what the lane
    /// plays, because a take still being written is not part of it. So the
    /// number only moves when the audio does, and nothing has to remember which
    /// mutators are the interesting ones. See [`SharedState::restate_lane`].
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
            // Seeded from what the lane actually holds, so a mixer that has just
            // loaded is not one edit behind itself.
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
            // How tall the lane is drawn. Zero is "never set", which is the lane
            // taking whatever height the window ships with — a stored zero and
            // an absent row have to mean the same thing, or a lane collapses to
            // nothing the first time somebody drags it to the top.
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
            // A track's width is whatever it taps, so it has no channel of its
            // own to set.
            _ => false,
        }
    }

    /// This track's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        // Not text, unlike the three beside it: a height is a number, and the
        // table's `value` is `ANY` precisely so that what a row *is* depends on
        // its key. Never written at all when nothing has been set.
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
    ///
    /// **One question with one answer, asked in one place.** Every reader of it
    /// — the audio backend provisioning a ring, the disk side folding a take,
    /// the browser drawing a lane — has to agree, and a fallback spelled out at
    /// each of them is one of them eventually spelling it differently.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }

    /// Where this track's takes end on the transport, in frames.
    ///
    /// What an export renders up to, and what the ruler is drawn to. Zero for a
    /// track that has recorded nothing, which is not the same as a track whose
    /// only take sits at zero and is empty — but nothing asks the two apart.
    pub(crate) fn end(&self) -> u64 {
        self.snippets
            .values()
            .map(|s| s.at.saturating_add(s.len))
            .max()
            .unwrap_or(0)
    }
}

/// One take, or one piece of one.
///
/// See the `snippets` table for why an edit never rewrites the file this names.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Snippet {
    pub(crate) id: SnippetId,
    /// The recording it plays a stretch of.
    ///
    /// A reference rather than a copy of the file's name, rate and width, which
    /// is the whole of what separating the two rows buys: several takes may name
    /// one recording — a cut leaves two and a copy makes a third — and they
    /// cannot come to disagree about what it holds.
    pub(crate) recording_id: RecordingId,
    /// Where it begins on the transport, in frames.
    pub(crate) at: u64,
    /// The stretch of the recording it plays, in frames.
    pub(crate) offset: u64,
    pub(crate) len: u64,
    /// Where this take sits in its lane's stack.
    ///
    /// **Highest is on top, and on top is what plays.** Takes may overlap, and
    /// where two do only one can be heard, so something has to say which — and
    /// it is this rather than anything derived from where they sit. Both the
    /// playback walk and the lane draw in this order, which is what makes what
    /// is on top and what is heard the same take rather than two answers that
    /// agree by luck.
    pub(crate) ord: u32,
    /// Whether the take is still being written.
    ///
    /// Live state rather than a column: a snippet that was being recorded when
    /// the mixer stopped is, by the time anything reads it back, simply a
    /// snippet. Nothing persists it, and a load reads every take as finished.
    pub(crate) recording: bool,
    /// Whether this take is silenced.
    ///
    /// **Answered where `recording` is** — on the disk side, by not reading the
    /// file at all — because both are the same question: whether this take is
    /// part of what the lane plays. That is why it is in `arrangement_of`: the
    /// audio already read ahead was read from an arrangement this take was in.
    pub(crate) muted: bool,
}

/// One recording: a file on the disk, and what it holds.
///
/// **Never rewritten.** Every edit a take can be given — moved, cut, resized,
/// copied, removed — writes the take's row and leaves the audio exactly as it
/// was captured. A file goes only when no take names its recording any more,
/// which is `tracks::store::reap`.
#[derive(Debug, Clone)]
pub struct Recording {
    pub(crate) id: RecordingId,
    /// The name within the tracks directory, never a path: the directory is a
    /// setting, and a path stored whole would survive a change to it as a row
    /// pointing at nothing.
    pub(crate) file: String,
    /// What the file holds. A rate that is not the graph's is refused rather
    /// than resampled.
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    /// What its samples are; see [`api::SampleFormat`]. Only ever float for a
    /// file livemix wrote, and whatever an imported one turned out to be.
    pub(crate) format: api::SampleFormat,
    /// How long it is, in frames.
    ///
    /// **What bounds a resize.** A take may be pulled out to the whole of its
    /// recording and no further, and before this existed there was nothing to
    /// ask short of opening the file on every drag. While a take is being
    /// written this grows with it.
    pub(crate) frames: u64,
    /// When the recording began, in milliseconds since the epoch.
    ///
    /// What the file is named after, kept so the name is derivable rather than
    /// being the only record of when a take was made.
    pub(crate) started: u64,
}

impl Snippet {
    /// Where this take ends on the transport, in frames.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.at.saturating_add(self.len)
    }

    /// Whether this take covers `position` on the transport.
    ///
    /// Half-open, so two halves of a cut cover the whole of what one did with
    /// no frame belonging to both and none to neither.
    #[inline]
    pub(crate) fn covers(&self, position: u64) -> bool {
        position >= self.at && position < self.end()
    }
}

/// Where a take sits in the recording it names.
///
/// See [`SharedState::snippet_placement`], which is the only thing that answers
/// one: three fields that have to be read together, because a stretch of a file
/// means nothing without the file and neither means anything if the take is
/// still being written into it.
pub(crate) struct Placement {
    /// The recording it plays, within the tracks directory.
    pub(crate) file: String,
    /// What that file's samples are, which is what says how to read it when a
    /// summary has to be rebuilt from the audio; see [`api::SampleFormat`].
    pub(crate) format: api::SampleFormat,
    /// Where in that recording it starts, in frames.
    pub(crate) offset: u64,
    /// How much of it this take plays, in frames.
    pub(crate) len: u64,
    /// Whether the recording is still being written, in which case its waveform
    /// is in shared state rather than on disk.
    pub(crate) recording: bool,
}

/// One instantiated plugin in a chain.
///
/// Settings are kept in their canonical stored form and adopted by the audio
/// backend between processing cycles.
#[derive(Debug, Clone)]
pub struct Plugin {
    /// The plugin identifier, unique within its host's own table.
    pub(crate) id: PluginId,
    /// Which builtin plugin this is.
    pub(crate) kind: PluginKind,
    /// Which of the host's two chains it sits in.
    pub(crate) insertion: Insertion,
    /// Its position within that chain.
    pub(crate) order: u32,
    /// Whether it processes, as opposed to being bypassed in place.
    pub(crate) enabled: bool,
    /// Every setting, keyed by parameter key. Seeded with the descriptor's
    /// defaults so an instance is fully described by what is stored for it and
    /// changing a default later cannot silently change an existing patch.
    settings: BTreeMap<ConfigKey, Value>,
    /// Where this plugin's detector reads instead of its own input.
    ///
    /// Not a setting, and deliberately not in [`Self::settings`]: a parameter is
    /// a number within a range its descriptor declares, and this is a link.
    /// [`Sidechain::NONE`] is the ordinary case, detecting off its own input.
    pub(crate) sidechain: Sidechain,
    /// Which of this plugin's outputs carries on down the chain.
    ///
    /// `0`, the main output, is what every plugin does until told otherwise, and
    /// is the only output most of them have. Pointing the chain at another one
    /// is what turns a reverb in an insert into a reverb in a send.
    pub(crate) output: u8,
    /// Whether the chain carries on with what this plugin produced.
    ///
    /// True is what a plugin in a chain means, and false is the other thing an
    /// effect can be: one that runs on the signal and hands the result somewhere
    /// else, leaving the strip carrying what it was carrying. A different
    /// question from [`Self::output`], which asks *which* of several outputs the
    /// chain reads. See [`api::SetPluginInChainRequest`].
    pub(crate) in_chain: bool,
    /// Every output of this plugin that is delivered to a port, at most one
    /// entry per (output, port) pairing. Usually empty.
    ///
    /// Not settings and not a single link: see [`PluginTap`] for why the output
    /// side is a set where the input side is one link.
    pub(crate) taps: Vec<PluginTap>,
    /// Lock-free operating levels written by the audio backend.
    pub(crate) levels: Arc<AtomicPluginLevels>,
    /// The level each of this plugin's outputs is producing, one cell per
    /// output the descriptor declares.
    ///
    /// An output is a channel somebody routes, so it has a meter beside its name
    /// in the matrix exactly as a port's channel does. Allocated with the plugin
    /// for the reason the spectrum is: a cell written to later still has to have
    /// somewhere to publish.
    pub(crate) meters: Arc<AtomicPluginMeters>,
    /// Latest spectrum magnitudes of the signal *leaving* this plugin.
    ///
    /// One cell, not the four a strip carries: a plugin hands the chain a single
    /// signal, so where its analyzer reads is not a question: a plugin with
    /// several outputs is read at whichever one [`Self::output`] carries on
    /// with, which is what that slot contributed. It is allocated with the
    /// plugin rather than when something starts watching, for the same reason a
    /// strip's are: a bank allocated later still has to have somewhere to
    /// publish.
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
    ///
    /// Everything that says what it *does* is carried: its kind, whether it is
    /// engaged, every setting, the key its detector reads, which output carries
    /// on down its chain, and everywhere its outputs are delivered. What is not
    /// carried is where it sits (the caller is placing it) and the lock-free
    /// cells, which are fresh: they are where the audio thread publishes what
    /// this instance is doing, and two plugins sharing a set of them would be
    /// two signals reported as one.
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

    // Every argument is a column of the row this is built from, so the width
    // here is the width of what is stored. Bundling them into a struct would
    // be the same list under another name, one more type to keep in step with
    // the schema.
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
            // A key that was never stored (a plugin from before the parameter
            // existed, or one just created) takes the default and is recorded,
            // so what is stored always describes the whole instance.
            let key = param
                .key
                .parse::<ConfigKey>()
                .expect("descriptor parameter key must be valid");
            settings
                .entry(key)
                .or_insert_with(|| param.encoded_default());
        }

        // Keys we do not recognize are dropped rather than carried: they cannot
        // reach the audio thread, and keeping them would make the stored form
        // disagree with what the plugin actually is.
        settings.retain(|key, _| descriptor.params.iter().any(|param| key.matches(param.key)));

        // An output this build does not declare is dropped for the same reason,
        // and unlike a stale source port it cannot come back: a port may be
        // replugged, but a plugin that has lost an output has lost it because
        // this build says it has none. A chain pointed at one would read a block
        // nothing renders, which is silence where the signal was.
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
            // A source naming a port that has since gone is answered as absent
            // when the chain is attached rather than being scrubbed here: the
            // port may well come back, and forgetting the wiring because a
            // device was unplugged is worse than a detector that reads its own
            // input until it does.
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
    ///
    /// What persistence reads back at its deadline, having kept only the key of
    /// the parameter that moved. A knob dragged for a second is one lookup here
    /// rather than a value carried per pointer event.
    #[inline]
    pub(crate) fn setting(&self, key: &ConfigKey) -> Option<&Value> {
        self.settings.get(key)
    }

    /// Set one setting, returning whether it changed anything.
    ///
    /// The value is normalized through the parameter's descriptor on the way in,
    /// so a request cannot store something out of range or of the wrong storage
    /// class.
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
    /// The gain for the target.
    pub(crate) gain: f32,
    /// If the target is muted.
    pub(crate) mute: bool,
    /// If the target is soloed.
    pub(crate) solo: bool,
    /// Whether the target is exempt from being silenced by an in-place solo,
    /// and always present in the cue.
    ///
    /// Carried here rather than beside `monitor` and `analyze` on each of the
    /// four things that can be soloed, because a DCA's has to reach the strips
    /// under it: [`crate::mixer::Dynamics::fold`] `or`s a DCA's solo into every
    /// strip it rides, and the only handle it has on a DCA is this cell. Living
    /// in the same packed word as `solo` is also what makes it free: the audio
    /// thread already reads this once a cycle for every strip.
    ///
    /// It is *not* part of [`api::UpdateStateRequest`] for the usual reason: it
    /// is a statement about what a strip is, not a knob, and folding it into the
    /// request that carries a fader drag would be one more thing a stale drag
    /// could put back. See [`api::SetSoloSafeRequest`].
    pub(crate) solo_safe: bool,
}

impl Default for State {
    /// A strip that has just come into existence: unity, and every switch off.
    ///
    /// Spelled out here rather than at each of the four places a fresh port,
    /// bus, send or DCA is built, so that a switch added later cannot be missed
    /// at three of them.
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
///
/// Control changes (gain/mute/solo) are stored here as well as in the
/// authoritative [`State`]. The audio backend holds an `Arc` to this cell and
/// reads the latest value once per process cycle, so rapid updates (e.g.
/// dragging a gain knob) never contend on the `ports`/`buses` mutex or wake the
/// audio backend: only the latest value matters, and the smoother interpolates
/// towards it. The whole state is packed into a single atomic so gain, mute and
/// solo are always read as a consistent snapshot.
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
///
/// [`AtomicState`]'s shape and read the same way, once per cycle, for the same
/// reason: dragging a track's playback fader must not contend on the `tracks`
/// mutex or wake the backend, and only the latest value matters because the
/// smoother interpolates towards it.
///
/// A cell of its own rather than an [`AtomicState`], because a track's switches
/// are not a strip's: `armed` is a question no fader asks, and a lane's solo is
/// resolved among the lanes rather than through the desk's own solo routing.
/// Sharing the type would mean every reader deciding which of the bits meant
/// anything here.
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
///
/// Trim is published exactly like an [`AtomicState`], and for the same reason:
/// the audio backend reads the latest value once per process cycle and ramps
/// towards it, so dragging the trim knob never contends on the `ports` mutex or
/// wakes the backend. A single `f32` needs no packing, so it is stored on its
/// own rather than crowding [`State`], which output ports and bus links share
/// but trim does not apply to.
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
///
/// Published exactly like an [`AtomicValue`], for the same reason: the audio
/// backend reads it once per cycle and ramps each channel towards the sign it
/// asks for. It is a whole number rather than a float because it is a set of
/// bits, and it is one cell rather than one per channel because a flip on one
/// side of a pair and a flip on the other are one decision about one port.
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
///
/// Four figures, and they are four rather than two because the audio and the
/// detector are only the same signal until something is keyed from elsewhere:
/// the peak in, the peak out, the level the detector reached, and what the curve
/// maps that level to. The gain reduction the UI shows is the last two's
/// difference, so it cannot disagree with the point it is drawn at.
///
/// All four in one atomic for the same reason [`AtomicMeter`] packs its pair: a
/// curve drawn from a level and a gain that came from different cycles would
/// jitter. Four `f32` do not fit in a `u64`, so each is stored as hundredths of
/// a decibel in an `i16`: 0.01 dB of resolution across ±327 dB, which is finer
/// than a meter can be read and wider than [`dsp::SILENCE_DB`] reaches.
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
///
/// The audio backend advances a logarithmic filter bank inline while processing
/// and stores its per-band magnitudes here; the spectrum broadcaster reads them
/// at UI frame rate. Unlike a meter level, a spectrum is a small array rather
/// than a scalar, so it is guarded by a mutex, but the audio thread only ever
/// `try_lock`s and skips the (rare) frame where the reader holds the lock, so it
/// never blocks.
pub struct AtomicSpectrum {
    inner: Mutex<Spectra>,
}

/// The latest magnitudes for one target, one channel's bins after another.
struct Spectra {
    /// Room for every channel a target can have, so a layout change never has
    /// to reallocate on the audio thread.
    data: Box<[f32]>,
    /// How many leading channels of `data` are live. Zero until the first frame
    /// is published.
    channels: usize,
    /// Number of native logarithmic bands in each channel block.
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
    ///
    /// The whole multi-channel frame is stored at once, so a reader never sees
    /// one channel from this hop beside another from the last.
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
///
/// The audio backend computes a peak-meter envelope inline while processing and
/// stores it here each cycle; the meter broadcaster reads the latest value at
/// UI frame rate. A single scalar per channel replaces the raw sample buffers
/// that used to be shipped over a channel.
///
/// Both channels are packed into one atomic so a stereo target's levels are
/// always read as a consistent pair, exactly like [`AtomicState`]. A mono target
/// leaves the right channel at zero.
/// One meter cell per output a plugin can declare.
///
/// A fixed array rather than a list sized by the descriptor: `dsp::MAX_OUTPUTS`
/// is three, so the whole thing is three words, and a plugin's outputs are
/// indexed by the descriptor either way — a cell for an output this kind has not
/// got is simply never written and never read.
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
    /// **The MIDI reading, in a cell of its own**, because three floats do not
    /// fit in a word that every target supports a lock-free store of.
    ///
    /// So a publish is two relaxed stores rather than one, and a reader can land
    /// between them. What that costs is stated where the reading is:
    /// [`MeterLevels`] -- the band is drawn beside the level rather than
    /// against it, so a frame's disagreement between them is not something an
    /// eye has anywhere to see.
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
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The port identifier.
    pub(crate) id: PortId,
    /// Order specification for the port.
    pub(crate) order: u32,
    /// The name of the input port.
    pub(crate) name: String,
    /// The channel the port is assigned to.
    pub(crate) channel: Channel,
    /// The channel layout of the port.
    pub(crate) kind: Kind,
    /// What the port carries: samples, or a sequence of MIDI events. Fixed when
    /// the port was made — see [`api::Signal`] — so nothing here writes it and
    /// it takes no lock-free mirror: the audio thread learns it once, when the
    /// port's channels are stood up.
    pub(crate) signal: Signal,
    /// The colours the port is drawn with.
    pub(crate) style: Style,
    /// The port state.
    pub(crate) state: State,
    /// The input trim, as a linear gain: a correction applied at the head of the
    /// channel strip, ahead of the meter, the fader and every route the port
    /// feeds. Only an input port applies it; an output port stays at unity.
    pub(crate) trim: f32,
    /// Which of the port's channels are inverted. Applied where the trim is, at
    /// the head of the strip, so the meter, the fader and every route the port
    /// feeds all see the flipped signal, which is the whole point of it, since
    /// what a flip fixes is how this port sums with another one.
    pub(crate) polarity: Polarity,
    /// How the port's signal sits between its channels, from -1 (fully left)
    /// through 0 (centred) to +1 (fully right). Only a stereo port has sides to
    /// balance; a mono port stays centred.
    pub(crate) balance: f32,
    /// Whether frequency-domain analysis is enabled for this port.
    pub(crate) analyze: bool,
    /// Where this port's meter (and analyzer) taps its signal.
    pub(crate) meter_insertion: Insertion,
    /// Whether this port is somewhere the solo cue is heard. While anything is
    /// soloed a monitor carries the cue instead of whatever is normally routed
    /// into it, so it is the one property of a port that changes what a *different*
    /// strip's routing does. Only an output port can be one.
    pub(crate) monitor: bool,
    /// Whether the desktop offers this strip as a volume control. See
    /// [`api::DesktopTarget`].
    pub(crate) desktop: bool,
    /// Whether this port stands in the graph as a node of its own rather than as
    /// a pair of ports on the one livemix node, which is what lets the desktop
    /// offer it as a device. See [`api::ConfigField::Device`].
    pub(crate) device: bool,
    /// Whether this strip draws a MIDI meter beside its audio one. See
    /// [`api::MidiMeter`].
    pub(crate) midi: MidiMeter,
    /// Whether this MIDI port is one of the two the desk uses for a surface: a
    /// **control port** on an input, which is what a surface is patched into
    /// and what its messages are read as, or a **feedback port** on an output,
    /// which is where a motorised surface is told where its controls are. See
    /// [`api::ConfigField::Control`].
    ///
    /// **`control_port` and not `control`**, because `control` on this struct is
    /// already the lock-free cell the audio thread reads this strip's gain,
    /// mute and solo out of. One word meaning two things on one struct is how a
    /// field comes to be read as the other one.
    pub(crate) control_port: bool,
    /// Whether a machine on the far end of a link may listen to this control
    /// port. See [`api::ConfigField::Advertise`].
    ///
    /// Means nothing on a port that is not a control input, and is stored all
    /// the same: it is read beside `control_port` rather than guarded on it,
    /// because two keyed rows are applied in whatever order they come back.
    pub(crate) advertise: bool,
    /// The output ports this one is delivered to directly, with no bus in
    /// between, keyed by destination. Only an input port has any; see
    /// [`api::PortOutputUpdatedEvent`].
    ///
    /// On the source rather than in a map of its own, because that is where the
    /// signal is: a direct out is one more thing this strip feeds, beside the
    /// sends that leave it, and the destination has no state of its own to hang
    /// it off. It is also what makes removing a port take its direct outs with
    /// it without anything having to walk a second table.
    pub(crate) outputs: HashMap<PortId, PortOutput>,
    /// Whether this strip is armed for recording.
    ///
    /// Half of what decides whether a take is captured; the other half is the
    /// arm on each track pointed at this port, and both have to be set. That
    /// division is what lets the button on the surface mean "this channel" while
    /// the tracks window still decides which of the takes on it are wanted.
    pub(crate) record: bool,
    /// Lock-free mirror of `state` read by the audio backend.
    pub(crate) control: Arc<AtomicState>,
    /// Lock-free mirror of `record` read by the audio backend.
    ///
    /// A cell of its own rather than a bit of [`State`], for the reason `trim`
    /// has one: `State` is shared by ports, buses, sends and DCAs, and a DCA
    /// carries no signal to arm. It is also folded differently — a DCA's mute
    /// Lock-free mirror of `trim` read by the audio backend.
    pub(crate) trim_control: Arc<AtomicValue>,
    /// Lock-free mirror of `polarity` read by the audio backend.
    pub(crate) polarity_control: Arc<AtomicPolarity>,
    /// Lock-free mirror of `balance` read by the audio backend.
    pub(crate) balance_control: Arc<AtomicValue>,
    /// Lock-free meter level written by the audio backend.
    pub(crate) meter: Arc<AtomicMeter>,
    /// Latest spectrum magnitudes written by the audio backend when analysis is
    /// enabled.
    /// Where each of the four tap points publishes its magnitudes.
    ///
    /// One per point rather than one per target: a strip can be analysed at its
    /// meter's point and at a plugin's at the same time, and those are different
    /// spectra of the same signal.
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

    // Every argument is a column of the row this is built from, so the width
    // here is the width of what is stored. Bundling them into a struct would
    // be the same list under another name, one more type to keep in step with
    // the schema.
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
            // Keyed rather than columned, so these arrive through `set_config`
            // exactly as the name and the colours do.
            desktop: false,
            device: false,
            midi: MidiMeter::Auto,
            control_port: false,
            advertise: false,
            outputs: HashMap::new(),
            // Derived from the lanes tapping this strip, never given; see
            // `Port::record` and `SharedState::sync_strip_record`.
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
    ///
    /// A key this build has no field for, or a value of the wrong shape for the
    /// field it names, leaves the port as it was. The stored row is still kept,
    /// so nothing is lost by a build that does not understand it.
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
            // **Both of these are ways of meeting the desktop, and the desktop
            // deals in audio.** A device node carries a media class saying it is
            // a sink or a source; a strip offered as a volume control is a
            // slider over a gain. A MIDI port has neither to give, so a row that
            // carries either flag is read as off rather than standing up a node
            // that describes itself as something it cannot be.
            ConfigField::Device if self.signal.is_midi() => false,
            ConfigField::Device => set_flag(&mut self.device, value),
            ConfigField::Midi => set_midi(&mut self.midi, value),
            // **Only a MIDI port can be one, and either direction can.** An
            // audio port has no messages to read as control and none to send as
            // feedback, so it is refused rather than stored, exactly as
            // `Device` is refused to a MIDI port above.
            //
            // **The output half is not the input half's mirror image, it is
            // the other half of a conversation**, and it has a name of its own:
            // an input is a control port and is where a surface is heard, an
            // output is a *feedback port* and is where a motorised one is told
            // where its controls are. Both are patched, both are visible, and
            // they are paired by naming the same hardware rather than by either
            // owning the other.
            ConfigField::Control if !self.signal.is_midi() => false,
            ConfigField::Control => set_flag(&mut self.control_port, value),
            // **Only what is heard is offered.** Advertising hands a subscriber
            // a surface to listen to; an output is what this desk *says*, and
            // there is nothing on it for another machine to take up.
            ConfigField::Advertise
                if !self.signal.is_midi() || self.direction != Direction::Input =>
            {
                false
            }
            ConfigField::Advertise => set_flag(&mut self.advertise, value),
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
            ConfigField::Control => return flag_config(self.control_port),
            ConfigField::Advertise => return flag_config(self.advertise),
            _ => return None,
        };

        Some(Value::from(value))
    }
}

/// Apply a stored on-or-off value, answering whether it moved.
///
/// A row of the wrong shape leaves the strip as it was, which is the rule every
/// keyed setting here follows: a database written by a newer build stays
/// readable, and what it holds is kept rather than corrected.
///
/// Named for what it is rather than for the first field to want it: `desktop`
/// and `device` are both one of these, and a second copy differing only in the
/// word in its error message is how two flags come to be read differently.
/// Apply a stored MIDI-meter setting, answering whether it moved.
///
/// Shaped exactly like [`set_flag`] and separate because a setting with three
/// states is not a flag. A row of the *wrong shape* -- anything that is not an
/// integer -- leaves the setting as it was, which is the rule every keyed
/// setting here follows; an integer this build has no answer for is `Auto`,
/// which is [`MidiMeter::from_stored`]'s decision and the same one an unwritten
/// row gives.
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
///
/// **Off is a `0` and not the absence of the row.** Nothing here removes a
/// keyed row — `present_ops` resolves a key to a value and writes it, and a
/// `None` writes nothing at all — so a flag that vanished when it was turned off
/// would leave the stored `1` standing and the strip would come back in the
/// panel after a restart. It is the same reading a colour takes, where "no
/// colour" is a transparent one written down rather than a missing row.
fn flag_config(flag: bool) -> Option<Value> {
    Some(Value::i64(i64::from(flag)))
}

/// A persistent link between a livemix port and an external PipeWire port.
///
/// The [`GraphLinkId`] is the key of the map this is stored in, so it is not
/// duplicated here.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    /// The livemix port this link is attached to.
    pub(crate) port: PortId,
    /// Which channel of that port the link is attached to; `0` for a mono port.
    pub(crate) channel: u32,
    /// The direction of the livemix port.
    pub(crate) direction: Direction,
    /// What this link is looking for, over the properties of a graph port and
    /// the node that owns it.
    pub(crate) rule: Rule,
    /// Whether the link is active.
    pub(crate) enabled: bool,
}

/// What the driver says about its clock, as the backend last reported it.
///
/// **livemix's own, rather than the audio stack's.** These began as PipeWire's
/// `clock.*` properties and are still named after them, because that is what the
/// settings page shows and what a person comparing livemix against `pw-metadata`
/// needs to see. But shared state is not a backend's to write its vocabulary
/// into: a backend fills in whichever of these its stack has an answer for and
/// leaves the rest absent, which is what an absent value already meant.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ClockSettings {
    /// The rate the graph runs at unless a rate is forced.
    pub(crate) rate: Option<u32>,
    /// The rate every driver is forced to.
    pub(crate) force_rate: Option<u32>,
    /// The quantum drivers settle on when nothing else constrains them.
    pub(crate) quantum: Option<u32>,
    /// The quantum every driver is forced to.
    pub(crate) force_quantum: Option<u32>,
    /// The floor a negotiated quantum is clamped to.
    pub(crate) min_quantum: Option<u32>,
    /// The ceiling a negotiated quantum is clamped to.
    pub(crate) max_quantum: Option<u32>,
    /// The largest quantum the driver will run at all, forced or not. Buffers
    /// everywhere are sized against this.
    pub(crate) quantum_limit: Option<u32>,
}

impl ClockSettings {
    /// The quantum the graph is being forced to, if it is being forced at all.
    ///
    /// PipeWire spells "not forced" as a zero rather than as an absent key, so
    /// the two collapse here: a caller asking what the graph is pinned to wants
    /// one answer for "nothing", not two.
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
///
/// The live quantum and rate are not here: they are read from every cycle and so
/// live in their own atomics (see [`SharedState::graph_quantum`]). These are the
/// things the daemon or a negotiation told us once, and which no cycle revisits.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct GraphClock {
    /// The daemon's own clock settings, as last reported.
    pub(crate) settings: ClockSettings,
    /// Whether those settings can be written: that is, whether a quantum can be
    /// enforced at all. False until the daemon's `settings` object is bound.
    pub(crate) writable: bool,
    /// The sample format livemix's ports negotiated, once one has.
    pub(crate) format: Option<&'static str>,
    /// Whether livemix is currently asking for a realtime audio thread, which is
    /// the stored setting resolved against how the server was launched.
    ///
    /// Here rather than read back out of the config row, because the row has a
    /// third state meaning "however the process was started" and only the process
    /// can answer that. Written by the control plane, unlike everything above it,
    /// which the audio backend publishes.
    pub(crate) realtime_wanted: bool,
    /// How the audio thread`s priority was actually come by, which is not the
    /// same question as what was asked for above.
    pub(crate) realtime: api::Realtime,
    /// Which audio backend livemix means to run: the stored setting resolved
    /// against how the process was launched.
    ///
    /// **Not the same as what is running**, and the difference is the whole
    /// point of reporting both. A backend named here that is not running below
    /// is a setting waiting on something outside livemix — a daemon to come up,
    /// or a build that has it — and it is deliberately left standing rather than
    /// corrected. Written by the control plane.
    pub(crate) backend_wanted: Option<api::AudioBackendKind>,
    /// Which backend is actually running, or `None` when none is.
    pub(crate) backend: Option<api::AudioBackendKind>,
}

/// How many published windows are kept.
///
/// The audio thread publishes one a second, so this is an hour. Long enough that
/// a graph which stumbles every twenty minutes is on the chart rather than only
/// ever just missed, and small enough to be worth carrying: an hour of five
/// `u64`s is well under a hundred kilobytes, which is a cache to write on the way
/// out rather than a file to manage.
pub(crate) const TIMINGS_HISTORY: usize = 60 * 60;

/// The published windows, where they sit, and the point the next one's glitch
/// count is measured from.
///
/// One lock over all three because the second two are only meaningful against
/// the first. A window's own health is the difference between the running totals
/// now and the totals when the previous window was stored, so a push skipped
/// because the lock was held is a difference the *next* push has to cover rather
/// than one that is lost, and that only holds while the counters and the ring
/// move together.
pub(crate) struct TimingsHistory {
    /// Oldest first.
    ///
    /// Allocated to its full length once and never grown, because the audio
    /// thread pushes into it: a `VecDeque` at capacity that pops before it
    /// pushes does no allocation, and a cycle that allocated would be a cycle
    /// that might not finish. See [`TIMINGS_HISTORY`].
    samples: VecDeque<api::TimingSample>,
    /// Which window `samples.front()` is.
    ///
    /// Continuous across a restart, because a restore puts back the numbering it
    /// cached along with the windows (see
    /// [`SharedState::restore_timings_history`]). That matters because a browser
    /// stores which stretch of the chart it is looking at in these terms: a run
    /// that started counting from zero again would put a frozen view on an
    /// arbitrary minute of the new run rather than on the one it was left on.
    first: u64,
    /// The cumulative counters as they stood at the end of the last window
    /// pushed. The audio thread's running total, which only ever goes up: it is
    /// here to be subtracted from, so that each window can be stored as what
    /// happened under it alone.
    health: Health,
    /// The same baseline per device, as each stood at the end of the last window
    /// pushed. Matched by name rather than by position, because an endpoint
    /// opened or closed between two windows moves every entry after it.
    ///
    /// Replaced whole each window rather than updated per device, which is what
    /// makes a device that has gone lose its baseline at once. That is the
    /// answer wanted: one that comes back has been *reopened*, so its totals
    /// start from zero, and a difference against what it did last time it was
    /// open would saturate the first window of the new stream to nothing.
    ///
    /// A window whose read of the live list was skipped leaves this standing, so
    /// the next window differences against the last totals actually seen rather
    /// than against an empty list — a missed read costs a coarser window, never
    /// an invented burst of faults.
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
    /// The sum of each measured cycle *squared*, which is the one extra
    /// accumulation a standard deviation needs: with the sum and the count
    /// beside it, the variance is `sum_squares / count - (sum / count)^2` and no
    /// second pass over the window is required.
    ///
    /// Accumulated rather than reduced to a deviation here for the same reason
    /// `sum` and `count` are published instead of an average: the window is the
    /// audio thread's, and what a reader wants to do with it is the reader's.
    pub(crate) sum_squares: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
    /// Cumulative health counters, published alongside the processing timings
    /// so the UI can show DSP health, not just latency.
    ///
    /// Monotonic as stored here, and as the audio thread writes them.
    /// [`SharedState::get_timings`] is what hands them out relative to the last
    /// clear, so nothing outside this module ever sees the running total.
    pub(crate) health: Health,
}

/// DSP health counters. Any non-zero value is an audible glitch.
///
/// The wire type itself rather than a mirror of it. These counters are counted
/// here, handed to the tray here, published to every browser, and stored against
/// each window of the history: four readings of one set of six numbers, and a
/// local struct beside the wire one would mean two definitions to keep in step
/// and a field-by-field conversion at each of the four. Everything the server
/// does with them ([`api::HealthEvent::since`], `merge`, `total`) is arithmetic
/// on the counters and belongs with them.
///
/// Monotonic as the audio thread writes them; see [`api::HealthEvent`] for the
/// difference between that reading and the per-window delta.
pub(crate) type Health = api::HealthEvent;

#[cfg(test)]
mod tests {
    use api::{
        ChainHost, ChannelMap, Insertion, MeterLevels, PluginId, PluginKind, PluginTap, PortId,
        Value, place_plugin,
    };

    use super::{AtomicMeter, AtomicState, Plugin, State};
    use crate::plugins::ConfigKey;

    /// **A client walk must not be holding the slab when a handle it upgraded
    /// goes.**
    ///
    /// The slab holds `Weak`s, so every walk upgraded one, used it and let it go
    /// inside the lock. `client::Inner::drop` calls `remove_client`, which takes
    /// that same lock, and `parking_lot::Mutex` is not reentrant — so a walker
    /// that happened to be the last owner wedged holding it, and every other
    /// thread that touched shared state wedged behind it. The audio thread reads
    /// lock-free mirrors, so the desk went on playing while the whole control
    /// plane, websockets included, stopped answering.
    ///
    /// The window is narrow: `upgrade` succeeds only while somebody else holds a
    /// strong reference, so the walker becomes the last owner only if that
    /// somebody lets go between the upgrade and the drop. A browser holds its
    /// client for as long as the tab is open; `livemixctl` connects, reads the
    /// burst and closes, which is why a few invocations in a row against a
    /// running mixer found it and nothing else did.
    ///
    /// So this makes and drops clients as fast as it can while another thread
    /// walks them, and asserts only that both threads finish. There is nothing
    /// to assert about the *values*: what was wrong was a lock nobody gave back.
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

        // The walker, standing in for the meter sampler: it is the one that runs
        // sixty times a second and so the one that was holding the lock.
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

        // And the churn: a client made and let go, which is what one `livemixctl`
        // is. Bounded by a deadline rather than by a count, because what is being
        // hunted is a race and the useful number is how long to hunt for.
        let deadline = Instant::now() + Duration::from_secs(2);

        while Instant::now() < deadline {
            drop(shared.notify_client());
        }

        stop.store(true, Ordering::Relaxed);
        walker.join().expect("the walker deadlocked on the slab");
    }

    /// **The button on a strip works the lanes recording it.**
    ///
    /// One question — is this channel going to tape — asked in one place. It was
    /// the other half of an AND, which meant a channel could be armed with every
    /// lane on it disarmed: the button lit, and nothing captured.
    #[test]
    fn arming_a_strip_arms_the_lanes_on_it() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().unwrap();
        let target = api::TrackTarget::Bus { id: bus_id };

        // Arming a channel with no lane makes one, which is what the button
        // promises: a channel with nowhere to put a take cannot record.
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
    ///
    /// That last part is the one worth a test: nothing here removes a keyed row,
    /// so a flag that vanished when it was turned off would leave the stored `1`
    /// standing and the strip would come back in the panel after a restart.
    /// **Only a MIDI port can carry the control flag, and either direction
    /// can**, and the refusal is here rather than only in the dialog that
    /// offers it.
    ///
    /// On an input it makes a *control port*: where a surface is patched and
    /// where its messages are read as control rather than mixed. On an output
    /// it makes a *feedback port*: where a motorised surface is told where its
    /// controls are. Neither means anything on an audio port, and a browser is
    /// not the only thing that can write a config row: the raw editor writes
    /// whatever it is given, and a database written by another build arrives
    /// through the same door.
    ///
    /// **The output used to be refused too**, and that is the half this test
    /// now asserts the opposite of. Feedback was an implicit second port the
    /// backend made from a device's rule, which is exactly the invisibility the
    /// control-port work is undoing — so the mouth became a port somebody makes
    /// and patches, and it carries the same flag its ear does.
    #[test]
    fn only_a_midi_port_can_be_a_control_port() {
        let config = crate::config::Config::new();
        let shared = super::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let key = api::ConfigField::Control.key();

        let stored = |id| {
            state
                .ports()
                .lock()
                .get(&id)
                .and_then(|p| p.config(api::ConfigField::Control))
        };

        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Midi);
        state.add_port(api::Direction::Input, api::Kind::Mono, api::Signal::Audio);
        state.add_port(api::Direction::Output, api::Kind::Mono, api::Signal::Midi);

        // **By what each port is, not by where it landed.** The collection is
        // keyed by an identifier that is random at the moment a port is made, so
        // an index into it names whichever port sorted there rather than the one
        // that was added first.
        let find = |direction, signal| {
            *state
                .ports()
                .lock()
                .iter()
                .find(|(_, p)| p.direction == direction && p.signal == signal)
                .map(|(id, _)| id)
                .expect("a port that was just added")
        };

        let midi_in = find(api::Direction::Input, api::Signal::Midi);
        let audio_in = find(api::Direction::Input, api::Signal::Audio);
        let midi_out = find(api::Direction::Output, api::Signal::Midi);

        // Off to begin with, and *written* rather than missing, which is what
        // lets the answer survive a restart; see the desktop flag below.
        assert_eq!(stored(midi_in), Some(api::Value::i64(0)));

        state.set_port_config(midi_in, key, api::Value::i64(1));
        assert_eq!(stored(midi_in), Some(api::Value::i64(1)));

        // **The MIDI output takes it, and what it makes is a feedback port.**
        // Same flag, and which of the two it is is the direction — there is no
        // second setting, because a port is on one side or the other and
        // nothing has to be kept in step.
        state.set_port_config(midi_out, key, api::Value::i64(1));
        assert_eq!(stored(midi_out), Some(api::Value::i64(1)));

        // **The one that cannot be either stays off however it is asked.** An
        // audio port has no messages to read as control and none to send as
        // feedback.
        state.set_port_config(audio_in, key, api::Value::i64(1));
        assert_eq!(stored(audio_in), Some(api::Value::i64(0)));

        // And it goes back off, written down, for the reason the desktop flag
        // is written down when it is turned off.
        state.set_port_config(midi_in, key, api::Value::i64(0));
        assert_eq!(stored(midi_in), Some(api::Value::i64(0)));
    }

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

        // livemix ships the main bus offered: a mixer nobody has arranged has
        // exactly one thing a panel could sensibly stand for.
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

        // And a value of the wrong shape leaves the strip as it was, which is
        // what every other keyed setting here does with one.
        state.set_bus_config(bus_id, key, api::Value::from(String::from("yes")));
        assert_eq!(offered(), Vec::new());
    }

    /// The strip's own switch is the answer to "is anything here armed", and is
    /// recomputed from the lanes rather than set beside them.
    ///
    /// So arming a lane in the tracks window lights the button on the mixer, and
    /// disarming *one* of two leaves it lit.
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
    ///
    /// A lit button over a channel that would capture nothing is the button
    /// lying about itself — and it would arm the next lane made there without
    /// anybody asking.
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
    ///
    /// The button on a strip means "anything on this channel is armed". Moving
    /// the last armed lane off a channel therefore has to put that button out —
    /// left lit it promises a take will be made where none can be, and there is
    /// nothing left on the channel to press it again.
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
    ///
    /// It used to delete them: a stereo port taken to mono lost its right-hand
    /// rules outright, so taking it back to stereo came up with that channel
    /// unwired and nothing anywhere saying what had gone. That is the opposite
    /// of what the rules window tells you about a channel that is not there —
    /// *these rules are kept, and take effect again if it comes back* — and it
    /// is wrong for the same reason a rule may name a device that is unplugged:
    /// a rule is written against a graph that moves.
    ///
    /// Nothing has to be torn down for that to be safe. A rule's own end is
    /// resolved per channel, so one naming a channel the port has not got
    /// resolves to nothing and `reconcile_graph_links` takes its links down —
    /// the same path an unplugged device already takes.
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
    ///
    /// A take is the one thing here that cannot be made again, and unplugging a
    /// device is not a reason to throw a recording away. The lane survives with
    /// no tap, keeping its takes, waiting to be pointed somewhere.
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
    ///
    /// Detaching is what happens to a lane's *tap*, because a lane with nowhere
    /// to record from records nothing and there is nothing else it could mean. A
    /// feed is not that: the lane still knows where it records from, so losing
    /// the strip it was being heard through puts it back to being heard where it
    /// is recorded — which is where every lane is heard until it is told
    /// otherwise. Detaching it instead would be a device unplugged in one room
    /// silently disconnecting a channel in another.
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

        // And the other way round: losing the *tap* leaves the lane with nothing
        // to record from, which is the detach that has always happened.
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
    ///
    /// It is a column only so it survives a restart, which makes it a cache —
    /// and a cache read as the answer is one that can be wrong. A row saying a
    /// channel is armed with no armed lane under it, or the reverse, is a mixer
    /// whose two surfaces disagree with nothing to say which is lying.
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
    ///
    /// The press this exists for. A take is a row over a file nothing rewrites,
    /// so undoing its removal is putting the numbers back — and the history is
    /// what keeps the file on the disk in the meantime; see
    /// `a_history_holds_a_recording_on_the_disk`.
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
        assert_eq!(back.offset, was.offset);
        assert_eq!(back.len, was.len);
        assert_eq!(back.recording_id, was.recording_id);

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
        assert_eq!(whole.len, 4_800, "at its full length");
    }

    /// **A removed lane comes back with everything on it.**
    ///
    /// The most expensive press there is: every recording on the lane stops
    /// being named, and a recording nothing names is deleted.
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
    ///
    /// A removed take is one press from returning, so its audio must not be
    /// reaped in between — otherwise undo restores a row naming a file that is
    /// no longer there, and nothing here rewrites a file, so it was the only
    /// copy. Both sides of the cursor, since an undone take can be redone.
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

        // Undone, so the take is on the lane again and the step ahead of the
        // cursor is the one that would remove it. Named either way.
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
    ///
    /// The lane is not a field on a take — it is which map the take is in — so
    /// crossing is a removal and an insertion, and getting only half of that
    /// right is a take that plays in both lanes at once.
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

        // A take still being written cannot travel: the ring feeding it belongs
        // to the lane it started in.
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
    ///
    /// The rule is asked in one place ([`super::tappable`]) precisely so that
    /// this holds however the plugin got there. Here it *is* a feedback path:
    /// an output port's chains run after everything has been mixed into it, so a
    /// tap out of one is summed back in on the following cycle.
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

        // A bus hosting the same plugin has no such conflict: a bus is not a
        // port, so nothing it delivers can arrive back at itself this way.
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
    ///
    /// Unlike a source port, which may well be replugged, an output that is not
    /// declared is not coming back, so the chain falls back to the main output
    /// rather than reading a block nothing renders, and the tap naming it is
    /// dropped rather than sitting in the grid pointing at nothing.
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

        // Both channels are packed into one word and the MIDI reading is a
        // second cell beside it, so every triple has to come back exactly as it
        // went in -- and the third must not disturb the pair it rides with.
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
    ///
    /// Four `f32` do not fit in the `u64` they share, so each is quantized; this
    /// is the assertion that the quantization is a rounding and not a reshuffle.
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
    ///
    /// The matrix does not draw the cell (`Crossing::of`), which covers every
    /// client that is drawing this build's matrix — and covers nothing else. A
    /// request naming one is the case that matters: an older browser, a hand-made
    /// call, or a session that still believes a port is what it was. Stored, it
    /// would be a route the audio thread silently drops, which looks exactly like
    /// a route that does not work.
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
