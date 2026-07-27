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
use crate::state::{Entry, GlobalHealth, GlobalTimings};
use crate::ui::{
    ContextMenu, ErrorBox, LanguageSelector, PluginWindows, SessionSelector, WindowManager,
};

use self::components::{
    Band, ClockConfigModal, DspModal, GraphLinks, Load, MeterConfig, MeterConfigModal, Mix,
    MixConfig, MixView, NavExtra, NavLink, Routing, StartupModal,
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
    /// Open a host's plugin window, or close it if it is already open. Naming
    /// an effect opens it on that effect and never closes it.
    TogglePluginWindow((api::ChainHost, Option<api::PluginId>)),
    /// Replace the open plugin windows with the set restored from the layout.
    SetPluginWindows(Rc<BTreeSet<api::ChainHost>>),
    /// Open or close the global meter settings dialog.
    ToggleMeterConfig(bool),
    /// Open or close the graph clock dialog.
    ToggleClockConfig(bool),
    /// Open or close the startup dialog.
    ToggleStartup(bool),
    /// Change what the mixer is showing, and remember it.
    SetMixConfig(MixConfig),
    /// Unlock or lock the mixer for rearranging.
    SetEditing(bool),
    MixConfigSaved(Result<ws::RawPacket, ws::Error>),
    /// Ask to look through another session. What comes back is a
    /// `SessionJoined`, which is what actually moves this client.
    JoinSession(SessionId),
    SessionJoinSent(Result<ws::RawPacket, ws::Error>),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(error: ws::Error) -> Self {
        Msg::WebSocketError(error)
    }
}

struct App {
    service: ws::Service,
    #[allow(dead_code)]
    state_listener: ws::StateListener,
    #[allow(dead_code)]
    state_update: ws::Listener,
    #[allow(dead_code)]
    output_samples: ws::Listener,
    #[allow(dead_code)]
    spectra: ws::Listener,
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
    /// Which hosts have their plugin window open. View state, so it lives here
    /// rather than in the shared model: the mixer opens one and the window
    /// manager renders it, and this is what both of them see.
    plugin_windows: Rc<BTreeSet<api::ChainHost>>,
    /// Advances only for user-visible open/close actions. Layout restoration
    /// and reconnect synchronization replace `plugin_windows` without advancing
    /// it, so the window manager does not write transient state back.
    plugin_windows_revision: u64,
    /// The effect a window was last opened onto, from a double-click on the
    /// strip that owns it.
    plugin_focus: Option<(api::ChainHost, api::PluginId)>,
    /// How every meter behaves, decoded once here rather than in each of the
    /// dozens of meters on screen, and handed down through context.
    meters: MeterConfig,
    /// Whether the meter settings dialog is open.
    meter_config_open: bool,
    /// What livemix asks of the graph clock. Decoded here for the same reason as
    /// the meters: the dialog that edits it and the status bar that opens it are
    /// not the place it is kept.
    graph: api::GraphConfig,
    /// Whether the graph clock dialog is open.
    clock_config_open: bool,
    /// Whether the startup dialog is open. There is nothing to decode beside it:
    /// autostart is reported by the server rather than stored, so the dialog
    /// reads it off `Global` like the clock's readings.
    startup_open: bool,
    /// What the mixer is showing. Decoded here because it is a stored setting
    /// like the others, and handed down so the surface and its toolbar are
    /// looking at one value rather than at a copy each.
    mix: MixConfig,
    /// Whether the mixer is unlocked for rearranging. Deliberately not
    /// persisted: a mode that outlives the session it was needed in is a mode
    /// nobody remembers turning on.
    editing: bool,
    set_mix: ws::Request,
    /// The session this browser is looking through. Remembered locally and
    /// asked for on every connect; the server is what confirms it, so this only
    /// moves when a `SessionJoined` says it has.
    session: SessionId,
    join_session: ws::Request,
}

impl App {
    /// Ask to look through a session.
    ///
    /// Nothing moves here: the server decides what this client is actually in,
    /// which is what makes a remembered session that no longer exists land on
    /// the default one rather than on nothing at all.
    fn join(&mut self, ctx: &Context<Self>, session_id: SessionId) {
        self.join_session = self
            .service
            .handle()
            .request()
            .body(api::JoinSessionRequest { session_id })
            .on_raw_packet(ctx.link().callback(Msg::SessionJoinSent))
            .send();
    }

    /// Close a host's editor when that host no longer exists.
    fn close_plugin_window(&mut self, host: api::ChainHost) {
        let mut open = (*self.plugin_windows).clone();

        if open.remove(&host) {
            self.plugin_windows = Rc::new(open);
            self.plugin_windows_revision = self.plugin_windows_revision.wrapping_add(1);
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

        Self {
            service,
            state_listener,
            state_update,
            output_samples,
            spectra,
            open: matches!(state_current, ws::State::Open),
            ready: false,
            bump_when_ready: false,
            error: None,
            global: Global::new(),
            samples: GlobalSamples::new(),
            l10n: L10n::new(l10n::load()),
            errors: ErrorSink::new(link.callback(Msg::Error)),
            onclearerror: link.callback(|()| Msg::ClearError),
            onsetlang: link.callback(Msg::SetLang),
            plugin_windows: Rc::new(BTreeSet::new()),
            plugin_windows_revision: 0,
            plugin_focus: None,
            meters: MeterConfig::default(),
            meter_config_open: false,
            graph: api::GraphConfig::default(),
            clock_config_open: false,
            startup_open: false,
            mix: MixConfig::default(),
            editing: false,
            set_mix: ws::Request::default(),
            session: session::load(),
            join_session: ws::Request::default(),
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

                true
            }
            Msg::StateUpdate(Err(error)) => {
                self.error = Some(RcError::from(Error::from(error)));
                true
            }
            Msg::StateUpdate(Ok(packet)) => {
                let event = match packet.decode_event() {
                    Ok(event) => event,
                    Err(error) => {
                        self.error = Some(RcError::from(Error::new(Message::DecodingState, error)));
                        return true;
                    }
                };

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
                        // that happens.
                        self.plugin_windows = Rc::new(BTreeSet::new());
                        self.ready = false;

                        // Nothing about a session is sent until one is asked
                        // for, so this is what makes the surface appear at all,
                        // on a first connect and on every reconnect alike.
                        self.join(ctx, self.session);
                    }
                    api::StateEvent::Started => {
                        self.ready = true;

                        if self.bump_when_ready {
                            self.global.bump();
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
                        // Meter settings are read by every meter on screen, so
                        // they are decoded once here and passed down as a value
                        // rather than re-parsed per meter per frame. A payload
                        // this build cannot read leaves the defaults in place.
                        if key == MeterConfig::KEY {
                            self.meters = MeterConfig::decode(&payload).unwrap_or_default();
                        }

                        // Likewise read once here rather than in the mixer: it is
                        // a stored setting, and this is where stored settings are
                        // decoded and handed down.
                        if key == MixConfig::KEY {
                            self.mix = MixConfig::decode(&payload).unwrap_or_default();
                        }

                        // The one setting the server acts on as well, which is
                        // why its shape is defined in `api` rather than here.
                        if key == api::GraphConfig::KEY {
                            self.graph = api::GraphConfig::decode(&payload).unwrap_or_default();
                        }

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

                // Indicates that interior state has been changed.

                if self.ready {
                    self.global.bump();
                    true
                } else {
                    self.bump_when_ready = true;
                    false
                }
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
            Msg::TogglePluginWindow((host, focus)) => {
                let mut open = (*self.plugin_windows).clone();

                match focus {
                    // A press that named an effect has asked to see it, so it
                    // opens the window rather than toggling one shut.
                    Some(plugin_id) => {
                        open.insert(host);
                        self.plugin_focus = Some((host, plugin_id));
                    }
                    None => {
                        if !open.remove(&host) {
                            open.insert(host);
                        }

                        self.plugin_focus = None;
                    }
                }

                self.plugin_windows = Rc::new(open);
                self.plugin_windows_revision = self.plugin_windows_revision.wrapping_add(1);
                true
            }
            Msg::SetPluginWindows(open) => {
                if self.plugin_windows == open {
                    return false;
                }

                self.plugin_windows = open;
                true
            }
            Msg::ToggleMeterConfig(open) => {
                if self.meter_config_open == open {
                    return false;
                }

                self.meter_config_open = open;
                true
            }
            Msg::ToggleClockConfig(open) => {
                if self.clock_config_open == open {
                    return false;
                }

                self.clock_config_open = open;
                true
            }
            Msg::ToggleStartup(open) => {
                if self.startup_open == open {
                    return false;
                }

                self.startup_open = open;
                true
            }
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
                        self.set_mix = self
                            .service
                            .handle()
                            .request()
                            .body(api::SetConfigRequest {
                                key: MixConfig::KEY.to_owned(),
                                payload,
                                scope: MixConfig::SCOPE,
                            })
                            .on_raw_packet(ctx.link().callback(Msg::MixConfigSaved))
                            .send();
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
            Msg::MixConfigSaved(response) => {
                if let Err(error) = response {
                    self.error = Some(RcError::from(Error::from(error)));
                    return true;
                }

                false
            }
            Msg::JoinSession(session_id) => {
                if self.session == session_id {
                    return false;
                }

                // Remembered here rather than when the server answers, so a
                // reload lands where you asked to be even if the answer has not
                // arrived yet. What is actually shown still waits for it.
                session::store(session_id);
                self.join(ctx, session_id);
                false
            }
            Msg::SessionJoinSent(response) => {
                if let Err(error) = response {
                    self.error = Some(RcError::from(Error::from(error)));
                    return true;
                }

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

            match route {
                Route::Mix => {
                    html! {
                        <Mix {ready} {onwebsocketerror} />
                    }
                }
                Route::MixBus { bus_id } => {
                    html! {
                        <Mix {ready} bus={bus_id} {onwebsocketerror} />
                    }
                }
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
            }
        });

        let plugin_windows = PluginWindows::new(
            self.plugin_windows.clone(),
            self.plugin_windows_revision,
            self.plugin_focus,
            ctx.link().callback(Msg::TogglePluginWindow),
            ctx.link().callback(Msg::SetPluginWindows),
        );

        let mix_view = MixView::new(
            self.mix,
            self.editing,
            ctx.link().callback(Msg::SetMixConfig),
            ctx.link().callback(Msg::SetEditing),
        );

        let meter_config = self.meter_config_open.then(|| {
            html! {
                <MeterConfigModal
                    config={self.meters}
                    on_close={ctx.link().callback(|()| Msg::ToggleMeterConfig(false))} />
            }
        });

        let clock_config = self.clock_config_open.then(|| {
            html! {
                <ClockConfigModal
                    config={self.graph}
                    on_close={ctx.link().callback(|()| Msg::ToggleClockConfig(false))} />
            }
        });

        let startup = self.startup_open.then(|| {
            html! {
                <StartupModal
                    on_close={ctx.link().callback(|()| Msg::ToggleStartup(false))} />
            }
        });

        html! {
            <ContextProvider<Global> context={self.global.clone()}>
                <ContextProvider<GlobalSamples> context={self.samples.clone()}>
                    <ContextProvider<MeterConfig> context={self.meters}>
                    <ContextProvider<ws::Handle> context={self.service.handle()}>
                    <ContextProvider<ErrorSink> context={self.errors.clone()}>
                    <ContextProvider<PluginWindows> context={plugin_windows}>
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
                                    onmeters={ctx.link().callback(|()| Msg::ToggleMeterConfig(true))}
                                    onclock={ctx.link().callback(|()| Msg::ToggleClockConfig(true))}
                                    onstartup={ctx.link().callback(|()| Msg::ToggleStartup(true))}
                                    session={self.session}
                                    onsetsession={ctx.link().callback(Msg::JoinSession)}
                                />

                                <main>
                                    <Switch<Route> render={switch} />
                                </main>

                                <WindowManager onwebsocketerror={ctx.link().callback(Msg::WebSocketError)} />
                                {meter_config}
                                {clock_config}
                                {startup}
                            </section>
                        </BrowserRouter>
                    </ContextProvider<L10n>>
                    </ContextProvider<MixView>>
                    </ContextProvider<PluginWindows>>
                    </ContextProvider<ErrorSink>>
                    </ContextProvider<ws::Handle>>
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
    /// Opens the global meter settings. Meters are on every page, so the way in
    /// belongs somewhere that is too.
    onmeters: Callback<()>,
    /// Opens the graph clock dialog, for the same reason.
    onclock: Callback<()>,
    /// Opens the startup dialog. Absent from the bar entirely on a server that
    /// cannot install itself, since there would be nothing behind it.
    onstartup: Callback<()>,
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

    // Only shown where there is something behind it: a server which cannot
    // install itself has nothing to say about starting at login. Lit when it is
    // on, so the bar answers the question without being opened.
    let startup = {
        let autostart = *global.autostart().borrow();

        autostart.supported.then(|| {
            let color = autostart.enabled.then_some("primary");

            html! {
                <span
                    class="item-inline clickable"
                    title={l10n.text("status-startup")}
                    onclick={props.onstartup.reform(|_: MouseEvent| ())}
                >
                    <span class={classes!("icon", "power", color)} />
                </span>
            }
        })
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

            // What the graph is running is a reading, but it is one with
            // settings behind it, so it opens a dialog rather than a popover.
            <span
                class="item-inline clickable"
                title={l10n.text("status-clock")}
                onclick={props.onclock.reform(|_: MouseEvent| ())}
            >
                <span class="icon clock" />
            </span>

            {dsp}

            <span
                class="item-inline clickable"
                title={l10n.text("status-meters")}
                onclick={props.onmeters.reform(|_: MouseEvent| ())}
            >
                <span class="icon adjustments-vertical" />
            </span>

            {startup}

            <SessionSelector current={props.session} onselect={props.onsetsession.clone()} />

            <LanguageSelector current={props.lang} onselect={props.onsetlang.clone()} />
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
