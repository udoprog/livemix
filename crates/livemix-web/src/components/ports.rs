use std::rc::Rc;

use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::BtnLink;
use crate::state::Port;
use crate::{Direction, Route, State};

pub(crate) enum Msg {
    WebSocketError(ws::Error),
    SetState(Rc<State>),
    AddPort,
    OnAddPort(ws::Packet<api::AddPort>),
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
    pub(crate) direction: Direction,
    pub(crate) ready: bool,
}

pub(crate) struct Ports {
    state: Rc<State>,
    _state_handle: ContextHandle<Rc<State>>,
    add_port: ws::Request<api::AddPort>,
}

impl Component for Ports {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (state, _state_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetState))
            .expect_throw("missing state");

        Self {
            state,
            _state_handle,
            add_port: ws::Request::empty(),
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::WebSocketError(error) => {
                log::error!("WebSocket error: {error}");
                false
            }
            Msg::SetState(state) => {
                self.state = state;
                true
            }
            Msg::AddPort => {
                let mut ports = self.state.ports(ctx.props().direction).borrow_mut();

                let new_port = Port {
                    name: format!("{} Port #{}", ctx.props().direction.long(), ports.len() + 1),
                };

                let direction = match ctx.props().direction {
                    Direction::Input => api::Direction::Input,
                    Direction::Output => api::Direction::Output,
                };

                self.add_port = ctx.props().ws.request(
                    ctx,
                    api::AddPortRequest {
                        name: &new_port.name,
                        direction,
                    },
                    Msg::OnAddPort,
                );
                ports.push(new_port);
                true
            }
            Msg::OnAddPort(packet) => {
                let Some(api::AddPortResponse) = packet.decode(ctx) else {
                    return false;
                };

                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.state.ports(ctx.props().direction).borrow();

        let onclick = ctx.link().callback(|_| Msg::AddPort);

        html! {
            <div class="rows gap-s page">
                {for ports.iter().enumerate().map(|(index, port)| {
                    html! {
                        <div key={index} class="columns gap-s">
                            <section>{&port.name}</section>
                            <section class="push">
                                <BtnLink to={Route::PortRouting { direction: ctx.props().direction, port: index }} class={"sm"}>{"routing"}</BtnLink>
                            </section>
                        </div>
                    }
                })}

                {ports.is_empty().then(|| html! {
                    <div>
                        <span class="text warning">{"No ports"}</span>
                    </div>
                })}

                <div>
                    <button class="btn primary" {onclick}>{"Add Port"}</button>
                </div>
            </div>
        }
    }
}
