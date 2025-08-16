use api::PortUuid;
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use web_sys::HtmlInputElement;
use yew::prelude::*;

use crate::{Direction, Global};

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
                let Some(api::AddLinkResponse) = packet.decode(ctx) else {
                    return false;
                };

                false
            }
            Msg::OnRemoveLink(packet) => {
                let Some(api::RemoveLinkResponse) = packet.decode(ctx) else {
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
        let outputs = self.global.ports(Direction::Output).borrow();
        let links = self.global.links.borrow();

        html! {
            <div class="rows gap-xs page">
                <h4>{format!("Routing")}</h4>

                <table class="table table-routing">
                    <tr>
                        <th></th>

                        {for outputs.values().map(|p| {
                            html! {
                                <th class="column-header">
                                    <span class="name">{&p.name}</span>
                                </th>
                            }
                        })}
                    </tr>

                    {for inputs.values().map(|p| {
                        let from = p.id;

                        html! {
                            <tr>
                                <th class="row-header">
                                    <span class="name">{&p.name}</span>
                                </th>

                                {for outputs.values().map(|p| {
                                    let to = p.id;

                                    let onchange = ctx.link().callback(move |e: Event| {
                                        let input: HtmlInputElement = e.target_unchecked_into();

                                        if input.checked() {
                                            Msg::AddLink(from, to)
                                        } else {
                                            Msg::RemoveLink(from, to)
                                        }
                                    });

                                    let checked = links.contains(&(from, to));

                                    html! {
                                        <td class="table-column">
                                            <input type="checkbox" {checked} {onchange} />
                                        </td>
                                    }
                                })}
                            </tr>
                        }
                    })}
                </table>
            </div>
        }
    }
}
