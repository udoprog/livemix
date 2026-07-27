mod components;
mod e2e;
mod error;
mod gain;
mod knob;
mod l10n;
mod session;
mod state;
mod ui;
mod wheel;

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use api::{BusId, Direction, PortId, SessionId};
use musli_web::web03::prelude::*;
use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use yew::prelude::*;
use yew_router::prelude::*;

use crate::error::{Error, ErrorSink, Message, RcError};
use crate::l10n::{L10n, Locale, args};
use crate::state::{Change, Entry, GlobalHealth, GlobalTimings, Listener, use_changes};
use crate::ui::{
    ContextMenu, ErrorBox, LanguageSelector, OpenWindows, SessionSelector, WindowId, WindowManager,
};

use self::components::{
    Band, ClockStatus, DspModal, GraphLinks, Load, MeterConfig, MixConfig, MixView, NavExtra,
    NavLink, Routing,
};
pub(crate) use self::state::{Fader, Global, GlobalSamples, Port};

#[derive(Routable, Clone, Debug, PartialEq)]
pub(crate) enum Route {
    #[at("/")]
    Mix,
    #[at("/mix/:bus_id")]
    MixBus { bus_id: BusId },
    #[at("/routing")]
    Routing,
    #[at("/graph/inputs")]
    GraphInputs,
    #[at("/graph/outputs")]
    GraphOutputs,
    #[at("/routing/:direction/:port_id")]
    PortRouting {
        direction: Direction,
        port_id: PortId,
    },
    #[at("/routing/bus/:bus_id")]
    BusRouting { bus_id: BusId },
    #[not_found]
    #[at("/404")]
    NotFound,
}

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
    /// Open a window that is opened by a press, or close it if it is already
    /// open. Naming an effect opens its window on that effect and never closes
    /// it.
    ToggleWindow((WindowId, Option<api::PluginId>)),
    /// Replace the open windows with the set restored from the layout.
    SetOpenWindows(Rc<BTreeSet<WindowId>>),
    /// An application-level setting moved, from wherever. Which one is not
    /// worth distinguishing: the three kept decoded here are read back out of
    /// the model together.
    ConfigChanged,
    /// Change what the mixer is showing, and remember it.
    SetMixConfig(MixConfig),
    /// Unlock or lock the mixer for rearranging.
    SetEditing(bool),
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
    Plugins(Change<api::ChainHost>),
    /// The graph outside livemix: links, the ports they reach, which are live.
    Graph,
    ControlGroups,
    Sessions,
    Config(Change<String>),
    Clock,
    Autostart,
    Timings,
}

impl Changed {
    fn of(event: &api::StateEvent) -> Self {
        match event {
            api::StateEvent::Connected | api::StateEvent::Started => Changed::Everything,
            api::StateEvent::PortUpdated(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::PortRemoved(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::PortConfigUpdated(e) => Changed::Port(Change::One(e.port_id)),
            api::StateEvent::BusUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusRemoved(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusConfigUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusInputUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::BusOutputUpdated(e) => Changed::Bus(Change::One(e.bus_id)),
            api::StateEvent::PortsOrdered(..) | api::StateEvent::BusesOrdered(..) => Changed::Order,
            api::StateEvent::PluginUpdated(e) => Changed::Plugins(Change::One(e.host)),
            api::StateEvent::PluginRemoved(e) => Changed::Plugins(Change::One(e.host)),
            api::StateEvent::ConfigUpdated(e) => Changed::Config(Change::One(e.key.clone())),
            api::StateEvent::SessionUpdated(..)
            | api::StateEvent::SessionConfigUpdated(..)
            | api::StateEvent::SessionRemoved(..)
            | api::StateEvent::SessionJoined(..)
            | api::StateEvent::SessionsPresence(..) => Changed::Sessions,
            api::StateEvent::ControlGroupCreated(..)
            | api::StateEvent::ControlGroupUpdated(..)
            | api::StateEvent::ControlTargetRemoved(..) => Changed::ControlGroups,
            api::StateEvent::GraphLinkUpdated(..)
            | api::StateEvent::GraphLinkRemoved(..)
            | api::StateEvent::ExternalPortDiscovered(..)
            | api::StateEvent::ExternalPortRemoved(..)
            | api::StateEvent::RuntimeLinksUpdated(..) => Changed::Graph,
            api::StateEvent::GraphClockUpdated(..) => Changed::Clock,
            api::StateEvent::AutostartUpdated(..) => Changed::Autostart,
            api::StateEvent::TimingsUpdated(..) => Changed::Timings,
        }
    }

    /// Wake whoever is watching the part that moved.
    fn emit(self, global: &Global) {
        match self {
            Changed::Everything => {
                global.port_changed(Change::All);
                global.order_changed();
                global.bus_changed(Change::All);
                global.plugins_changed(Change::All);
                global.graph_changed();
                global.control_groups_changed();
                global.sessions_changed();
                global.config_changed(Change::All);
                global.clock_changed();
                global.autostart_changed();
                global.timings_changed();
            }
            Changed::Port(change) => global.port_changed(change),
            Changed::Order => global.order_changed(),
            Changed::Bus(change) => global.bus_changed(change),
            Changed::Plugins(change) => global.plugins_changed(change),
            Changed::Graph => global.graph_changed(),
            Changed::ControlGroups => global.control_groups_changed(),
            Changed::Sessions => global.sessions_changed(),
            Changed::Config(change) => global.config_changed(change),
            Changed::Clock => global.clock_changed(),
            Changed::Autostart => global.autostart_changed(),
            Changed::Timings => global.timings_changed(),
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
    config: Listener<Change<String>>,
    open: bool,
    ready: bool,
    bump_when_ready: bool,
    error: Option<RcError>,
    global: Global,
    samples: GlobalSamples,
    /// The active language, shared with every component through context.
    l10n: L10n,
    /// Where components send errors they cannot handle; shared through context.
    errors: ErrorSink,
    onclearerror: Callback<()>,
    onsetlang: Callback<Locale>,
    /// Which of the windows that are opened by a press are open. View state, so
    /// it lives here rather than in the shared model: the mixer and the status
    /// bar open them and the window manager renders them, and this is what all
    /// of them see.
    open_windows: Rc<BTreeSet<WindowId>>,
    /// Advances only for user-visible open/close actions. Layout restoration
    /// and reconnect synchronization replace `open_windows` without advancing
    /// it, so the window manager does not write transient state back.
    open_windows_revision: u64,
    /// The effect a window was last opened onto, from a double-click on the
    /// strip that owns it.
    plugin_focus: Option<(api::ChainHost, api::PluginId)>,
    /// How every meter behaves, decoded once here rather than in each of the
    /// dozens of meters on screen, and handed down through context.
    meters: MeterConfig,
    /// What livemix asks of the graph clock. Decoded here for the same reason as
    /// the meters: the settings page that edits it and the status bar that picks
    /// a size off it are not the place it is kept.
    graph: api::GraphConfig,
    /// What the mixer is showing. Decoded here because it is a stored setting
    /// like the others, and handed down so the surface and its toolbar are
    /// looking at one value rather than at a copy each.
    mix: MixConfig,
    /// Whether the mixer is unlocked for rearranging. Deliberately not
    /// persisted: a mode that outlives the session it was needed in is a mode
    /// nobody remembers turning on.
    editing: bool,
    /// The session this browser is looking through. Remembered locally and
    /// asked for on every connect; the server is what confirms it, so this only
    /// moves when a `SessionJoined` says it has.
    session: SessionId,
}

impl App {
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
    /// is never reported back to it — the server stamps every report with the
    /// channel that caused it and a client drops its own. A local write and
    /// somebody else's therefore have to arrive by the same door, or the surface
    /// that made one of them is the only place it never reaches.
    fn reload_configs(&mut self) -> bool {
        let (meters, graph) = {
            let configs = self.global.configs().borrow();

            (
                configs
                    .get(MeterConfig::KEY)
                    .and_then(|payload| MeterConfig::decode(payload))
                    .unwrap_or_default(),
                configs
                    .get(api::GraphConfig::KEY)
                    .and_then(|payload| api::GraphConfig::decode(payload))
                    .unwrap_or_default(),
            )
        };

        // Which strips are on show is one person's view of a mixer everyone is
        // sharing, so it is the one of the three kept per session.
        let mix = self
            .global
            .session_configs()
            .borrow()
            .get(MixConfig::KEY)
            .and_then(|payload| MixConfig::decode(payload))
            .unwrap_or_default();

        let changed = self.meters != meters || self.graph != graph || self.mix != mix;

        self.meters = meters;
        self.graph = graph;
        self.mix = mix;
        changed
    }

    /// Close a host's editor when that host no longer exists.
    fn close_plugin_window(&mut self, host: api::ChainHost) {
        let mut open = (*self.open_windows).clone();

        if open.remove(&WindowId::Plugins(host)) {
            self.open_windows = Rc::new(open);
            self.open_windows_revision = self.open_windows_revision.wrapping_add(1);
        }
    }
}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let service = ws::connect(ws::Connect::location("ws"))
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

        Self {
            service,
            open_channel: ws::Request::default(),
            state_listener,
            state_update,
            output_samples,
            spectra,
            config,
            open: matches!(state_current, ws::State::Open),
            ready: false,
            bump_when_ready: false,
            error: None,
            global,
            samples: GlobalSamples::new(),
            l10n: L10n::new(l10n::load()),
            errors,
            onclearerror: link.callback(|()| Msg::ClearError),
            onsetlang: link.callback(Msg::SetLang),
            open_windows: Rc::new(BTreeSet::new()),
            open_windows_revision: 0,
            plugin_focus: None,
            meters: MeterConfig::default(),
            graph: api::GraphConfig::default(),
            mix: MixConfig::default(),
            editing: false,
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
                    self.ready = false;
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
                // top of it — the whole reason the model owns every mutation.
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
                        self.global.graph_links().borrow_mut().clear();
                        self.global.external_ports().borrow_mut().clear();
                        self.global.runtime_links().borrow_mut().clear();
                        self.global.plugins().borrow_mut().clear();
                        // Hosts are re-announced after a reconnect. Do not
                        // leave windows pointing at the previous graph while
                        // that happens. The whole set goes, not just those
                        // windows: the layout is re-announced too, and it is
                        // what puts them all back.
                        self.open_windows = Rc::new(BTreeSet::new());
                        self.ready = false;

                        // Nothing about a session is sent until one is asked
                        // for, so this is what makes the surface appear at all,
                        // on a first connect and on every reconnect alike.
                        self.join(self.session);
                    }
                    api::StateEvent::Started => {
                        self.ready = true;

                        // Everything that arrived before this was applied to the
                        // model without waking anybody, because nothing should
                        // redraw against a half-stated model. `Started` reports
                        // as every part having changed, which is what puts the
                        // surface up.
                        if self.bump_when_ready {
                            self.samples.bump();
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

                        let host = api::ChainHost::Port { id: port_id };
                        self.global.plugins().borrow_mut().remove_host(host);
                        self.close_plugin_window(host);
                    }
                    api::StateEvent::PortUpdated(api::PortUpdatedEvent {
                        direction,
                        port_id,
                        order,
                        kind,
                        gain,
                        trim,
                        balance,
                        mute,
                        solo,
                        analyze,
                        meter,
                    }) => match self.global.ports().borrow_mut().entry(port_id) {
                        Entry::Occupied(e) => {
                            let port = e.into_mut();

                            // Control state is re-stated in bulk on every knob
                            // change anywhere, so most of what arrives here
                            // already matches. Re-rendering the surface for it
                            // would fight whichever control is being turned.
                            if port.direction == direction
                                && port.order == order
                                && port.kind == kind
                                && port.analyze == analyze
                                && port.meter == meter
                                && port.trim == trim
                                && port.balance == balance
                                && port.fader == (Fader { gain, mute, solo })
                            {
                                return false;
                            }

                            port.direction = direction;
                            port.order = order;
                            port.kind = kind;
                            port.analyze = analyze;
                            port.meter = meter;
                            port.trim = trim;
                            port.balance = balance;
                            port.fader = Fader { gain, mute, solo };
                        }
                        Entry::Vacant(e) => {
                            // Name, channel and colours follow as their own
                            // events, so a fresh port starts at its defaults.
                            e.insert(Port {
                                direction,
                                id: port_id,
                                order,
                                name: String::new(),
                                channel: api::Channel::default(),
                                kind,
                                style: api::Style::default(),
                                analyze,
                                meter,
                                trim,
                                balance,
                                fader: Fader { gain, mute, solo },
                            });
                        }
                    },
                    api::StateEvent::BusUpdated(api::BusUpdatedEvent {
                        bus_id,
                        order,
                        kind,
                        gain,
                        balance,
                        mute,
                        solo,
                        meter,
                        analyze,
                    }) => match self.global.buses().borrow_mut().entry(bus_id) {
                        Entry::Occupied(e) => {
                            let b = e.into_mut();

                            if b.fader == (Fader { gain, mute, solo })
                                && b.order == order
                                && b.kind == kind
                                && b.balance == balance
                                && b.meter == meter
                                && b.analyze == analyze
                            {
                                return false;
                            }

                            b.kind = kind;
                            b.order = order;
                            b.balance = balance;
                            b.meter = meter;
                            b.analyze = analyze;
                            b.fader = Fader { gain, mute, solo };
                        }
                        Entry::Vacant(e) => {
                            // Name and colours follow as their own events.
                            e.insert(state::Bus {
                                id: bus_id,
                                order,
                                name: String::new(),
                                style: api::Style::default(),
                                kind,
                                meter,
                                analyze,
                                balance,
                                fader: Fader { gain, mute, solo },
                                inputs: HashMap::new(),
                                outputs: HashMap::new(),
                            });
                        }
                    },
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
                        let host = api::ChainHost::Bus { id: bus_id };
                        self.global.plugins().borrow_mut().remove_host(host);
                        self.close_plugin_window(host);
                    }
                    api::StateEvent::PluginUpdated(api::PluginUpdatedEvent {
                        host,
                        id,
                        kind,
                        insertion,
                        order,
                        enabled,
                        settings,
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
                            },
                        ) {
                            return false;
                        }
                    }
                    api::StateEvent::PluginRemoved(api::PluginRemovedEvent { host, id }) => {
                        self.global.plugins().borrow_mut().remove(host, id);
                    }
                    api::StateEvent::ConfigUpdated(api::ConfigUpdatedEvent {
                        key,
                        payload,
                        scope,
                    }) => {
                        // Kept apart so that leaving a session can drop
                        // everything it was showing without having to know
                        // which of the settings were its.
                        match scope {
                            api::ConfigScope::Global => {
                                self.global.configs().borrow_mut().insert(key, payload);
                            }
                            api::ConfigScope::Session => {
                                self.global
                                    .session_configs()
                                    .borrow_mut()
                                    .insert(key, payload);
                            }
                        }

                        // Read back out of the store rather than off the event,
                        // so a change reported from elsewhere and one made here
                        // land by the same door. See `reload_configs`.
                        _ = self.reload_configs();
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
                        // Everything this session is showing arrives right
                        // behind this, so what the last one was showing goes
                        // now: a setting the new session never stored has to
                        // read as its default rather than as what was there.
                        self.global.session_configs().borrow_mut().clear();
                        self.mix = MixConfig::default();

                        self.session = session_id;
                        session::store(session_id);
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

                        let input = state::BusInput {
                            enabled,
                            fader: Fader { gain, mute, solo },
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
                        count,
                        min,
                        max,
                        health,
                    }) => {
                        *self.global.timings().borrow_mut() = GlobalTimings {
                            sum,
                            count,
                            min,
                            max,
                            health: GlobalHealth {
                                input_xruns: health.input_xruns,
                                output_xruns: health.output_xruns,
                                input_size_mismatch: health.input_size_mismatch,
                                output_size_mismatch: health.output_size_mismatch,
                                output_stalled: health.output_stalled,
                                output_inactive: health.output_inactive,
                            },
                        };
                    }
                    api::StateEvent::GraphClockUpdated(clock) => {
                        *self.global.clock().borrow_mut() = clock;
                    }
                    api::StateEvent::AutostartUpdated(autostart) => {
                        *self.global.autostart().borrow_mut() = autostart;
                    }
                    api::StateEvent::ControlGroupCreated(api::ControlGroupCreatedEvent {
                        group_id,
                        target,
                    }) => {
                        self.global
                            .control_groups()
                            .borrow_mut()
                            .create_group(group_id, target);
                    }
                    api::StateEvent::ControlGroupUpdated(api::ControlGroupUpdatedEvent {
                        group_id,
                        target,
                        action,
                    }) => {
                        let mut control_groups = self.global.control_groups().borrow_mut();

                        match action {
                            api::ControlGroupAction::Assign => {
                                control_groups.assign_to_control_group(group_id, target)
                            }
                            api::ControlGroupAction::Unassign => {
                                control_groups.unassign_from_control_group(group_id, target)
                            }
                        }
                    }
                    api::StateEvent::ControlTargetRemoved(api::ControlTargetRemovedEvent {
                        target,
                    }) => {
                        self.global
                            .control_groups()
                            .borrow_mut()
                            .remove_target_from_all_groups(target);
                    }
                    api::StateEvent::GraphLinkUpdated(api::GraphLinkUpdatedEvent {
                        id,
                        port,
                        channel,
                        direction: _,
                        node_name,
                        port_name,
                        object_path: _,
                        enabled: _,
                    }) => {
                        self.global.graph_links().borrow_mut().insert(
                            id,
                            state::GraphLink {
                                port,
                                channel,
                                node_name,
                                port_name,
                            },
                        );
                    }
                    api::StateEvent::GraphLinkRemoved(api::GraphLinkRemovedEvent { id }) => {
                        self.global.graph_links().borrow_mut().remove(&id);
                    }
                    api::StateEvent::ExternalPortDiscovered(api::ExternalPortEvent {
                        node_name,
                        node_label,
                        port_name,
                        direction,
                        object_path,
                    }) => {
                        self.global.external_ports().borrow_mut().insert(
                            (node_name.clone(), port_name.clone()),
                            state::ExternalPort {
                                node_name,
                                node_label,
                                port_name,
                                direction,
                                object_path,
                            },
                        );
                    }
                    api::StateEvent::ExternalPortRemoved(api::ExternalPortEvent {
                        node_name,
                        port_name,
                        ..
                    }) => {
                        self.global
                            .external_ports()
                            .borrow_mut()
                            .remove(&(node_name, port_name));
                    }
                    api::StateEvent::RuntimeLinksUpdated(api::RuntimeLinksEvent { links }) => {
                        *self.global.runtime_links().borrow_mut() = links
                            .into_iter()
                            .map(|rl| state::RuntimeLink {
                                graph_link: rl.graph_link,
                                node_id: rl.node_id,
                                node_label: rl.node_label,
                                active: rl.active,
                            })
                            .collect();
                    }
                }

                // The model has been changed above; this is what wakes whoever
                // reads the part of it that moved. Nothing is woken before the
                // server has finished stating everything.

                if self.ready {
                    changed.emit(&self.global);
                }

                // Rendering is a listener's business now, so this message never
                // redraws the app on its own account.
                false
            }
            Msg::OutputSamples(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::OutputSamples(Ok(packet)) => {
                let api::SamplesBody { samples, plugins } = match packet.decode_event() {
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

                if self.ready {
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

                if self.ready {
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
            Msg::ToggleWindow((id, focus)) => {
                let mut open = (*self.open_windows).clone();

                // A press that named an effect has asked to see it, so it opens
                // the window rather than toggling one shut.
                if focus.is_some() {
                    open.insert(id);
                } else if !open.remove(&id) {
                    open.insert(id);
                }

                self.plugin_focus = match (id, focus) {
                    (WindowId::Plugins(host), Some(plugin_id)) => Some((host, plugin_id)),
                    _ => None,
                };

                self.open_windows = Rc::new(open);
                self.open_windows_revision = self.open_windows_revision.wrapping_add(1);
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
            Msg::SetMixConfig(mix) => {
                if self.mix == mix {
                    return false;
                }

                self.mix = mix;

                // Kept where the rest of the application's settings are, so the
                // surface comes back the way it was left rather than the way it
                // ships. Against the session rather than the machine: what is on
                // show is one person's view of a mixer everyone is sharing.
                match mix.encode() {
                    Ok(payload) => {
                        self.global
                            .set_config(MixConfig::KEY, payload, MixConfig::SCOPE);
                    }
                    Err(error) => {
                        self.error =
                            Some(RcError::from(Error::new(Message::UpdatingConfig, error)));
                    }
                }

                true
            }
            Msg::SetEditing(editing) => {
                if self.editing == editing {
                    return false;
                }

                self.editing = editing;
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

    fn view(&self, ctx: &Context<Self>) -> Html {
        let ready = self.ready;
        let link = ctx.link().clone();
        let l10n = self.l10n.clone();

        let onwebsocketerror = link.callback(|error| Msg::WebSocketError(error));

        let switch = Callback::from(move |route: Route| -> Html {
            let onwebsocketerror = onwebsocketerror.clone();
            let l10n = l10n.clone();

            // The mixer is a window rather than a page: it is docked, moved and
            // popped out like everything else on the surface, so the window
            // manager renders it and the route only says which mixer it is
            // showing. There is no `main` at all on those routes — an empty one
            // would still be a column between the two docks.
            let content = match route {
                Route::Mix | Route::MixBus { .. } => return html!(),
                Route::Routing => html! {
                    <Routing {ready} {onwebsocketerror} />
                },
                Route::GraphInputs => html! {
                    <GraphLinks {ready} direction={Direction::Input} {onwebsocketerror} />
                },
                Route::GraphOutputs => html! {
                    <GraphLinks {ready} direction={Direction::Output} {onwebsocketerror} />
                },
                Route::PortRouting { direction, port_id } => {
                    let (filter_from, filter_to) = match direction {
                        Direction::Input => (port_id, PortId::EMPTY),
                        Direction::Output => (PortId::EMPTY, port_id),
                    };

                    html! {
                        <Routing {ready} {filter_from} {filter_to} {onwebsocketerror} />
                    }
                }
                Route::BusRouting { bus_id } => {
                    html! {
                        <Routing {ready} filter_bus={bus_id}  {onwebsocketerror} />
                    }
                }
                Route::NotFound => {
                    html! {
                        <div id="content" class="page banner danger">{l10n.text("not-found")}</div>
                    }
                }
            };

            html! { <main>{content}</main> }
        });

        let open_windows = OpenWindows::new(
            self.open_windows.clone(),
            self.open_windows_revision,
            self.plugin_focus,
            ctx.link().callback(Msg::ToggleWindow),
            ctx.link().callback(Msg::SetOpenWindows),
        );

        let mix_view = MixView::new(
            self.mix,
            self.editing,
            ctx.link().callback(Msg::SetMixConfig),
            ctx.link().callback(Msg::SetEditing),
        );

        html! {
            <ContextProvider<Global> context={self.global.clone()}>
                <ContextProvider<GlobalSamples> context={self.samples.clone()}>
                    <ContextProvider<MeterConfig> context={self.meters}>
                    <ContextProvider<ErrorSink> context={self.errors.clone()}>
                    <ContextProvider<OpenWindows> context={open_windows}>
                    <ContextProvider<MixView> context={mix_view}>
                    <ContextProvider<L10n> context={self.l10n.clone()}>
                        <BrowserRouter>
                            <section class="container">
                                <nav>
                                    <section class="nav-items">
                                        <NavLink to={Route::Mix}>{self.l10n.text("nav-mix")}</NavLink>
                                        <NavLink to={Route::Routing}>{self.l10n.text("nav-routing")}</NavLink>
                                        <NavLink to={Route::GraphInputs}>{self.l10n.text("nav-inputs")}</NavLink>
                                        <NavLink to={Route::GraphOutputs}>{self.l10n.text("nav-outputs")}</NavLink>
                                        <NavExtra />
                                    </section>
                                </nav>

                                <StatusBar
                                    connected={self.open}
                                    {ready}
                                    error={self.error.clone()}
                                    onclearerror={self.onclearerror.clone()}
                                    lang={self.l10n.lang()}
                                    onsetlang={self.onsetlang.clone()}
                                    graph={self.graph}
                                    session={self.session}
                                    onsetsession={ctx.link().callback(Msg::JoinSession)}
                                />

                                // The routed page sits between the two docks, so
                                // it is handed to the manager rather than placed
                                // beside it: the workspace is one row, and what
                                // shares it has to be laid out together.
                                <WindowManager
                                    meters={self.meters}
                                    graph={self.graph}
                                    session={self.session}
                                    {ready}
                                    onwebsocketerror={ctx.link().callback(Msg::WebSocketError)}
                                >
                                    <Switch<Route> render={switch} />
                                </WindowManager>
                            </section>
                        </BrowserRouter>
                    </ContextProvider<L10n>>
                    </ContextProvider<MixView>>
                    </ContextProvider<OpenWindows>>
                    </ContextProvider<ErrorSink>>
                    </ContextProvider<MeterConfig>>
                </ContextProvider<GlobalSamples>>
            </ContextProvider<Global>>
        }
    }
}

#[derive(Properties, PartialEq)]
struct StatusBarProps {
    connected: bool,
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
}

#[function_component]
fn StatusBar(props: &StatusBarProps) -> Html {
    let l10n = use_context::<L10n>().expect("Expected l10n in context");
    let global = use_context::<Global>().expect("Expected global in context");

    // The status bar reads the DSP load and the clock it is judged against.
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

    // The DSP dialog's open state, and a baseline snapshot: "reset" records the
    // current cumulative totals as the baseline so the displayed counters are
    // events *since* the reset. The baseline is kept out here rather than in the
    // dialog because closing the dialog must not undo a reset, and because the
    // count beside the indicator is drawn from it too.
    let dsp_open = use_state(|| false);
    let health_baseline = use_state(GlobalHealth::default);

    let on_dsp_toggle = {
        let dsp_open = dsp_open.clone();
        Callback::from(move |_| dsp_open.set(!*dsp_open))
    };

    let on_dsp_close = {
        let dsp_open = dsp_open.clone();
        Callback::from(move |()| dsp_open.set(false))
    };

    let on_health_reset = {
        let health_baseline = health_baseline.clone();
        let global = global.clone();
        Callback::from(move |_| {
            health_baseline.set(global.timings().borrow().health);
        })
    };

    let (icon, icon_color, title) = if props.connected {
        ("signal", "success", l10n.text("status-connected"))
    } else {
        ("signal-slash", "danger", l10n.text("status-disconnected"))
    };

    // Cycle times and glitch counters are worth a glance, not a permanent row
    // of numbers across the toolbar. They live behind one indicator, which opens
    // a dialog because there is more to say about them than a popover can hold.
    let dsp = props.ready.then(|| {
        let t = global.timings().borrow();

        // Glitches since the last reset (baseline subtraction).
        let total = t.health.since(&health_baseline).total();

        // Whether the slowest recent cycle is anywhere near the time a cycle has.
        // `None` until both the graph and the DSP have reported: no reading is not
        // the same as a good one, so an unknown load colours the same as a clear
        // one but explains nothing.
        let load = Load::new(&t, &global.clock().borrow());
        let band = load.map(Load::band);

        let modal = (*dsp_open).then(|| {
            html! {
                <DspModal
                    baseline={*health_baseline}
                    on_reset={on_health_reset.clone()}
                    on_close={on_dsp_close.clone()}
                />
            }
        });

        // A DSP that cannot finish inside a cycle is the worst thing this bar can
        // report, worse than the glitches it causes, because it is the reason for
        // them and the thing that can be acted on. So it owns the colour, and the
        // tooltip says what it means rather than leaving red to be guessed at.
        let (color, title) = match (band, total) {
            (Some(Band::Over), _) => {
                let load = load.expect("a band implies a load");

                (
                    Band::Over.text(),
                    l10n.msg(
                        "status-dsp-over",
                        &args([("percent", load.percent()), ("budget", load.budget())]),
                    ),
                )
            }
            (_, 1..) => (
                "text-danger",
                l10n.msg("status-dsp-glitches", &args([("count", total.to_string())])),
            ),
            (Some(Band::Tight), _) => {
                let load = load.expect("a band implies a load");

                (
                    Band::Tight.text(),
                    l10n.msg(
                        "status-dsp-tight",
                        &args([("percent", load.percent()), ("budget", load.budget())]),
                    ),
                )
            }
            _ => ("text-success", l10n.text("status-dsp-open")),
        };

        // The glitch count is the one thing worth surfacing without opening
        // anything, and only when there is something to report: a glitch has to be
        // noticeable from across the room, a clean run needs no number at all.
        html! {
            <>
                <span
                    class={classes!("item-inline", "clickable", color)}
                    {title}
                    onclick={on_dsp_toggle.clone()}
                >
                    <span class="icon cpu-chip" />
                    if total > 0 {
                        <span class="status-count">{total.to_string()}</span>
                    }
                </span>
                {modal}
            </>
        }
    });

    html! {
        <status>
            <span class="item-inline" {title}>
                <span class={classes!("icon", icon, icon_color)} />
            </span>

            if let Some(error) = &props.error {
                <span class="text">{"/"}</span>

                <span
                    ref={anchor.clone()}
                    class="item-inline clickable"
                    title={l10n.text(error.message.key())}
                    onclick={on_open}
                >
                    <span class="icon exclamation-triangle danger" />
                </span>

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

            // Pushed to the far end of the bar: which session this browser is
            // looking through and which language it is reading are choices about
            // this browser, not readings from the running system, so they are
            // kept away from the indicators that are.
            <span class="status-end">
                <SessionSelector current={props.session} onselect={props.onsetsession.clone()} />

                <LanguageSelector current={props.lang} onselect={props.onsetlang.clone()} />
            </span>
        </status>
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
