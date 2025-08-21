use api::{BusUuid, Direction, Link, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{LineLevels, TextLink};
use crate::{Global, GlobalSamples, Route};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    EnableLink(BusUuid, Link, bool),
    OnEnableLink(ws::Packet<api::EnableLink>),
    SetGlobal(Global),
    SetGlobalSamples(GlobalSamples),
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
    samples: GlobalSamples,
    _state_handle: ContextHandle<Global>,
    _samples_handle: ContextHandle<GlobalSamples>,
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

        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobalSamples))
            .expect_throw("missing global samples");

        Self {
            global,
            samples,
            _state_handle,
            _samples_handle,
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
            Msg::SetGlobalSamples(samples) => {
                self.samples = samples;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();
        let samples = self.samples.samples().borrow();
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

                            {for ports.values().filter(|p| p.direction == Direction::Output).filter_map(|to| {
                                if !filter_to.is_empty() {
                                    if to.id != filter_to {
                                        return None;
                                    }
                                }

                                let sample = samples.get(to.id);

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

                        {for ports.values().filter(|p| p.direction == Direction::Input).filter_map(|from| {
                            if !filter_from.is_empty() && from.id != filter_from {
                                return None;
                            }

                            let sample = samples.get(from.id);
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

                                    {for ports.values().filter(|p| p.direction == Direction::Output).filter_map(|to| {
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
