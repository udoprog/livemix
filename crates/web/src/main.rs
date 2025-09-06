mod components;
mod e2e;
mod gain;
mod state;

use std::collections::{HashMap, VecDeque};
use std::fmt::Write;

use api::{BusUuid, Direction, PortUuid};
use musli_web::web03::prelude::*;
use tracing::Level;
use tracing_subscriber::{Registry, layer::SubscriberExt};
use tracing_wasm::{WASMLayer, WASMLayerConfigBuilder};
use yew::prelude::*;
use yew_router::prelude::*;

use crate::state::{Entry, GlobalTimings};

use self::components::{Buses, Mix, NavExtra, NavLink, Ports, Routing};
pub(crate) use self::state::{BusLink, Global, GlobalSamples, Port};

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
    WebSocketError(ws::Error),
    ConnectionUpdate(ws::State),
    StateUpdate(Result<ws::Packet<api::State>, ws::Error>),
    OutputSamples(Result<ws::Packet<api::Samples>, ws::Error>),
    ClearError,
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
    open: bool,
    ready: bool,
    bump_when_ready: bool,
    error: String,
    global: Global,
    samples: GlobalSamples,
    queue: VecDeque<&'static str>,
}

impl Component for App {
    type Message = Msg;
    type Properties = ();

    fn create(ctx: &Context<Self>) -> Self {
        let service = ws::connect(ws::Connect::location("ws"))
            .on_error(ctx.link().callback(Msg::WebSocketError))
            .build();

        service.connect();

        let state_update = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::StateUpdate));

        let output_samples = service
            .handle()
            .on_broadcast(ctx.link().callback(Msg::OutputSamples));

        let (state_current, state_listener) = service
            .handle()
            .on_state_change(ctx.link().callback(Msg::ConnectionUpdate));

        Self {
            service,
            state_listener,
            state_update,
            output_samples,
            open: matches!(state_current, ws::State::Open),
            ready: false,
            bump_when_ready: false,
            error: String::new(),
            global: Global::new(),
            samples: GlobalSamples::new(),
            queue: VecDeque::new(),
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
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
            Msg::StateUpdate(Err(error)) => {
                self.error.clear();
                _ = write!(self.error, "{error}");
                true
            }
            Msg::StateUpdate(Ok(packet)) => {
                let Ok(event) = packet.decode_broadcast() else {
                    return false;
                };

                if self.ready {
                    self.queue.push_back(event.kind());
                }

                match event {
                    api::Event::Connected => {
                        self.global.ports().borrow_mut().clear();
                        self.ready = false;
                    }
                    api::Event::Started => {
                        self.ready = true;

                        if self.bump_when_ready {
                            self.global.bump();
                            self.samples.bump();
                        }
                    }
                    api::Event::PortRemoved(api::PortRemovedEvent { port_id }) => {
                        self.global.ports().borrow_mut().remove(&port_id);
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
                    }) => match self.global.ports().borrow_mut().entry(port_id) {
                        Entry::Occupied(e) => {
                            let port = e.into_mut();
                            port.direction = direction;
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
                                direction,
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
                    }) => match self.global.buses().borrow_mut().entry(bus_id) {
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
                        let mut buses = self.global.buses().borrow_mut();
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
                        let mut buses = self.global.buses().borrow_mut();

                        if let Some(bus) = buses.get_mut(&bus_id) {
                            let link = bus.links.entry(link).or_insert_with(BusLink::default);

                            link.enabled = enabled;
                            link.gain = gain;
                            link.mute = mute;
                            link.solo = solo;
                        }
                    }
                    api::Event::PortsOrdered(api::PortsOrderedEvent { orders }) => {
                        let mut ports = self.global.ports().borrow_mut();

                        for (port_id, order) in orders {
                            if let Some(port) = ports.get_mut(&port_id) {
                                port.order = order;
                            }
                        }

                        ports.sort();
                    }
                    api::Event::BusesOrdered(api::BusesOrderedEvent { orders }) => {
                        let mut buses = self.global.buses().borrow_mut();

                        for (bus_id, order) in orders {
                            if let Some(bus) = buses.get_mut(&bus_id) {
                                bus.order = order;
                            }
                        }

                        buses.sort();
                    }
                    api::Event::TimingsUpdated(api::TimingsEvent {
                        sum,
                        count,
                        min,
                        max,
                    }) => {
                        *self.global.timings().borrow_mut() = GlobalTimings {
                            sum,
                            count,
                            min,
                            max,
                        };
                    }
                    api::Event::ControlGroupCreated(api::ControlGroupCreatedEvent {
                        group_id,
                        target,
                    }) => {
                        self.global
                            .control_groups()
                            .borrow_mut()
                            .create_group(group_id, target);
                    }
                    api::Event::ControlGroupUpdated(api::ControlGroupUpdatedEvent {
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
                    api::Event::ControlTargetRemoved(api::ControlTargetRemovedEvent { target }) => {
                        self.global
                            .control_groups()
                            .borrow_mut()
                            .remove_target_from_all_groups(target);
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
                self.error.clear();
                _ = write!(self.error, "{error}");
                true
            }
            Msg::OutputSamples(Ok(packet)) => {
                let Ok(api::SamplesBody {
                    port_samples,
                    bus_samples,
                }) = packet.decode_broadcast()
                else {
                    return false;
                };

                self.samples.samples().borrow_mut().replace(&port_samples);
                self.samples
                    .bus_samples()
                    .borrow_mut()
                    .replace(&bus_samples);

                if self.ready {
                    self.samples.bump();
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

    fn rendered(&mut self, _: &Context<Self>, _: bool) {
        // Hook up e2e triggers for when we are done rendering.
        if self.ready {
            while let Some(kind) = self.queue.pop_front() {
                crate::e2e::trigger(kind);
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
                <span class="text-success">{format!("Connected")}</span>
            }
        } else {
            html! {
                <span class="text-danger">{format!("Disconnected")}</span>
            }
        };

        let started = if self.ready {
            html! {
                <span class="text-success">{"Ready"}</span>
            }
        } else {
            html! {
                <span class="text-warning">{"Not ready"}</span>
            }
        };

        let status = html! {
            <div id="collection" class="columns gap-xs">
                {connection}
                <span>{"/"}</span>
                {started}
                {error}
            </div>
        };

        let timings = self.global.timings().borrow();

        let timings = self.ready.then(|| {
            html! {
                <div id="timings" class="columns gap-xs">
                    <span>{"DSP:"}</span>
                    <span>{format!("min: {}", timing(timings.min))}</span>
                    <span>{"-"}</span>
                    <span>{format!("avg: {}", timing(timings.average()))}</span>
                    <span>{"-"}</span>
                    <span>{format!("max: {}", timing(timings.max))}</span>
                </div>
            }
        });

        let ready = self.ready;
        let link = ctx.link().clone();

        let onwebsocketerror = link.callback(|error| Msg::WebSocketError(error));

        let switch = Callback::from(move |route: Route| -> Html {
            let onwebsocketerror = onwebsocketerror.clone();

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
                Route::Ports => html! {
                    <section class="rows gap fill pad-sm">
                        <Ports {ready} {onwebsocketerror} />
                    </section>
                },
                Route::Buses => html! {
                    <section class="rows gap fill pad-sm">
                        <Buses {ready} {onwebsocketerror} />
                    </section>
                },
                Route::Routing => html! {
                    <section class="rows gap fill pad-sm">
                        <Routing {ready} {onwebsocketerror} />
                    </section>
                },
                Route::PortRouting { direction, port_id } => {
                    let (filter_from, filter_to) = match direction {
                        Direction::Input => (port_id, PortUuid::EMPTY),
                        Direction::Output => (PortUuid::EMPTY, port_id),
                    };

                    html! {
                        <section class="rows gap fill pad-sm">
                            <Routing {ready} {filter_from} {filter_to} {onwebsocketerror} />
                        </section>
                    }
                }
                Route::BusRouting { bus_id } => {
                    html! {
                        <section class="rows gap fill pad-sm">
                            <Routing {ready} filter_bus={bus_id}  {onwebsocketerror} />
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
                <ContextProvider<GlobalSamples> context={self.samples.clone()}>
                    <ContextProvider<ws::Handle> context={self.service.handle()}>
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

                                <div id="status" class="columns gap-sm pad-xs text text-xs">
                                    {status}
                                    {timings}
                                </div>

                                <Switch<Route> render={switch} />
                            </section>
                        </BrowserRouter>
                    </ContextProvider<ws::Handle>>
                </ContextProvider<GlobalSamples>>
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

fn timing(nanos: u64) -> String {
    if nanos < 1_000 {
        format!("{}ns", nanos)
    } else if nanos < 1_000_000 {
        let rem = nanos % 1_000;
        format!("{}.{rem:03}μs", nanos / 1_000)
    } else if nanos < 1_000_000_000 {
        let rem = (nanos % 1_000_000) / 1_000;
        format!("{}.{rem:03}ms", nanos / 1_000_000)
    } else {
        let rem = (nanos % 1_000_000_000) / 1_000_000;
        format!("{}.{rem:03}s", nanos / 1_000_000_000)
    }
}
