use api::PortUuid;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::{Direction, Global};

pub(crate) enum Msg {
    SetGlobal(Global),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) direction: Direction,
    pub(crate) port: PortUuid,
    pub(crate) ready: bool,
}

pub(crate) struct PortRouting {
    global: Global,
    _state_handle: ContextHandle<Global>,
}

impl Component for PortRouting {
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
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.global.ports(ctx.props().direction).borrow();
        let related = self.global.ports(ctx.props().direction.inverse()).borrow();

        let Some(port) = ports.get(&ctx.props().port) else {
            return html! {
                <div class="page banner warning">
                    {"Port not found"}
                </div>
            };
        };

        html! {
            <div class="rows gap-xs page">
                <h4>{format!("Routing for port: {}", port.name)}</h4>

                <div class="rows gap-s">
                    {for related.values().map(|p| {
                        html! {
                            <div class="port columns">
                                <input type="checkbox" />
                                <span class="name">{&p.name}</span>
                            </div>
                        }
                    })}
                </div>
            </div>
        }
    }
}
