use std::collections::HashSet;

use api::{BusUuid, Direction, PortUuid};
use musli_web::yew021 as ws;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;
use yew::virtual_dom::VList;

use crate::Global;
use crate::components::Slider;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MixPortState {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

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
    pub(crate) onportstate: Callback<(Direction, PortUuid, MixPortState)>,
    pub(crate) onbusportstate: Callback<(BusUuid, PortUuid, MixPortState)>,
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

            let ports = self.global.ports(direction).borrow();
            let samples = self.global.samples(direction).borrow();

            inner.push(html! {
                <div class="rows fill">
                    <h4>{direction.long()}</h4>

                    <div class="columns gap-sm">
                        {for ports.values().map(|p| {
                            let port_id = p.id;
                            let sample = samples.get(p.id);

                            let base = MixPortState {
                                gain: p.slider.gain,
                                mute: p.slider.mute,
                                solo: p.slider.solo,
                            };

                            let ongain = ctx.props().onportstate.reform(move |gain| (direction, port_id, MixPortState { gain, ..base }));
                            let onmute = ctx.props().onportstate.reform(move |mute| (direction, port_id, MixPortState { mute, ..base }));
                            let onsolo = ctx.props().onportstate.reform(move |solo| (direction, port_id, MixPortState { solo, ..base }));

                            html! {
                                <Slider
                                    {ongain}
                                    gain={p.slider.gain}
                                    disabled={!ctx.props().ready}
                                    name={p.name.clone()}
                                    channel={p.channel}
                                    {sample}
                                    {onmute}
                                    mute={p.slider.mute}
                                    {onsolo}
                                    solo={p.slider.solo} />
                            }
                        })}
                    </div>
                </div>
            });
        }

        for bus in buses.values() {
            if self.hide.contains(&Group::Bus(bus.id)) {
                continue;
            }

            let gains = self.global.samples(Direction::Input).borrow();
            let ports = self.global.ports(Direction::Input).borrow();

            let mut input_ports = Vec::new();

            for (port_id, _) in bus.links.iter() {
                if let Some(p) = ports.get(&port_id) {
                    input_ports.push(p);
                }
            }

            input_ports.sort_by_key(|p| (p.order, p.id));

            inner.push(html! {
                <div class="rows fill">
                    <h4>{bus.name.clone()}</h4>

                    <div class="columns gap-sm">
                        {for input_ports.into_iter().map(|p| {
                            let bus_id = bus.id;
                            let port_id = p.id;
                            let gain = gains.get(p.id);

                            let base = MixPortState {
                                gain: p.slider.gain,
                                mute: p.slider.mute,
                                solo: p.slider.solo,
                            };

                            let ongain = ctx.props().onbusportstate.reform(move |gain| (bus_id, port_id, MixPortState { gain, ..base }));
                            let onmute = ctx.props().onbusportstate.reform(move |mute| (bus_id, port_id, MixPortState { mute, ..base }));
                            let onsolo = ctx.props().onbusportstate.reform(move |solo| (bus_id, port_id, MixPortState { solo, ..base }));

                            html! {
                                <Slider
                                    {ongain}
                                    gain={p.slider.gain}
                                    disabled={!ctx.props().ready}
                                    name={p.name.clone()}
                                    channel={p.channel}
                                    {gain}
                                    {onmute}
                                    mute={p.slider.mute}
                                    {onsolo}
                                    solo={p.slider.solo} />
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
