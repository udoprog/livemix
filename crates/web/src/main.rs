mod components;
mod e2e;
mod error;
mod gain;
mod help;
mod knob;
mod l10n;
mod param;
mod query;
mod session;
mod state;
mod stored;
mod theme;
mod ui;
mod wheel;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{BusId, ConfigKey, Direction, PortId, SessionId, TutorialConfig};
use musli_web::web03::prelude::*;
use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use yew::prelude::*;

use crate::error::{Error, ErrorSink, Message, RcError};
use crate::l10n::{L10n, Locale, args};
use crate::state::{Change, Entry, GlobalTimings, Listener, use_changes};
use crate::theme::ThemeConfig;
use crate::ui::{
    Carried, Carry, ContextMenu, ErrorBox, GraphFilter, LanguageSelector, OpenWindows, PortalHost,
    Press, RoutingFilter, SessionSelector, Ticker, WindowKind, WindowManager,
};

use self::components::{
    AnalyzerConfig, Band, ClearSolo, ClockStatus, ColorInput, ConfigTarget, Confirm, ControlMenu,
    Drag, FIRST_VIEW, Feeding, Flow, Help, Load, MeterConfig, MixConfigs, MixView, MixViewId,
    StripKey, SurfaceConfigs, SurfaceId, SurfaceView, Swatch, TransportBar,
};

pub(crate) use self::state::{Fader, Global, GlobalSamples, Port};

enum Msg {
    WebSocketError(ws::Error),
    ConnectionUpdate(ws::State),
    StateUpdate(Result<ws::Packet<api::State>, ws::Error>),
    OutputSamples(Result<ws::Packet<api::Samples>, ws::Error>),
    Spectra(Result<ws::Packet<api::Spectra>, ws::Error>),
    /// An error a component could not handle, routed here through [`ErrorSink`].
    Error(Error),
    ClearError,
    SetLang(Locale),
    /// An effect was picked up out of some chain, or put down again. See
    /// [`Carry`] for why this is the root's to hold.
    SetCarried(Option<Carried>),
    /// Read the introduction again, or stop. The press that asks for it is in
    /// the windows menu; the sheet itself is what says it is done.
    ShowTutorial(bool),
    /// A press on something that stands for a window. What it asks for is the
    /// [`Press`]: a button standing for a window toggles it, while a press
    /// naming what to look at only ever opens.
    PressWindow((WindowKind, Press)),
    /// Replace the open windows with the set restored from the layout.
    SetOpenWindows(Rc<BTreeSet<WindowKind>>),
    /// An application-level setting moved, from wherever. Which one is not
    /// worth distinguishing: the three kept decoded here are read back out of
    /// the model together.
    ConfigChanged,
    /// What livemix is waiting to learn moved, from wherever: this browser
    /// armed it, or another one did.
    MidiLearnChanged,
    /// The arming has been up long enough. See [`App::midi_lapse`].
    MidiLearnLapsed,
    /// Change what the mixer is showing, and remember it.
    SetMixConfig(MixConfigs),
    /// Unlock or lock one mixer for rearranging.
    SetEditing(MixViewId, bool),
    /// Change what is on a control surface, and remember it.
    SetSurfaceConfig(SurfaceConfigs),
    /// Unlock or lock one control surface for rearranging.
    SetSurfaceEditing(SurfaceId, bool),
    /// A strip was picked up somewhere on the surface, aimed at a new place, or
    /// let go of. Here for the reason [`Msg::SetCarried`] is: a drop lands on a
    /// strip that knows nothing about the one being dropped onto it.
    SetDrag(Option<Drag>),
    /// Ask to look through another session. What comes back is a
    /// `SessionJoined`, which is what actually moves this client.
    JoinSession(SessionId),
    /// A channel was opened, naming this browser to the server for as long as
    /// this connection lasts.
    ChannelOpen(Result<ws::Channel, ws::Error>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(error: ws::Error) -> Self {
        Msg::WebSocketError(error)
    }
}

/// Which part of the model an event touches.
///
/// Worked out from the event before it is consumed applying it, so that the
/// arms below stay about applying it and there is one place to look when adding
/// an event. What this decides is who gets woken: the alternative was one
/// counter for the whole model, where a timings tick once a second re-rendered
/// every mixer strip on screen.
enum Changed {
    /// Everything, because everything was just dropped or restated.
    Everything,
    Port(Change<PortId>),
    /// Strips reordered, ports or buses: all of them move at once.
    Order,
    Bus(Change<BusId>),
    Dca(Change<api::DcaId>),
    Plugins(Change<api::ChainHost>),
    /// The graph outside livemix: links, the ports they reach, which are live.
    Graph,
    Sessions,
    /// This browser moved into a session. Everything that session is showing
    /// arrives behind it, and everything the last one was showing has just been
    /// dropped, so every session-scoped setting has moved without any one of
    /// them being announced.
    Joined,
    Config(Change<ConfigKey>),
    Clock,
    Autostart,
    Server,
    Timings,
    /// A lane, or one of its takes. Takes ride the lane's topic for the reason a
    /// DCA's assignments ride its own: the lane is the only thing that draws
    /// either.
    Track(Change<api::TrackId>),
    Transport,
    /// What livemix is waiting to learn a MIDI mapping onto.
    MidiLearn,
    /// Where the links to other livemix instances stand.
    Peers,
    /// What the joined machines are sharing.
    SharedDevices,
}

impl Changed {
    fn of(event: &api::StateEvent) -> Self {
        match event {
            // Everything was just dropped, or everything has just been stated.
            // `SessionStated` is here rather than beside `SessionJoined`
            // because it is what makes the surface readable: nothing was woken
            // for any of the rows that arrived under the join, so this is the
            // one announcement all of them get.
            api::StateEvent::Connected
            | api::StateEvent::Started
            | api::StateEvent::SessionStated => Changed::Everything,
            api::StateEvent::PortUpdated(e) => Changed::Port(Change::One(e.port_id)),
            // A recording is drawn only through the takes that play it, so what
            // wakes for one is the lanes. `Change::All` because a recording
            // names no lane: after a cut two takes play one, and a copy may put
            // those two on different lanes.
            api::StateEvent::RecordingUpdated(_) | api::StateEvent::RecordingRemoved(_) => {
                Changed::Track(Change::All)
            }
            api::StateEvent::PortRemoved(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::PortConfigUpdated(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::BusUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusRemoved(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusConfigUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusInputUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusOutputUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            // Held on the source, so that is what changed. The destination
            // draws nothing of its own from a direct out — the matrix reads the
            // route off the source's row.
            api::StateEvent::PortOutputUpdated(e) => Changed::Port(Change::One(e.from_port)),
            api::StateEvent::DcaUpdated(e) => Changed::Dca(Change::One(e.dca_id)),
            api::StateEvent::DcaRemoved(e) => Changed::Dca(Change::One(e.dca_id)),
            api::StateEvent::DcaConfigUpdated(e) => Changed::Dca(Change::One(e.dca_id)),
            // Membership is drawn by the DCA's own strip and by the strip it
            // names; the latter reads it out of the DCA, so one topic covers it.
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
            api::StateEvent::GraphClockUpdated(..) => Changed::Clock,
            api::StateEvent::AutostartUpdated(..) => Changed::Autostart,
            api::StateEvent::ServerUpdated(..) => Changed::Server,
            api::StateEvent::TimingsUpdated(..)
            | api::StateEvent::TimingsHistory(..)
            | api::StateEvent::TimingsWindows(..)
            // The same reading broken down by device, arriving on the same tick
            // and drawn by the same panel, so it wakes the same watchers.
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
            // A join drops everything the last session was showing and states
            // the new one's behind it, so the settings that moved are exactly
            // the ones that are *not* about to be announced: a key the new
            // session never stored has no event of its own, and whoever holds
            // it decoded would go on showing the last session's value.
            Changed::Joined => {
                global.sessions_changed();
                global.config_changed(Change::All);
            }
            Changed::Config(change) => global.config_changed(change),
            Changed::Clock => global.clock_changed(),
            Changed::Autostart => global.autostart_changed(),
            Changed::Server => global.server_changed(),
            Changed::Timings => global.timings_changed(),
            Changed::MidiLearn => global.midi_learn_changed(),
            Changed::Peers => global.peers_changed(),
            Changed::SharedDevices => global.shared_devices_changed(),
        }
    }
}

struct App {
    service: ws::Service,
    /// Retains the in-flight request that opens this connection's channel.
    open_channel: ws::Request,
    #[allow(dead_code)]
    state_listener: ws::StateListener,
    #[allow(dead_code)]
    state_update: ws::Listener,
    #[allow(dead_code)]
    output_samples: ws::Listener,
    #[allow(dead_code)]
    spectra: ws::Listener,
    /// Watches the application settings this component keeps decoded. Held
    /// because dropping a listener is how you stop watching.
    #[allow(dead_code)]
    config: Listener<Change<ConfigKey>>,
    /// Watches what livemix is waiting to learn, so the clock below can be
    /// started and stopped with it.
    #[allow(dead_code)]
    midi_learn: Listener<()>,
    /// The clock that gives an arming up.
    ///
    /// **The server checks its own timeout on the way out of an arming**, which
    /// is right there and no use here: on a desk with no control surface plugged
    /// in nothing ever asks, so a control armed and walked away from would go on
    /// saying it was waiting. The browser is the thing with a clock and a
    /// redraw, so it runs the same one over its own copy; see
    /// [`api::MIDI_LEARN_TIMEOUT_MS`].
    ///
    /// `None` whenever nothing is armed, which is also how it is stopped:
    /// dropping the ticker is what stops the browser calling it.
    midi_lapse: Option<Ticker>,
    open: bool,
    /// Whether the machine's own state has been stated. `Started` closes the
    /// connect.
    started: bool,
    /// Whether the joined session's state has been stated. `SessionStated`
    /// closes the join, which is a separate question because a session cannot be
    /// stated until the client has said which one it is in, so it is answered
    /// one round trip behind the connect, and again every time this browser
    /// moves to another session.
    stated: bool,
    /// Whether the surface has ever been ready.
    ///
    /// The loading indicator is for the *first* sync only. A reconnect and a
    /// session switch reopen the gate above (nothing is woken while the state
    /// is being restated), but the surface stays up and merely stops being live,
    /// because taking it away and putting it back for something that is over in
    /// a round trip loses every window on screen along with it.
    ever_ready: bool,
    bump_when_ready: bool,
    error: Option<RcError>,
    global: Global,
    samples: GlobalSamples,
    /// The active language, shared with every component through context.
    l10n: L10n,
    /// Where components send errors they cannot handle; shared through context.
    errors: ErrorSink,
    /// Where every popover is drawn, decided once here; see `PortalHost`.
    portal: PortalHost,
    /// Every callback this component hands down, made once.
    ///
    /// **A `Callback` compares by pointer identity**, so one built in `view` is
    /// never equal to the one built by the render before it. Props holding one
    /// therefore never compare equal, and a `ContextProvider` whose value holds
    /// one notifies every consumer on every render of this component, which is
    /// every meter frame. Built here, a render that moved nothing moves nothing
    /// downstream: the window manager stopped re-reading the stored layout sixty
    /// times a second, and every strip on the surface stopped redrawing for a
    /// context that had not changed. The same reasoning, and the same fix, as
    /// `ui::window`'s memoised child callbacks.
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
    onsetdrag: Callback<Option<Drag>>,
    onsetcarried: Callback<Option<Carried>>,
    onshowtutorial: Callback<()>,
    onclosetutorial: Callback<()>,
    /// Which of the windows that are opened by a press are open. View state, so
    /// it lives here rather than in the shared model: the mixer and the toolbar
    /// open them and the window manager renders them, and this is what all
    /// of them see.
    open_windows: Rc<BTreeSet<WindowKind>>,
    /// Advances only for user-visible open/close actions. Layout restoration
    /// and reconnect synchronization replace `open_windows` without advancing
    /// it, so the window manager does not write transient state back.
    open_windows_revision: u64,
    /// The effect a drag is carrying. Here, at the root, because a drop lands
    /// on the destination and only the source knows what was picked up; see
    /// [`Carry`]. View state and never persisted: it is a gesture, and it is
    /// over by the time anything would be written.
    carried: Option<Carried>,
    /// The strip the edit window was last pointed at. There is one such window,
    /// so this is one target rather than one per host.
    config_target: Option<ConfigTarget>,
    /// The session the session window was last pointed at, held for the reason
    /// `config_target` is: there is one of that window too.
    session_target: Option<SessionId>,
    /// What the inspector was last asked to show, stamped with the press that
    /// asked so that asking twice is two different values. Never stored: a graph
    /// id is one run of the daemon's, and a rule tried out in that window is a
    /// question somebody asked once.
    inspect: Option<(ui::Inspecting, u64)>,
    /// The device the settings window was last asked to configure, held for the
    /// reason `config_target` is: there is one settings window. Never stored — a
    /// device name is a fact about the machine this browser is talking to, and
    /// the layout it would be stored in is the session's.
    settings_device: Option<Rc<str>>,
    /// What the last press replaced with what, so the window manager can hand
    /// the replacement the box its predecessor was in. Behind a pointer for the
    /// reason `OpenWindows`'s own field is.
    retarget: Option<Rc<(WindowKind, WindowKind)>>,
    /// What the last press asked to see, so the manager can bring it forward
    /// whether or not that press is what opened it.
    shown: Option<WindowKind>,
    /// How every meter behaves, decoded once here rather than in each of the
    /// dozens of meters on screen, and handed down through context.
    meters: MeterConfig,
    /// How far an analyzer reads and what its levels are coloured on, decoded
    /// and handed down for the same reason: every plot on the surface follows
    /// it, and the page that edits it is not where it is kept.
    analyzer: AnalyzerConfig,
    /// What livemix asks of the graph clock. Decoded here for the same reason as
    /// the meters: the settings page that edits it and the toolbar that picks
    /// a size off it are not the place it is kept.
    graph: api::GraphConfig,
    /// How soloing listens. Decoded here for the same reason the graph clock is;
    /// the server reads the same row and acts on it.
    solo: api::SoloConfig,
    /// Where livemix is asked to listen. Decoded here like the two above, and
    /// the only one of them the server cannot act on until it is started again,
    /// which is why the settings page draws it against
    /// `Global::server()`, what is actually in force.
    server: api::ServerConfig,
    /// Where recordings are written, as stored. Decoded here for the reason
    /// every other setting is: a component reading it off the incoming event
    /// would be the one place it took effect everywhere but where it was set.
    tracks: api::TracksConfig,
    /// How much of the introduction has been read. Decoded here like the rest,
    /// and the one of them that decides whether anything is drawn at all rather
    /// than how: see [`components::Help`].
    tutorial: TutorialConfig,
    /// Which desk this browser is reading, which is a session-scoped setting
    /// like the layout; see [`mod@theme`]. Held decoded here beside the others,
    /// and *applied* to the document on the way past — the stylesheet is what
    /// draws it, so nothing takes it as a prop.
    theme: ThemeConfig,
    /// Whether somebody asked to read the introduction *again*, which is the one
    /// way it is shown that has nothing to do with the cutoff. Not stored, and
    /// not derived from anything: it is a press, and it lasts until the sheet is
    /// answered.
    tutorial_asked: bool,
    /// What the mixer is showing. Decoded here because it is a stored setting
    /// like the others, and handed down so the surface and its toolbar are
    /// looking at one value rather than at a copy each.
    mix: Rc<MixConfigs>,
    /// Which mixers are unlocked for rearranging. Deliberately not persisted: a
    /// mode that outlives the session it was needed in is a mode nobody
    /// remembers turning on.
    ///
    /// By mixer, because the pencil is in one mixer's titlebar and what it
    /// guards is that mixer's own arrangement.
    editing: Rc<BTreeSet<MixViewId>>,
    /// What is on each control surface. Stored, decoded and handed down exactly
    /// as `mix` is, because a surface is the same kind of thing a mixer view is:
    /// one person's arrangement of a mixer everyone is sharing.
    surfaces: Rc<SurfaceConfigs>,
    /// Which control surfaces are unlocked for rearranging. Not persisted, for
    /// the reason `editing` is not.
    surface_editing: Rc<BTreeSet<SurfaceId>>,
    /// The strip a drag has picked up, and where it would land. Here for the
    /// reason `carried` is: a drop lands on the destination, and nothing the
    /// destination holds says what was picked up. Never persisted: it is a
    /// gesture, and it is over by the time anything would be written.
    drag: Option<Drag>,
    /// The session this browser is looking through. Remembered locally and
    /// asked for on every connect; the server is what confirms it, so this only
    /// moves when a `SessionJoined` says it has.
    session: SessionId,
}

impl App {
    /// Whether the server has finished stating everything this browser is
    /// looking at.
    ///
    /// **Both halves, because a surface is only whole once it has both.** The
    /// machine's state is stated up front and the session's one round trip
    /// behind it, and everything that arrives between the two is applied to the
    /// model without waking anybody. Answering with the connect alone put the
    /// surface up before its arrangement had been heard of, and every stored
    /// window then arrived as an event of its own: one whole-workspace render
    /// each, which is what the page stuttering its way in was.
    #[inline]
    fn ready(&self) -> bool {
        self.started && self.stated
    }

    /// Ask to look through a session.
    ///
    /// Nothing moves here: the server decides what this client is actually in,
    /// which is what makes a remembered session that no longer exists land on
    /// the default one rather than on nothing at all.
    fn join(&mut self, session_id: SessionId) {
        self.global.join_session(session_id);
    }

    /// Re-read the application settings this component keeps decoded, reporting
    /// whether any of them moved.
    ///
    /// Decoded once here rather than in each of the dozens of meters, in the
    /// mixer, and in the pages that edit them. Read back out of the model rather
    /// than off whatever announced the change, because a change this client made
    /// is never reported back to it: the server stamps every report with the
    /// channel that caused it and a client drops its own. A local write and
    /// somebody else's therefore have to arrive by the same door, or the surface
    /// that made one of them is the only place it never reaches.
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
                // A row that is not there is somebody who has never been told
                // anything, which is exactly what the default says; see
                // `api::TutorialConfig`.
                configs
                    .get(&TutorialConfig::KEY)
                    .and_then(TutorialConfig::decode)
                    .unwrap_or_default(),
            )
        };

        // The desk itself, which is the session's as much as the arrangement is.
        // Applied here rather than by whoever changed it: a change made on
        // another screen arrives as a stored row like any other, and this is the
        // one door every one of them comes through.
        let theme = self
            .global
            .session_configs()
            .borrow()
            .get(&ThemeConfig::KEY)
            .and_then(ThemeConfig::decode)
            .unwrap_or_default();

        if self.theme != theme {
            theme::apply(theme.theme);
        }

        // Which strips are on show is one person's view of a mixer everyone is
        // sharing, so it is the one of the three kept per session. Assembled
        // from a row per mixer rather than decoded from one payload: a mixer
        // this build cannot read costs that mixer and not the rest of them.
        let mix =
            MixConfigs::from_rows(self.global.session_configs().borrow().iter().filter_map(
                |(key, payload)| Some((api::mix_of(key)?, MixConfigs::decode(payload)?)),
            ));

        // A row per surface, scanned through the same door and refused the same
        // way: one surface this build cannot read costs that surface alone.
        let surfaces =
            SurfaceConfigs::from_rows(self.global.session_configs().borrow().iter().filter_map(
                |(key, payload)| Some((api::surface_of(key)?, SurfaceConfigs::decode(payload)?)),
            ));

        let changed = self.meters != meters
            || self.analyzer != analyzer
            || self.graph != graph
            || self.solo != solo
            || self.server != server
            || self.tracks != tracks
            || self.tutorial != tutorial
            || self.theme != theme
            || *self.mix != mix
            || *self.surfaces != surfaces;

        self.meters = meters;
        self.analyzer = analyzer;
        self.graph = graph;
        self.solo = solo;
        self.server = server;
        self.tracks = tracks;
        self.tutorial = tutorial;
        self.theme = theme;
        self.mix = Rc::new(mix);
        self.surfaces = Rc::new(surfaces);
        changed
    }

    /// Close a host's chain window, and every effect window of that chain, when
    /// the host no longer exists. Reports whether there was anything to close.
    ///
    /// The effect windows as well as the rail, because an effect is a window in
    /// its own right now: leaving them up would be a panel of controls for
    /// something that is not in the graph any more, on a strip that is not
    /// either.
    fn close_plugin_window(&mut self, host: api::ChainHost) -> bool {
        let mut open = (*self.open_windows).clone();
        let before = open.len();

        open.remove(&WindowKind::Plugins(host));
        open.retain(|id| !matches!(id, WindowKind::Plugin(owner, _) if *owner == host));

        if open.len() == before {
            return false;
        }

        self.open_windows = Rc::new(open);
        self.open_windows_revision = self.open_windows_revision.wrapping_add(1);
        true
    }

    /// Close the routes mixer, and forget the view it was showing, when what it
    /// is aimed at is no longer there.
    ///
    /// Both halves, because the pair is what a routes mixer *is*: a view saying
    /// which strip it shows and a window named after that view. Left behind,
    /// the view is a stored row that comes back on the next join and reopens a
    /// mixer for a bus that is not there; and because `Mix` sends a section
    /// whose target has gone back to the inputs, what it would come back as is
    /// a second copy of the desk's inputs with nothing saying why.
    ///
    /// There is one such mixer whatever it is aimed at, so this asks what it is
    /// showing rather than asking for the mixer that shows one strip: a panel
    /// re-aimed at something else is not one to close, and closing it would take
    /// the run somebody is reading with it.
    ///
    /// The view goes through `Msg::SetMixConfig` rather than being dropped
    /// here, so it is written and announced exactly like every other change to a
    /// mixer instead of by a second path that would have to agree with that one.
    fn close_sends(&mut self, ctx: &Context<Self>, feeding: Feeding) -> bool {
        let Some(view) = self.mix.sends() else {
            return false;
        };

        if self.mix.get(view).feeding != Some(feeding) {
            return false;
        }

        ctx.link()
            .send_message(Msg::SetMixConfig(self.mix.without(view)));

        let mut open = (*self.open_windows).clone();

        if !open.remove(&WindowKind::Mix(view)) {
            return false;
        }

        self.open_windows = Rc::new(open);
        self.open_windows_revision = self.open_windows_revision.wrapping_add(1);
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
        // **A self-describing format, because a configuration value is dynamic.**
        // A keyed value crosses as `musli::value::Value`, and decoding one asks
        // the decoder what it is looking at — which only a self-describing
        // format can answer. Negotiation happens before either side may write
        // anything, so this is the format the whole connection speaks, the
        // opening burst of state included.
        //
        // Descriptive unless the address asks for JSON, which is the same
        // traffic said in the form the `*_config` tables are written in and is
        // there to be read by eye; see `crate::query`.
        let service = ws::connect(ws::Connect::location("ws"))
            .format(crate::query::format())
            .on_error(ctx.link().callback(Msg::WebSocketError))
            .build();

        service.open();

        let state_update = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::StateUpdate));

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

        // Made before the model, which holds it: a mutation reports its own
        // failure rather than handing the plumbing back to whoever asked.
        let errors = ErrorSink::new(link.callback(Msg::Error));

        let global = Global::new(errors.clone());

        // A change this client made is never reported back to it, so a local
        // write announces itself on this topic instead. Without it the settings
        // decoded here would only ever move on somebody else's edit, and the
        // surface that made the change would be the one place it did not reach.
        let config = global.on_config(link.callback(|_| Msg::ConfigChanged));
        let midi_learn = global.on_midi_learn(link.callback(|()| Msg::MidiLearnChanged));

        Self {
            service,
            open_channel: ws::Request::default(),
            state_listener,
            state_update,
            output_samples,
            spectra,
            config,
            midi_learn,
            midi_lapse: None,
            open: matches!(state_current, ws::State::Open),
            started: false,
            stated: false,
            ever_ready: false,
            bump_when_ready: false,
            error: None,
            global,
            samples: GlobalSamples::new(),
            l10n: L10n::new(l10n::load()),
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
            onsetsurfaceediting: link.callback(|(id, editing)| Msg::SetSurfaceEditing(id, editing)),
            onsetdrag: link.callback(Msg::SetDrag),
            onsetcarried: link.callback(Msg::SetCarried),
            onshowtutorial: link.callback(|()| Msg::ShowTutorial(true)),
            onclosetutorial: link.callback(|()| Msg::ShowTutorial(false)),
            open_windows: Rc::new(BTreeSet::new()),
            open_windows_revision: 0,
            carried: None,
            config_target: None,
            session_target: None,
            inspect: None,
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
            tutorial_asked: false,
            mix: Rc::new(MixConfigs::default()),
            editing: Rc::new(BTreeSet::new()),
            surfaces: Rc::new(SurfaceConfigs::default()),
            surface_editing: Rc::new(BTreeSet::new()),
            drag: None,
            session: session::load(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::ConnectionUpdate(state) => {
                self.open = matches!(state, ws::State::Open);

                if matches!(state, ws::State::Closed) {
                    self.started = false;
                    self.stated = false;
                }

                // A channel belongs to one connection, so it is asked for as
                // soon as there is a connection to ask over and let go of the
                // moment there is not. Requests made before one is open are
                // attributed to nobody, which is the safe direction to fail in:
                // what they change is reported back here like anyone else's
                // change rather than being taken for ours and dropped.
                if self.open {
                    self.open_channel = self
                        .service
                        .handle()
                        .channel()
                        .on_open(ctx.link().callback(Msg::ChannelOpen))
                        .send();
                } else {
                    self.global.set_channel(ws::Channel::default());
                }

                true
            }
            Msg::ChannelOpen(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::ChannelOpen(Ok(channel)) => {
                // Carried in the model rather than kept here, because the model
                // is what every component already holds and requests are about
                // to be made through it.
                self.global.set_channel(channel);
                true
            }
            Msg::StateUpdate(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::StateUpdate(Ok(packet)) => {
                // A change this client asked for is one it already made for
                // itself, and the server stamps what it reports with the channel
                // that caused it. Dropping our own is what stops a report that
                // was in flight before the change from being applied over the
                // top of it: the whole reason the model owns every mutation.
                //
                // Only ever true once a channel is open, so anything sent before
                // that is reported back like anyone else's work and applied.
                let channel = self.global.channel();

                if channel != ws::ChannelId::NONE && packet.channel() == channel {
                    return false;
                }

                let event = match packet.decode_event() {
                    Ok(event) => event,
                    Err(error) => {
                        self.error = Some(RcError::from(Error::new(Message::DecodingState, error)));
                        return true;
                    }
                };

                // Whether this component's *own* state moved, as opposed to the
                // model's. Everything in the model is announced on a topic and
                // redrawn by whoever is watching it, so nothing there is a
                // reason to render here, but the settings decoded in this
                // component, which session this browser is in and which windows
                // are open are handed down as props and context, and nothing
                // else announces them. Left unanswered, they reached the model
                // and never reached the screen: a session switch only took hold
                // when a meter frame happened along and rendered the app for
                // unrelated reasons.
                let mut redraw = false;

                // Decided before the event is consumed below, and emitted after
                // it has been applied, so a component woken by it reads a model
                // that already holds the change.
                let changed = Changed::of(&event);

                match event {
                    api::StateEvent::Connected => {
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
                        // Hosts are re-announced after a reconnect. Do not
                        // leave windows pointing at the previous graph while
                        // that happens. The whole set goes, not just those
                        // windows: the layout is re-announced too, and it is
                        // what puts them all back.
                        self.open_windows = Rc::new(BTreeSet::new());
                        self.started = false;
                        self.stated = false;
                        redraw = true;

                        // Nothing about a session is sent until one is asked
                        // for, so this is what makes the surface appear at all,
                        // on a first connect and on every reconnect alike.
                        self.join(self.session);
                    }
                    // Half of the answer each, and neither is worth anything
                    // without the other; see `App::ready`. Everything that
                    // arrived before the second of them was applied to the model
                    // without waking anybody, because nothing should redraw
                    // against a half-stated model, and both report as every
                    // part having changed, so whichever completes the pair is
                    // what puts the surface up.
                    api::StateEvent::Started => {
                        self.started = true;
                        redraw = true;

                        if self.ready() {
                            self.ever_ready = true;

                            if self.bump_when_ready {
                                self.samples.bump();
                            }
                        }
                    }
                    api::StateEvent::SessionStated => {
                        self.stated = true;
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

                        // The server cascades a removed port out of every bus it
                        // was routed through and sends no event per link, so the
                        // same cascade happens here.
                        for bus in self.global.buses().borrow_mut().values_mut() {
                            bus.inputs.remove(&port_id);
                            bus.outputs.remove(&port_id);
                        }

                        // And out of every direct out naming it, on both sides:
                        // the ones leaving it went with the port itself, and
                        // these are the ones aimed at it.
                        for port in self.global.ports().borrow_mut().values_mut() {
                            port.outputs.remove(&port_id);
                        }

                        // The same cascade, for the same reason: a port that has
                        // gone is under no DCA, and no event says so per DCA.
                        for dca in self.global.dcas().borrow_mut().values_mut() {
                            dca.targets.remove(&api::DcaTarget::Port { id: port_id });
                        }

                        // A mixer given over to this port's routes is a mixer
                        // showing a strip that is not there; see `close_sends`.
                        // Both directions and both sides, because a stored view
                        // outlives the port it names and nothing here knows
                        // which of the four it was.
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
                        signal,
                        gain,
                        trim,
                        polarity,
                        balance,
                        mute,
                        solo,
                        solo_safe,
                        analyze,
                        meter,
                        monitor,
                        record,
                    }) => {
                        let mut ports = self.global.ports().borrow_mut();

                        let moved = match ports.entry(port_id) {
                            Entry::Occupied(e) => {
                                let port = e.into_mut();

                                // Control state is re-stated in bulk on every
                                // knob change anywhere, so most of what arrives
                                // here already matches. Re-rendering the surface
                                // for it would fight whichever control is being
                                // turned.
                                if port.direction == direction
                                    && port.order == order
                                    && port.kind == kind
                                    && port.analyze == analyze
                                    && port.meter == meter
                                    && port.trim == trim
                                    && port.polarity == polarity
                                    && port.balance == balance
                                    && port.monitor == monitor
                                    && port.solo_safe == solo_safe
                                    && port.record == record
                                    && port.fader == (Fader { gain, mute, solo })
                                {
                                    return false;
                                }

                                let moved = port.order != order;

                                port.direction = direction;
                                port.order = order;
                                port.kind = kind;
                                port.analyze = analyze;
                                port.meter = meter;
                                port.trim = trim;
                                port.polarity = polarity;
                                port.balance = balance;
                                port.monitor = monitor;
                                port.solo_safe = solo_safe;
                                port.record = record;
                                port.fader = Fader { gain, mute, solo };
                                moved
                            }
                            Entry::Vacant(e) => {
                                // Name, channel and colours follow as their own
                                // events, so a fresh port starts at its defaults.
                                //
                                // The signal is read here and nowhere else: it
                                // is fixed when the port is made, so the arm
                                // above neither compares nor re-assigns it.
                                e.insert(Port {
                                    direction,
                                    id: port_id,
                                    order,
                                    name: String::new(),
                                    channel: api::Channel::default(),
                                    kind,
                                    signal,
                                    style: api::Style::default(),
                                    analyze,
                                    meter,
                                    trim,
                                    polarity,
                                    balance,
                                    monitor,
                                    solo_safe,
                                    record,
                                    fader: Fader { gain, mute, solo },
                                    // All of these follow as their own events,
                                    // exactly as the name and colours do: a
                                    // direct out is a link of its own, and the
                                    // flags and the MIDI setting are keyed.
                                    desktop: false,
                                    device: false,
                                    midi: api::MidiMeter::Auto,
                                                    outputs: HashMap::new(),
                                });

                                // Inserting sorts, having just put one in.
                                false
                            }
                        };

                        // A port stating a new place has to be put in it. The
                        // collection is read in order and nothing downstream
                        // sorts again, so an order set and left unsorted is a
                        // strip that stays where it was.
                        if moved {
                            ports.sort();
                        }
                    }
                    api::StateEvent::BusUpdated(api::BusUpdatedEvent {
                        bus_id,
                        order,
                        kind,
                        signal,
                        gain,
                        balance,
                        mute,
                        solo,
                        solo_safe,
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
                                    && b.balance == balance
                                    && b.meter == meter
                                    && b.analyze == analyze
                                    && b.solo_safe == solo_safe
                                    && b.record == record
                                {
                                    return false;
                                }

                                let moved = b.order != order;

                                b.kind = kind;
                                b.order = order;
                                b.balance = balance;
                                b.meter = meter;
                                b.analyze = analyze;
                                b.solo_safe = solo_safe;
                                b.record = record;
                                b.fader = Fader { gain, mute, solo };
                                moved
                            }
                            Entry::Vacant(e) => {
                                // Name, colours, `desktop` and the MIDI meter
                                // setting follow as their own events: every one
                                // of them is a keyed setting.
                                e.insert(state::Bus {
                                    id: bus_id,
                                    order,
                                    name: String::new(),
                                    style: api::Style::default(),
                                    kind,
                                    // Read here and nowhere else: fixed when the
                                    // bus was made, so the arm above neither
                                    // compares nor re-assigns it.
                                    signal,
                                    meter,
                                    analyze,
                                    balance,
                                    solo_safe,
                                    record,
                                    desktop: false,
                                    midi: api::MidiMeter::Auto,
                                    fader: Fader { gain, mute, solo },
                                    inputs: HashMap::new(),
                                    outputs: HashMap::new(),
                                });

                                false
                            }
                        };

                        // See `PortUpdated`.
                        if moved {
                            buses.sort();
                        }
                    }
                    // Configuration arrives keyed, so a value added later needs
                    // no new arm, only a `ConfigField` and somewhere to put it.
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
                        // A bus that has gone is under nothing.
                        for dca in self.global.dcas().borrow_mut().values_mut() {
                            dca.targets.remove(&api::DcaTarget::Bus { id: bus_id });
                        }
                        let host = api::ChainHost::Bus { id: bus_id };
                        self.global.plugins().borrow_mut().remove_host(host);
                        redraw |= self.close_plugin_window(host);
                        // Both ways round: a bus that is gone has neither the
                        // sends feeding it nor the outputs it fed, and a mixer
                        // left showing either is a stored row that comes back on
                        // the next join naming a bus that is not there.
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
                        solo_safe,
                    }) => {
                        let mut dcas = self.global.dcas().borrow_mut();

                        let moved = match dcas.entry(dca_id) {
                            Entry::Occupied(e) => {
                                let d = e.into_mut();

                                // Re-stated in bulk on every knob change
                                // anywhere, exactly as a port and a bus are; see
                                // `PortUpdated`.
                                if d.order == order
                                    && d.solo_safe == solo_safe
                                    && d.fader == (Fader { gain, mute, solo })
                                {
                                    return false;
                                }

                                let moved = d.order != order;

                                d.order = order;
                                d.solo_safe = solo_safe;
                                d.fader = Fader { gain, mute, solo };
                                moved
                            }
                            Entry::Vacant(e) => {
                                // Name and colours follow as their own events,
                                // and membership as its own too.
                                e.insert(state::Dca {
                                    id: dca_id,
                                    order,
                                    name: String::new(),
                                    style: api::Style::default(),
                                    targets: BTreeSet::new(),
                                    solo_safe,
                                    desktop: false,
                                    fader: Fader { gain, mute, solo },
                                });

                                false
                            }
                        };

                        // See `PortUpdated`.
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
                        insertion,
                        order,
                        enabled,
                        settings,
                        sidechain,
                        output,
                        in_chain,
                        taps,
                    }) => {
                        // See `PortUpdated`: every chain is repeated in the
                        // bulk re-state, so most of these change nothing.
                        if !self.global.plugins().borrow_mut().update(
                            host,
                            state::Plugin {
                                id,
                                kind,
                                insertion,
                                order,
                                enabled,
                                settings: settings.into_iter().collect(),
                                sidechain,
                                output,
                                in_chain,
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

                        // An effect is a window, so an effect that is gone is a
                        // window showing controls for nothing. Closed by whoever
                        // noticed, exactly as a removed host's chain is.
                        redraw |= self.close_plugin(host, id);
                    }
                    api::StateEvent::ConfigUpdated(api::ConfigUpdatedEvent {
                        key,
                        value,
                        scope,
                    }) => {
                        // Kept apart so that leaving a session can drop
                        // everything it was showing without having to know
                        // which of the settings were its.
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

                        // Read back out of the store rather than off the event,
                        // so a change reported from elsewhere and one made here
                        // land by the same door. See `reload_configs`.
                        //
                        // The answer is kept rather than dropped: the topic
                        // emitted below comes back as `Msg::ConfigChanged` and
                        // re-reads, but by then this call has already applied
                        // the change, so that one finds nothing moved and asks
                        // for no render. Dropping it here was a setting that
                        // reached every decoded copy and none of the screens.
                        redraw |= self.reload_configs();
                    }
                    // Gone rather than changed. Taken out of the same store it
                    // would have been put into, and read back the same way, so a
                    // removal reaches every decoded copy by the door a write
                    // does.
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
                        // Its name and colours follow as their own events, so a
                        // session starts out as nothing but its identifier.
                        self.global
                            .sessions()
                            .borrow_mut()
                            .entry(session_id)
                            .or_insert_with(|| state::Session::new(session_id));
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
                        // Everything this session is showing arrives between
                        // here and the `SessionStated` that closes the join, one
                        // row at a time. Nothing is woken for any of it: a
                        // switch is a whole new arrangement, and drawing it as
                        // it is assembled is the same stutter putting the
                        // surface up early was.
                        self.stated = false;

                        // A join that does not move the session is a
                        // *confirmation*, not a change. One is asked for on
                        // every connect and every reconnect (that is what
                        // makes the surface appear at all), and it lands some
                        // way behind the first render, so throwing the view away
                        // here would throw away whatever has been done to the
                        // surface in between. It was: pressing the mixer's
                        // pencil in that window unpressed itself a moment later,
                        // and the browser tests, which press it the instant the
                        // surface is up, failed in a different subset each run.
                        //
                        // Nothing has to be put back for a session already
                        // joined, either: a reconnect has cleared the settings
                        // above already, and each of them arrives again behind
                        // this and reloads itself (see `ConfigUpdated`).
                        if self.session != session_id {
                            // Everything the new session is showing arrives
                            // right behind this, so what the last one was
                            // showing goes now: a setting the new session never
                            // stored has to read as its default rather than as
                            // what was there.
                            self.global.session_configs().borrow_mut().clear();

                            // Read back against the now-empty set rather than
                            // restated one field at a time: whatever is decoded
                            // from a session-scoped setting goes to its default
                            // by the same door every other change to it arrives
                            // through, and a setting added later is covered
                            // without this arm being remembered.
                            _ = self.reload_configs();

                            // A lock names a view, and a view id only means
                            // anything within the session that numbered it:
                            // kept, it would arm whichever mixer of the new
                            // session happened to take the same number. It is
                            // the one thing about a mixer that is not stored, so
                            // it is the one thing this has to say; the rest went
                            // with the settings above.
                            self.editing = Rc::new(BTreeSet::new());

                            // Which windows are open is the session's too, and
                            // for a sharper reason than the lock: kept, it is
                            // the *previous* session's answer, and the window
                            // manager reads a window missing from it as one that
                            // has just been closed. The arrangement arriving for
                            // the new session then puts a window up and this
                            // immediately closes it again — which is what made a
                            // session forget what it was showing after having
                            // been left once.
                            //
                            // Emptied rather than guessed at: the manager
                            // publishes what it holds the moment it has read the
                            // new session's rows, so this is only ever blank for
                            // the instant between.
                            self.open_windows = Rc::new(BTreeSet::new());
                            self.shown = None;
                            self.config_target = None;
                            self.session_target = None;

                            self.session = session_id;
                            session::store(session_id);
                        }

                        // The session is a prop of the window manager and of the
                        // toolbar, and moving it is the whole of what puts
                        // the surface back: without a render here the manager is
                        // never told it has changed session, so a session that
                        // has never been arranged goes on showing the last one's
                        // windows.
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
                        solo_safe,
                        analyze,
                        meter,
                        insertion,
                        channels,
                    }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        let input = state::BusInput {
                            enabled,
                            fader: Fader { gain, mute, solo },
                            solo_safe,
                            balance,
                            analyze,
                            meter,
                            insertion,
                            channels,
                        };

                        // See `PortUpdated`: the bulk re-state repeats every
                        // route on every knob change.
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

                        bus.outputs.insert(to_port, state::BusOutput { channels });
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

                        let output = state::PortOutput {
                            channels,
                            insertion,
                        };

                        // See `PortUpdated`: the bulk re-state repeats every
                        // direct out on every knob change anywhere.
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
                        // The live reading only. What joins the history is what
                        // the server says it stored, which arrives separately:
                        // this tick and the audio thread's are two one-second
                        // clocks that drift, so appending whatever was last
                        // measured stored some windows twice and missed others.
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
                        // Sent whole and only when it changes, so it is stored
                        // whole rather than merged: what is not in it is a
                        // device that is no longer open.
                        *self.global.device_health().borrow_mut() = devices;
                    }
                    api::StateEvent::TimingsHistory(api::TimingsHistoryEvent {
                        first,
                        samples,
                    }) => {
                        // Sent once, on connect. Everything after it arrives as
                        // windows to append.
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
                        channels,
                        feed,
                        fold,
                        armed,
                        gain,
                        muted,
                        soloed,
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let moved = match tracks.entry(track_id) {
                            Entry::Occupied(e) => {
                                let t = e.into_mut();

                                // The playback fader is restated in bulk on every
                                // knob change anywhere, so most of what arrives
                                // here already matches; redrawing for it would
                                // fight whichever control is being turned. Same
                                // guard, same reason, as `PortUpdated`.
                                if t.order == order
                                    && t.target == target
                                    && t.insertion == insertion
                                    && t.channels == channels
                                    && t.feed == feed
                                    && t.fold == fold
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
                                t.channels = channels;
                                t.feed = feed;
                                t.fold = fold;
                                t.armed = armed;
                                t.gain = gain;
                                t.muted = muted;
                                t.soloed = soloed;
                                moved
                            }
                            Entry::Vacant(e) => {
                                // Name and colours follow as their own events,
                                // and the takes as theirs.
                                e.insert(state::Track {
                                    id: track_id,
                                    order,
                                    // Name, colours and height follow as their
                                    // own config events.
                                    name: String::new(),
                                    style: api::Style::default(),
                                    height: 0,
                                    target,
                                    insertion,
                                    channels,
                                    feed,
                                    fold,
                                    armed,
                                    gain,
                                    muted,
                                    soloed,
                                    snippets: BTreeMap::new(),
                                });

                                false
                            }
                        };

                        // See `PortUpdated`: a lane stating a new place has to
                        // be put in it, or the window draws it where it was.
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
                        // The takes go with it: they are held inside the lane,
                        // so there is nothing left over to tidy.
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
                        recording_id,
                        at,
                        offset,
                        len,
                        ord,
                        recording,
                        muted,
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let Some(track) = tracks.get_mut(&track_id) else {
                            return false;
                        };

                        let snippet = state::Snippet {
                            id: snippet_id,
                            recording_id,
                            at,
                            offset,
                            len,
                            ord,
                            recording,
                            muted,
                        };

                        // A take that is still being written restates its length
                        // several times a second. Redrawing the whole window for
                        // one that has not actually moved is the same waste the
                        // fader guard above avoids.
                        if track.snippets.get(&snippet_id) == Some(&snippet) {
                            return false;
                        }

                        track.snippets.insert(snippet_id, snippet);

                        // **A take is in one lane, so arriving in this one is
                        // leaving every other.** A move across lanes is one
                        // event carrying where it ended up; without this the
                        // take is inserted here and left behind there, and the
                        // browser that did not make the move draws it twice —
                        // in both lanes, playing in both, until a reload.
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
                        channels,
                        format,
                        frames,
                    }) => {
                        let recording = state::Recording {
                            id: recording_id,
                            file,
                            rate,
                            channels,
                            format,
                            frames,
                        };

                        // A recording being written restates its length four
                        // times a second, so a restatement that changed nothing
                        // must not redraw — the same guard the take beside it
                        // has, and for the same reason.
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
                    api::StateEvent::TransportUpdated(api::TransportEvent {
                        transport,
                        directory,
                    }) => {
                        let mut current = self.global.transport().borrow_mut();

                        // The position is *not* taken from here. It arrives with
                        // the meters sixty times a second, and this event is
                        // rare; letting a stale one write it back would jump the
                        // playhead backwards every time the transport was
                        // reported.
                        let position = current.transport.position;

                        current.transport = transport;
                        current.transport.position = position;
                        current.directory = directory;
                    }
                    api::StateEvent::AutostartUpdated(autostart) => {
                        *self.global.autostart().borrow_mut() = autostart;
                    }
                    api::StateEvent::GraphLinkUpdated(api::GraphLinkUpdatedEvent {
                        id,
                        port,
                        channel,
                        direction: _,
                        rule,
                        enabled,
                    }) => {
                        self.global.graph_links().borrow_mut().insert(
                            id,
                            state::GraphLink {
                                port,
                                channel,
                                rule,
                                enabled,
                            },
                        );
                    }
                    api::StateEvent::GraphLinkRemoved(api::GraphLinkRemovedEvent { id }) => {
                        self.global.graph_links().borrow_mut().remove(&id);
                    }
                    // The graph is the server's observation of PipeWire, so it
                    // is stored exactly as it arrives. A node always precedes
                    // its ports and outlives them, which is what lets anything
                    // drawing a port look its node up unconditionally.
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
                        // Keyed as a cell is keyed, since that is the only
                        // question asked of them: the set arrives whole, so it
                        // is rebuilt rather than merged.
                        *self.global.foreign_links().borrow_mut() = links
                            .into_iter()
                            .map(|fl| ((fl.port, fl.channel, fl.peer), fl.id))
                            .collect();
                    }
                }

                // The model has been changed above; this is what wakes whoever
                // reads the part of it that moved. Nothing is woken before the
                // server has finished stating everything.

                if self.ready() {
                    changed.emit(&self.global);
                }

                // Rendering the model is a listener's business; this component's
                // own state is nobody else's, so it says here when it moved.
                redraw
            }
            Msg::OutputSamples(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::OutputSamples(Ok(packet)) => {
                let api::SamplesBody {
                    samples,
                    plugins,
                    transport,
                } = match packet.decode_event() {
                    Ok(body) => body,
                    Err(error) => {
                        self.error =
                            Some(RcError::from(Error::new(Message::DecodingSamples, error)));
                        return true;
                    }
                };

                {
                    let mut borrow = self.samples.samples().borrow_mut();
                    borrow.replace(&samples);
                    borrow.replace_plugins(&plugins);
                }

                // The playhead rides the meter frame, so it is written straight
                // into the model without waking the transport topic: whatever
                // draws it is already being re-rendered at frame rate by the
                // meters beside it, and a topic firing sixty times a second
                // would be every listener redrawing for a number it is reading
                // anyway.
                //
                // Absorbed rather than assigned, because this is the one channel
                // that carries no attribution and so cannot be dropped by the
                // browser that caused it; see `GlobalTransport::seeking`.
                self.global.transport().borrow_mut().absorb(transport);

                if self.ready() {
                    self.samples.bump();
                    true
                } else {
                    self.bump_when_ready = true;
                    false
                }
            }
            Msg::Spectra(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::Spectra(Ok(packet)) => {
                let api::SpectraBody {
                    sample_rate,
                    bands,
                    spectra,
                } = match packet.decode_event() {
                    Ok(body) => body,
                    Err(error) => {
                        self.error =
                            Some(RcError::from(Error::new(Message::DecodingSamples, error)));
                        return true;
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
            Msg::Error(error) => {
                self.error = Some(RcError::from(error));
                true
            }
            Msg::ClearError => {
                self.error = None;
                true
            }
            Msg::SetLang(lang) => {
                if self.l10n.lang() == lang {
                    return false;
                }

                self.l10n = self.l10n.with_lang(lang);
                l10n::store(lang);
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
                    // A press that names what to look at has asked to see it, so
                    // it opens the window rather than toggling one shut.
                    Press::Show
                    | Press::ShowConfig(_)
                    | Press::ShowSession(_)
                    | Press::ShowDevice(_)
                    | Press::Inspect(_) => {
                        open.insert(id);
                    }
                    Press::Close => {
                        open.remove(&id);
                    }
                    // One window becomes another, in the box the first was in.
                    // The pair is remembered below so the manager can move it.
                    Press::Retarget(to) => {
                        open.remove(&id);
                        open.insert(*to);
                    }
                }

                self.retarget = match &press {
                    Press::Retarget(to) => Some(Rc::new((id, *to))),
                    _ => None,
                };

                // What this press asked to see, which is what gets brought
                // forward. A press that has just put a window away asked for the
                // opposite, so it names nothing.
                self.shown = match &press {
                    Press::Retarget(to) => Some(*to),
                    Press::Close => None,
                    Press::Toggle if !open.contains(&id) => None,
                    _ => Some(id),
                };

                // Not cleared by the next press elsewhere. There is one edit
                // window and it stays aimed where it was put; the window manager
                // writes the same target into the layout, and clearing this on
                // every other press would have the two disagree for as long as
                // the window stayed up.
                if let Press::ShowConfig(target) = &press {
                    self.config_target = Some(*target);
                }

                // The same, for the same reason: one session window, aimed
                // where it was last put.
                if let Press::ShowSession(session_id) = &press {
                    self.session_target = Some(*session_id);
                }

                // And one settings window, aimed at the device somebody pressed
                // through to from its readings.
                if let Press::ShowDevice(device) = &press {
                    self.settings_device = Some(device.clone());
                }

                self.open_windows = Rc::new(open);
                self.open_windows_revision = self.open_windows_revision.wrapping_add(1);

                // Stamped with the revision the press bumped, so that pressing
                // the same object twice is two different answers and the second
                // press takes you there again.
                if let Press::Inspect(aim) = &press {
                    self.inspect = Some((aim.clone(), self.open_windows_revision));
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
            // Started and stopped by what it is timing, so an arming re-aimed at
            // another control gets the whole timeout rather than the tail of the
            // last one's — which is what somebody re-aiming it is asking for.
            //
            // Nothing is redrawn here: whoever draws the control is watching the
            // same topic that woke this.
            Msg::MidiLearnChanged => {
                let armed = self.global.midi_learn().borrow().is_some();

                self.midi_lapse = armed.then(|| {
                    Ticker::every(ctx, api::MIDI_LEARN_TIMEOUT_MS as i32, || {
                        Msg::MidiLearnLapsed
                    })
                });

                false
            }
            // The clock is dropped by the write below, which clears the arming
            // and comes back through `MidiLearnChanged` — so this fires once
            // however long it is left.
            Msg::MidiLearnLapsed => {
                if self.global.midi_learn().borrow().is_some() {
                    *self.global.midi_learn().borrow_mut() = None;
                    self.global.midi_learn_changed();
                }

                false
            }
            Msg::SetMixConfig(mix) => {
                if *self.mix == mix {
                    return false;
                }

                // Only the mixers that actually moved. Kept where the rest of
                // the application's settings are, so the surface comes back the
                // way it was left rather than the way it ships; against the
                // session rather than the machine, since what is on show is one
                // person's view of a mixer everyone is sharing.
                //
                // A row each, so hiding a strip in one mixer writes that mixer.
                // Written together, every such press restated every tab the
                // session had and handed all of them to every other screen.
                for id in mix.ids() {
                    if self.mix.ids().contains(&id) && self.mix.get(id) == mix.get(id) {
                        continue;
                    }

                    if let Some(value) = mix.encode(id) {
                        self.global
                            .set_config(api::mix_key(id), value, MixConfigs::SCOPE);
                    }
                }

                // A mixer that is gone is a row that is gone. Left behind, it is
                // read back on the next join and the tab comes back.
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

                // Only the surfaces that actually moved, a row each, exactly as
                // the mixers above: moving one cell writes that surface and
                // hands that surface to the other screens.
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

                // A surface that is gone is a row that is gone; left behind, it
                // is read back on the next join and the window comes back.
                for id in self.surfaces.ids() {
                    if !surfaces.ids().contains(&id) {
                        self.global
                            .remove_config(api::surface_key(id), SurfaceConfigs::SCOPE);
                    }
                }

                self.surfaces = Rc::new(surfaces);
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

                // Remembered here rather than when the server answers, so a
                // reload lands where you asked to be even if the answer has not
                // arrived yet. What is actually shown still waits for it.
                session::store(session_id);
                self.join(session_id);
                false
            }
        }
    }

    // Nothing here reaches for the link: every callback this hands down was made
    // once, in `create`. See the fields it is kept in for why that matters.
    fn view(&self, _: &Context<Self>) -> Html {
        let ready = self.ready();

        let open_windows = OpenWindows::new(
            self.open_windows.clone(),
            self.open_windows_revision,
            self.config_target,
            self.session_target,
            self.inspect.clone(),
            self.settings_device.clone(),
            self.retarget.clone(),
            self.shown,
            self.onpresswindow.clone(),
            self.onsetopenwindows.clone(),
        );

        let mix_view = MixView::new(
            self.mix.clone(),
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

        let carry = Carry::new(self.carried, self.onsetcarried.clone());

        html! {
            <ContextProvider<Global> context={self.global.clone()}>
                <ContextProvider<GlobalSamples> context={self.samples.clone()}>
                    <ContextProvider<MeterConfig> context={self.meters}>
                    // Beside the meters, and read by the analyzer alone: what
                    // it answers is how a *plot* is read, where the meters
                    // answer how a ladder is.
                    <ContextProvider<AnalyzerConfig> context={self.analyzer}>
                    <ContextProvider<ErrorSink> context={self.errors.clone()}>
                    <ContextProvider<PortalHost> context={self.portal.clone()}>
                    // `MixView` is outside `OpenWindows`, and that nesting is
                    // load-bearing rather than tidy. A provider notifies its
                    // consumers as it is handed a new value, in tree order, so
                    // the window manager hears from the outer one first, and
                    // the one thing it does that cannot be done again is place
                    // a window the first time it opens. A sends mixer is a
                    // window whose dock is a fact about the *view* it shows
                    // (`WindowManager::dock_for`), so being told the window
                    // opened before being told the view exists is being asked
                    // where to put a mixer it cannot yet tell from any other.
                    // The press writes the view and opens the window in that
                    // order; this is what makes the manager hear them in it.
                    <ContextProvider<MixView> context={mix_view}>
                    // Outside `OpenWindows` for the reason `MixView` is: adding
                    // a control to a new surface writes the surface and then
                    // opens the window showing it, and the manager places a
                    // window exactly once.
                    <ContextProvider<SurfaceView> context={surface_view}>
                    <ContextProvider<OpenWindows> context={open_windows}>
                    <ContextProvider<Carry> context={carry}>
                    <ContextProvider<L10n> context={self.l10n.clone()}>
                        // No router and no page: everything livemix shows is
                        // a window, and the window manager is the whole of the
                        // surface below the toolbar.
                        <section class="container">
                            <Toolbar
                                connected={self.open}
                                format={self.service.handle().format()}
                                {ready}
                                error={self.error.clone()}
                                onclearerror={self.onclearerror.clone()}
                                lang={self.l10n.lang()}
                                onsetlang={self.onsetlang.clone()}
                                onshowtutorial={self.onshowtutorial.clone()}
                                graph={self.graph}
                                session={self.session}
                                onsetsession={self.onjoinsession.clone()}
                            />

                            // Nothing is drawn until the server has finished
                            // stating both the machine and the session, the
                            // first time. What arrives in between is applied
                            // without waking anybody (see the `ready` gate in
                            // `update`), so a surface put up before that is one
                            // being assembled a window at a time in front of
                            // whoever is watching: every row of a stored
                            // arrangement rendering the whole workspace on its
                            // way past. Afterwards the surface stays up through
                            // a reconnect and a session change alike, and is
                            // told it is not live rather than taken away; see
                            // `ever_ready`.
                            if ready || self.ever_ready {
                                <WindowManager
                                    meters={self.meters}
                                    analyzer={self.analyzer}
                                    graph={self.graph}
                                    solo={self.solo}
                                    server={self.server.clone()}
                                    tracks={self.tracks.clone()}
                                    theme={self.theme}
                                    session={self.session}
                                    {ready}
                                    onwebsocketerror={self.onwebsocketerror.clone()}
                                />
                            } else {
                                <div class="workspace-loading">
                                    <span class="icon arrow-path" aria-hidden="true" />
                                    <span>{self.l10n.text("loading")}</span>
                                </div>
                            }
                            // Draws nothing until a control is right-clicked.
                            // Inside every provider it reads, and outside the
                            // ready check, because a right-click is answered
                            // wherever a control is drawn.
                            <ControlMenu />

                            // And nothing until the server has said what has
                            // been read, which is why this is *inside* the
                            // ready check's siblings but behind its own state:
                            // an introduction put up before the settings
                            // arrived would be one shown for a frame to
                            // somebody who had dismissed it a year ago.
                            if ready || self.ever_ready {
                                <Help
                                    config={self.tutorial}
                                    asked={self.tutorial_asked}
                                    onclose={self.onclosetutorial.clone()}
                                />
                            }
                        </section>
                    </ContextProvider<L10n>>
                    </ContextProvider<Carry>>
                    </ContextProvider<OpenWindows>>
                    </ContextProvider<SurfaceView>>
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

#[derive(Properties, PartialEq)]
struct ToolbarProps {
    connected: bool,
    /// Which format the websocket settled on, which is only ever said out loud
    /// when it is not the one livemix speaks by default; see `crate::query`.
    format: musli_web::api::Format,
    ready: bool,
    /// The last error, if one is outstanding. Shown as a warning indicator; the
    /// detail is a click away.
    error: Option<RcError>,
    onclearerror: Callback<()>,
    lang: Locale,
    onsetlang: Callback<Locale>,
    /// What livemix wants of the graph clock, which is the size the buffer
    /// menu marks as chosen.
    graph: api::GraphConfig,
    /// The session this browser is looking through. Alongside the language
    /// picker, because both are choices about this browser rather than about
    /// the mixer everyone is sharing.
    session: SessionId,
    onsetsession: Callback<SessionId>,
    /// Read livemix's introduction again. The one row in the windows menu that
    /// does not stand for a window: the sheet is drawn over the workspace rather
    /// than docked in it, so there is no panel to open — see
    /// [`components::Help`].
    onshowtutorial: Callback<()>,
}

/// Which face of the windows menu is showing.
///
/// Not part of anything's identity and stored nowhere: it is where a hand is in
/// a menu that is open, and a menu that came back on the page it was left on
/// would open somewhere different depending on what was done last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    /// Every window livemix can put up, which is what the menu opens on.
    Root,
    /// Every mixer there is, open or not: one to show, one to unmake, or another
    /// to make.
    Mixers,
    /// The same, for control surfaces.
    Surfaces,
    /// Every *other* session, as somewhere to put one of them.
    ///
    /// A third face rather than a menu opened over the second, for the reason
    /// the second is a face: one menu is one backdrop, one Escape and one arrow
    /// walk. It carries what is being sent, since that is the whole of what
    /// tells this pane from the run it was reached through.
    SendTo(Made),
}

/// One thing somebody *made*: a mixer, a control surface.
///
/// What the menu's two runs are runs of, and what a row in either of them is
/// about. The two are the same four gestures over two kinds of thing — show it,
/// recolour it, hand it to another session, unmake it — so what differs between
/// them is a picture and a handful of message keys, which is what [`Words`]
/// below carries. Each pane keeping its own set was how the two could come to
/// word one question differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    Mix(MixViewId),
    Surface(SurfaceId),
}

impl Made {
    /// The row this stands for, as the server names it: what crosses when it is
    /// sent to another session.
    fn item(self) -> api::SessionItem {
        match self {
            Self::Mix(id) => api::SessionItem::Mix { id },
            Self::Surface(id) => api::SessionItem::Surface { id },
        }
    }

    /// The run it is listed in, which is where a pane about one goes back to.
    fn pane(self) -> Pane {
        match self {
            Self::Mix(_) => Pane::Mixers,
            Self::Surface(_) => Pane::Surfaces,
        }
    }

    /// The window it is drawn in, which is where its picture comes from: what
    /// you press and what appears wear the same one.
    fn icon(self) -> &'static str {
        match self {
            Self::Mix(id) => WindowKind::Mix(id).icon(),
            Self::Surface(id) => WindowKind::Surface(id).icon(),
        }
    }

    /// Everything the two runs say differently, in one place.
    fn words(self) -> Words {
        match self {
            Self::Mix(_) => Words {
                open_hint: "mixers-open-hint",
                open_test: "mixers-open",
                color_title: "mix-color",
                send_hint: "mixers-send-hint",
                send_test: "mixers-send",
                send_title: "mixers-send-title",
                back_hint: "toolbar-mixers-back",
                forget_hint: "mixers-forget-hint",
                forget_test: "mixers-forget",
                forget_prompt: "mixers-forget-prompt",
                forget_cascade: "mixers-forget-cascade",
                forget_confirm: "mixers-forget-confirm",
            },
            Self::Surface(_) => Words {
                open_hint: "surfaces-open-hint",
                open_test: "surfaces-open",
                color_title: "surface-color",
                send_hint: "surfaces-send-hint",
                send_test: "surfaces-send",
                send_title: "surfaces-send-title",
                back_hint: "toolbar-surfaces-back",
                forget_hint: "surfaces-forget-hint",
                forget_test: "surfaces-forget",
                forget_prompt: "surfaces-forget-prompt",
                forget_cascade: "surfaces-forget-cascade",
                forget_confirm: "surfaces-forget-confirm",
            },
        }
    }
}

/// The message keys one kind of made thing answers to.
///
/// A table rather than a method apiece: what matters about these is that the two
/// vocabularies are the *same* vocabulary said about two things, and a struct
/// literal per kind is the one place that can be read across. A key missing from
/// one of them is a field the compiler asks for.
struct Words {
    /// The row that shows it, and what a browser test presses it by.
    open_hint: &'static str,
    open_test: &'static str,
    /// The swatch beside the name.
    color_title: &'static str,
    /// The press that leads into the run of sessions, and the heading that run
    /// is drawn under.
    send_hint: &'static str,
    send_test: &'static str,
    send_title: &'static str,
    /// The way back out of that run, which is the run this was reached
    /// through rather than the menu's first face.
    back_hint: &'static str,
    /// The bin, and the question it asks before anything happens; see
    /// [`components::Confirm`].
    forget_hint: &'static str,
    forget_test: &'static str,
    forget_prompt: &'static str,
    forget_cascade: &'static str,
    forget_confirm: &'static str,
}

#[function_component]
fn Toolbar(props: &ToolbarProps) -> Html {
    let l10n = use_context::<L10n>().expect("Expected l10n in context");
    let global = use_context::<Global>().expect("Expected global in context");

    // The toolbar reads the DSP load and the clock it is judged against.
    // Autostart is no longer shown here, and the session picker beside it
    // watches the sessions itself.
    use_changes(|on| global.on_timings(on));
    use_changes(|on| global.on_clock(on));

    // Whether the error detail popover is open. Starts closed on every new error:
    // an error is worth showing, not worth interrupting for.
    let open = use_state(|| false);
    let anchor = use_node_ref();

    let on_open = {
        let open = open.clone();
        Callback::from(move |_| open.set(true))
    };

    let on_close = {
        let open = open.clone();
        Callback::from(move |()| open.set(false))
    };

    // Dismissing the error takes the popover with it.
    let on_clear = {
        let open = open.clone();
        let onclearerror = props.onclearerror.clone();

        Callback::from(move |()| {
            open.set(false);
            onclearerror.emit(());
        })
    };

    // Everything livemix shows is a window, so everything it shows is opened
    // from here — as **one menu**, not as a row of glyphs.
    //
    // A row of icons is read at a glance for as long as it is short. Nine of
    // them is not a row, it is a bar that has to be learned: each picture is the
    // only thing saying what it opens, so the only way to find out is to hover
    // every one of them in turn, and the readings beside it — the clock, the
    // load, the transport — are crowded out by a set that has nothing to do with
    // them. A menu says it in words, keeps the same pictures beside those words,
    // groups them by what they are about, and costs the bar one button.
    let windows = use_context::<OpenWindows>().expect("Expected open windows in context");

    let windows_open = use_state(|| false);
    let windows_anchor = use_node_ref();

    // **Which of the menu's two faces is showing.** A mixer and a surface are
    // things somebody *made*, so the row naming each is a way in to the run of
    // them rather than a press that makes another; everything else in the menu
    // is one window and opens straight away.
    //
    // The body swaps in place rather than opening a second popover beside the
    // first. One menu is one backdrop, one Escape and one arrow walk — all three
    // of which `ui::ContextMenu` already keeps — where two stacked popovers are
    // two of each, and nothing else in the application nests one menu in
    // another. Reset whenever the menu is put away: a menu that came back on the
    // page it was left on is one that opens somewhere different depending on
    // what was done last.
    let pane = use_state(|| Pane::Root);

    // **What a copy leaves behind to look at**, which is nothing at all: it
    // writes a row into a session this browser is not looking through, so the
    // only thing that can say it happened is the row that was pressed.
    //
    // Held as the pair rather than as the session alone, so that walking into
    // another thing's run of sessions is a tick that no longer matches anything
    // rather than a tick left standing beside the wrong name. Put down with the
    // menu for the reason the pane is, being a fact about a press rather than
    // about the desk.
    let sent = use_state(|| Option::<(Made, SessionId)>::None);

    let on_windows = {
        let windows_open = windows_open.clone();
        let pane = pane.clone();
        let sent = sent.clone();

        Callback::from(move |_: MouseEvent| {
            pane.set(Pane::Root);
            sent.set(None);
            windows_open.set(!*windows_open);
        })
    };

    let on_windows_close = {
        let windows_open = windows_open.clone();
        let pane = pane.clone();
        let sent = sent.clone();

        Callback::from(move |()| {
            pane.set(Pane::Root);
            sent.set(None);
            windows_open.set(false);
        })
    };

    // Which removal is armed, and the button it is armed on. **The prompt is
    // drawn outside the menu** and anchored back into it: `Confirm` is itself a
    // popover, and one written among the menu's own children would be laid out
    // by the menu it is asking about. Same shape the tracks window uses for the
    // bin inside a lane's menu.
    let forget = use_state(|| Option::<Made>::None);
    let forget_anchor = use_node_ref();

    // A press that opens something takes the menu down with it, exactly as
    // every other row in this menu does.
    let on_show_tutorial = {
        let windows_open = windows_open.clone();
        let onshowtutorial = props.onshowtutorial.clone();

        Callback::from(move |_: MouseEvent| {
            windows_open.set(false);
            onshowtutorial.emit(());
        })
    };

    // Both runs are managed here rather than in a mixer's or a surface's own
    // titlebar, because no mixer and no surface is special and every one of them
    // can be closed: a button that lived on one would be unreachable from the
    // one state that most needs it, which is a workspace with none left.
    let mix_view = use_context::<MixView>().expect("Expected mix view in context");
    let surface_view = use_context::<SurfaceView>().expect("Expected surface view in context");

    let on_add_mix = {
        let windows = windows.clone();
        let mix_view = mix_view.clone();
        let windows_open = windows_open.clone();

        Callback::from(move |_: MouseEvent| {
            windows_open.set(false);
            windows.show(WindowKind::Mix(mix_view.add_view()));
        })
    };

    let on_add_surface = {
        let windows = windows.clone();
        let surface_view = surface_view.clone();
        let windows_open = windows_open.clone();

        Callback::from(move |_: MouseEvent| {
            windows_open.set(false);
            windows.show(WindowKind::Surface(surface_view.add_surface()));
        })
    };

    // **Taking one off this session**, which is the last step of a move as much
    // as it is the whole of an unmaking: a mixer that has gone somewhere else
    // and one that has gone for good leave by the same door, and the only
    // difference between them is whether anything was written down first.
    let unmake = {
        let windows = windows.clone();
        let mix_view = mix_view.clone();
        let surface_view = surface_view.clone();

        Callback::from(move |made: Made| {
            // Closed first, then unmade, which is the order
            // `WindowManager::prune` needs: it forgets a *closed* window whose
            // subject has gone, and says nothing about one still on screen — so
            // a panel drawing a mixer that no longer exists is what the removal
            // has to take away first.
            match made {
                Made::Mix(id) => {
                    windows.close(WindowKind::Mix(id));
                    mix_view.remove_view(id);
                }
                Made::Surface(id) => {
                    windows.close(WindowKind::Surface(id));
                    surface_view.remove_surface(id);
                }
            }
        })
    };

    // Do it, and stay on the list: unmaking one of several is usually unmaking
    // two of several, and a menu that put itself away after each would be the
    // whole walk again for the second.
    let on_forget = {
        let unmake = unmake.clone();
        let forget = forget.clone();

        Callback::from(move |()| {
            if let Some(&made) = forget.as_ref() {
                unmake.emit(made);
            }

            forget.set(None);
        })
    };

    let on_forget_cancel = {
        let forget = forget.clone();
        Callback::from(move |()| forget.set(None))
    };

    // One row of the menu: what is opened, said in a word, with the window's own
    // picture beside it and the whole of what it is a hover away.
    //
    // The icon is the window's own, not this row's: the thing you press and the
    // thing that appears wear the same picture because there is only one answer
    // to what that picture is. It is the ordinary `.menu-option` every other
    // menu in the application is built from, so a window is picked here the same
    // way a buffer size or a session is.
    let window_row = |icon: &'static str,
                      label: &'static str,
                      hint: &'static str,
                      active: bool,
                      onclick: Callback<MouseEvent>| {
        html! {
            <button
                type="button"
                class={classes!("menu-option", active.then_some("active"))}
                title={l10n.text(hint)}
                aria-pressed={active.to_string()}
                data-test={hint}
                {onclick}
            >
                <span class={classes!("icon", icon)} />
                <span class="fill">{l10n.text(label)}</span>
            </button>
        }
    };

    // Opens; never closes. These are the windows with nowhere else to be asked
    // for, and more than one of them is a normal thing to want up at once: a
    // press that put the last one away would be spending the row on undoing
    // itself. A window is closed from its own titlebar, which is where closing
    // anything else lives too.
    let window_entry = |id: WindowKind, label: &'static str, hint: &'static str| {
        // Marked by the window rather than by what it is showing: a links window
        // narrowed to one port is the links window, so the row is marked and
        // pressing it widens that window back to the whole side.
        let open = windows.showing(id);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            Callback::from(move |_: MouseEvent| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        window_row(id.icon(), label, hint, open, onclick)
    };

    // One thing somebody made, on a row of its own: its colour, its name, the
    // colour picker and the bin.
    //
    // A `.menu-identity` rather than a `.menu-option`, for the reason the take
    // menu's is one — what a list of made things is *for* is getting back to one
    // of them, so the name is the press, and what can be done *to* the name
    // stands beside it. A `.menu-option` is a `<button>`, and the picker and the
    // bin cannot go inside one.
    //
    // The colour is here as well as on the thing's own edit bar because this is
    // the one place a *closed* mixer or surface can be reached at all, and
    // telling one from the next is exactly what the run of them is read for.
    let made_row = |made: Made,
                    color: api::Color,
                    chosen: api::Color,
                    name: AttrValue,
                    armed: bool,
                    onopen: Callback<MouseEvent>,
                    oncolor: Callback<api::Color>,
                    onsend: Callback<MouseEvent>,
                    onforget: Callback<MouseEvent>| {
        let words = made.words();

        html! {
            <div class={classes!("menu-identity", armed.then_some("armed"))}>
                <button
                    type="button"
                    class="menu-option fill"
                    data-test={words.open_test}
                    title={l10n.text(words.open_hint)}
                    onclick={onopen}
                >
                    <span class={classes!("icon", made.icon())} />
                    <Swatch color={color} label={name.clone()} />
                    <span class="fill">{name}</span>
                </button>

                // Opened on the colour it already has, so the picker starts from
                // what is on screen; clearing goes back to the one its
                // identifier gives it rather than to no colour at all.
                <ColorInput
                    value={chosen}
                    auto={color}
                    title={l10n.text(words.color_title)}
                    onchange={oncolor} />

                // **Somewhere else to be**, which is the one thing about a made
                // thing that is not about this session: it leads into the run of
                // the others rather than doing anything, because what it needs
                // next is which one.
                <button
                    type="button"
                    class="btn"
                    data-test={words.send_test}
                    title={l10n.text(words.send_hint)}
                    aria-haspopup="menu"
                    onclick={onsend}
                >
                    <span class="icon arrow-right-on-rectangle" />
                </button>

                <button
                    ref={if armed { forget_anchor.clone() } else { NodeRef::default() }}
                    type="button"
                    class="btn btn-danger"
                    data-test={words.forget_test}
                    title={l10n.text(words.forget_hint)}
                    onclick={onforget}
                >
                    <span class="icon trash" />
                </button>
            </div>
        }
    };

    // Back out of a pane to the one it was reached through. First row rather
    // than last: it is where a hand that came in one press ago is, and it is the
    // one row of a pane that is not about the things in it.
    //
    // Told where to go rather than always the menu's first face, because the run
    // of sessions is reached from a run rather than from the root: a Back that
    // skipped the list a hand had just been walking would be the walk again.
    let back_row = |to: Pane, hint: &'static str| {
        let pane = pane.clone();
        let forget = forget.clone();

        window_row(
            "arrow-left",
            "windows-back",
            hint,
            false,
            Callback::from(move |_: MouseEvent| {
                forget.set(None);
                pane.set(to);
            }),
        )
    };

    // Every mixer there is, open or not, and the one press that makes another.
    let mixers_pane = || {
        let rows = mix_view.listed().into_iter().map(|id| {
            let made = Made::Mix(id);

            let onopen = {
                let windows = windows.clone();
                let windows_open = windows_open.clone();

                Callback::from(move |_: MouseEvent| {
                    windows_open.set(false);
                    windows.show(WindowKind::Mix(id));
                })
            };

            let oncolor = {
                let mix_view = mix_view.clone();
                Callback::from(move |color| mix_view.set_color(id, color))
            };

            let onsend = {
                let pane = pane.clone();
                let forget = forget.clone();

                Callback::from(move |_: MouseEvent| {
                    forget.set(None);
                    pane.set(Pane::SendTo(made));
                })
            };

            let onforget = {
                let forget = forget.clone();
                Callback::from(move |_: MouseEvent| forget.set(Some(made)))
            };

            made_row(
                made,
                mix_view.color_of(id),
                mix_view.chosen_color(id),
                mix_view.name_of(id, &l10n),
                *forget == Some(made),
                onopen,
                oncolor,
                onsend,
                onforget,
            )
        });

        // A workspace with no mixer left in it is exactly the state this run has
        // to be usable from, so it says so rather than showing an empty box.
        let list = if mix_view.listed().is_empty() {
            html! { <span class="form-hint">{l10n.text("mixers-none")}</span> }
        } else {
            html! { <div class="menu-list">{for rows}</div> }
        };

        html! {
            <>
                <div class="menu-list">{back_row(Pane::Root, "toolbar-windows-back")}</div>
                {list}
                <div class="menu-list">
                    {window_row(
                        "plus",
                        "mixers-add-action",
                        "toolbar-add-mix",
                        false,
                        on_add_mix.clone(),
                    )}
                </div>
            </>
        }
    };

    // The same run for surfaces. Two spellings of one list, and deliberately so:
    // they are the same *kind* of thing said about two different things, and a
    // helper generic over both would take a colour, a name, four message keys
    // and three callbacks to say which — which is the row builder above, and is
    // where the sharing already is.
    let surfaces_pane = || {
        let rows = surface_view.ids().into_iter().map(|id| {
            let made = Made::Surface(id);

            let onopen = {
                let windows = windows.clone();
                let windows_open = windows_open.clone();

                Callback::from(move |_: MouseEvent| {
                    windows_open.set(false);
                    windows.show(WindowKind::Surface(id));
                })
            };

            let oncolor = {
                let surface_view = surface_view.clone();
                Callback::from(move |color| surface_view.set_color(id, color))
            };

            let onsend = {
                let pane = pane.clone();
                let forget = forget.clone();

                Callback::from(move |_: MouseEvent| {
                    forget.set(None);
                    pane.set(Pane::SendTo(made));
                })
            };

            let onforget = {
                let forget = forget.clone();
                Callback::from(move |_: MouseEvent| forget.set(Some(made)))
            };

            made_row(
                made,
                surface_view.color_of(id),
                surface_view.chosen_color(id),
                surface_view.name_of(id, &l10n),
                *forget == Some(made),
                onopen,
                oncolor,
                onsend,
                onforget,
            )
        });

        let list = if surface_view.ids().is_empty() {
            html! { <span class="form-hint">{l10n.text("surfaces-none")}</span> }
        } else {
            html! { <div class="menu-list">{for rows}</div> }
        };

        html! {
            <>
                <div class="menu-list">{back_row(Pane::Root, "toolbar-windows-back")}</div>
                {list}
                <div class="menu-list">
                    {window_row(
                        "plus",
                        "surfaces-add-action",
                        "toolbar-add-surface",
                        false,
                        on_add_surface.clone(),
                    )}
                </div>
            </>
        }
    };

    // **Every other session, as somewhere to put this one thing.**
    //
    // Two verbs on each row rather than a mode chosen first: *copy* and *move*
    // are one press apart and differ in exactly one thing — whether it is still
    // here afterwards — so a pane that had to be told which it was would be a
    // question asked before the one that matters, which is where.
    //
    // The session this browser is looking through is left out. Sending a thing
    // to where it already is means nothing for a move, and for a copy it is a
    // duplicate — a different offer, and one the run of made things has no row
    // for.
    let send_pane = |made: Made| {
        let words = made.words();

        let value = match made {
            Made::Mix(id) => mix_view.encode(id),
            Made::Surface(id) => surface_view.encode(id),
        };

        let rows = global
            .sessions_ordered()
            .into_iter()
            .filter(|session| session.id != props.session)
            .map(|session| {
                let session_id = session.id;

                let name = if session.name.is_empty() {
                    l10n.text("session-unnamed")
                } else {
                    AttrValue::from(session.name.clone())
                };

                // **Nothing is sent that is not stored.** A row this browser
                // cannot encode is a row it has not got, and every mixer the run
                // lists has one (`MixView::ensure`); the buttons go dead rather
                // than sending an empty arrangement over the top of somebody's.
                let sending = value.clone();

                let onsend = |keep: bool| {
                    let Some(value) = sending.clone() else {
                        return Callback::noop();
                    };

                    let global = global.clone();
                    let unmake = unmake.clone();
                    let pane = pane.clone();
                    let sent = sent.clone();

                    Callback::from(move |_: MouseEvent| {
                        let unmake = unmake.clone();
                        let pane = pane.clone();
                        let sent = sent.clone();

                        // **The answer is waited for, and this is the whole
                        // reason there is one**: the unmaking of a move happens
                        // only once the copy exists, so a session removed
                        // between the press and the write cannot take the
                        // arrangement with it.
                        let on_landed = Callback::from(move |landed: bool| {
                            if !landed {
                                return;
                            }

                            if keep {
                                // A copy leaves nothing to see — what it wrote
                                // is in a session this browser is not looking
                                // through — so the row says so, and the pane
                                // stays up because sending one thing to two
                                // sessions is one press more from here.
                                sent.set(Some((made, session_id)));
                                return;
                            }

                            unmake.emit(made);
                            pane.set(made.pane());
                        });

                        global.send_to_session(session_id, made.item(), value.clone(), on_landed);
                    })
                };

                let landed = *sent == Some((made, session_id));

                // Nothing to send is drawn as nothing to press, rather than as
                // two live buttons that do nothing when they are pressed.
                let dead = value.is_none().then_some("disabled");

                html! {
                    <div class="menu-identity" key={session_id}>
                        // A label and not a press: what is pressed on this row
                        // is which of the two things happens, and a name that
                        // did one of them would be a third answer to the
                        // question the row is asking.
                        <span class="fill" style={session.style.port_style()}>
                            <Swatch color={session.style.color} label={name.clone()} />
                            <span class="fill">{name.clone()}</span>
                        </span>

                        <button
                            type="button"
                            class={classes!("btn", dead, landed.then_some("btn-primary"))}
                            data-test="session-copy-here"
                            title={l10n.msg(
                                if landed { "send-copied" } else { "send-copy" },
                                &args([("session", name.to_string())]),
                            )}
                            onclick={onsend(true)}
                        >
                            <span class={classes!(
                                "icon",
                                if landed { "check" } else { "document-duplicate" },
                            )} />
                        </button>

                        <button
                            type="button"
                            class={classes!("btn", dead)}
                            data-test="session-move-here"
                            title={l10n.msg("send-move", &args([("session", name.to_string())]))}
                            onclick={onsend(false)}
                        >
                            <span class="icon arrow-right-on-rectangle" />
                        </button>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        // One session is the ordinary state of a livemix nobody has arranged, so
        // the pane says where another comes from rather than showing an empty
        // box: the picker at the other end of the bar is not somewhere a hand
        // that came in this way would think to look.
        let list = if rows.is_empty() {
            html! { <span class="form-hint">{l10n.text("send-none")}</span> }
        } else {
            html! { <div class="menu-list">{for rows}</div> }
        };

        html! {
            <>
                <div class="menu-list">{back_row(made.pane(), words.back_hint)}</div>
                <span class="form-hint">{l10n.text("send-hint")}</span>
                {list}
            </>
        }
    };

    // A row that leads into a run rather than opening a window. It wears the
    // window's own picture like every other row, and says so with a caret: what
    // separates it from the rows around it is that something else happens in the
    // same box rather than on the desk behind it.
    let run_row = |icon: &'static str, label: &'static str, hint: &'static str, to: Pane| {
        let onclick = {
            let pane = pane.clone();
            Callback::from(move |_: MouseEvent| pane.set(to))
        };

        html! {
            <button
                type="button"
                class="menu-option"
                title={l10n.text(hint)}
                data-test={hint}
                aria-haspopup="menu"
                {onclick}
            >
                <span class={classes!("icon", icon)} />
                <span class="fill">{l10n.text(label)}</span>
                <span class="icon chevron-right" />
            </button>
        }
    };

    // What the menu is headed with and what is in it, which is the whole of what
    // a pane is.
    let (menu_icon, menu_prompt, menu_help, menu_body) = match *pane {
        Pane::Mixers => (
            WindowKind::Mix(FIRST_VIEW).icon(),
            l10n.text("mixers-title"),
            l10n.text("mixers-hint"),
            mixers_pane(),
        ),
        Pane::Surfaces => (
            WindowKind::Surface(SurfaceId::EMPTY).icon(),
            l10n.text("surfaces-title"),
            l10n.text("surfaces-hint"),
            surfaces_pane(),
        ),
        // Headed with what is being sent rather than with the word *Sessions*:
        // the run is the same run the picker shows, and what tells this reading
        // of it from that one is the thing in hand.
        Pane::SendTo(made) => (
            made.icon(),
            AttrValue::from(l10n.msg(
                made.words().send_title,
                &args([(
                    "name",
                    match made {
                        Made::Mix(id) => mix_view.name_of(id, &l10n).to_string(),
                        Made::Surface(id) => surface_view.name_of(id, &l10n).to_string(),
                    },
                )]),
            )),
            l10n.text("send-help"),
            send_pane(made),
        ),
        Pane::Root => (
            "rectangle-stack",
            l10n.text("windows-prompt"),
            l10n.text("windows-hint"),
            html! {
                <>
                    // **What is worked on**, in the order a desk is built: the
                    // mix, a surface of the controls worth reaching for, and the
                    // tape. Each is a thing to be in front of rather than a
                    // panel consulted beside one, which is also why all three
                    // dock in the centre.
                    //
                    // The first two lead into a run rather than making one more:
                    // a mixer and a surface are *made*, they outlive the windows
                    // they are drawn in, and a row that only ever added another
                    // was a menu with no way back to what had already been
                    // built. The tape is one window and opens straight away.
                    <span class="form-hint">{l10n.text("windows-working")}</span>
                    <div class="menu-list">
                        {run_row(
                            WindowKind::Mix(FIRST_VIEW).icon(),
                            "windows-mix",
                            "toolbar-mixers",
                            Pane::Mixers,
                        )}
                        {run_row(
                            WindowKind::Surface(SurfaceId::EMPTY).icon(),
                            "windows-surface",
                            "toolbar-surfaces",
                            Pane::Surfaces,
                        )}
                        {window_entry(WindowKind::Tracks, "window-tracks", "toolbar-tracks")}
                    </div>

                    // **Routing is its own section**, and it is the one section
                    // here with an order that means something: what the graph
                    // sends in, what livemix does with it, where it goes out.
                    // Read down, it is the path a signal takes through the
                    // machine, which is the same reading the two sides of the
                    // patchbay are docked left and right to give. A sidechain is
                    // wiring too — it is where a detector listens and where an
                    // effect's second output is delivered — so it belongs to
                    // this question rather than beside the settings.
                    <span class="form-hint">{l10n.text("windows-routing")}</span>
                    <div class="menu-list">
                        {window_entry(
                            WindowKind::Graph(GraphFilter::side(Direction::Input)),
                            "window-graph-inputs",
                            "toolbar-graph-inputs",
                        )}
                        {window_entry(
                            WindowKind::Routing(RoutingFilter::default()),
                            "window-routing",
                            "toolbar-routing",
                        )}
                        {window_entry(
                            WindowKind::Graph(GraphFilter::side(Direction::Output)),
                            "window-graph-outputs",
                            "toolbar-graph-outputs",
                        )}
                    </div>

                    // What livemix says about itself, and what it is set to.
                    // Neither is mixed with, which is the whole of why they are
                    // last.
                    <span class="form-hint">{l10n.text("windows-about")}</span>
                    <div class="menu-list">
                        {window_entry(
                            WindowKind::Inspector,
                            "window-inspector",
                            "toolbar-inspector",
                        )}
                        {window_entry(WindowKind::Settings, "window-settings", "toolbar-settings")}

                        // The same settings said the way they are stored, which
                        // opens on the machine's own rows and is aimed at
                        // anything else from the thing itself: a strip's menu, an
                        // effect's titlebar. Beside the settings because that is
                        // where it lived as a page, and under the inspector
                        // because the pair is the same offer — what livemix
                        // knows, rather than what it is doing with it.
                        {window_entry(
                            WindowKind::Raw(api::RawTarget::Global),
                            "window-raw",
                            "toolbar-raw",
                        )}

                        // What livemix has been *saying*, which is the third of
                        // the same offer and the one that answers "why did it
                        // do that" rather than "what is it holding". Here
                        // because on a desktop launch — and on Windows always —
                        // the file it is the tail of is somewhere nobody would
                        // find without being told the path.
                        {window_entry(WindowKind::Logs, "window-logs", "toolbar-logs")}

                        // Which knob moves which control, which is the one
                        // question about a control surface that nothing else on
                        // the desk can answer: learning binds a message nobody
                        // chose and no cell shows.
                        {window_entry(WindowKind::Midi, "window-midi", "toolbar-midi")}

                        // And what the surfaces are actually sending, which is
                        // the other half of that question: the row above says
                        // what livemix listens for, and a knob that does
                        // nothing is answered by neither of them alone.
                        {window_entry(
                            WindowKind::MidiMonitor,
                            "window-midi-monitor",
                            "toolbar-midi-monitor",
                        )}

                        // And the surfaces themselves, which is what the two
                        // rows above are *about*: one says what livemix listens
                        // for on them and the other what arrived, and neither
                        // says what the thing on the end of the cable is.
                        {window_entry(
                            WindowKind::Controllers,
                            "window-controllers",
                            "toolbar-controllers",
                        )}

                        // **The one row here that is not a window.** Help is
                        // drawn over the workspace rather than docked in it, so
                        // there is nothing to toggle and nothing to mark as
                        // open; what the press does is ask for it, and the panel
                        // is what says it is done.
                        //
                        // In this section because it is what livemix says about
                        // itself, which is what this section is.
                        {window_row(
                            "book-open",
                            "windows-help",
                            "toolbar-help",
                            false,
                            on_show_tutorial,
                        )}
                    </div>
                </>
            },
        ),
    };

    let (icon, icon_color, title) = if props.connected {
        ("signal", "success", l10n.text("toolbar-connected"))
    } else {
        ("signal-slash", "danger", l10n.text("toolbar-disconnected"))
    };

    // Cycle times and glitch counters are worth a glance, not a permanent row
    // of numbers across the toolbar. They live behind one indicator, which opens
    // the window they are reported in: there is more to say about them than a
    // popover can hold, and it is worth leaving up beside the mixer while
    // changing what is on it.
    let dsp = props.ready.then(|| {
        let t = global.timings().borrow();

        // Already the count since the last clear; the server keeps it.
        let total = t.health.total();

        // Whether the slowest recent cycle is anywhere near the time a cycle has.
        // `None` until both the graph and the DSP have reported: no reading is not
        // the same as a good one, so an unknown load colours the same as a clear
        // one but explains nothing.
        let load = Load::new(&t, &global.clock().borrow());
        let band = load.map(Load::band);

        // A DSP that cannot finish inside a cycle is the worst thing this bar can
        // report, worse than the glitches it causes, because it is the reason for
        // them and the thing that can be acted on. So it owns the colour, and the
        // tooltip says what it means rather than leaving red to be guessed at.
        let (color, title) = match (band, total) {
            (Some(Band::Over), _) => {
                let load = load.expect("a band implies a load");

                (
                    Band::Over.text(),
                    AttrValue::from(l10n.msg(
                        "toolbar-dsp-over",
                        &args([("percent", load.percent()), ("budget", load.budget())]),
                    )),
                )
            }
            (_, 1..) => (
                "text-danger",
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-glitches",
                    &args([("count", total.to_string())]),
                )),
            ),
            (Some(Band::Tight), _) => {
                let load = load.expect("a band implies a load");

                (
                    Band::Tight.text(),
                    AttrValue::from(l10n.msg(
                        "toolbar-dsp-tight",
                        &args([("percent", load.percent()), ("budget", load.budget())]),
                    )),
                )
            }
            _ => ("text-success", l10n.text("toolbar-dsp-open")),
        };

        // Toggled, not shown: this indicator *stands for* the window rather than
        // naming something to look at, so pressing it again is asking for it to
        // go away. See the window buttons above, which open and never close.
        let ondsp = {
            let windows = windows.clone();
            Callback::from(move |_: MouseEvent| windows.toggle_window(WindowKind::Dsp))
        };

        // The glitch count is the one thing worth surfacing without opening
        // anything, and only when there is something to report: a glitch has to be
        // noticeable from across the room, a clean run needs no number at all.
        html! {
            <span
                class={classes!("toolbar-item", "clickable", color)}
                {title}
                data-test="toolbar-dsp"
                aria-pressed={windows.contains(WindowKind::Dsp).to_string()}
                onclick={ondsp}
            >
                <span class={classes!("icon", WindowKind::Dsp.icon())} />
                if total > 0 {
                    <span class="toolbar-count">{total.to_string()}</span>
                }
            </span>
        }
    });

    html! {
        <toolbar>
            <span class={classes!("icon", icon, icon_color)} {title} />

            // **Said only when it is not the usual one.** The format is a fact
            // about how this page was opened rather than a setting, and one
            // nothing else on screen would betray — so a diagnostic switched on
            // and forgotten about would be a connection quietly costing several
            // times the bytes with nothing to say why. Every other reading in
            // this bar is here always; this one earns its place by being
            // unusual.
            if props.format != musli_web::api::Format::Descriptive {
                <span class="text">{"/"}</span>

                <span
                    class="chip"
                    data-test="toolbar-format"
                    title={l10n.msg("toolbar-format", &args([("format", props.format.name())]))}
                >
                    {props.format.name()}
                </span>
            }

            if let Some(error) = &props.error {
                <span class="text">{"/"}</span>

                <span
                    ref={anchor.clone()}
                    class="icon exclamation-triangle danger clickable"
                    title={l10n.text(error.message.key())}
                    onclick={on_open}
                />

                if *open {
                    <ContextMenu
                        icon="exclamation-triangle"
                        prompt={l10n.text("toolbar-error")}
                        anchor={anchor.clone()}
                        {on_close}
                    >
                        <ErrorBox error={error.clone()} onclearerror={on_clear} />
                    </ContextMenu>
                }
            }

            // The buffer size is a reading and a control at once: it is the
            // number the DSP indicator beside it has to be read against, and
            // the one clock setting worth changing without going looking for it.
            <ClockStatus config={props.graph} />

            {dsp}

            // The transport, here as well as in the tracks window. Arming a
            // channel is a press on the mixer, so making somebody find a window
            // before the tape would roll put a navigation between the two halves
            // of one gesture. The same component either way; see `TransportBar`.
            // `shortcuts` here and nowhere else: this is the copy that is always
            // mounted, so it is the one that answers the space bar. See
            // `transport::Props`.
            <TransportBar ready={props.ready} class="toolbar-transport" shortcuts={true} />

            // The windows livemix can show that nothing else opens. A strip
            // opens its own effects and its own routes, and the analyzer follows
            // what is being analyzed; these have nowhere else to be asked for.
            //
            // A stack of panels, which is what the menu is a list of.
            <span
                ref={windows_anchor.clone()}
                class="icon clickable rectangle-stack"
                title={l10n.text("windows-open")}
                data-test="toolbar-windows"
                aria-haspopup="menu"
                aria-expanded={(*windows_open).to_string()}
                onclick={on_windows}
            />

            if *windows_open {
                <ContextMenu
                    icon={menu_icon}
                    prompt={menu_prompt}
                    help={menu_help}
                    anchor={windows_anchor.clone()}
                    on_close={on_windows_close}
                >
                    {menu_body}
                </ContextMenu>
            }

            // **Outside the menu, anchored back into it.** The prompt is a
            // popover of its own; written among the menu's children it would be
            // placed by the box it is asking about. The menu stays up behind it,
            // which is the point — what is being unmade is still on screen
            // beside the question, and unmaking one of several is usually
            // unmaking two.
            if let Some(what) = *forget {
                <Confirm
                    prompt={l10n.text(what.words().forget_prompt)}
                    cost={l10n.text(what.words().forget_cascade)}
                    action={l10n.text("config-remove")}
                    anchor={forget_anchor.clone()}
                    onconfirm={on_forget}
                    oncancel={on_forget_cancel}
                    test={what.words().forget_confirm}
                />
            }

            // Pushed to the far end of the bar: which session this browser is
            // looking through and which language it is reading are choices about
            // this browser, not readings from the running system, so they are
            // kept away from the indicators that are.
            <span class="toolbar-end">
                // **Only while something is soloed**, and blinking while it is;
                // see `ClearSolo`. It stands with the readings rather than in
                // the windows menu because that is what it is — a report that
                // the mix is not what it looks like — and it is the one reading
                // here that can be answered by pressing it.
                //
                // **At the far end, and in this group rather than before it**,
                // which is the one exception to what the group is for. Two
                // reasons, and the second is why it is *inside*: a lamp that
                // must be noticed from across the room belongs where the eye
                // ends its sweep of the bar, not buried among the readings; and
                // this group is flush right (`margin-left: auto`), so it grows
                // *leftward* into the empty middle. Standing anywhere in the
                // left-hand run, the lamp appearing shoved every control after
                // it sideways — the windows button most of all, which is the one
                // thing in the bar a hand goes to by position.
                <ClearSolo ready={props.ready} />

                <SessionSelector
                    current={props.session}
                    ready={props.ready}
                    onselect={props.onsetsession.clone()} />

                <LanguageSelector current={props.lang} onselect={props.onsetlang.clone()} />
            </span>
        </toolbar>
    }
}

fn main() {
    console_error_panic_hook::set_once();

    let mut config = WASMLayerConfigBuilder::new();
    config.set_max_level(Level::INFO);

    if let Err(error) = tracing::subscriber::set_global_default(
        Registry::default().with(WASMLayer::new(config.build())),
    ) {
        panic!("Failed to set logger: {error:?}");
    }

    tracing::info!("Started up");
    yew::Renderer::<App>::new().render();
}
