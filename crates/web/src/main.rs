mod components;
mod gain;
mod state;

use std::collections::BTreeSet;
use std::fmt::Write;

use api::{BusUuid, Direction, PortUuid};
use musli_web::yew021::{self as ws, Connect};
use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use yew::prelude::*;
use yew_router::prelude::*;

use self::components::{Buses, Mix, NavExtra, NavLink, Ports, Routing};
pub(crate) use self::state::{Global, Port, Slider};

#[derive(Routable, Clone, Debug, PartialEq)]
pub(crate) enum Route {
    #[at("/")]
    Mix,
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
    SetVolume(Direction, PortUuid, f32),
    OnSetVolume(ws::Packet<api::SetVolume>),
    SetMute(Direction, PortUuid, bool),
    OnSetMute(ws::Packet<api::SetMute>),
    SetSolo(Direction, PortUuid, bool),
    OnSetSolo(ws::Packet<api::SetSolo>),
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
    error: String,
    global: Global,
    set_volume: ws::Request<api::SetVolume>,
    set_mute: ws::Request<api::SetMute>,
    set_solo: ws::Request<api::SetSolo>,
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
            error: String::new(),
            global: Global::new(),
            set_volume: ws::Request::empty(),
            set_mute: ws::Request::empty(),
            set_solo: ws::Request::empty(),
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
            Msg::SetVolume(direction, port_id, volume) => {
                let req = api::SetVolumeRequest {
                    direction,
                    port_id,
                    volume,
                };

                self.set_volume = self.ws.request(ctx, req, Msg::OnSetVolume);
                true
            }
            Msg::OnSetVolume(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::SetMute(direction, port_id, mute) => {
                let req = api::SetMuteRequest {
                    direction,
                    port_id,
                    mute,
                };

                self.set_mute = self.ws.request(ctx, req, Msg::OnSetMute);
                true
            }
            Msg::OnSetMute(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::SetSolo(direction, port_id, solo) => {
                let req = api::SetSoloRequest {
                    direction,
                    port_id,
                    solo,
                };

                self.set_solo = self.ws.request(ctx, req, Msg::OnSetSolo);
                true
            }
            Msg::OnSetSolo(packet) => {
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
                        self.global.input_sliders.borrow_mut().clear();
                        self.global.output_sliders.borrow_mut().clear();
                        self.global.input_ports.borrow_mut().clear();
                        self.global.output_ports.borrow_mut().clear();
                        self.ready = false;
                    }
                    api::Event::Started => {
                        self.ready = true;
                    }
                    api::Event::PortRemoved(api::PortRemovedEvent { direction, port_id }) => {
                        match direction {
                            api::Direction::Input => {
                                self.global.input_ports.borrow_mut().remove(&port_id);
                                self.global.input_sliders.borrow_mut().remove(&port_id);
                            }
                            api::Direction::Output => {
                                self.global.output_ports.borrow_mut().remove(&port_id);
                                self.global.output_sliders.borrow_mut().remove(&port_id);
                            }
                        }
                    }
                    api::Event::PortUpdated(api::PortUpdatedEvent {
                        direction,
                        port_id,
                        order,
                        name,
                        channel,
                        volume,
                        mute,
                        solo,
                    }) => {
                        self.global.ports(direction).borrow_mut().insert(
                            port_id,
                            Port {
                                id: port_id,
                                order,
                                name: name.to_owned(),
                                channel,
                            },
                        );

                        self.global.sliders(direction).borrow_mut().insert(
                            port_id,
                            Slider {
                                port_id,
                                order,
                                volume,
                                mute,
                                solo,
                            },
                        );
                    }
                    api::Event::BusUpdated(api::BusUpdatedEvent {
                        bus_id,
                        order,
                        name,
                        gain,
                    }) => {
                        let mut buses = self.global.buses.borrow_mut();

                        let new = || state::Bus {
                            id: bus_id,
                            order,
                            name: name.clone(),
                            links: BTreeSet::new(),
                            gain,
                        };

                        let update = |b: &mut state::Bus| {
                            if b.gain == gain && b.name == name && b.order == order {
                                return false;
                            }

                            b.name = name.clone();
                            b.gain = gain;
                            b.order = order;
                            true
                        };

                        if !buses.insert_or_update(bus_id, new, update) {
                            return false;
                        }

                        tracing::info!("BUS UPDATED");
                    }
                    api::Event::BusRemoved(api::BusRemovedEvent { bus_id }) => {
                        let mut buses = self.global.buses.borrow_mut();
                        _ = buses.remove(&bus_id).is_some();
                    }
                    api::Event::LinkAdded(api::LinkAddedEvent { bus_id, from, to }) => {
                        let mut buses = self.global.buses.borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        bus.links.insert((from, to));
                    }
                    api::Event::LinkRemoved(api::LinkRemovedEvent { bus_id, from, to }) => {
                        let mut buses = self.global.buses.borrow_mut();

                        let Some(bus) = buses.get_mut(&bus_id) else {
                            return false;
                        };

                        bus.links.remove(&(from, to));
                    }
                    api::Event::PortsOrdered(api::PortsOrderedEvent { direction, orders }) => {
                        let mut ports = self.global.ports(direction).borrow_mut();
                        let mut sliders = self.global.sliders(direction).borrow_mut();

                        for (port_id, order) in orders {
                            if let Some(port) = ports.get_mut(&port_id) {
                                port.order = order;
                            }

                            if let Some(slider) = sliders.get_mut(&port_id) {
                                slider.order = order;
                            }
                        }

                        ports.sort();
                        sliders.sort();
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
                self.global.bump();
                true
            }
            Msg::OutputSamples(packet) => {
                let Some(api::SamplesBody {
                    input_samples,
                    output_samples,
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

                self.global.bump();
                true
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
                    let onvolume = link.callback(move |(direction, port, volume)| {
                        Msg::SetVolume(direction, port, volume)
                    });
                    let onmute = link.callback(move |(direction, port, mute)| {
                        Msg::SetMute(direction, port, mute)
                    });
                    let onsolo = link.callback(move |(direction, port, solo)| {
                        Msg::SetSolo(direction, port, solo)
                    });

                    html! {
                        <Mix {ready} ws={ws.clone()} {onvolume} {onmute} {onsolo} />
                    }
                }
                Route::Ports => html! {
                    <Ports {ready} ws={ws.clone()} {onwebsocketerror} />
                },
                Route::Buses => html! {
                    <Buses {ready} ws={ws.clone()} {onwebsocketerror} />
                },
                Route::Routing => html! {
                    <Routing {ready} ws={ws.clone()} {onwebsocketerror} />
                },
                Route::PortRouting { direction, port_id } => {
                    let (filter_from, filter_to) = match direction {
                        Direction::Input => (port_id, PortUuid::EMPTY),
                        Direction::Output => (PortUuid::EMPTY, port_id),
                    };

                    html! {
                        <Routing {ready} ws={ws.clone()} {onwebsocketerror} {filter_from} {filter_to} />
                    }
                }
                Route::BusRouting { bus_id } => {
                    html! {
                        <Routing {ready} ws={ws.clone()} {onwebsocketerror} filter_bus={bus_id} />
                    }
                }
                Route::NotFound => {
                    html! {
                        <div id="content" class="page banner danger">{"There is nothing here"}</div>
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

                        <section class="rows gap fill pad-sm">
                            <Switch<Route> render={switch} />
                        </section>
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
