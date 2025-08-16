use api::PortUuid;
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::Slider;
use crate::{Direction, Global};

pub(crate) enum Msg {
    SetGlobal(Global),
    SetVolume(PortUuid, f32),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    pub(crate) direction: Direction,
    pub(crate) ws: ws::Handle,
    pub(crate) onvolume: Callback<(PortUuid, f32)>,
}

pub(crate) struct Mix {
    global: Global,
    _state_handle: ContextHandle<Global>,
}

impl Component for Mix {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (state, _state_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetGlobal))
            .expect_throw("missing global");

        Self {
            global: state,
            _state_handle,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetVolume(port, volume) => {
                ctx.props().onvolume.emit((port, volume));
                false
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let sliders = self.global.sliders(ctx.props().direction).borrow();
        let ports = self.global.ports(ctx.props().direction).borrow();

        html! {
            <div class="columns push gap-xs">
                {for sliders.values().enumerate().map(|(index, s)| {
                    let port_id = s.port_id;

                    let gain = match ctx.props().direction  {
                        Direction::Input => self.global.input_samples.borrow().get(index).copied().unwrap_or_default(),
                        Direction::Output => self.global.output_samples.borrow().get(index).copied().unwrap_or_default(),
                    };

                    let title = if let Some(p) = ports.get(&s.port_id) {
                        p.name.clone()
                    } else {
                        String::from("")
                    };

                    let onvolume = ctx.link().callback(move |v: f32| Msg::SetVolume(port_id, v));
                    html!(<Slider {onvolume} volume={s.volume} disabled={!ctx.props().ready} {title} {gain} />)
                })}
            </div>
        }
    }
}
