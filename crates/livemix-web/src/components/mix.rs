use std::rc::Rc;

use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::State;
use crate::components::Slider;

pub(crate) enum Msg {
    SetState(Rc<State>),
    SetVolume(usize, f32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    pub(crate) ws: ws::Handle,
    pub(crate) onvolume: Callback<(usize, f32)>,
}

pub(crate) struct Mix {
    state: Rc<State>,
    _state_handle: ContextHandle<Rc<State>>,
}

impl Component for Mix {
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

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetVolume(port, volume) => {
                ctx.props().onvolume.emit((port, volume));
                false
            }
            Msg::SetState(state) => {
                log::info!("new state");
                self.state = state;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        html! {
            <div class="columns push gap-xs">
                {for self.state.sliders.borrow().iter().enumerate().map(|(index, s)| {
                    let onvolume = ctx.link().callback(move |v: f32| Msg::SetVolume(index, v));
                    html!(<Slider {onvolume} volume={s.volume} disabled={!ctx.props().ready} />)
                })}
            </div>
        }
    }
}
