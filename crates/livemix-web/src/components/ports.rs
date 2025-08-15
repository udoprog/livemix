use std::rc::Rc;

use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::BtnLink;
use crate::{Direction, Route, State};

pub(crate) enum Msg {
    SetState(Rc<State>),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) direction: Direction,
    pub(crate) ready: bool,
}

pub(crate) struct Ports {
    state: Rc<State>,
    _state_handle: ContextHandle<Rc<State>>,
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
                        <span class="text primary">{"No ports"}</span>
                    </div>
                })}

                <div>
                    <button class="btn primary">{"Add Port"}</button>
                </div>
            </div>
        }
    }
}
