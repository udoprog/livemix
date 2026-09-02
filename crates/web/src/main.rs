mod components;
mod ctx;
mod e2e;
mod error;
mod gain;
mod help;
mod knob;
mod l10n;
#[cfg(test)]
mod panic_ban;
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

use api::{BusId, ConfigKey, PortId, SessionId, TutorialConfig};
use musli_web::web03::prelude::*;
use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use yew::prelude::*;

use crate::ctx::use_ctx;
use crate::error::{Error, ErrorSink, Message, RcError};
use crate::l10n::{L10n, Locale, args};
use crate::state::{Change, Entry, GlobalTimings, Listener, use_changes};
use crate::theme::ThemeConfig;
use crate::ui::{
    Carried, Carry, ContextMenu, ErrorBox, LanguageSelector, MenuItem, OpenWindows, PortalHost,
    Press, RoutingFilter, RulesFilter, SessionSelector, Ticker, WindowKind, WindowManager,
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
    Error(Error),
    ClearError,
    SetLang(Locale),
    SetCarried(Option<Carried>),
    ShowTutorial(bool),
    PressWindow((WindowKind, Press)),
    SetOpenWindows(Rc<BTreeSet<WindowKind>>),
    ConfigChanged,
    MidiLearnChanged,
    MidiLearnLapsed,
    SetMixConfig(MixConfigs),
    SetEditing(MixViewId, bool),
    SetSurfaceConfig(SurfaceConfigs),
    SetSurfaceEditing(SurfaceId, bool),
    SetDrag(Option<Drag>),
    JoinSession(SessionId),
    ChannelOpen(Result<ws::Channel, ws::Error>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(error: ws::Error) -> Self {
        Msg::WebSocketError(error)
    }
}

/// Which part of the model an event touches.
enum Changed {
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
    Server,
    Timings,
    Track(Change<api::TrackId>),
    Transport,
    MidiLearn,
    Peers,
    SharedDevices,
}

impl Changed {
    fn of(event: &api::StateEvent) -> Self {
        match event {
            api::StateEvent::Connected
            | api::StateEvent::Started
            | api::StateEvent::SessionStated => Changed::Everything,
            api::StateEvent::PortUpdated(e) => Changed::Port(Change::One(e.port_id)),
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
            api::StateEvent::GraphClockUpdated(..) => Changed::Clock,
            api::StateEvent::AutostartUpdated(..) => Changed::Autostart,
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
    open_channel: ws::Request,
    #[expect(dead_code, reason = "held so the connection state keeps arriving")]
    state_listener: ws::StateListener,
    #[expect(dead_code, reason = "held so the state broadcast keeps arriving")]
    state_update: ws::Listener,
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
    started: bool,
    stated: bool,
    ever_ready: bool,
    bump_when_ready: bool,
    error: Option<RcError>,
    global: Global,
    samples: GlobalSamples,
    l10n: L10n,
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
    onsetdrag: Callback<Option<Drag>>,
    onsetcarried: Callback<Option<Carried>>,
    onshowtutorial: Callback<()>,
    onclosetutorial: Callback<()>,
    open_windows: Rc<BTreeSet<WindowKind>>,
    open_windows_revision: u64,
    carried: Option<Carried>,
    config_target: Option<ConfigTarget>,
    session_target: Option<SessionId>,
    inspect: Option<(ui::Inspecting, u64)>,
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
    tutorial_asked: bool,
    mix: Rc<MixConfigs>,
    editing: Rc<BTreeSet<MixViewId>>,
    surfaces: Rc<SurfaceConfigs>,
    surface_editing: Rc<BTreeSet<SurfaceId>>,
    drag: Option<Drag>,
    session: SessionId,
}

impl App {
    /// Whether the server has finished stating everything this browser is
    /// looking at.
    #[inline]
    fn ready(&self) -> bool {
        self.started && self.stated
    }

    /// Ask to look through a session.
    fn join(&mut self, session_id: SessionId) {
        self.global.join_session(session_id);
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

        let mix =
            MixConfigs::from_rows(self.global.session_configs().borrow().iter().filter_map(
                |(key, payload)| Some((api::mix_of(key)?, MixConfigs::decode(payload)?)),
            ));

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
                self.global.set_channel(channel);
                true
            }
            Msg::StateUpdate(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::StateUpdate(Ok(packet)) => {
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

                let mut redraw = false;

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
                        self.open_windows = Rc::new(BTreeSet::new());
                        self.started = false;
                        self.stated = false;
                        redraw = true;

                        self.join(self.session);
                    }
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
                                    desktop: false,
                                    device: false,
                                    midi: api::MidiMeter::Auto,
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
                                e.insert(state::Bus {
                                    id: bus_id,
                                    order,
                                    name: String::new(),
                                    style: api::Style::default(),
                                    kind,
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
                        solo_safe,
                    }) => {
                        let mut dcas = self.global.dcas().borrow_mut();

                        let moved = match dcas.entry(dca_id) {
                            Entry::Occupied(e) => {
                                let d = e.into_mut();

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
                        self.stated = false;

                        if self.session != session_id {
                            self.global.session_configs().borrow_mut().clear();

                            _ = self.reload_configs();

                            self.editing = Rc::new(BTreeSet::new());

                            self.open_windows = Rc::new(BTreeSet::new());
                            self.shown = None;
                            self.config_target = None;
                            self.session_target = None;

                            self.session = session_id;
                            session::store(session_id);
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
                                e.insert(state::Track {
                                    id: track_id,
                                    order,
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
                    }) => {
                        let mut tracks = self.global.tracks().borrow_mut();

                        let Some(track) = tracks.get_mut(&track_id) else {
                            return false;
                        };

                        let snippet = state::Snippet {
                            id: snippet_id,
                            at,
                            ord,
                            recording,
                            muted,
                            parts,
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

                session::store(session_id);
                self.join(session_id);
                false
            }
        }
    }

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

        let carry = Carry::new(self.carried, self.onsetcarried.clone());

        html! {
            <ContextProvider<Global> context={self.global.clone()}>
                <ContextProvider<GlobalSamples> context={self.samples.clone()}>
                    <ContextProvider<MeterConfig> context={self.meters}>
                    <ContextProvider<AnalyzerConfig> context={self.analyzer}>
                    <ContextProvider<ErrorSink> context={self.errors.clone()}>
                    <ContextProvider<PortalHost> context={self.portal.clone()}>
                    <ContextProvider<MixView> context={mix_view}>
                    <ContextProvider<SurfaceView> context={surface_view}>
                    <ContextProvider<OpenWindows> context={open_windows}>
                    <ContextProvider<Carry> context={carry}>
                    <ContextProvider<L10n> context={self.l10n.clone()}>
                        <section class="container">
                            <Toolbar
                                key="toolbar"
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
                                    session={self.session}
                                    {ready}
                                    onwebsocketerror={self.onwebsocketerror.clone()}
                                />
                            } else {
                                <div key="workspace-loading" class="workspace-loading">
                                    <span class="icon arrow-path" aria-hidden="true" />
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
    format: musli_web::api::Format,
    ready: bool,
    error: Option<RcError>,
    onclearerror: Callback<()>,
    lang: Locale,
    onsetlang: Callback<Locale>,
    graph: api::GraphConfig,
    session: SessionId,
    onsetsession: Callback<SessionId>,
    onshowtutorial: Callback<()>,
}

/// Which face of the windows menu is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Root,
    Mixers,
    Surfaces,
    SendTo(Made),
}

/// One thing somebody *made*: a mixer, a control surface.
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
struct Words {
    open_hint: &'static str,
    open_test: &'static str,
    color_title: &'static str,
    send_hint: &'static str,
    send_test: &'static str,
    send_title: &'static str,
    back_hint: &'static str,
    forget_hint: &'static str,
    forget_test: &'static str,
    forget_prompt: &'static str,
    forget_cascade: &'static str,
    forget_confirm: &'static str,
}

#[function_component]
fn Toolbar(props: &ToolbarProps) -> Html {
    let l10n = use_ctx::<L10n>();
    let global = use_ctx::<Global>();

    use_changes(|on| global.on_timings(on));
    use_changes(|on| global.on_clock(on));

    let open = use_state(|| false);
    let anchor = use_node_ref();

    let on_open = {
        let open = open.clone();
        use_callback((), move |_, ()| open.set(true))
    };

    let on_close = {
        let open = open.clone();
        use_callback((), move |(), ()| open.set(false))
    };

    let on_clear = {
        let open = open.clone();

        use_callback(props.onclearerror.clone(), move |(), onclearerror| {
            open.set(false);
            onclearerror.emit(());
        })
    };

    let windows = use_ctx::<OpenWindows>();

    let windows_open = use_state(|| false);
    let windows_anchor = use_node_ref();

    let pane = use_state(|| Pane::Root);

    let sent = use_state(|| Option::<(Made, SessionId)>::None);

    let on_windows = {
        let windows_open = windows_open.clone();
        let pane = pane.clone();
        let sent = sent.clone();

        use_callback(*windows_open, move |_: MouseEvent, open| {
            pane.set(Pane::Root);
            sent.set(None);
            windows_open.set(!*open);
        })
    };

    let on_windows_close = {
        let windows_open = windows_open.clone();
        let pane = pane.clone();
        let sent = sent.clone();

        use_callback((), move |(), ()| {
            pane.set(Pane::Root);
            sent.set(None);
            windows_open.set(false);
        })
    };

    let forget = use_state(|| Option::<Made>::None);
    let forget_anchor = use_node_ref();

    let on_show_tutorial = {
        let windows_open = windows_open.clone();

        use_callback(
            props.onshowtutorial.clone(),
            move |_: MouseEvent, onshowtutorial| {
                windows_open.set(false);
                onshowtutorial.emit(());
            },
        )
    };

    let mix_view = use_ctx::<MixView>();
    let surface_view = use_ctx::<SurfaceView>();

    let on_add_mix = {
        let windows_open = windows_open.clone();

        use_callback(
            (windows.clone(), mix_view.clone()),
            move |_: MouseEvent, (windows, mix_view)| {
                windows_open.set(false);
                windows.show(WindowKind::Mix(mix_view.add_view()));
            },
        )
    };

    let on_add_surface = {
        let windows_open = windows_open.clone();

        use_callback(
            (windows.clone(), surface_view.clone()),
            move |_: MouseEvent, (windows, surface_view)| {
                windows_open.set(false);
                windows.show(WindowKind::Surface(surface_view.add_surface()));
            },
        )
    };

    let unmake = use_callback(
        (windows.clone(), mix_view.clone(), surface_view.clone()),
        move |made: Made, (windows, mix_view, surface_view)| match made {
            Made::Mix(id) => {
                windows.close(WindowKind::Mix(id));
                mix_view.remove_view(id);
            }
            Made::Surface(id) => {
                windows.close(WindowKind::Surface(id));
                surface_view.remove_surface(id);
            }
        },
    );

    // Deliberately not memoized: `Confirm`'s anchor popover only measures itself
    // in `rendered()` when its props compare unequal to the last render, and the
    // very first measurement can race the anchor's ref being attached. A fresh
    // `Callback` identity every render is what gives it another try.
    let on_forget = {
        let forget = forget.clone();
        let unmake = unmake.clone();

        Callback::from(move |(): ()| {
            if let Some(&made) = forget.as_ref() {
                unmake.emit(made);
            }

            forget.set(None);
        })
    };

    let on_forget_cancel = {
        let forget = forget.clone();
        Callback::from(move |(): ()| forget.set(None))
    };

    let window_row = |icon: &'static str,
                      label: &'static str,
                      hint: &'static str,
                      active: bool,
                      onclick: Callback<MouseEvent>| {
        html! {
            <MenuItem
                {active}
                pressed={active}
                title={l10n.text(hint)}
                test={hint}
                {onclick}
            >
                <span class={classes!("icon", "menu-glyph", icon)} />
                <span class="fill">{l10n.text(label)}</span>
            </MenuItem>
        }
    };

    let help_row = {
        let on_show_tutorial = on_show_tutorial.clone();
        use_memo(on_show_tutorial.clone(), move |on_show_tutorial| {
            window_row(
                "book-open",
                "windows-help",
                "toolbar-help",
                false,
                on_show_tutorial.clone(),
            )
        })
    };

    // A window's row is memoized on its own onclick and open state, not just
    // built fresh: MenuItem's `children: Html` carries a fresh NodeRef every
    // render, so it can never compare equal on its own - stabilizing the
    // callback alone changes nothing unless the row's whole Html is memoized
    // against it, the way each `use_memo` below does. A hook has to be called
    // directly in the component body for the same reason a loop or an `if`
    // cannot hold one - a local macro's expansion is invisible to
    // `#[function_component]`'s own scan for them, so each entry is written
    // out rather than generated.
    let entry_tracks = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Tracks);
            })
        };

        let open = windows.showing(WindowKind::Tracks);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Tracks.icon(),
                "window-tracks",
                "toolbar-tracks",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_routing = {
        let id = WindowKind::Routing(RoutingFilter::default());

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-routing",
                "toolbar-routing",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_rules = {
        let id = WindowKind::Rules(RulesFilter::All);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-rules",
                "toolbar-rules",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_controllers = {
        let id = WindowKind::Controllers(None);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-controllers",
                "toolbar-controllers",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_midi = {
        let id = WindowKind::Midi(None);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-midi",
                "toolbar-midi",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_midi_monitor = {
        let id = WindowKind::MidiMonitor(None);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-midi-monitor",
                "toolbar-midi-monitor",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_inspector = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Inspector);
            })
        };

        let open = windows.showing(WindowKind::Inspector);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Inspector.icon(),
                "window-inspector",
                "toolbar-inspector",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_raw = {
        let id = WindowKind::Raw(api::RawTarget::Global);

        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(id);
            })
        };

        let open = windows.showing(id);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                id.icon(),
                "window-raw",
                "toolbar-raw",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_logs = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Logs);
            })
        };

        let open = windows.showing(WindowKind::Logs);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Logs.icon(),
                "window-logs",
                "toolbar-logs",
                *open,
                onclick.clone(),
            )
        })
    };

    let entry_settings = {
        let onclick = {
            let windows = windows.clone();
            let windows_open = windows_open.clone();

            use_callback((), move |_: MouseEvent, ()| {
                windows_open.set(false);
                windows.show(WindowKind::Settings);
            })
        };

        let open = windows.showing(WindowKind::Settings);

        use_memo((onclick.clone(), open), move |(onclick, open)| {
            window_row(
                WindowKind::Settings.icon(),
                "window-settings",
                "toolbar-settings",
                *open,
                onclick.clone(),
            )
        })
    };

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
            <menu-identity>
                <MenuItem
                    class="fill"
                    test={words.open_test}
                    title={l10n.text(words.open_hint)}
                    onclick={onopen}
                >
                    <span class={classes!("icon", "menu-glyph", made.icon())} />
                    <Swatch color={color} label={name.clone()} />
                    <span class="fill">{name}</span>
                </MenuItem>
                <ColorInput
                    value={chosen}
                    auto={color}
                    title={l10n.text(words.color_title)}
                    onchange={oncolor} />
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
            </menu-identity>
        }
    };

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

        let list = if mix_view.listed().is_empty() {
            html! { <menu-note>{l10n.text("mixers-none")}</menu-note> }
        } else {
            html! { <menu-group>{for rows}</menu-group> }
        };

        html! {
            <>
                <menu-group>{back_row(Pane::Root, "toolbar-windows-back")}</menu-group>
                <separator />
                {list}

                <separator />
                <menu-group>
                    {window_row(
                        "plus",
                        "mixers-add-action",
                        "toolbar-add-mix",
                        false,
                        on_add_mix.clone(),
                    )}
                </menu-group>
            </>
        }
    };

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
            html! { <menu-note>{l10n.text("surfaces-none")}</menu-note> }
        } else {
            html! { <menu-group>{for rows}</menu-group> }
        };

        html! {
            <>
                <menu-group>{back_row(Pane::Root, "toolbar-windows-back")}</menu-group>
                <separator />
                {list}

                <separator />
                <menu-group>
                    {window_row(
                        "plus",
                        "surfaces-add-action",
                        "toolbar-add-surface",
                        false,
                        on_add_surface.clone(),
                    )}
                </menu-group>
            </>
        }
    };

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

                        let on_landed = Callback::from(move |landed: bool| {
                            if !landed {
                                return;
                            }

                            if keep {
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

                let dead = value.is_none().then_some("disabled");

                html! {
                    <menu-identity key={session_id}>
                        <span class="fill session-identity" style={session.style.port_style()}>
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
                    </menu-identity>
                }
            })
            .collect::<Vec<_>>();

        let list = if rows.is_empty() {
            html! { <menu-note>{l10n.text("send-none")}</menu-note> }
        } else {
            html! { <menu-group>{for rows}</menu-group> }
        };

        html! {
            <>
                <menu-group>{back_row(made.pane(), words.back_hint)}</menu-group>
                <separator />
                <menu-note>{l10n.text("send-hint")}</menu-note>
                {list}
            </>
        }
    };

    let run_row = |icon: &'static str,
                   label: &'static str,
                   hint: &'static str,
                   onclick: Callback<MouseEvent>| {
        html! {
            <MenuItem
                title={l10n.text(hint)}
                test={hint}
                opens=true
                {onclick}
            >
                <span class={classes!("icon", "menu-glyph", icon)} />
                <span class="fill">{l10n.text(label)}</span>
                <span class="icon menu-glyph chevron-right" />
            </MenuItem>
        }
    };

    let entry_run_mixers = {
        let onclick = {
            let pane = pane.clone();
            use_callback((), move |_: MouseEvent, ()| pane.set(Pane::Mixers))
        };

        use_memo(onclick.clone(), move |onclick| {
            run_row(
                WindowKind::Mix(FIRST_VIEW).icon(),
                "windows-mix",
                "toolbar-mixers",
                onclick.clone(),
            )
        })
    };

    let entry_run_surfaces = {
        let onclick = {
            let pane = pane.clone();
            use_callback((), move |_: MouseEvent, ()| pane.set(Pane::Surfaces))
        };

        use_memo(onclick.clone(), move |onclick| {
            run_row(
                WindowKind::Surface(SurfaceId::EMPTY).icon(),
                "windows-surface",
                "toolbar-surfaces",
                onclick.clone(),
            )
        })
    };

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
            "bars-3",
            l10n.text("windows-prompt"),
            l10n.text("windows-hint"),
            html! {
                <>
                    <menu-label>{l10n.text("windows-desk")}</menu-label>
                    <menu-group>
                        {(*entry_run_mixers).clone()}
                        {(*entry_run_surfaces).clone()}
                        {(*entry_tracks).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-routing")}</menu-label>
                    <menu-group>
                        {(*entry_routing).clone()}
                        {(*entry_rules).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-control")}</menu-label>
                    <menu-group>
                        {(*entry_controllers).clone()}
                        {(*entry_midi).clone()}
                        {(*entry_midi_monitor).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-underneath")}</menu-label>
                    <menu-group>
                        {(*entry_inspector).clone()}
                        {(*entry_raw).clone()}
                        {(*entry_logs).clone()}
                    </menu-group>
                    <menu-label>{l10n.text("windows-about")}</menu-label>
                    <menu-group>
                        {(*entry_settings).clone()}
                        {(*help_row).clone()}
                    </menu-group>
                </>
            },
        ),
    };

    let (icon, icon_color, title) = if props.connected {
        ("signal", "success", l10n.text("toolbar-connected"))
    } else {
        ("signal-slash", "danger", l10n.text("toolbar-disconnected"))
    };

    let dsp = props.ready.then(|| {
        let t = global.timings().borrow();

        let total = t.health.total();

        let load = Load::new(&t, &global.clock().borrow());

        let (color, title) = match (load, total) {
            (Some(load), _) if load.band() == Band::Over => (
                Band::Over.text(),
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-over",
                    &args([("percent", load.percent()), ("budget", load.budget())]),
                )),
            ),
            (_, 1..) => (
                "text-danger",
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-glitches",
                    &args([("count", total.to_string())]),
                )),
            ),
            (Some(load), _) if load.band() == Band::Tight => (
                Band::Tight.text(),
                AttrValue::from(l10n.msg(
                    "toolbar-dsp-tight",
                    &args([("percent", load.percent()), ("budget", load.budget())]),
                )),
            ),
            _ => ("text-success", l10n.text("toolbar-dsp-open")),
        };

        let ondsp = {
            let windows = windows.clone();
            Callback::from(move |_: MouseEvent| windows.toggle_window(WindowKind::Dsp))
        };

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

            <ClockStatus config={props.graph} />
            {dsp}

            <TransportBar ready={props.ready} class="toolbar-transport" shortcuts={true} />
            <span
                ref={windows_anchor.clone()}
                class="icon clickable bars-3"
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

            <span class="toolbar-end">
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

    // Exempt from the panic ban: this runs once, before `App` mounts anything,
    // so there is no live signal or in-progress gesture to lose - the failure
    // this reports (a global subscriber already installed) means `main` ran
    // more than once, which nothing past this line could render correctly
    // anyway.
    if let Err(error) = tracing::subscriber::set_global_default(
        Registry::default().with(WASMLayer::new(config.build())),
    ) {
        panic!("Failed to set logger: {error:?}");
    }

    tracing::info!("Started up");
    yew::Renderer::<App>::new().render();
}
