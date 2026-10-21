//! The application root: the `App` component that owns the global state
//! wiring and renders the workspace, and the messages that drive it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{BusId, ConfigKey, PortId, SessionId, TutorialConfig};
use musli_web::web03::prelude::*;
use yew::prelude::*;

use crate::error::{Error, ErrorSink, Message, RcError};
use crate::l10n::{Locale, Phrases};
use crate::state::{Change, Entry, GlobalTimings, Listener};
use crate::theme::ThemeConfig;
use crate::toolbar::ToolbarConfig;
use crate::ui::{
    Carried, Carry, OpenWindows, PortalHost, Press, Ticker, WindowKind, WindowManager,
};

use crate::components::Toolbar;
use crate::components::{
    AnalyzerConfig, Banner, ConfigTarget, ControlMenu, Drag, Feeding, Flow, Help, MeterConfig,
    MixConfigs, MixView, MixViewId, PersistNotice, StripKey, StripTemplates, SurfaceConfigs,
    SurfaceId, SurfaceView, TemplateView,
};

use crate::{Fader, Global, GlobalSamples, Port};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    ConnectionUpdate(ws::State),
    StateUpdate(Result<ws::Packet<api::State>, ws::Error>),
    ProtocolUpdate(Result<ws::Packet<api::Protocol>, ws::Error>),
    OutputSamples(Result<ws::Packet<api::Samples>, ws::Error>),
    Spectra(Result<ws::Packet<api::Spectra>, ws::Error>),
    Error(Error),
    ClearError,
    SetLang(Locale),
    SetCarried(Option<Carried>),
    ShowTutorial(bool),
    /// Open the manual at the page with this `id`.
    ShowManual(AttrValue),
    PressWindow((WindowKind, Press)),
    SetOpenWindows(Rc<BTreeSet<WindowKind>>),
    ConfigChanged,
    MidiLearnChanged,
    MidiLearnLapsed,
    SetMixConfig(MixConfigs),
    SetEditing(MixViewId, bool),
    SetSurfaceConfig(SurfaceConfigs),
    SetTemplates(StripTemplates),
    SetSurfaceEditing(SurfaceId, bool),
    SetDrag(Option<Drag>),
    JoinSession(SessionId),
    ChannelChange(ws::ChannelEvent),
    ChannelRetry,
    Reload,
}

/// Whether the current socket has identified a compatible application wire
/// protocol. State broadcasts, meter broadcasts, and controls all wait for it;
/// rejecting a version closes only this page's websocket.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProtocolState {
    Awaiting,
    Compatible,
    Mismatch,
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(error: ws::Error) -> Self {
        Msg::WebSocketError(error)
    }
}

/// **How often to retry opening the request channel while the socket stays
/// `Open` but no channel has come back, in milliseconds.** A CONNECT that
/// fails outright reaches `Msg::ChannelChange(Failed(_))`, but one whose response
/// never arrives -- dropped on the way, or a server that never answers --
/// invokes nothing at all; `Msg::ChannelRetry`'s ticker is what notices
/// either case, since it does not wait for a callback that might not come.
///
/// See `channel_retry_tests` for the state-machine coverage this and
/// `MAX_CHANNEL_ATTEMPTS` are held to.
const CHANNEL_RETRY_MS: i32 = 2_000;

/// **How many attempts one connection gets, the immediate one included,
/// before recovery gives up until the next real reconnect.** Bounded so a
/// channel that never opens goes quiet instead of retrying forever; a fresh
/// `ws::State::Open` -- an actual reconnect, not a retry of this one -- resets
/// the budget in `Msg::ConnectionUpdate`.
const MAX_CHANNEL_ATTEMPTS: u32 = 5;

/// Which part of the model an event touches.
enum Changed {
    Operations,
    Everything,
    Port(Change<PortId>),
    Order,
    Bus(Change<BusId>),
    Dca(Change<api::DcaId>),
    Plugins(Change<api::ChainHost>),
    Graph,
    Sessions,
    Joined,
    Config(Change<ConfigKey>),
    Clock,
    Autostart,
    Persist,
    Server,
    Timings,
    Track(Change<api::TrackId>),
    Transport,
    MidiLearn,
    Peers,
    Projects,
    SharedDevices,
}

impl Changed {
    fn of(event: &api::StateEvent) -> Self {
        match event {
            api::StateEvent::RecordingOperations(_) | api::StateEvent::LibraryFolders => {
                Changed::Operations
            }
            api::StateEvent::Connected
            | api::StateEvent::Started
            | api::StateEvent::SessionStated => Changed::Everything,
            api::StateEvent::PortUpdated(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::RecordingUpdated(_) | api::StateEvent::RecordingRemoved(_) => {
                Changed::Track(Change::All)
            }
            api::StateEvent::ProjectUpdated(_)
            | api::StateEvent::ProjectRemoved(_)
            | api::StateEvent::ProjectFolders
            | api::StateEvent::CurrentProjectUpdated(_) => Changed::Projects,
            api::StateEvent::PortRemoved(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::PortConfigUpdated(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::BusUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusRemoved(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusConfigUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusInputUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusOutputUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::PortOutputUpdated(e) => Changed::Port(Change::One(e.from_port)),
            api::StateEvent::DcaUpdated(e) => Changed::Dca(Change::One(e.dca_id)),
            api::StateEvent::DcaRemoved(e) => Changed::Dca(Change::One(e.dca_id)),
            api::StateEvent::DcaConfigUpdated(e) => Changed::Dca(Change::One(e.dca_id)),
            api::StateEvent::DcaAssigned(e) => Changed::Dca(Change::One(e.dca_id)),
            api::StateEvent::PortsOrdered(..)
            | api::StateEvent::BusesOrdered(..)
            | api::StateEvent::DcasOrdered(..) => Changed::Order,
            api::StateEvent::PluginUpdated(e) => Changed::Plugins(Change::One(e.host)),
            api::StateEvent::PluginRemoved(e) => Changed::Plugins(Change::One(e.host)),
            api::StateEvent::ConfigUpdated(e) => Changed::Config(Change::One(e.key)),
            api::StateEvent::ConfigRemoved(e) => Changed::Config(Change::One(e.key)),
            api::StateEvent::SessionUpdated(..)
            | api::StateEvent::SessionConfigUpdated(..)
            | api::StateEvent::SessionRemoved(..)
            | api::StateEvent::SessionsPresence(..) => Changed::Sessions,
            api::StateEvent::SessionJoined(..) => Changed::Joined,
            api::StateEvent::GraphLinkUpdated(..)
            | api::StateEvent::GraphLinkRemoved(..)
            | api::StateEvent::GraphNodeUpdated(..)
            | api::StateEvent::GraphNodeRemoved(..)
            | api::StateEvent::GraphPortUpdated(..)
            | api::StateEvent::GraphPortRemoved(..)
            | api::StateEvent::ForeignLinksUpdated(..) => Changed::Graph,
            api::StateEvent::MidiLearn(..) => Changed::MidiLearn,
            api::StateEvent::Peers(..) => Changed::Peers,
            api::StateEvent::SharedDevicesUpdated(..) => Changed::SharedDevices,
            api::StateEvent::GraphClockUpdated(..) | api::StateEvent::LatencyUpdated(..) => {
                Changed::Clock
            }
            api::StateEvent::AutostartUpdated(..) => Changed::Autostart,
            api::StateEvent::PersistUpdated(..) => Changed::Persist,
            api::StateEvent::ServerUpdated(..) => Changed::Server,
            api::StateEvent::TimingsUpdated(..)
            | api::StateEvent::TimingsHistory(..)
            | api::StateEvent::TimingsWindows(..)
            | api::StateEvent::DevicesHealthUpdated(..) => Changed::Timings,
            api::StateEvent::TrackUpdated(e) => Changed::Track(Change::One(e.track_id)),
            api::StateEvent::TrackRemoved(e) => Changed::Track(Change::One(e.track_id)),
            api::StateEvent::TrackConfigUpdated(e) => Changed::Track(Change::One(e.track_id)),
            api::StateEvent::SnippetUpdated(e) => Changed::Track(Change::One(e.track_id)),
            api::StateEvent::SnippetRemoved(e) => Changed::Track(Change::One(e.track_id)),
            api::StateEvent::TracksOrdered(..) => Changed::Track(Change::All),
            api::StateEvent::TransportUpdated(..) => Changed::Transport,
        }
    }

    /// Wake whoever is watching the part that moved.
    fn emit(self, global: &Global) {
        match self {
            Changed::Operations => {}
            Changed::Everything => {
                global.port_changed(Change::All);
                global.order_changed();
                global.bus_changed(Change::All);
                global.dca_changed(Change::All);
                global.plugins_changed(Change::All);
                global.graph_changed();
                global.sessions_changed();
                global.config_changed(Change::All);
                global.clock_changed();
                global.autostart_changed();
                global.persist_changed();
                global.server_changed();
                global.timings_changed();
                global.track_changed(Change::All);
                global.transport_changed();
            }
            Changed::Track(change) => global.track_changed(change),
            Changed::Transport => global.transport_changed(),
            Changed::Port(change) => global.port_changed(change),
            Changed::Order => global.order_changed(),
            Changed::Bus(change) => global.bus_changed(change),
            Changed::Dca(change) => global.dca_changed(change),
            Changed::Plugins(change) => global.plugins_changed(change),
            Changed::Graph => global.graph_changed(),
            Changed::Sessions => global.sessions_changed(),
            Changed::Joined => {
                global.sessions_changed();
                global.config_changed(Change::All);
            }
            Changed::Config(change) => global.config_changed(change),
            Changed::Clock => global.clock_changed(),
            Changed::Autostart => global.autostart_changed(),
            Changed::Persist => global.persist_changed(),
            Changed::Server => global.server_changed(),
            Changed::Timings => global.timings_changed(),
            Changed::MidiLearn => global.midi_learn_changed(),
            Changed::Peers => global.peers_changed(),
            Changed::Projects => global.projects_changed(),
            Changed::SharedDevices => global.shared_devices_changed(),
        }
    }
}

pub(crate) struct App {
    service: ws::Service,
    open_channel: ws::Channel,
    /// Ticks `Msg::ChannelRetry` while the current connection has no open
    /// channel yet. `None` once the channel opens or the attempt budget below
    /// is spent, so a permanently failing channel stops on its own.
    channel_retry: Option<Ticker>,
    /// Attempts spent on the current connection, the immediate one on
    /// `ws::State::Open` included. Reset to `0` on every fresh `Open`.
    channel_attempts: u32,
    #[expect(dead_code, reason = "held so the connection state keeps arriving")]
    state_listener: ws::StateListener,
    #[expect(dead_code, reason = "held so the state broadcast keeps arriving")]
    state_update: ws::Listener,
    #[expect(dead_code, reason = "held so the protocol handshake keeps arriving")]
    protocol_update: ws::Listener,
    #[expect(dead_code, reason = "held so the output samples keep arriving")]
    output_samples: ws::Listener,
    #[expect(dead_code, reason = "held so the spectra keep arriving")]
    spectra: ws::Listener,
    #[expect(dead_code, reason = "held so config changes keep arriving")]
    config: Listener<Change<ConfigKey>>,
    #[expect(dead_code, reason = "held so MIDI learn changes keep arriving")]
    midi_learn: Listener<()>,
    midi_lapse: Option<Ticker>,
    open: bool,
    protocol: ProtocolState,
    ever_ready: bool,
    bump_when_ready: bool,
    error: Option<RcError>,
    global: Global,
    samples: GlobalSamples,
    l10n: Phrases,
    errors: ErrorSink,
    portal: PortalHost,
    onclearerror: Callback<()>,
    onsetlang: Callback<Locale>,
    onwebsocketerror: Callback<ws::Error>,
    onjoinsession: Callback<SessionId>,
    onpresswindow: Callback<(WindowKind, Press)>,
    onsetopenwindows: Callback<Rc<BTreeSet<WindowKind>>>,
    onsetmixconfig: Callback<MixConfigs>,
    onsetediting: Callback<(MixViewId, bool)>,
    onsetsurfaceconfig: Callback<SurfaceConfigs>,
    onsetsurfaceediting: Callback<(SurfaceId, bool)>,
    onsettemplates: Callback<StripTemplates>,
    onsetdrag: Callback<Option<Drag>>,
    onsetcarried: Callback<Option<Carried>>,
    onshowtutorial: Callback<()>,
    onclosetutorial: Callback<()>,
    manual: crate::ui::Manual,
    manual_at: Option<AttrValue>,
    open_windows: Rc<BTreeSet<WindowKind>>,
    open_windows_revision: u64,
    carried: Option<Carried>,
    config_target: Option<ConfigTarget>,
    session_target: Option<SessionId>,
    player_target: Option<(crate::ui::PlayerItem, u64)>,
    playlist_add: Option<(crate::ui::PlayerItem, u64)>,
    inspect: Option<(crate::ui::Inspecting, u64)>,
    log_jump: Option<(u64, u64)>,
    history: Option<(api::RecordingId, u64)>,
    settings_device: Option<Rc<str>>,
    retarget: Option<Rc<(WindowKind, WindowKind)>>,
    shown: Option<WindowKind>,
    meters: MeterConfig,
    analyzer: AnalyzerConfig,
    graph: api::GraphConfig,
    solo: api::SoloConfig,
    server: api::ServerConfig,
    tracks: api::TracksConfig,
    tutorial: TutorialConfig,
    theme: ThemeConfig,
    toolbar: ToolbarConfig,
    tutorial_asked: bool,
    mix: Rc<MixConfigs>,
    editing: Rc<BTreeSet<MixViewId>>,
    surfaces: Rc<SurfaceConfigs>,
    surface_editing: Rc<BTreeSet<SurfaceId>>,
    templates: Rc<StripTemplates>,
    drag: Option<Drag>,
    session: SessionId,
}

impl App {
    /// Whether the server has finished stating everything this browser is
    /// looking at. Kept on the model rather than here: a window that polls on
    /// a clock has the same question and no way to reach an application field.
    #[inline]
    fn ready(&self) -> bool {
        self.global.stated()
    }

    /// Ask to look through a session.
    fn join(&mut self, session_id: SessionId) {
        self.global.join_session(session_id);
    }

    /// **What a synced [`api::RecordingUpdatedEvent::problem`] says, in the
    /// Library row's words** -- the row shows [`Global::recording_problems`]
    /// verbatim, while a take rewords a synced problem as its own
    /// (`synced_take_problem_key` in the tracks lane), so there is no take
    /// wording to pick here. A refusal an action meets later that says the
    /// same thing logs nothing: see
    /// [`crate::state::Global::report_recording_refusal`].
    fn synced_recording_problem_text(&self, refusal: api::ActionRefusal) -> AttrValue {
        self.l10n.text(library_rebuild_refusal_key(refusal)).into()
    }

    /// The l10n key the [`api::StateEvent::RecordingOperations`] handler
    /// resolves a rebuild refusal it syncs from another client to, worded
    /// for whichever surface's own direct response would have written first.
    fn rebuild_refusal_key(
        &self,
        recording_id: api::RecordingId,
        refusal: api::ActionRefusal,
    ) -> &'static str {
        if self.global.recording_is_a_take(recording_id) {
            match refusal {
                api::ActionRefusal::Removed => "tracks-take-recording-removed",
                api::ActionRefusal::Recording => "tracks-take-rebuild-refused-recording",
                api::ActionRefusal::Missing => "tracks-take-rebuild-refused-missing",
                api::ActionRefusal::Unreadable => "tracks-take-rebuild-refused-unreadable",
                api::ActionRefusal::Busy => "tracks-take-rebuild-refused-busy",
                api::ActionRefusal::Stale | api::ActionRefusal::Failed => {
                    "tracks-take-rebuild-refused-failed"
                }
            }
        } else {
            library_rebuild_refusal_key(refusal)
        }
    }

    /// Send one channel-open attempt over the socket, which must already be
    /// `Open`. Replacing `open_channel` drops whatever attempt was pending --
    /// a `ws::Channel` stops opening once its last clone is dropped -- so at
    /// most one channel is ever being opened at a time, and an `Opened` that
    /// was already on its way from an earlier attempt is told apart by its id.
    fn request_channel(&mut self, ctx: &Context<Self>) {
        self.channel_attempts += 1;
        self.open_channel = self
            .service
            .handle()
            .channel()
            .on_change(ctx.link().callback(Msg::ChannelChange))
            .open();
    }

    /// Freeze this page's wire traffic while retaining its last rendered desk.
    fn reject_protocol(&mut self) {
        self.protocol = ProtocolState::Mismatch;
        self.open_channel = ws::Channel::default();
        self.channel_retry = None;
        self.global.set_channel(ws::Channel::default());
        self.service.close();
    }

    /// Put an error up as the toolbar's mark, and tell the server so it
    /// becomes a row in the log the mark points back to. Every editor error
    /// reaches the log this way, whichever `Msg` noticed it.
    fn raise_error(&mut self, error: Error) -> bool {
        let error = RcError::from(error);
        self.global.report_error(error.clone());
        self.error = Some(error);
        true
    }

    /// Re-read the application settings this component keeps decoded, reporting
    /// whether any of them moved.
    fn reload_configs(&mut self) -> bool {
        let (meters, analyzer, graph, solo, server, tracks, tutorial) = {
            let configs = self.global.configs().borrow();

            (
                configs
                    .get(&MeterConfig::KEY)
                    .and_then(MeterConfig::decode)
                    .unwrap_or_default(),
                configs
                    .get(&AnalyzerConfig::KEY)
                    .and_then(AnalyzerConfig::decode)
                    .unwrap_or_default(),
                configs
                    .get(&api::GraphConfig::KEY)
                    .and_then(api::GraphConfig::decode)
                    .unwrap_or_default(),
                configs
                    .get(&api::SoloConfig::KEY)
                    .and_then(api::SoloConfig::decode)
                    .unwrap_or_default(),
                configs
                    .get(&api::ServerConfig::KEY)
                    .and_then(api::ServerConfig::decode)
                    .unwrap_or_default(),
                configs
                    .get(&api::TracksConfig::KEY)
                    .and_then(api::TracksConfig::decode)
                    .unwrap_or_default(),
                configs
                    .get(&TutorialConfig::KEY)
                    .and_then(TutorialConfig::decode)
                    .unwrap_or_default(),
            )
        };

        let (theme, toolbar) = {
            let session = self.global.session_configs().borrow();

            (
                session
                    .get(&ThemeConfig::KEY)
                    .and_then(ThemeConfig::decode)
                    .unwrap_or_default(),
                session
                    .get(&ToolbarConfig::KEY)
                    .and_then(ToolbarConfig::decode)
                    .unwrap_or_default(),
            )
        };

        if self.theme != theme {
            crate::theme::apply(theme.theme);
        }

        let mix =
            MixConfigs::from_rows(self.global.session_configs().borrow().iter().filter_map(
                |(key, payload)| Some((api::mix_of(key)?, MixConfigs::decode(payload)?)),
            ));

        let surfaces =
            SurfaceConfigs::from_rows(self.global.session_configs().borrow().iter().filter_map(
                |(key, payload)| Some((api::surface_of(key)?, SurfaceConfigs::decode(payload)?)),
            ));

        let templates =
            StripTemplates::from_rows(self.global.configs().borrow().iter().filter_map(
                |(key, payload)| {
                    Some((
                        api::strip_template_of(key)?,
                        StripTemplates::decode(payload)?,
                    ))
                },
            ));

        let changed = self.meters != meters
            || self.analyzer != analyzer
            || self.graph != graph
            || self.solo != solo
            || self.server != server
            || self.tracks != tracks
            || self.tutorial != tutorial
            || self.theme != theme
            || self.toolbar != toolbar
            || *self.mix != mix
            || *self.surfaces != surfaces
            || *self.templates != templates;

        self.meters = meters;
        self.analyzer = analyzer;
        self.graph = graph;
        self.solo = solo;
        self.server = server;
        self.tracks = tracks;
        self.tutorial = tutorial;
        self.theme = theme;
        self.toolbar = toolbar;
        self.mix = Rc::new(mix);
        self.surfaces = Rc::new(surfaces);
        self.templates = Rc::new(templates);
        changed
    }

    /// Close every effect window of a host's chain, when the host no longer
    /// exists. Reports whether there was anything to close.
    fn close_plugin_window(&mut self, host: api::ChainHost) -> bool {
        let mut open = (*self.open_windows).clone();
        let before = open.len();

        open.retain(|id| !matches!(id, WindowKind::Plugin(owner, _) if *owner == host));

        if open.len() == before {
            return false;
        }

        self.open_windows = Rc::new(open);
        self.open_windows_revision = self.open_windows_revision.wrapping_add(1);
        true
    }

    /// Give every mixer's inputs section back, on every mixer it has been
    /// given over to `feeding`, when what it was aimed at is no longer there.
    /// The mixer itself stays open: only its inputs section changes back.
    fn close_sends(&mut self, ctx: &Context<Self>, feeding: Feeding) -> bool {
        let mut mix = (*self.mix).clone();
        let mut changed = false;

        for id in self.mix.ids() {
            if self.mix.get(id).feeding != Some(feeding) {
                continue;
            }

            mix = mix.with(id, mix.get(id).without_feeding());
            changed = true;
        }

        if !changed {
            return false;
        }

        ctx.link().send_message(Msg::SetMixConfig(mix));
        true
    }

    /// The same, for one effect that has been removed from a chain that is
    /// otherwise still there.
    fn close_plugin(&mut self, host: api::ChainHost, plugin_id: api::PluginId) -> bool {
        let mut open = (*self.open_windows).clone();

        if !open.remove(&WindowKind::Plugin(host, plugin_id)) {
            return false;
        }

        self.open_windows = Rc::new(open);
        self.open_windows_revision = self.open_windows_revision.wrapping_add(1);
        true
    }
}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let service = ws::connect(ws::Connect::location("ws"))
            .format(crate::query::format())
            .on_error(ctx.link().callback(Msg::WebSocketError))
            .build();

        service.open();

        let state_update = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::StateUpdate));

        let protocol_update = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::ProtocolUpdate));

        let output_samples = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::OutputSamples));

        let spectra = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::Spectra));

        let (state_current, state_listener) = service
            .handle()
            .on_state_change(ctx.link().callback(Msg::ConnectionUpdate));

        let link = ctx.link();

        let errors = ErrorSink::new(link.callback(Msg::Error));

        let global = Global::new(errors.clone());

        let config = global.on_config(link.callback(|_| Msg::ConfigChanged));
        let midi_learn = global.on_midi_learn(link.callback(|()| Msg::MidiLearnChanged));

        Self {
            service,
            open_channel: ws::Channel::default(),
            channel_retry: None,
            channel_attempts: 0,
            state_listener,
            state_update,
            protocol_update,
            output_samples,
            spectra,
            config,
            midi_learn,
            midi_lapse: None,
            open: matches!(state_current, ws::State::Open),
            protocol: ProtocolState::Awaiting,
            ever_ready: false,
            bump_when_ready: false,
            error: None,
            global,
            samples: GlobalSamples::new(),
            l10n: crate::l10n::initial(),
            errors,
            portal: PortalHost::body(),
            onclearerror: link.callback(|()| Msg::ClearError),
            onsetlang: link.callback(Msg::SetLang),
            onwebsocketerror: link.callback(Msg::WebSocketError),
            onjoinsession: link.callback(Msg::JoinSession),
            onpresswindow: link.callback(Msg::PressWindow),
            onsetopenwindows: link.callback(Msg::SetOpenWindows),
            onsetmixconfig: link.callback(Msg::SetMixConfig),
            onsetediting: link.callback(|(view, editing)| Msg::SetEditing(view, editing)),
            onsetsurfaceconfig: link.callback(Msg::SetSurfaceConfig),
            onsettemplates: link.callback(Msg::SetTemplates),
            onsetsurfaceediting: link.callback(|(id, editing)| Msg::SetSurfaceEditing(id, editing)),
            onsetdrag: link.callback(Msg::SetDrag),
            onsetcarried: link.callback(Msg::SetCarried),
            onshowtutorial: link.callback(|()| Msg::ShowTutorial(true)),
            onclosetutorial: link.callback(|()| Msg::ShowTutorial(false)),
            manual: crate::ui::Manual {
                open: link.callback(Msg::ShowManual),
            },
            manual_at: None,
            open_windows: Rc::new(BTreeSet::new()),
            open_windows_revision: 0,
            carried: None,
            config_target: None,
            session_target: None,
            player_target: None,
            playlist_add: None,
            inspect: None,
            log_jump: None,
            history: None,
            settings_device: None,
            retarget: None,
            shown: None,
            meters: MeterConfig::default(),
            analyzer: AnalyzerConfig::default(),
            graph: api::GraphConfig::default(),
            solo: api::SoloConfig::default(),
            server: api::ServerConfig::default(),
            tracks: api::TracksConfig::default(),
            tutorial: TutorialConfig::default(),
            theme: ThemeConfig::default(),
            toolbar: ToolbarConfig::default(),
            tutorial_asked: false,
            mix: Rc::new(MixConfigs::default()),
            editing: Rc::new(BTreeSet::new()),
            surfaces: Rc::new(SurfaceConfigs::default()),
            surface_editing: Rc::new(BTreeSet::new()),
            templates: Rc::new(StripTemplates::default()),
            drag: None,
            session: crate::session::load(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => self.raise_error(Error::from(error)),
            Msg::ConnectionUpdate(state) => {
                self.open = matches!(state, ws::State::Open);

                if matches!(state, ws::State::Closed) {
                    self.global.set_desk_stated(false);
                    self.global.set_session_stated(false);
                }

                if self.open && self.protocol != ProtocolState::Mismatch {
                    // A fresh `Open` is a new connection generation: whatever
                    // budget and pending attempt an earlier one spent do not
                    // carry over.
                    self.channel_attempts = 0;
                    self.protocol = ProtocolState::Awaiting;
                } else {
                    self.open_channel = ws::Channel::default();
                    self.channel_retry = None;
                    self.channel_attempts = 0;
                    self.global.set_channel(ws::Channel::default());
                }

                true
            }
            Msg::ProtocolUpdate(Err(_)) => {
                if self.protocol == ProtocolState::Mismatch {
                    return false;
                }
                self.reject_protocol();
                true
            }
            Msg::ProtocolUpdate(Ok(packet)) => {
                if self.protocol == ProtocolState::Mismatch {
                    return false;
                }

                let protocol = match packet.decode_event() {
                    Ok(protocol) => protocol,
                    Err(_) => {
                        self.reject_protocol();
                        return true;
                    }
                };

                if protocol.version != api::PROTOCOL_VERSION {
                    self.reject_protocol();
                    return true;
                }

                self.protocol = ProtocolState::Compatible;
                self.channel_attempts = 0;
                self.request_channel(ctx);
                self.channel_retry =
                    Some(Ticker::every(ctx, CHANNEL_RETRY_MS, || Msg::ChannelRetry));
                true
            }
            Msg::ChannelChange(ws::ChannelEvent::Failed(error))
                if self.protocol == ProtocolState::Compatible =>
            {
                self.raise_error(Error::from(error))
            }
            Msg::ChannelChange(ws::ChannelEvent::Opened(id)) => {
                // An event from an attempt since replaced by a retry is stale.
                if self.protocol != ProtocolState::Compatible || self.open_channel.id() != id {
                    return false;
                }

                self.global.set_channel(self.open_channel.clone());
                self.channel_retry = None;
                self.channel_attempts = 0;
                true
            }
            Msg::ChannelChange(_) => false,
            Msg::ChannelRetry => {
                // The channel opened, or the socket moved on since this tick
                // was scheduled -- either way there is nothing left to retry.
                if !self.open
                    || self.protocol != ProtocolState::Compatible
                    || self.global.channel() != ws::ChannelId::NONE
                {
                    self.channel_retry = None;
                    return false;
                }

                if self.channel_attempts >= MAX_CHANNEL_ATTEMPTS {
                    // Bounded: stop spinning on a channel that never opens.
                    // Only a fresh `ws::State::Open` starts a new budget.
                    self.channel_retry = None;
                    return false;
                }

                self.request_channel(ctx);
                false
            }
            Msg::StateUpdate(Err(error)) => self.raise_error(Error::from(error)),
            Msg::StateUpdate(Ok(packet)) => {
                if self.protocol == ProtocolState::Awaiting {
                    self.reject_protocol();
                    return true;
                }

                if self.protocol == ProtocolState::Mismatch {
                    return false;
                }

                let channel = self.global.channel();

                if channel != ws::ChannelId::NONE && packet.channel() == channel {
                    return false;
                }

                let event = match packet.decode_event() {
                    Ok(event) => event,
                    Err(error) => {
                        return self.raise_error(Error::new(Message::DecodingState, error));
                    }
                };

                let mut redraw = false;

                let changed = Changed::of(&event);

                match event {
                    api::StateEvent::Connected => {
                        self.global.reset_recording_operations();
                        self.global.configs().borrow_mut().clear();
                        self.global.session_configs().borrow_mut().clear();
                        self.global.sessions().borrow_mut().clear();
                        self.global.session_presence().borrow_mut().clear();
                        self.global.ports().borrow_mut().clear();
                        self.global.dcas().borrow_mut().clear();
                        self.global.graph_links().borrow_mut().clear();
                        self.global.graph_nodes().borrow_mut().clear();
                        self.global.graph_ports().borrow_mut().clear();
                        self.global.foreign_links().borrow_mut().clear();
                        self.global.plugins().borrow_mut().clear();
                        self.open_windows = Rc::new(BTreeSet::new());
                        self.global.set_desk_stated(false);
                        self.global.set_session_stated(false);
                        redraw = true;

                        self.join(self.session);
                    }
                    api::StateEvent::Started => {
                        self.global.set_desk_stated(true);
                        redraw = true;

                        if self.ready() {
                            self.ever_ready = true;

                            if self.bump_when_ready {
                                self.samples.bump();
                            }
                        }
                    }
                    api::StateEvent::SessionStated => {
                        self.global.set_session_stated(true);
                        redraw = true;

                        if self.ready() {
                            self.ever_ready = true;

                            if self.bump_when_ready {
                                self.samples.bump();
                            }
                        }
                    }
                    api::StateEvent::PortRemoved(api::PortRemovedEvent { port_id }) => {
                        self.global.ports().borrow_mut().remove(&port_id);

                        for bus in self.global.buses().borrow_mut().values_mut() {
                            bus.inputs.remove(&port_id);
                            bus.outputs.remove(&port_id);
                        }

                        for port in self.global.ports().borrow_mut().values_mut() {
                            port.outputs.remove(&port_id);
                        }

                        for dca in self.global.dcas().borrow_mut().values_mut() {
                            dca.targets.remove(&api::DcaTarget::Port { id: port_id });
                        }

                        for direction in [api::Direction::Input, api::Direction::Output] {
                            for flow in [Flow::Receives, Flow::Sends] {
                                let key = StripKey::Port(direction, port_id);
                                redraw |= self.close_sends(ctx, Feeding::Routes(key, flow));
                            }
                        }

                        let host = api::ChainHost::Port { id: port_id };
                        self.global.plugins().borrow_mut().remove_host(host);
                        redraw |= self.close_plugin_window(host);
                    }
                    api::StateEvent::PortUpdated(api::PortUpdatedEvent {
                        direction,
                        port_id,
                        order,
                        kind,
                        midi_enabled,
                        carries,
                        controllers,
                        gain,
                        trim,
                        output_gain,
                        output_delay,
                        report_latency,
                        auto_output_delay,
                        polarity,
                        balance,
                        mute,
                        solo,
                        analyze,
                        meter,
                        monitor,
                        record,
                    }) => {
                        let mut ports = self.global.ports().borrow_mut();

                        let moved = match ports.entry(port_id) {
                            Entry::Occupied(e) => {
                                let port = e.into_mut();

                                if port.direction == direction
                                    && port.controllers == controllers
                                    && port.order == order
                                    && port.kind == kind
                                    && port.midi_enabled == midi_enabled
                                    && port.carries == carries
                                    && port.analyze == analyze
                                    && port.meter == meter
                                    && port.trim == trim
                                    && port.output_gain == output_gain
                                    && port.output_delay == output_delay
                                    && port.report_latency == report_latency
                                    && port.auto_output_delay == auto_output_delay
                                    && port.polarity == polarity
                                    && port.balance == balance
                                    && port.monitor == monitor
                                    && port.record == record
                                    && port.fader == (Fader { gain, mute, solo })
                                {
                                    return false;
                                }

                                let moved = port.order != order;

                                port.direction = direction;
                                port.controllers = controllers;
                                port.order = order;
                                port.kind = kind;
                                port.midi_enabled = midi_enabled;
                                port.carries = carries;
                                port.analyze = analyze;
                                port.meter = meter;
                                port.trim = trim;
                                port.output_gain = output_gain;
                                port.output_delay = output_delay;
                                port.report_latency = report_latency;
                                port.auto_output_delay = auto_output_delay;
                                port.polarity = polarity;
                                port.balance = balance;
                                port.monitor = monitor;
                                port.record = record;
                                port.fader = Fader { gain, mute, solo };
                                moved
                            }
                            Entry::Vacant(e) => {
                                e.insert(Port {
                                    direction,
                                    id: port_id,
                                    order,
                                    name: String::new(),
                                    channel: api::Channel::default(),
                                    kind,
                                    midi_enabled,
                                    carries,
                                    style: api::Style::default(),
                                    controllers,
                                    analyze,
                                    meter,
                                    trim,
                                    output_gain,
                                    output_delay,
                                    report_latency,
                                    auto_output_delay,
                                    polarity,
                                    balance,
                                    monitor,
                                    connected: true,
                                    disconnectable: false,
                                    record,
                                    fader: Fader { gain, mute, solo },
                                    desktop: false,
                                    device: true,
                                    app_hold: api::AppHold::Suggest,
                                    width: api::STRIP_UNITS,
                                    layout: None,
                                    outputs: HashMap::new(),
                                });

                                false
                            }
                        };

                        if moved {
                            ports.sort();
                        }
                    }
                    api::StateEvent::BusUpdated(api::BusUpdatedEvent {
                        bus_id,
                        order,
                        kind,
                        midi_enabled,
                        carries,
                        gain,
                        balance,
                        mute,
                        solo,
                        meter,
                        analyze,
                        record,
                    }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        let moved = match buses.entry(bus_id) {
                            Entry::Occupied(e) => {
                                let b = e.into_mut();

                                if b.fader == (Fader { gain, mute, solo })
                                    && b.order == order
                                    && b.kind == kind
                                    && b.midi_enabled == midi_enabled
                                    && b.carries == carries
                                    && b.balance == balance
                                    && b.meter == meter
                                    && b.analyze == analyze
                                    && b.record == record
                                {
                                    return false;
                                }

                                let moved = b.order != order;

                                b.kind = kind;
                                b.midi_enabled = midi_enabled;
                                b.carries = carries;
                                b.order = order;
                                b.balance = balance;
                                b.meter = meter;
                                b.analyze = analyze;
                                b.record = record;
                                b.fader = Fader { gain, mute, solo };
                                moved
                            }
                            Entry::Vacant(e) => {
                                e.insert(crate::state::Bus {
                                    id: bus_id,
                                    order,
                                    name: String::new(),
                                    style: api::Style::default(),
                                    kind,
                                    midi_enabled,
                                    carries,
                                    meter,
                                    analyze,
                                    balance,
                                    record,
                                    width: api::STRIP_UNITS,
                                    layout: None,
                                    desktop: false,
                                    fader: Fader { gain, mute, solo },
                                    inputs: HashMap::new(),
                                    outputs: HashMap::new(),
                                });

                                false
                            }
                        };

                        if moved {
                            buses.sort();
                        }
                    }
                    api::StateEvent::PortConfigUpdated(api::PortConfigUpdatedEvent {
                        port_id,
                        key,
                        value,
                    }) => {
                        let mut ports = self.global.ports().borrow_mut();

                        let Some(port) = ports.get_mut(&port_id) else {
                            return false;
                        };

                        if !port.set_config(key, &value) {
                            return false;
                        }
                    }
                    api::StateEvent::BusConfigUpdated(api::BusConfigUpdatedEvent {
                        bus_id,
                        key,
                        value,
                    }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        if !bus.set_config(key, &value) {
                            return false;
                        }
                    }
                    api::StateEvent::BusRemoved(api::BusRemovedEvent { bus_id }) => {
                        _ = self.global.buses().borrow_mut().remove(&bus_id).is_some();
                        for dca in self.global.dcas().borrow_mut().values_mut() {
                            dca.targets.remove(&api::DcaTarget::Bus { id: bus_id });
                        }
                        let host = api::ChainHost::Bus { id: bus_id };
                        self.global.plugins().borrow_mut().remove_host(host);
                        redraw |= self.close_plugin_window(host);
                        for flow in [Flow::Receives, Flow::Sends] {
                            let feeding = Feeding::Routes(StripKey::Bus(bus_id), flow);
                            redraw |= self.close_sends(ctx, feeding);
                        }
                    }
                    api::StateEvent::DcaUpdated(api::DcaUpdatedEvent {
                        dca_id,
                        order,
                        gain,
                        mute,
                        solo,
                    }) => {
                        let mut dcas = self.global.dcas().borrow_mut();

                        let moved = match dcas.entry(dca_id) {
                            Entry::Occupied(e) => {
                                let d = e.into_mut();

                                if d.order == order && d.fader == (Fader { gain, mute, solo }) {
                                    return false;
                                }

                                let moved = d.order != order;

                                d.order = order;
                                d.fader = Fader { gain, mute, solo };
                                moved
                            }
                            Entry::Vacant(e) => {
                                e.insert(crate::state::Dca {
                                    id: dca_id,
                                    order,
                                    name: String::new(),
                                    style: api::Style::default(),
                                    targets: BTreeSet::new(),
                                    desktop: false,
                                    width: api::STRIP_UNITS,
                                    layout: None,
                                    fader: Fader { gain, mute, solo },
                                });

                                false
                            }
                        };

                        if moved {
                            dcas.sort();
                        }
                    }
                    api::StateEvent::DcaConfigUpdated(api::DcaConfigUpdatedEvent {
                        dca_id,
                        key,
                        value,
                    }) => {
                        let mut dcas = self.global.dcas().borrow_mut();

                        let Some(dca) = dcas.get_mut(&dca_id) else {
                            return false;
                        };

                        if !dca.set_config(key, &value) {
                            return false;
                        }
                    }
                    api::StateEvent::DcaRemoved(api::DcaRemovedEvent { dca_id }) => {
                        _ = self.global.dcas().borrow_mut().remove(&dca_id);
                        redraw |= self.close_sends(ctx, Feeding::Dca(dca_id));
                    }
                    api::StateEvent::DcaAssigned(api::DcaAssignedEvent {
                        dca_id,
                        target,
                        assigned,
                    }) => {
                        let mut dcas = self.global.dcas().borrow_mut();

                        let Some(dca) = dcas.get_mut(&dca_id) else {
                            return false;
                        };

                        let changed = if assigned {
                            dca.targets.insert(target)
                        } else {
                            dca.targets.remove(&target)
                        };

                        if !changed {
                            return false;
                        }
                    }
                    api::StateEvent::DcasOrdered(api::DcasOrderedEvent { orders }) => {
                        let mut dcas = self.global.dcas().borrow_mut();

                        for (dca_id, order) in orders {
                            if let Some(d) = dcas.get_mut(&dca_id) {
                                d.order = order;
                            }
                        }

                        dcas.sort();
                    }
                    api::StateEvent::PluginUpdated(api::PluginUpdatedEvent {
                        host,
                        id,
                        kind,
                        name,
                        insertion,
                        order,
                        enabled,
                        width,
                        settings,
                        keys,
                        ports,
                        taps,
                    }) => {
                        if !self.global.plugins().borrow_mut().update(
                            host,
                            crate::state::Plugin {
                                id,
                                kind,
                                name,
                                insertion,
                                order,
                                enabled,
                                width,
                                settings: settings.into_iter().collect(),
                                keys,
                                ports,
                                taps,
                            },
                        ) {
                            return false;
                        }
                    }
                    api::StateEvent::PluginRemoved(api::PluginRemovedEvent { host, id }) => {
                        if !self.global.plugins().borrow_mut().remove(host, id) {
                            return false;
                        }

                        redraw |= self.close_plugin(host, id);
                    }
                    api::StateEvent::ConfigUpdated(api::ConfigUpdatedEvent {
                        key,
                        value,
                        scope,
                    }) => {
                        match scope {
                            api::ConfigScope::Global => {
                                self.global.configs().borrow_mut().insert(key, value);
                            }
                            api::ConfigScope::Session => {
                                self.global
                                    .session_configs()
                                    .borrow_mut()
                                    .insert(key, value);
                            }
                        }

                        redraw |= self.reload_configs();
                    }
                    api::StateEvent::ConfigRemoved(api::ConfigRemovedEvent { key, scope }) => {
                        let removed = match scope {
                            api::ConfigScope::Global => {
                                self.global.configs().borrow_mut().remove(&key).is_some()
                            }
                            api::ConfigScope::Session => self
                                .global
                                .session_configs()
                                .borrow_mut()
                                .remove(&key)
                                .is_some(),
                        };

                        if !removed {
                            return false;
                        }

                        redraw |= self.reload_configs();
                    }
                    api::StateEvent::SessionUpdated(api::SessionUpdatedEvent { session_id }) => {
                        self.global
                            .sessions()
                            .borrow_mut()
                            .entry(session_id)
                            .or_insert_with(|| crate::state::Session::new(session_id));
                    }
                    api::StateEvent::SessionConfigUpdated(api::SessionConfigUpdatedEvent {
                        session_id,
                        key,
                        value,
                    }) => {
                        let mut sessions = self.global.sessions().borrow_mut();

                        let Some(session) = sessions.get_mut(&session_id) else {
                            return false;
                        };

                        if !session.set_config(key, &value) {
                            return false;
                        }
                    }
                    api::StateEvent::SessionRemoved(api::SessionRemovedEvent { session_id }) => {
                        self.global.sessions().borrow_mut().remove(&session_id);
                        self.global
                            .session_presence()
                            .borrow_mut()
                            .remove(&session_id);
                    }
                    api::StateEvent::SessionJoined(api::SessionJoinedEvent { session_id }) => {
                        self.global.set_session_stated(false);

                        if self.session != session_id {
                            self.global.session_configs().borrow_mut().clear();

                            _ = self.reload_configs();

                            self.editing = Rc::new(BTreeSet::new());

                            self.open_windows = Rc::new(BTreeSet::new());
                            self.shown = None;
                            self.config_target = None;
                            self.session_target = None;

                            self.session = session_id;
                            crate::session::store(session_id);
                        }

                        redraw = true;
                    }
                    api::StateEvent::SessionsPresence(api::SessionsPresenceEvent { counts }) => {
                        *self.global.session_presence().borrow_mut() = counts.into_iter().collect();
                    }
                    api::StateEvent::BusInputUpdated(api::BusInputUpdatedEvent {
                        bus_id,
                        from_port,
                        enabled,
                        gain,
                        balance,
                        mute,
                        solo,
                        analyze,
                        meter,
                        insertion,
                        channels,
                    }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        let input = crate::state::BusInput {
                            enabled,
                            fader: Fader { gain, mute, solo },
                            balance,
                            analyze,
                            meter,
                            insertion,
                            channels,
                        };

                        if bus.inputs.get(&from_port) == Some(&input) {
                            return false;
                        }

                        bus.inputs.insert(from_port, input);
                    }
                    api::StateEvent::BusOutputUpdated(api::BusOutputUpdatedEvent {
                        bus_id,
                        to_port,
                        channels,
                    }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        if bus.outputs.get(&to_port).map(|o| o.channels) == Some(channels) {
                            return false;
                        }

                        bus.outputs
                            .insert(to_port, crate::state::BusOutput { channels });
                    }
                    api::StateEvent::PortOutputUpdated(api::PortOutputUpdatedEvent {
                        from_port,
                        to_port,
                        channels,
                        insertion,
                    }) => {
                        let mut ports = self.global.ports().borrow_mut();

                        let Some(port) = ports.get_mut(&from_port) else {
                            return false;
                        };

                        let output = crate::state::PortOutput {
                            channels,
                            insertion,
                        };

                        if port.outputs.get(&to_port) == Some(&output) {
                            return false;
                        }

                        port.outputs.insert(to_port, output);
                    }
                    api::StateEvent::PortsOrdered(api::PortsOrderedEvent { orders }) => {
                        let mut ports = self.global.ports().borrow_mut();

                        for (port_id, order) in orders {
                            if let Some(port) = ports.get_mut(&port_id) {
                                port.order = order;
                            }
                        }

                        ports.sort();
                    }
                    api::StateEvent::BusesOrdered(api::BusesOrderedEvent { orders }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        for (bus_id, order) in orders {
                            if let Some(bus) = buses.get_mut(&bus_id) {
                                bus.order = order;
                            }
                        }

                        buses.sort();
                    }
                    api::StateEvent::TimingsUpdated(api::TimingsEvent {
                        sum,
                        sum_squares,
                        count,
                        min,
                        max,
                        health,
                    }) => {
                        *self.global.timings().borrow_mut() = GlobalTimings {
                            sum,
                            sum_squares,
                            count,
                            min,
                            max,
                            health,
                        };
                    }
                    api::StateEvent::DevicesHealthUpdated(api::DevicesHealthEvent { devices }) => {
                        *self.global.device_health().borrow_mut() = devices;
                    }
                    api::StateEvent::TimingsHistory(api::TimingsHistoryEvent {
                        first,
                        samples,
                    }) => {
                        self.global.set_timings_history(first, samples);
                    }
                    api::StateEvent::TimingsWindows(api::TimingsWindowsEvent {
                        first,
                        samples,
                    }) => {
                        self.global.push_timings(first, samples);
                    }
                    api::StateEvent::GraphClockUpdated(clock) => {
                        *self.global.clock().borrow_mut() = clock;
                    }
                    api::StateEvent::LatencyUpdated(latency) => {
                        *self.global.latency().borrow_mut() = latency;
                    }
                    api::StateEvent::MidiLearn(api::MidiLearnEvent { control }) => {
                        *self.global.midi_learn().borrow_mut() = control;
                    }
                    api::StateEvent::Peers(api::PeersEvent { peers }) => {
                        *self.global.peers().borrow_mut() = peers;
                    }
                    api::StateEvent::SharedDevicesUpdated(api::SharedDevicesEvent { devices }) => {
                        *self.global.shared_devices().borrow_mut() = devices;
                    }
                    api::StateEvent::ServerUpdated(server) => {
                        *self.global.server().borrow_mut() = server;
                    }
                    api::StateEvent::TrackUpdated(api::TrackUpdatedEvent {
                        track_id,
                        order,
                        target,
                        insertion,
                        playback_insertion,
                        audio_layout,
                        channels,
                        feed,
                        fold,
                        capture,
                        armed,
                        gain,
                        muted,
                        soloed,
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let moved = match tracks.entry(track_id) {
                            Entry::Occupied(e) => {
                                let t = e.into_mut();

                                if t.order == order
                                    && t.target == target
                                    && t.insertion == insertion
                                    && t.playback_insertion == playback_insertion
                                    && t.audio_layout == audio_layout
                                    && t.channels == channels
                                    && t.feed == feed
                                    && t.fold == fold
                                    && t.capture == capture
                                    && t.armed == armed
                                    && t.gain == gain
                                    && t.muted == muted
                                    && t.soloed == soloed
                                {
                                    return false;
                                }

                                let moved = t.order != order;

                                t.order = order;
                                t.target = target;
                                t.insertion = insertion;
                                t.playback_insertion = playback_insertion;
                                t.audio_layout = audio_layout;
                                t.channels = channels;
                                t.feed = feed;
                                t.fold = fold;
                                t.capture = capture;
                                t.armed = armed;
                                t.gain = gain;
                                t.muted = muted;
                                t.soloed = soloed;
                                moved
                            }
                            Entry::Vacant(e) => {
                                e.insert(crate::state::Track {
                                    id: track_id,
                                    order,
                                    name: String::new(),
                                    style: api::Style::default(),
                                    height: 0,
                                    target,
                                    insertion,
                                    playback_insertion,
                                    audio_layout,
                                    channels,
                                    feed,
                                    fold,
                                    capture,
                                    armed,
                                    gain,
                                    muted,
                                    soloed,
                                    snippets: BTreeMap::new(),
                                });

                                false
                            }
                        };

                        if moved {
                            tracks.sort();
                        }
                    }
                    api::StateEvent::TrackConfigUpdated(api::TrackConfigUpdatedEvent {
                        track_id,
                        key,
                        value,
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let Some(track) = tracks.get_mut(&track_id) else {
                            return false;
                        };

                        if !track.set_config(key, &value) {
                            return false;
                        }
                    }
                    api::StateEvent::TrackRemoved(api::TrackRemovedEvent { track_id }) => {
                        self.global.tracks().borrow_mut().remove(&track_id);
                    }
                    api::StateEvent::TracksOrdered(api::TracksOrderedEvent { orders }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        for (track_id, order) in orders {
                            if let Some(track) = tracks.get_mut(&track_id) {
                                track.order = order;
                            }
                        }

                        tracks.sort();
                    }
                    api::StateEvent::SnippetUpdated(api::SnippetUpdatedEvent {
                        snippet_id,
                        track_id,
                        at,
                        ord,
                        recording,
                        muted,
                        parts,
                        name,
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let Some(track) = tracks.get_mut(&track_id) else {
                            return false;
                        };

                        let snippet = crate::state::Snippet {
                            id: snippet_id,
                            at,
                            ord,
                            recording,
                            muted,
                            parts,
                            name,
                        };

                        if track.snippets.get(&snippet_id) == Some(&snippet) {
                            return false;
                        }

                        track.snippets.insert(snippet_id, snippet);

                        for track in tracks.values_mut() {
                            if track.id != track_id {
                                track.snippets.remove(&snippet_id);
                            }
                        }
                    }
                    api::StateEvent::SnippetRemoved(api::SnippetRemovedEvent {
                        snippet_id,
                        track_id,
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let Some(track) = tracks.get_mut(&track_id) else {
                            return false;
                        };

                        if track.snippets.remove(&snippet_id).is_none() {
                            return false;
                        }
                    }
                    api::StateEvent::RecordingUpdated(api::RecordingUpdatedEvent {
                        recording_id,
                        file,
                        rate,
                        signal,
                        channels,
                        format,
                        frames,
                        revision,
                        started,
                        name,
                        folder,
                        problem,
                        removed,
                    }) => {
                        let recording = crate::state::Recording {
                            id: recording_id,
                            file,
                            rate,
                            signal,
                            channels,
                            format,
                            frames,
                            revision,
                            started,
                            name,
                            folder,
                            removed,
                        };

                        // The desk already checked this, before anyone tries
                        // to play, rebuild, check, or repair the recording --
                        // report or clear it through the same map those
                        // actions themselves write to, so the take's mark and
                        // its menu read one fact rather than two. Reported
                        // and cleared as a *synced* problem: a rebuild, check,
                        // repair, or play failure sitting in this same map
                        // must survive an unrelated sync of this recording
                        // (a rename, say) reporting none.
                        match problem {
                            Some(refusal) => {
                                self.global.report_synced_recording_problem(
                                    recording_id,
                                    refusal,
                                    self.synced_recording_problem_text(refusal).to_string(),
                                );
                            }
                            None => {
                                self.global.clear_synced_recording_problem(recording_id);
                            }
                        }

                        let mut recordings = self.global.recordings().borrow_mut();

                        if recordings.get(&recording_id) == Some(&recording) {
                            return false;
                        }

                        recordings.insert(recording_id, recording);
                    }
                    api::StateEvent::RecordingRemoved(api::RecordingRemovedEvent {
                        recording_id,
                    }) => {
                        if self
                            .global
                            .recordings()
                            .borrow_mut()
                            .remove(&recording_id)
                            .is_none()
                        {
                            return false;
                        }
                    }
                    api::StateEvent::RecordingOperations(snapshot) => {
                        if snapshot.revision < self.global.recording_operations_revision() {
                            return false;
                        }
                        for op in &snapshot.operations {
                            if op.action != api::RecordingHistoryAction::Rebuilt
                                || self.global.recording_operation(op.recording_id).as_ref()
                                    == Some(op)
                            {
                                continue;
                            }
                            // This same map backs the take's mark and menu,
                            // the tracks lane, and the library row alike, so a
                            // rebuild's direct response and this cross-client
                            // sync of it must speak the same surface's words,
                            // or a retry that hits the identical refusal
                            // writes a second, differently-worded row to the
                            // log instead of only refreshing the mark.
                            let refusal = match op.outcome {
                                Some(api::RecordingHistoryOutcome::Failed) => {
                                    Some(api::ActionRefusal::Failed)
                                }
                                Some(api::RecordingHistoryOutcome::Refused(reason)) => Some(reason),
                                _ => None,
                            };
                            if let Some(refusal) = refusal {
                                self.global.report_recording_refusal(
                                    op.recording_id,
                                    Some(refusal),
                                    self.l10n
                                        .text(self.rebuild_refusal_key(op.recording_id, refusal))
                                        .to_string(),
                                );
                            } else {
                                self.global.clear_recording_problem(op.recording_id);
                            }
                        }
                        self.global.set_recording_operations(snapshot);
                    }
                    api::StateEvent::LibraryFolders => {
                        self.global.library_folders_changed();
                    }
                    api::StateEvent::TransportUpdated(api::TransportEvent {
                        transport,
                        directory,
                        pinned,
                        peaks_directory,
                        peaks_pinned,
                    }) => {
                        let mut current = self.global.transport().borrow_mut();

                        let position = current.transport.position;

                        current.transport = transport;
                        current.transport.position = position;
                        current.directory = directory;
                        current.pinned = pinned;
                        current.peaks_directory = peaks_directory;
                        current.peaks_pinned = peaks_pinned;
                    }
                    api::StateEvent::AutostartUpdated(autostart) => {
                        *self.global.autostart().borrow_mut() = autostart;
                    }
                    // Nothing is kept here: `Changed::Projects` wakes the
                    // library and the tracks editor, and each asks the desk for
                    // what it shows rather than assembling it from events.
                    api::StateEvent::ProjectUpdated(_)
                    | api::StateEvent::ProjectRemoved(_)
                    | api::StateEvent::ProjectFolders
                    | api::StateEvent::CurrentProjectUpdated(_) => {}
                    api::StateEvent::PersistUpdated(api::PersistEvent { problem }) => {
                        *self.global.persist_problem().borrow_mut() = problem;
                    }
                    api::StateEvent::GraphLinkUpdated(api::GraphLinkUpdatedEvent {
                        id,
                        port,
                        target,
                        direction,
                        rule,
                        enabled,
                        failed,
                        links_itself,
                    }) => {
                        self.global.put_graph_link(
                            id,
                            crate::state::GraphLink {
                                port,
                                target,
                                direction,
                                rule,
                                enabled,
                                failed,
                                links_itself,
                                seen: 0,
                            },
                        );
                    }
                    api::StateEvent::GraphLinkRemoved(api::GraphLinkRemovedEvent { id }) => {
                        self.global.graph_links().borrow_mut().remove(&id);
                    }
                    api::StateEvent::GraphNodeUpdated(node) => {
                        self.global.graph_nodes().borrow_mut().insert(node.id, node);
                    }
                    api::StateEvent::GraphNodeRemoved(api::GraphObjectRemovedEvent { id }) => {
                        self.global.graph_nodes().borrow_mut().remove(&id);
                    }
                    api::StateEvent::GraphPortUpdated(port) => {
                        self.global.graph_ports().borrow_mut().insert(port.id, port);
                    }
                    api::StateEvent::GraphPortRemoved(api::GraphObjectRemovedEvent { id }) => {
                        self.global.graph_ports().borrow_mut().remove(&id);
                    }
                    api::StateEvent::ForeignLinksUpdated(api::ForeignLinksEvent { links }) => {
                        *self.global.foreign_links().borrow_mut() = links
                            .into_iter()
                            .map(|fl| ((fl.port, fl.channel, fl.peer), fl.id))
                            .collect();
                    }
                }

                if self.ready() {
                    changed.emit(&self.global);
                }

                redraw
            }
            Msg::Reload => {
                if let Some(window) = web_sys::window() {
                    _ = window.location().reload();
                }
                false
            }
            Msg::OutputSamples(Err(error)) => self.raise_error(Error::from(error)),
            Msg::OutputSamples(Ok(packet)) => {
                if self.protocol != ProtocolState::Compatible {
                    return false;
                }

                let api::SamplesBody {
                    samples,
                    plugins,
                    transport,
                } = match packet.decode_event() {
                    Ok(body) => body,
                    Err(error) => {
                        return self.raise_error(Error::new(Message::DecodingSamples, error));
                    }
                };

                {
                    let mut borrow = self.samples.samples().borrow_mut();
                    borrow.replace(&samples);
                    borrow.replace_plugins(&plugins);
                }

                self.global.transport().borrow_mut().absorb(transport);

                if self.ready() {
                    self.samples.bump();
                    true
                } else {
                    self.bump_when_ready = true;
                    false
                }
            }
            Msg::Spectra(Err(error)) => self.raise_error(Error::from(error)),
            Msg::Spectra(Ok(packet)) => {
                if self.protocol != ProtocolState::Compatible {
                    return false;
                }

                let api::SpectraBody {
                    sample_rate,
                    bands,
                    spectra,
                } = match packet.decode_event() {
                    Ok(body) => body,
                    Err(error) => {
                        return self.raise_error(Error::new(Message::DecodingSamples, error));
                    }
                };

                self.samples
                    .samples()
                    .borrow_mut()
                    .replace_spectra(sample_rate, &bands, &spectra);

                if self.ready() {
                    self.samples.bump();
                    true
                } else {
                    self.bump_when_ready = true;
                    false
                }
            }
            Msg::Error(error) => self.raise_error(error),
            Msg::ClearError => {
                self.error = None;
                true
            }
            Msg::SetLang(lang) => {
                let lang = crate::l10n::lang(lang);

                if self.l10n.lang() == lang {
                    return false;
                }

                self.l10n = self.l10n.with_lang(lang);
                self.l10n.store();
                true
            }
            Msg::SetCarried(carried) => {
                if self.carried == carried {
                    return false;
                }

                self.carried = carried;
                true
            }
            Msg::ShowTutorial(asked) => {
                if self.tutorial_asked == asked {
                    return false;
                }

                self.tutorial_asked = asked;

                if !asked {
                    self.manual_at = None;
                }

                true
            }
            Msg::ShowManual(page) => {
                self.tutorial_asked = true;
                self.manual_at = Some(page);
                true
            }
            Msg::PressWindow((id, press)) => {
                let mut open = (*self.open_windows).clone();

                match &press {
                    Press::Toggle => {
                        if !open.remove(&id) {
                            open.insert(id);
                        }
                    }
                    Press::Show
                    | Press::ShowConfig(_)
                    | Press::ShowSession(_)
                    | Press::ShowDevice(_)
                    | Press::ShowPlayer(_)
                    | Press::AddToPlaylist(_)
                    | Press::Inspect(_)
                    | Press::ShowLog(_)
                    | Press::ShowHistory(_) => {
                        open.insert(id);
                    }
                    Press::Close => {
                        open.remove(&id);
                    }
                    Press::Retarget(to) => {
                        open.remove(&id);
                        open.insert(*to);
                    }
                }

                self.retarget = match &press {
                    Press::Retarget(to) => Some(Rc::new((id, *to))),
                    _ => None,
                };

                self.shown = match &press {
                    Press::Retarget(to) => Some(*to),
                    Press::Close => None,
                    Press::Toggle if !open.contains(&id) => None,
                    _ => Some(id),
                };

                if let Press::ShowConfig(target) = &press {
                    self.config_target = Some(*target);
                }

                if let Press::ShowSession(session_id) = &press {
                    self.session_target = Some(*session_id);
                }

                if let Press::ShowDevice(device) = &press {
                    self.settings_device = Some(device.clone());
                }

                self.open_windows = Rc::new(open);
                self.open_windows_revision = self.open_windows_revision.wrapping_add(1);

                if let Press::ShowPlayer(item) = &press {
                    self.player_target = Some((*item, self.open_windows_revision));
                }

                if let Press::AddToPlaylist(item) = &press {
                    self.playlist_add = Some((*item, self.open_windows_revision));
                }

                if let Press::Inspect(aim) = &press {
                    self.inspect = Some((aim.clone(), self.open_windows_revision));
                }

                if let Press::ShowLog(seq) = &press {
                    self.log_jump = Some((*seq, self.open_windows_revision));
                }

                if let Press::ShowHistory(recording_id) = &press {
                    self.history = Some((*recording_id, self.open_windows_revision));
                }

                true
            }
            Msg::SetOpenWindows(open) => {
                if self.open_windows == open {
                    return false;
                }

                self.open_windows = open;
                true
            }
            Msg::ConfigChanged => self.reload_configs(),
            Msg::MidiLearnChanged => {
                let armed = self.global.midi_learn().borrow().is_some();

                self.midi_lapse = armed.then(|| {
                    Ticker::every(ctx, api::MIDI_LEARN_TIMEOUT_MS as i32, || {
                        Msg::MidiLearnLapsed
                    })
                });

                false
            }
            Msg::MidiLearnLapsed => {
                if let Some(message) = midi_learn_lapse(self.global.midi_learn().borrow().is_some())
                {
                    *self.global.midi_learn().borrow_mut() = None;
                    self.global.midi_learn_changed();
                    self.errors.emit(crate::error::Error::bare(message));
                }

                false
            }
            Msg::SetMixConfig(mix) => {
                if *self.mix == mix {
                    return false;
                }

                for id in mix.ids() {
                    if self.mix.ids().contains(&id) && self.mix.get(id) == mix.get(id) {
                        continue;
                    }

                    if let Some(value) = mix.encode(id) {
                        self.global
                            .set_config(api::mix_key(id), value, MixConfigs::SCOPE);
                    }
                }

                for id in self.mix.ids() {
                    if !mix.ids().contains(&id) {
                        self.global
                            .remove_config(api::mix_key(id), MixConfigs::SCOPE);
                    }
                }

                self.mix = Rc::new(mix);
                true
            }
            Msg::SetEditing(view, editing) => {
                if self.editing.contains(&view) == editing {
                    return false;
                }

                let unlocked = Rc::make_mut(&mut self.editing);

                if editing {
                    unlocked.insert(view);
                } else {
                    unlocked.remove(&view);
                }

                true
            }
            Msg::SetSurfaceConfig(surfaces) => {
                if *self.surfaces == surfaces {
                    return false;
                }

                for id in surfaces.ids() {
                    if self.surfaces.ids().contains(&id)
                        && self.surfaces.get(id) == surfaces.get(id)
                    {
                        continue;
                    }

                    if let Some(value) = surfaces.encode(id) {
                        self.global
                            .set_config(api::surface_key(id), value, SurfaceConfigs::SCOPE);
                    }
                }

                for id in self.surfaces.ids() {
                    if !surfaces.ids().contains(&id) {
                        self.global
                            .remove_config(api::surface_key(id), SurfaceConfigs::SCOPE);
                    }
                }

                self.surfaces = Rc::new(surfaces);
                true
            }
            Msg::SetTemplates(templates) => {
                if *self.templates == templates {
                    return false;
                }

                for id in templates.ids() {
                    if self.templates.ids().contains(&id)
                        && self.templates.get(id) == templates.get(id)
                    {
                        continue;
                    }

                    if let Some(value) = templates.encode(id) {
                        self.global.set_config(
                            api::strip_template_key(id),
                            value,
                            StripTemplates::SCOPE,
                        );
                    }
                }

                for id in self.templates.ids() {
                    if !templates.ids().contains(&id) {
                        self.global
                            .remove_config(api::strip_template_key(id), StripTemplates::SCOPE);
                    }
                }

                self.templates = Rc::new(templates);
                true
            }
            Msg::SetSurfaceEditing(id, editing) => {
                if self.surface_editing.contains(&id) == editing {
                    return false;
                }

                let unlocked = Rc::make_mut(&mut self.surface_editing);

                if editing {
                    unlocked.insert(id);
                } else {
                    unlocked.remove(&id);
                }

                true
            }
            Msg::SetDrag(drag) => {
                if self.drag == drag {
                    return false;
                }

                self.drag = drag;
                true
            }
            Msg::JoinSession(session_id) => {
                if self.session == session_id {
                    return false;
                }

                self.join(session_id);
                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let ready = self.ready();

        let open_windows = OpenWindows::new(
            self.open_windows.clone(),
            self.open_windows_revision,
            self.config_target,
            self.session_target,
            self.inspect.clone(),
            self.settings_device.clone(),
            self.player_target,
            self.playlist_add,
            self.log_jump,
            self.history,
            self.retarget.clone(),
            self.shown,
            self.onpresswindow.clone(),
            self.onsetopenwindows.clone(),
        );

        let mix_view = MixView::new(
            self.mix.clone(),
            self.session,
            self.editing.clone(),
            self.drag,
            self.onsetmixconfig.clone(),
            self.onsetediting.clone(),
            self.onsetdrag.clone(),
        );

        let surface_view = SurfaceView::new(
            self.surfaces.clone(),
            self.surface_editing.clone(),
            self.onsetsurfaceconfig.clone(),
            self.onsetsurfaceediting.clone(),
        );

        let template_view = TemplateView::new(self.templates.clone(), self.onsettemplates.clone());

        let carry = Carry::new(self.carried, self.onsetcarried.clone());

        html! {
            <ContextProvider<Global> context={self.global.clone()}>
                <ContextProvider<GlobalSamples> context={self.samples.clone()}>
                    <ContextProvider<MeterConfig> context={self.meters}>
                    <ContextProvider<AnalyzerConfig> context={self.analyzer}>
                    <ContextProvider<ErrorSink> context={self.errors.clone()}>
                    <ContextProvider<PortalHost> context={self.portal.clone()}>
                    <ContextProvider<MixView> context={mix_view}>
                    <ContextProvider<TemplateView> context={template_view}>
                    <ContextProvider<SurfaceView> context={surface_view}>
                    <ContextProvider<OpenWindows> context={open_windows}>
                    <ContextProvider<Carry> context={carry}>
                    <ContextProvider<Phrases> context={self.l10n.clone()}>
                    <ContextProvider<crate::ui::Manual> context={self.manual.clone()}>
                        <section class="container">
                            <Toolbar
                                key="toolbar"
                                connected={self.open}
                                format={self.service.handle().format()}
                                {ready}
                                error={self.error.clone()}
                                onclearerror={self.onclearerror.clone()}
                                lang={crate::l10n::locale(&self.l10n)}
                                onsetlang={self.onsetlang.clone()}
                                onshowtutorial={self.onshowtutorial.clone()}
                                graph={self.graph}
                                session={self.session}
                                onsetsession={self.onjoinsession.clone()}
                                toolbar={self.toolbar.clone()}
                            />

                            <div key="app-notices" class="app-notices">
                                <PersistNotice />

                                if self.protocol == ProtocolState::Mismatch {
                                    <Banner
                                        class="app-notice"
                                        test="protocol-mismatch"
                                        icon="exclamation-triangle"
                                        text={self.l10n.text("protocol-mismatch")}
                                    >
                                        <button
                                            type="button"
                                            class="btn app-notice-action"
                                            data-test="protocol-reload"
                                            onclick={ctx.link().callback(|_: MouseEvent| Msg::Reload)}
                                        >
                                            <icon name="arrow-path" aria-hidden="true" />
                                            <span>{self.l10n.text("protocol-reload")}</span>
                                        </button>
                                    </Banner>
                                }
                            </div>

                            if ready || self.ever_ready {
                                <WindowManager
                                    key="window-manager"
                                    meters={self.meters}
                                    analyzer={self.analyzer}
                                    graph={self.graph}
                                    solo={self.solo}
                                    server={self.server.clone()}
                                    tracks={self.tracks.clone()}
                                    theme={self.theme}
                                    toolbar={self.toolbar.clone()}
                                    session={self.session}
                                    {ready}
                                    onwebsocketerror={self.onwebsocketerror.clone()}
                                />
                            } else {
                                <div key="workspace-loading" class="workspace-loading">
                                    <icon name="arrow-path" aria-hidden="true" />
                                    <span>{self.l10n.text("loading")}</span>
                                </div>
                            }

                            <ControlMenu key="control-menu" />

                            if ready || self.ever_ready {
                                <Help
                                    key="help"
                                    config={self.tutorial}
                                    asked={self.tutorial_asked}
                                    onclose={self.onclosetutorial.clone()}
                                    start={self.manual_at.clone()}
                                />
                            }
                        </section>
                    </ContextProvider<crate::ui::Manual>>
                    </ContextProvider<Phrases>>
                    </ContextProvider<Carry>>
                    </ContextProvider<OpenWindows>>
                    </ContextProvider<SurfaceView>>
                    </ContextProvider<TemplateView>>
                    </ContextProvider<MixView>>
                    </ContextProvider<PortalHost>>
                    </ContextProvider<ErrorSink>>
                    </ContextProvider<AnalyzerConfig>>
                    </ContextProvider<MeterConfig>>
                </ContextProvider<GlobalSamples>>
            </ContextProvider<Global>>
        }
    }
}

fn midi_learn_lapse(active: bool) -> Option<Message> {
    active.then_some(Message::MidiLearnTimedOut)
}

/// The Library row's words for why a rebuild of one of its recordings was
/// refused, which is also how a synced problem is worded.
fn library_rebuild_refusal_key(refusal: api::ActionRefusal) -> &'static str {
    match refusal {
        api::ActionRefusal::Removed => "library-rebuild-refused-removed",
        api::ActionRefusal::Recording => "library-rebuild-refused-recording",
        api::ActionRefusal::Missing => "library-rebuild-refused-missing",
        api::ActionRefusal::Unreadable => "library-rebuild-refused-unreadable",
        api::ActionRefusal::Busy => "library-rebuild-refused-busy",
        api::ActionRefusal::Stale | api::ActionRefusal::Failed => "library-rebuild-refused-failed",
    }
}

#[cfg(test)]
mod tests {
    use super::midi_learn_lapse;
    use crate::error::Message;

    #[test]
    fn an_active_learn_lapse_is_reported_but_manual_cancel_is_silent() {
        assert_eq!(midi_learn_lapse(true), Some(Message::MidiLearnTimedOut));
        assert_eq!(midi_learn_lapse(false), None);
    }
}

/// A state-machine model of `Msg::ConnectionUpdate`/`Msg::ChannelChange`/
/// `Msg::ChannelRetry`'s bounded channel-open recovery, standing in for
/// `App` and for `Global::when_open`/`Global::set_channel`'s queue the way
/// `components::tracks::waveform`'s `Lane` stands in for `Tracks` --
/// `App` needs a real `wasm_bindgen`/`web_sys` page (a live `ws::Service`, a
/// `Context`, a real `Ticker`) and cannot be driven from a plain `#[test]`,
/// so this reproduces its policy over plain values instead: a socket that
/// stays `Open` throughout, a fixture standing in for the channel transport
/// whose Nth attempt can go silent (lost, no callback ever fires -- the case
/// a bare `Err` cannot represent), fail outright, or open, and a queue
/// standing in for `Global`'s `pending`.
///
/// This is not a browser reproduction of the Firefox incident or of any
/// other observed stall -- see the card (`54133097`) for what was actually
/// checked before writing this: the source at `app.rs:604-631` (pre-fix)
/// sent CONNECT exactly once per `Open` and never retried a failed or lost
/// attempt, which these tests exercise directly against the fixed policy
/// above rather than inheriting numbers from an unrelated model.
#[cfg(test)]
mod channel_retry_tests {
    /// One simulated attempt's outcome. `Lost` is the case a real
    /// `ws::Request` cannot signal on its own -- its callback simply never
    /// fires -- which is exactly why recovery cannot wait for `Err` and has
    /// to retry on a clock instead.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Outcome {
        Lost,
        Failed,
        Opened,
    }

    /// Mirrors `App::channel_attempts`/`channel_retry` (`retrying`, here)
    /// plus `Global`'s `channel`/`pending` (`queue`/`drained`), driven by
    /// explicit calls standing in for `Msg::ConnectionUpdate(Open)`,
    /// `Msg::ChannelRetry` ticks and broadcasts arriving independently of
    /// either.
    #[derive(Default)]
    struct Model {
        open: bool,
        attempts: u32,
        channel_open: bool,
        retrying: bool,
        queue: Vec<&'static str>,
        drained: Vec<&'static str>,
        broadcasts: u32,
    }

    impl Model {
        fn new() -> Self {
            Self::default()
        }

        /// `Msg::ConnectionUpdate(ws::State::Open)`: a new connection
        /// generation, with its own attempt budget, and the immediate first
        /// attempt `App::create`'s wiring sends right away.
        fn connection_open(&mut self, outcomes: &[Outcome]) {
            self.open = true;
            self.attempts = 0;
            self.channel_open = false;
            self.retrying = true;
            self.attempt(outcomes);
        }

        /// `App::request_channel`, resolved synchronously against the
        /// fixture rather than asynchronously over `Msg::ChannelChange` -- the
        /// two ticks apart in these tests, since the model has no real
        /// callback to wait on.
        fn attempt(&mut self, outcomes: &[Outcome]) {
            self.attempts += 1;

            let outcome = outcomes
                .get((self.attempts - 1) as usize)
                .copied()
                .unwrap_or(Outcome::Lost);

            if outcome == Outcome::Opened {
                self.channel_open = true;
                self.retrying = false;
                self.drained.extend(self.queue.drain(..));
            }
        }

        /// One `Msg::ChannelRetry` tick from the retry `Ticker`.
        fn retry_tick(&mut self, outcomes: &[Outcome]) {
            if !self.retrying {
                return;
            }

            if !self.open || self.channel_open {
                self.retrying = false;
                return;
            }

            if self.attempts >= super::MAX_CHANNEL_ATTEMPTS {
                self.retrying = false;
                return;
            }

            self.attempt(outcomes);
        }

        /// A global-state broadcast (`Msg::StateUpdate`), which keeps
        /// arriving and advancing the desk whether or not the channel is
        /// open -- it is not gated on `retry_tick` at all.
        fn broadcast(&mut self) {
            self.broadcasts += 1;
        }

        /// A controls send, a session join or a waveform ask
        /// (`Global::when_open`): goes straight through once the channel is
        /// open, or waits in `queue` until it is.
        fn queue_action(&mut self, action: &'static str) {
            if self.channel_open {
                self.drained.push(action);
            } else {
                self.queue.push(action);
            }
        }
    }

    /// The first attempt is lost -- not merely `Err`, its callback never
    /// fires at all -- while broadcasts keep advancing the desk and actions
    /// keep queuing. A later bounded retry opens the channel and drains
    /// everything that queued, exactly once: a second queued action goes
    /// straight through afterward instead of joining a second drain.
    #[test]
    fn a_lost_first_attempt_is_retried_and_queued_work_resumes_exactly_once() {
        let outcomes = [Outcome::Lost, Outcome::Opened];
        let mut model = Model::new();

        model.connection_open(&outcomes);
        assert_eq!(model.attempts, 1);
        assert!(
            !model.channel_open,
            "the first attempt was lost, not opened"
        );

        model.queue_action("controls");
        model.queue_action("join_session");
        model.queue_action("report_error");

        for _ in 0..20 {
            model.broadcast();
        }
        assert_eq!(
            model.broadcasts, 20,
            "broadcasts must keep arriving while the channel stays closed"
        );
        assert!(
            model.drained.is_empty(),
            "nothing queued may send before the channel opens"
        );

        model.retry_tick(&outcomes);
        assert!(model.channel_open);
        assert_eq!(model.attempts, 2);
        assert_eq!(
            model.drained,
            vec!["controls", "join_session", "report_error"],
            "the queue must drain in order, exactly once, the moment the channel opens"
        );
        assert!(model.queue.is_empty());

        model.queue_action("second_waveform_ask");
        assert_eq!(
            model.drained,
            vec![
                "controls",
                "join_session",
                "report_error",
                "second_waveform_ask"
            ],
            "an action queued after the channel is open must go straight through"
        );

        model.retry_tick(&outcomes);
        assert_eq!(
            model.attempts, 2,
            "the ticker must have stopped retrying once the channel opened"
        );
    }

    /// A channel that never opens -- every attempt lost -- must stop
    /// retrying once the attempt budget is spent, however many ticks keep
    /// arriving after that, rather than spinning forever.
    #[test]
    fn a_permanently_lost_channel_gives_up_without_spinning() {
        // A mix of explicit failures and lost callbacks, neither of which
        // ever opens the channel.
        let outcomes = [
            Outcome::Failed,
            Outcome::Lost,
            Outcome::Failed,
            Outcome::Lost,
            Outcome::Failed,
        ];
        let mut model = Model::new();

        model.connection_open(&outcomes);
        assert_eq!(model.attempts, 1);

        for _ in 0..50 {
            model.retry_tick(&outcomes);
        }

        assert_eq!(
            model.attempts,
            super::MAX_CHANNEL_ATTEMPTS,
            "bounded: never more attempts than the budget, however many ticks arrive"
        );
        assert!(!model.channel_open);
        assert!(
            !model.retrying,
            "give-up must stop the ticker outright, not just skip further attempts"
        );
        assert!(model.drained.is_empty());
        assert_eq!(model.queue.len(), 0);
    }

    /// A permanently failing connection does not poison the next one: a real
    /// reconnect (a fresh `Open`, not a retry of the same connection) starts
    /// a new attempt budget and can still recover, draining whatever queued
    /// across the whole failed connection exactly once.
    #[test]
    fn a_fresh_reconnect_resets_the_attempt_budget() {
        let lost: [Outcome; 0] = [];
        let mut model = Model::new();

        model.connection_open(&lost);
        for _ in 0..10 {
            model.retry_tick(&lost);
        }
        assert_eq!(model.attempts, super::MAX_CHANNEL_ATTEMPTS);
        assert!(!model.retrying);

        model.queue_action("waveform_ask");

        // The socket actually drops and a new one opens -- a new generation.
        model.open = false;
        model.channel_open = false;

        let recovers = [Outcome::Opened];
        model.connection_open(&recovers);

        assert_eq!(
            model.attempts, 1,
            "a fresh Open must start a new budget rather than continuing the spent one"
        );
        assert!(model.channel_open);
        assert_eq!(model.drained, vec!["waveform_ask"]);
    }
}
