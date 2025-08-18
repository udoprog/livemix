use api::{Direction, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::components::{LineLevels, TextLink};
use crate::{Global, Route};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    AddLink(PortUuid, PortUuid),
    RemoveLink(PortUuid, PortUuid),
    OnAddLink(ws::Packet<api::AddLink>),
    OnRemoveLink(ws::Packet<api::RemoveLink>),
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
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) filter_from: PortUuid,
    #[prop_or_default]
    pub(crate) filter_to: PortUuid,
}

pub(crate) struct Routing {
    global: Global,
    _state_handle: ContextHandle<Global>,
    add_link: ws::Request<api::AddLink>,
    remove_link: ws::Request<api::RemoveLink>,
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
            add_link: ws::Request::default(),
            remove_link: ws::Request::default(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => {
                log::error!("WebSocket error: {error}");
                false
            }
            Msg::AddLink(from, to) => {
                self.add_link =
                    ctx.props()
                        .ws
                        .request(ctx, api::AddLinkRequest { from, to }, Msg::OnAddLink);
                true
            }
            Msg::RemoveLink(from, to) => {
                self.remove_link = ctx.props().ws.request(
                    ctx,
                    api::RemoveLinkRequest { from, to },
                    Msg::OnRemoveLink,
                );
                true
            }
            Msg::OnAddLink(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                false
            }
            Msg::OnRemoveLink(packet) => {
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
        let links = self.global.links.borrow();
        let filter_from = ctx.props().filter_from;
        let filter_to = ctx.props().filter_to;

        html! {
            <div class="rows gap-xs page">
                <h4><TextLink to={Route::Routing} title="Show all routes">{format!("Routing")}</TextLink></h4>

                <section class="table table-routing">
                    <section class="table-row">
                        <section class="table-cell"></section>

                        {for outputs.values().enumerate().filter_map(|(index, to)| {
                            if !filter_to.is_empty() {
                                if to.id != filter_to {
                                    return None;
                                }
                            }

                            let gain = output_samples.get(index).copied().unwrap_or(0.0);

                            Some(html! {
                                <section class="table-cell column-header">
                                    <section class="rows gap-xs">
                                        <TextLink
                                            to={Route::PortRouting { direction: Direction::Output, port_id: to.id }}
                                            title={format!("Only show all routes related to `{}`", to.name)}>
                                                {&to.name}
                                        </TextLink>

                                        <LineLevels class="vertical-adjust" {gain} />
                                    </section>
                                </section>
                            })
                        })}
                    </section>

                    {for inputs.values().enumerate().filter_map(|(index, from)| {
                        if !filter_from.is_empty() {
                            if from.id != filter_from {
                                return None;
                            }
                        }

                        let gain = input_samples.get(index).copied().unwrap_or(0.0);

                        let from_id = from.id;

                        Some(html! {
                            <section class="table-row">
                                <section class="table-cell row-header">
                                    <section class="rows gap-xs">
                                        <TextLink
                                            to={Route::PortRouting { direction: Direction::Input, port_id: from.id }}
                                            title={format!("Only show all routes related to `{}`", from.name)}>
                                            {&from.name}
                                        </TextLink>

                                        <LineLevels {gain} />
                                    </section>
                                </section>

                                {for outputs.values().filter_map(|to| {
                                    if !filter_to.is_empty() {
                                        if to.id != filter_to {
                                            return None;
                                        }
                                    }

                                    let to_id = to.id;

                                    let onchange = ctx.link().callback(move |e: Event| {
                                        let input: HtmlInputElement = e.target_unchecked_into();

                                        if input.checked() {
                                            Msg::AddLink(from_id, to_id)
                                        } else {
                                            Msg::RemoveLink(from_id, to_id)
                                        }
                                    });

                                    let checked = links.contains(&(from_id, to_id));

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
        }
    }
}
