use std::collections::HashSet;

use api::{BusUuid, Channel, Direction, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::Slider;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Group {
    Direction(Direction),
    Bus(BusUuid),
}

pub(crate) enum Msg {
    SetGlobal(Global),
    Toggle(Group),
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
    hide: HashSet<Group>,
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
            Msg::Toggle(group) => {
                if self.hide.contains(&group) {
                    self.hide.remove(&group);
                } else {
                    self.hide.insert(group);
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
        let buses = self.global.buses.borrow();

        let mut inner = VList::default();

        for direction in [Direction::Input, Direction::Output] {
            if self.hide.contains(&Group::Direction(direction)) {
                continue;
            }

            let sliders = self.global.sliders(direction).borrow();
            let ports = self.global.ports(direction).borrow();
            let gains = self.global.samples(direction).borrow();

            inner.push(html! {
                <div class="rows fill">
                    <h4>{direction.long()}</h4>

                    <div class="columns gap-sm">
                        {for sliders.values().map(|s| {
                            let port_id = s.port_id;
                            let gain = gains.get(s.port_id);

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

        let a = [Direction::Input, Direction::Output]
            .into_iter()
            .map(|direction| {
                let group = Group::Direction(direction);

                let onclick = ctx.link().callback(move |_| Msg::Toggle(group));
                let classes = classes!(
                    "btn",
                    "btn-primary",
                    "btn-sm",
                    (!self.hide.contains(&group)).then_some("active")
                );

                html! {
                    <button class={classes} {onclick}>{direction.short()}</button>
                }
            });

        let b = buses.values().into_iter().map(|bus| {
            let group = Group::Bus(bus.id);

            let onclick = ctx.link().callback(move |_| Msg::Toggle(group));

            let classes = classes!(
                "btn",
                "btn-primary",
                "btn-sm",
                (!self.hide.contains(&group)).then_some("active")
            );

            html! {
                <button class={classes} {onclick}>{bus.name.clone()}</button>
            }
        });

        let controls = a.chain(b);

        html! {
            <>
                <div class="btn-group">
                    <span class="btn btn-sm btn-input disabled">{"Knobs:"}</span>
                    {for controls}
                </div>

                <div class="columns push gap-xs">
                    {inner}
                </div>
            </>
        }
    }
}
