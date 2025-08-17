use api::PortUuid;
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::components::{BtnLink, TextInput};
use crate::{Direction, Global, Route};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    SetGlobal(Global),
    AddPort(Direction),
    OnAddPort(ws::Packet<api::AddPort>),
    RenamePort(Direction, PortUuid, String),
    RemovePort(Direction, PortUuid),
    OnRemovePort(ws::Packet<api::RemovePort>),
    OnRenamePort(ws::Packet<api::RenamePort>),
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

pub(crate) struct Ports {
    global: Global,
    _state_handle: ContextHandle<Global>,
    add_port: ws::Request<api::AddPort>,
    remove_port: ws::Request<api::RemovePort>,
    rename_port: ws::Request<api::RenamePort>,
}

impl Component for Ports {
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
            add_port: ws::Request::empty(),
            remove_port: ws::Request::empty(),
            rename_port: ws::Request::empty(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => {
                log::error!("WebSocket error: {error}");
                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
            Msg::AddPort(direction) => {
                self.add_port = ctx.props().ws.request(
                    ctx,
                    api::AddPortRequest {
                        direction: direction.to_api(),
                    },
                    Msg::OnAddPort,
                );
                true
            }
            Msg::OnAddPort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::RenamePort(direction, port_id, name) => {
                self.rename_port = ctx.props().ws.request(
                    ctx,
                    api::RenamePortRequest {
                        direction: direction.to_api(),
                        port_id,
                        name: &name,
                    },
                    Msg::OnRenamePort,
                );

                true
            }
            Msg::RemovePort(direction, port_id) => {
                self.remove_port = ctx.props().ws.request(
                    ctx,
                    api::RemovePortRequest {
                        direction: direction.to_api(),
                        port_id,
                    },
                    Msg::OnRemovePort,
                );
                true
            }
            Msg::OnRemovePort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
            Msg::OnRenamePort(packet) => {
                let Some(api::Empty) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let mut inner = VList::new();

        for direction in [Direction::Input, Direction::Output] {
            let ports = self.global.ports(direction).borrow();
            let onclick = ctx.link().callback(move |_| Msg::AddPort(direction));

            inner.push(html! {
                <div class="rows fill gap">
                    <h4>{direction.long()}</h4>

                    <div>
                        <button class="btn btn-sm primary" {onclick}>{"Add Port"}</button>
                    </div>

                    {for ports.values().map(move |port| {
                        let port_id = port.id;

                        let onremove = ctx.link().callback(move |_| {
                            Msg::RemovePort(direction, port_id)
                        });

                        let port_id = port.id;

                        let onsave = ctx.link().callback(move |text| {
                            Msg::RenamePort(direction, port_id, text)
                        });

                        let name = html!(
                            <TextInput {onsave} value={port.name.clone()} />
                        );

                        html! {
                            <div key={port.id} class="columns gap-sm table">
                                <section class="table-cell text-sm">
                                    {name}
                                </section>
                                <section class="table-fill"></section>
                                <section class="table-cell">
                                    <section class="push btn-group">
                                        <div class="btn btn-sm danger" onclick={onremove}>{"remove"}</div>
                                        <BtnLink to={Route::PortRouting { direction, port_id: port.id }} class={"btn-sm"}>{"routing"}</BtnLink>
                                    </section>
                                </section>
                            </div>
                        }
                    })}

                    {ports.is_empty().then(|| html! {
                        <div>
                            <span class="text warning">{"No ports"}</span>
                        </div>
                    })}
                </div>
            });
        }

        html! {
            <div class="columns gap page">
                {inner}
            </div>
        }
    }
}
