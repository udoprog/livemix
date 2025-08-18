use std::collections::HashSet;

use api::{Channel, Direction, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::Slider;

pub(crate) enum Msg {
    SetGlobal(Global),
    Toggle(Direction),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    pub(crate) ws: ws::Handle,
    pub(crate) onvolume: Callback<(Direction, PortUuid, f32)>,
    pub(crate) onmute: Callback<(Direction, PortUuid, bool)>,
    pub(crate) onsolo: Callback<(Direction, PortUuid, bool)>,
}

pub(crate) struct Mix {
    global: Global,
    hide: HashSet<Direction>,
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
            hide: HashSet::new(),
            _state_handle,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Toggle(direction) => {
                if self.hide.contains(&direction) {
                    self.hide.remove(&direction);
                } else {
                    self.hide.insert(direction);
                }

                true
            }
            Msg::SetGlobal(global) => {
                self.global = global;
                true
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let mut inner = VList::default();

        for direction in [Direction::Input, Direction::Output] {
            if self.hide.contains(&direction) {
                continue;
            }

            let sliders = self.global.sliders(direction).borrow();
            let ports = self.global.ports(direction).borrow();
            let gains = self.global.samples(direction).borrow();

            inner.push(html! {
                <div class="rows fill">
                    <h4>{direction.long()}</h4>

                    <div class="columns gap-sm">
                        {for sliders.values().enumerate().map(|(index, s)| {
                            let port_id = s.port_id;
                            let gain = gains.get(index).copied().unwrap_or_default();

                            let name;
                            let channel;

                            if let Some(p) = ports.get(&s.port_id) {
                                name = p.name.clone();
                                channel = p.channel;
                            } else {
                                name = String::default();
                                channel = Channel::default();
                            }

                            let onvolume = ctx.props().onvolume.reform(move |v: f32| (direction, port_id, v));
                            let onmute = ctx.props().onmute.reform(move |v: bool| (direction, port_id, v));
                            let onsolo = ctx.props().onsolo.reform(move |v: bool| (direction, port_id, v));

                            html! {
                                <Slider
                                    {onvolume}
                                    volume={s.volume}
                                    disabled={!ctx.props().ready}
                                    {name}
                                    {channel}
                                    {gain}
                                    {onmute}
                                    mute={s.mute}
                                    {onsolo}
                                    solo={s.solo} />
                            }
                        })}
                    </div>
                </div>
            });
        }

        let controls = [Direction::Input, Direction::Output]
            .into_iter()
            .map(|direction| {
                let onclick = ctx.link().callback(move |_| Msg::Toggle(direction));
                let classes = classes!(
                    "btn",
                    "primary",
                    (!self.hide.contains(&direction)).then_some("active")
                );

                html! {
                    <button class={classes} {onclick}>{direction.long()}</button>
                }
            });

        html! {
            <>
                <div class="columns gap-sm">
                    {for controls}
                </div>

                <div class="columns push gap-xs">
                    {inner}
                </div>
            </>
        }
    }
}
