use std::rc::Rc;

use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::{Direction, State};

pub(crate) enum Msg {
    SetState(Rc<State>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) direction: Direction,
    pub(crate) port: usize,
    pub(crate) ready: bool,
}

pub(crate) struct Routing {
    state: Rc<State>,
    _state_handle: ContextHandle<Rc<State>>,
}

impl Component for Routing {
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
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetState(state) => {
                self.state = state;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.state.ports(ctx.props().direction).borrow();

        let Some(port) = ports.get(ctx.props().port) else {
            return html! {
                <div class="page banner warning">
                    {"Port not found"}
                </div>
            };
        };

        html! {
            <div class="rows gap-xs page">
                <h4>{format!("Routing for `{}`", port.name)}</h4>
            </div>
        }
    }
}
