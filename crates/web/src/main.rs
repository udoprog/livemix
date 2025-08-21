mod components;
mod gain;
mod state;

use std::collections::HashMap;
use std::fmt::Write;

use api::{BusUuid, Direction, Link, PortUuid};
use musli_web::yew021::{self as ws, Connect};
use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use yew::prelude::*;
use yew_router::prelude::*;

use crate::state::Entry;

use self::components::{Buses, Mix, MixPortState, NavExtra, NavLink, Ports, Routing};
pub(crate) use self::state::{BusLink, Global, Port};

#[derive(Routable, Clone, Debug, PartialEq)]
pub(crate) enum Route {
    #[at("/")]
    Mix,
    #[at("/mix/:bus_id")]
    MixBus { bus_id: BusUuid },
    #[at("/ports")]
    Ports,
    #[at("/buses")]
    Buses,
    #[at("/routing")]
    Routing,
    #[at("/routing/:direction/:port_id")]
    PortRouting {
        direction: Direction,
        port_id: PortUuid,
    },
    #[at("/routing/bus/:bus_id")]
    BusRouting { bus_id: BusUuid },
    #[not_found]
    #[at("/404")]
    NotFound,
}

enum Msg {
    WebSocket(ws::Msg),
    WebSocketError(ws::Error),
    ConnectionUpdate(ws::State),
    StateUpdate(ws::Packet<api::State>),
    OutputSamples(ws::Packet<api::Samples>),
    UpdatePortState(Direction, PortUuid, MixPortState),
    OnUpdatePortState(ws::Packet<api::UpdatePortState>),
    UpdateLink(BusUuid, Link, MixPortState),
    OnUpdateLink(ws::Packet<api::UpdateLink>),
    ClearError,
}

impl From<ws::Msg> for Msg {
    #[inline]
    fn from(msg: ws::Msg) -> Self {
        Msg::WebSocket(msg)
    }
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(error: ws::Error) -> Self {
        Msg::WebSocketError(error)
    }
}

struct App {
    service: ws::Service<Self>,
    ws: ws::Handle,
    _state: ws::Listener<api::State>,
    _output_samples: ws::Listener<api::Samples>,
    _updates: ws::StateListener,
    open: bool,
    ready: bool,
    bump_when_ready: bool,
    error: String,
    global: Global,
    port_state: ws::Request<api::UpdatePortState>,
    bus_port_state: ws::Request<api::UpdateLink>,
}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let (mut service, handle) = ws::Service::new(ctx, Connect::location_with_path("/ws"));

        service.connect();

        let _state = handle.listen(ctx, Msg::StateUpdate);
        let _output_samples = handle.listen(ctx, Msg::OutputSamples);
        let _updates = handle.state_changes(ctx, Msg::ConnectionUpdate);

        Self {
            service,
            ws: handle,
            _state,
            _output_samples,
            _updates,
            open: false,
            ready: false,
            bump_when_ready: false,
            error: String::new(),
            global: Global::new(),
            port_state: ws::Request::empty(),
            bus_port_state: ws::Request::empty(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocket(msg) => {
                self.service.update(msg);
                false
            }
            Msg::WebSocketError(error) => {
                self.error.clear();
                _ = write!(self.error, "{error}");
                true
            }
            Msg::ConnectionUpdate(state) => {
                self.open = matches!(state, ws::State::Open);

                if matches!(state, ws::State::Closed) {
                    self.ready = false;
                }

                true
            }
            Msg::UpdatePortState(direction, port_id, state) => {
                let req = api::UpdatePortStateRequest {
                    direction,
                    port_id,
                    gain: state.gain,
                    mute: state.mute,
                    solo: state.solo,
                };

                self.port_state = self.ws.request(ctx, req, Msg::OnUpdatePortState);
                true
            }
            Msg::OnUpdatePortState(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::UpdateLink(bus_id, link, state) => {
                let req = api::UpdateLinkRequest {
                    bus_id,
                    link,
                    gain: state.gain,
                    mute: state.mute,
                    solo: state.solo,
                };

                self.bus_port_state = self.ws.request(ctx, req, Msg::OnUpdateLink);
                true
            }
            Msg::OnUpdateLink(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::StateUpdate(packet) => {
                let Some(state) = packet.decode_broadcast(ctx) else {
                    return false;
                };

                match state {
                    api::Event::Connected => {
                        self.global.input_ports.borrow_mut().clear();
                        self.global.output_ports.borrow_mut().clear();
                        self.ready = false;
                    }
                    api::Event::Started => {
                        self.ready = true;

                        if self.bump_when_ready {
                            self.global.bump();
                        }
                    }
                    api::Event::PortRemoved(api::PortRemovedEvent { direction, port_id }) => {
                        match direction {
                            api::Direction::Input => {
                                self.global.input_ports.borrow_mut().remove(&port_id);
                            }
                            api::Direction::Output => {
                                self.global.output_ports.borrow_mut().remove(&port_id);
                            }
                        }
                    }
                    api::Event::PortUpdated(api::PortUpdatedEvent {
                        direction,
                        port_id,
                        order,
                        name,
                        channel,
                        color,
                        gain,
                        mute,
                        solo,
                    }) => match self.global.ports(direction).borrow_mut().entry(port_id) {
                        Entry::Occupied(e) => {
                            let port = e.into_mut();
                            port.order = order;
                            port.name = name.to_owned();
                            port.channel = channel;
                            port.color = color;
                            port.slider.gain = gain;
                            port.slider.mute = mute;
                            port.slider.solo = solo;
                        }
                        Entry::Vacant(e) => {
                            e.insert(Port {
                                id: port_id,
                                order,
                                name: name.to_owned(),
                                channel,
                                color,
                                slider: BusLink {
                                    enabled: true,
                                    gain,
                                    mute,
                                    solo,
                                },
                            });
                        }
                    },
                    api::Event::BusUpdated(api::BusUpdatedEvent {
                        bus_id,
                        order,
                        name,
                        gain,
                    }) => match self.global.buses.borrow_mut().entry(bus_id) {
                        Entry::Occupied(e) => {
                            let b = e.into_mut();

                            if b.gain == gain && b.name == name && b.order == order {
                                return false;
                            }

                            b.name = name.clone();
                            b.gain = gain;
                            b.order = order;
                        }
                        Entry::Vacant(e) => {
                            e.insert(state::Bus {
                                id: bus_id,
                                order,
                                name: name.clone(),
                                gain,
                                links: HashMap::new(),
                            });
                        }
                    },
                    api::Event::BusRemoved(api::BusRemovedEvent { bus_id }) => {
                        let mut buses = self.global.buses.borrow_mut();
                        _ = buses.remove(&bus_id).is_some();
                    }
                    api::Event::LinkUpdated(api::LinkUpdatedEvent {
                        bus_id,
                        link,
                        enabled,
                        gain,
                        mute,
                        solo,
                    }) => {
                        let mut buses = self.global.buses.borrow_mut();

                        if let Some(bus) = buses.get_mut(&bus_id) {
                            let link = bus.links.entry(link).or_insert_with(BusLink::default);

                            link.enabled = enabled;
                            link.gain = gain;
                            link.mute = mute;
                            link.solo = solo;
                        }
                    }
                    api::Event::LinkRemoved(api::LinkRemovedEvent { bus_id, link }) => {
                        let mut buses = self.global.buses.borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        bus.links.remove(&link);
                    }
                    api::Event::PortsOrdered(api::PortsOrderedEvent { direction, orders }) => {
                        let mut ports = self.global.ports(direction).borrow_mut();

                        for (port_id, order) in orders {
                            if let Some(port) = ports.get_mut(&port_id) {
                                port.order = order;
                            }
                        }

                        ports.sort();
                    }
                    api::Event::BusesOrdered(api::BusesOrderedEvent { orders }) => {
                        let mut buses = self.global.buses.borrow_mut();

                        for (bus_id, order) in orders {
                            if let Some(bus) = buses.get_mut(&bus_id) {
                                bus.order = order;
                            }
                        }

                        buses.sort();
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
            Msg::OutputSamples(packet) => {
                let Some(api::SamplesBody {
                    input_samples,
                    output_samples,
                    buses_samples,
                }) = packet.decode_broadcast(ctx)
                else {
                    return false;
                };

                self.global
                    .input_samples
                    .borrow_mut()
                    .replace(&input_samples);

                self.global
                    .output_samples
                    .borrow_mut()
                    .replace(&output_samples);

                self.global.bus_samples.borrow_mut().replace(&buses_samples);

                if self.ready {
                    self.global.bump();
                    true
                } else {
                    self.bump_when_ready = true;
                    false
                }
            }
            Msg::ClearError => {
                self.error.clear();
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let error = if !self.error.is_empty() {
            let onclick = ctx.link().callback(|_| Msg::ClearError);

            html! {
                <>
                    <span class="text text-xs">{"/"}</span>
                    <span class="text text-xs text-danger clickable" onclick={onclick.clone()} title="Click to hide">{format!("{}", self.error)}</span>
                    <span class="text text-xs clickable" onclick={onclick.clone()}>{"🗙"}</span>
                </>
            }
        } else {
            html! {}
        };

        let connection = if self.open {
            html! {
                <span class="text text-xs text-success">{format!("Connected")}</span>
            }
        } else {
            html! {
                <span class="text text-xs text-danger">{format!("Disconnected")}</span>
            }
        };

        let started = if self.ready {
            html! {
                <span class="text text-xs text-success">{"Ready"}</span>
            }
        } else {
            html! {
                <span class="text text-xs text-warning">{"Not ready"}</span>
            }
        };

        let status = html! {
            <div id="status" class="columns gap-xs pad-xs">
                {connection}
                <span class="text text-xs">{"/"}</span>
                {started}
                {error}
            </div>
        };

        let ready = self.ready;
        let ws = self.ws.clone();

        let link = ctx.link().clone();

        let onwebsocketerror = link.callback(|error| Msg::WebSocketError(error));

        let switch = Callback::from(move |route: Route| -> Html {
            let onwebsocketerror = onwebsocketerror.clone();

            match route {
                Route::Mix => {
                    let onportstate = link.callback(|(a, b, c)| Msg::UpdatePortState(a, b, c));
                    let onbusportstate = link.callback(|(a, b, c)| Msg::UpdateLink(a, b, c));

                    html! {
                        <Mix {ready} ws={ws.clone()} {onportstate} {onbusportstate} />
                    }
                }
                Route::MixBus { bus_id } => {
                    let onportstate = link.callback(|(a, b, c)| Msg::UpdatePortState(a, b, c));
                    let onbusportstate = link.callback(|(a, b, c)| Msg::UpdateLink(a, b, c));

                    html! {
                        <Mix {ready} ws={ws.clone()} bus={bus_id} {onportstate} {onbusportstate} />
                    }
                }
                Route::Ports => html! {
                    <section class="rows gap fill pad-sm">
                        <Ports {ready} ws={ws.clone()} {onwebsocketerror} />
                    </section>
                },
                Route::Buses => html! {
                    <section class="rows gap fill pad-sm">
                        <Buses {ready} ws={ws.clone()} {onwebsocketerror} />
                    </section>
                },
                Route::Routing => html! {
                    <section class="rows gap fill pad-sm">
                        <Routing {ready} ws={ws.clone()} {onwebsocketerror} />
                    </section>
                },
                Route::PortRouting { direction, port_id } => {
                    let (filter_from, filter_to) = match direction {
                        Direction::Input => (port_id, PortUuid::EMPTY),
                        Direction::Output => (PortUuid::EMPTY, port_id),
                    };

                    html! {
                        <section class="rows gap fill pad-sm">
                        <Routing {ready} ws={ws.clone()} {onwebsocketerror} {filter_from} {filter_to} />
                        </section>
                    }
                }
                Route::BusRouting { bus_id } => {
                    html! {
                        <section class="rows gap fill pad-sm">
                            <Routing {ready} ws={ws.clone()} {onwebsocketerror} filter_bus={bus_id} />
                        </section>
                    }
                }
                Route::NotFound => {
                    html! {
                        <section class="rows gap fill pad-sm">
                            <div id="content" class="page banner danger">{"There is nothing here"}</div>
                        </section>
                    }
                }
            }
        });

        html! {
            <ContextProvider<Global> context={self.global.clone()}>
                <BrowserRouter>
                    <section class="container rows">
                        <nav>
                            <section class="nav-items">
                                <NavLink to={Route::Mix}>{"Mix"}</NavLink>
                                <NavLink to={Route::Ports}>{"Ports"}</NavLink>
                                <NavLink to={Route::Buses}>{"Buses"}</NavLink>
                                <NavLink to={Route::Routing}>{"Routing"}</NavLink>
                                <NavExtra />
                            </section>
                        </nav>

                        {status}

                        <Switch<Route> render={switch} />
                    </section>
                </BrowserRouter>
            </ContextProvider<Global>>
        }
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
