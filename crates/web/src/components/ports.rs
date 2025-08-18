use std::collections::HashSet;

use api::{Direction, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::components::input::AddedPort;
use crate::components::{AddPort, ButtonLink, ConfirmableButton, EditPort, LineLevels};
use crate::{Global, Route};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    SetGlobal(Global),
    AddPort(Direction, AddedPort),
    OnAddPort(ws::Packet<api::AddPort>),
    EditPort(Direction, PortUuid, AddedPort),
    ToggleEditPort(PortUuid, bool),
    RemovePort(Direction, PortUuid),
    ReorderPort(Direction, PortUuid, i32),
    OnRemovePort(ws::Packet<api::RemovePort>),
    OnRenamePort(ws::Packet<api::EditPort>),
    OnReorderPort(ws::Packet<api::ReorderPort>),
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
    edited: HashSet<PortUuid>,
    _state_handle: ContextHandle<Global>,
    add_port: ws::Request<api::AddPort>,
    rename_port: ws::Request<api::EditPort>,
    remove_port: ws::Request<api::RemovePort>,
    reorder_port: ws::Request<api::ReorderPort>,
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
            edited: HashSet::new(),
            _state_handle,
            add_port: ws::Request::empty(),
            remove_port: ws::Request::empty(),
            rename_port: ws::Request::empty(),
            reorder_port: ws::Request::empty(),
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
            Msg::AddPort(direction, port) => {
                self.add_port = ctx.props().ws.request(
                    ctx,
                    api::AddPortRequest {
                        direction,
                        name: &port.name,
                        channel: port.channel,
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
            Msg::EditPort(direction, port_id, port) => {
                self.rename_port = ctx.props().ws.request(
                    ctx,
                    api::EditPortRequest {
                        direction,
                        port_id,
                        name: &port.name,
                        channel: port.channel,
                    },
                    Msg::OnRenamePort,
                );

                true
            }
            Msg::ToggleEditPort(port_id, edit) => {
                if edit {
                    self.edited.insert(port_id);
                } else {
                    self.edited.remove(&port_id);
                }

                true
            }
            Msg::RemovePort(direction, port_id) => {
                self.remove_port = ctx.props().ws.request(
                    ctx,
                    api::RemovePortRequest { direction, port_id },
                    Msg::OnRemovePort,
                );
                true
            }
            Msg::ReorderPort(direction, port_id, delta) => {
                self.reorder_port = ctx.props().ws.request(
                    ctx,
                    api::ReorderPortRequest {
                        direction,
                        port_id,
                        delta,
                    },
                    Msg::OnReorderPort,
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
            Msg::OnReorderPort(packet) => {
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
            let gains = self.global.samples(direction).borrow();
            let onaddport = ctx
                .link()
                .callback(move |port: AddedPort| Msg::AddPort(direction, port));
            let number = u32::try_from(ports.len()).unwrap_or(u32::MAX);

            inner.push(html! {
                <div class="rows fill gap-sm">
                    <h4>{direction.long()}</h4>

                    {for ports.values().enumerate().map(move |(index, port)| {
                        let port_id = port.id;
                        let gain = gains.get(index).copied().unwrap_or_default();

                        let onremove = ctx.link().callback(move |()| {
                            Msg::RemovePort(direction, port_id)
                        });

                        let port_id = port.id;

                        let onsave = ctx.link().callback(move |port| {
                            Msg::EditPort(direction, port_id, port)
                        });

                        let onedit = ctx.link().callback(move |edit| {
                            Msg::ToggleEditPort(port_id, edit)
                        });

                        let reorder = |delta: i32| {
                            ctx.link().callback(move |_| Msg::ReorderPort(direction, port_id, delta))
                        };

                        let edit = self.edited.contains(&port_id).then(|| html! {
                            <>
                                <ConfirmableButton class="btn-sm" onconfirm={onremove}>{"del"}</ConfirmableButton>
                                <span class="btn btn-sm" onclick={reorder(-1)}>{"↑"}</span>
                                <span class="btn btn-sm" onclick={reorder(1)}>{"↓"}</span>
                            </>
                        });

                        html! {
                            <>
                                <div key={port.id} class="columns gap-sm table">
                                    <section class="table-cell text-sm rows">
                                        <EditPort {onsave} {onedit} name={port.name.clone()} {direction} channel={port.channel} />
                                    </section>
                                    <section class="table-fill"></section>
                                    <section class="table-cell">
                                        <section class="push btn-group">
                                            {edit}
                                            <ButtonLink to={Route::PortRouting { direction, port_id: port.id }} class={"btn-sm"}>{"routes"}</ButtonLink>
                                        </section>
                                    </section>
                                </div>

                                <LineLevels gain={gain} />
                            </>
                        }
                    })}

                    <div>
                        <AddPort {onaddport} {direction} {number} />
                    </div>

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
