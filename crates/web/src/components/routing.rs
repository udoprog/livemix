use api::{BusUuid, Direction, Link, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{LineLevels, TextLink};
use crate::{Global, Route};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    EnableLink(BusUuid, Link, bool),
    OnEnableLink(ws::Packet<api::EnableLink>),
    SetGlobal(Global),
}

impl From<ws::Error> for Msg {
    #[inline]
    fn from(err: ws::Error) -> Self {
        Msg::WebSocketError(err)
    }
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ws: ws::Handle,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) filter_from: PortUuid,
    #[prop_or_default]
    pub(crate) filter_to: PortUuid,
    #[prop_or_default]
    pub(crate) filter_bus: Option<BusUuid>,
}

pub(crate) struct Routing {
    global: Global,
    _state_handle: ContextHandle<Global>,
    enable_link: ws::Request<api::EnableLink>,
}

impl Component for Routing {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _state_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        Self {
            global,
            _state_handle,
            enable_link: ws::Request::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => {
                ctx.props().onwebsocketerror.emit(error);
                false
            }
            Msg::EnableLink(bus_id, link, enabled) => {
                self.enable_link = ctx.props().ws.request(
                    ctx,
                    api::EnableLinkRequest {
                        bus_id,
                        link,
                        enabled,
                    },
                    Msg::OnEnableLink,
                );
                true
            }
            Msg::OnEnableLink(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let inputs = self.global.ports(Direction::Input).borrow();
        let input_samples = self.global.samples(Direction::Input).borrow();
        let outputs = self.global.ports(Direction::Output).borrow();
        let output_samples = self.global.samples(Direction::Output).borrow();
        let buses = self.global.buses.borrow();
        let filter_from = ctx.props().filter_from;
        let filter_to = ctx.props().filter_to;
        let filter_bus = ctx.props().filter_bus;

        let buses = buses.values().flat_map(|bus| {
            if let Some(filter_bus) = filter_bus {
                if bus.id != filter_bus {
                    return None;
                }
            }

            let bus_id = bus.id;

            let content = html! {
                <div class="rows gap-xs page">
                    <h4><TextLink to={Route::BusRouting { bus_id }} title="Only show routes for bus">{bus.name.clone()}</TextLink></h4>

                    <section class="table table-routing">
                        <section class="table-row">
                            <section class="table-cell"></section>

                            {for outputs.values().filter_map(|to| {
                                if !filter_to.is_empty() {
                                    if to.id != filter_to {
                                        return None;
                                    }
                                }

                                let sample = output_samples.get(to.id);

                                Some(html! {
                                    <section class="table-cell column-header">
                                        <section class="rows gap-xs">
                                            <TextLink
                                                to={Route::PortRouting { direction: Direction::Output, port_id: to.id }}
                                                class="port-color"
                                                style={to.color.border_style()}
                                                title={format!("Only show all routes related to `{}`", to.name)}>
                                                {&to.name}
                                            </TextLink>

                                            <LineLevels class="vertical-adjust" {sample} />
                                        </section>
                                    </section>
                                })
                            })}
                        </section>

                        {for inputs.values().filter_map(|from| {
                            if !filter_from.is_empty() {
                                if from.id != filter_from {
                                    return None;
                                }
                            }

                            let sample = input_samples.get(from.id);

                            let from_id = from.id;

                            Some(html! {
                                <section class="table-row">
                                    <section class="table-cell row-header">
                                        <section class="rows gap-xs">
                                            <TextLink
                                                to={Route::PortRouting { direction: Direction::Input, port_id: from.id }}
                                                class="port-color"
                                                style={from.color.border_style()}
                                                title={format!("Only show all routes related to `{}`", from.name)}>
                                                {&from.name}
                                            </TextLink>

                                            <LineLevels {sample} />
                                        </section>
                                    </section>

                                    {for outputs.values().filter_map(|to| {
                                        if !filter_to.is_empty() {
                                            if to.id != filter_to {
                                                return None;
                                            }
                                        }

                                        let to_id = to.id;

                                        let link = Link::new(from_id, to_id);

                                        let onchange = ctx.link().callback(move |e: Event| {
                                            let input: HtmlInputElement = e.target_unchecked_into();
                                            Msg::EnableLink(bus_id, link, input.checked())
                                        });

                                        let checked = bus.links.get(&link).map(|l| l.enabled).unwrap_or_default();

                                        Some(html! {
                                            <section class="table-cell middle route">
                                                <input class="input-grid" type="checkbox" {checked} {onchange} />
                                            </section>
                                        })
                                    })}
                                </section>
                            })
                        })}
                    </section>
                </div>
            };

            Some(content)
        });

        html! {
            {for buses}
        }
    }
}
