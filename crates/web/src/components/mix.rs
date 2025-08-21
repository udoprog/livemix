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
    show: HashSet<Group>,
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
            show: HashSet::from([
                Group::Direction(Direction::Input),
                Group::Direction(Direction::Output),
            ]),
            _state_handle,
        }
    }

    fn update(&mut self, _: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Toggle(group) => {
                if self.show.contains(&group) {
                    self.show.remove(&group);
                } else {
                    self.show.insert(group);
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

        let direction_sliders = |direction: Direction| {
            if !self.show.contains(&Group::Direction(direction)) {
                return None;
            }

            let ports = self.global.ports(direction).borrow();
            let samples = self.global.samples(direction).borrow();

            Some(html! {
                <div class="rows">
                    <h4 class="mix-title">{direction.long()}</h4>

                    <div class="columns slider-gap">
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
                                    from={p.name.clone()}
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
            })
        };

        let direction_button = |direction: Direction| {
            let group = Group::Direction(direction);

            let onclick = ctx.link().callback(move |_| Msg::Toggle(group));
            let classes = classes!(
                "btn",
                "btn-primary",
                "btn-sm",
                self.show.contains(&group).then_some("active")
            );

            html! {
                <button class={classes} {onclick}>{direction.short()}</button>
            }
        };

        let mut inner = VList::default();
        inner.extend(direction_sliders(Direction::Input));

        for bus in buses.values() {
            if !self.show.contains(&Group::Bus(bus.id)) {
                continue;
            }

            let input_ports = self.global.ports(Direction::Input).borrow();
            let output_ports = self.global.ports(Direction::Output).borrow();
            let samples = self.global.bus_samples().borrow();

            let mut links = Vec::new();

            for (from_port_id, to_port_id) in bus.links.iter() {
                if let (Some(from), Some(to)) = (
                    input_ports.get(&from_port_id),
                    output_ports.get(&to_port_id),
                ) {
                    links.push((from, to));
                }
            }

            links.sort_by_key(|(from, to)| (from.order, from.id, to.order, to.id));

            inner.push(html! {
                <div class="rows">
                    <h4 class="mix-title">{bus.name.clone()}</h4>

                    <div class="columns slider-gap">
                        {for links.into_iter().flat_map(|(from, to)| {
                            let bus_id = bus.id;
                            let from_port_id = from.id;

                            let state = bus.ports.get(&from_port_id)?;
                            let sample = samples.get(bus.id, from.id);

                            let base = MixPortState {
                                gain: state.gain,
                                mute: state.mute,
                                solo: state.solo,
                            };

                            let ongain = ctx.props().onbusportstate.reform(move |gain| (bus_id, from_port_id, MixPortState { gain, ..base }));
                            let onmute = ctx.props().onbusportstate.reform(move |mute| (bus_id, from_port_id, MixPortState { mute, ..base }));
                            let onsolo = ctx.props().onbusportstate.reform(move |solo| (bus_id, from_port_id, MixPortState { solo, ..base }));

                            Some(html! {
                                <Slider
                                    {ongain}
                                    gain={state.gain}
                                    disabled={!ctx.props().ready}
                                    from={from.name.clone()}
                                    to={to.name.clone()}
                                    channel={to.channel}
                                    {sample}
                                    {onmute}
                                    mute={state.mute}
                                    {onsolo}
                                    solo={state.solo} />
                            })
                        })}
                    </div>
                </div>
            });
        }

        inner.extend(direction_sliders(Direction::Output));

        let buses = buses.values().into_iter().map(|bus| {
            let group = Group::Bus(bus.id);

            let onclick = ctx.link().callback(move |_| Msg::Toggle(group));

            let classes = classes!(
                "btn",
                "btn-primary",
                "btn-sm",
                self.show.contains(&group).then_some("active")
            );

            html! {
                <button class={classes} {onclick}>{bus.name.clone()}</button>
            }
        });

        let controls = [direction_button(Direction::Input)]
            .into_iter()
            .chain(buses)
            .chain([direction_button(Direction::Output)]);

        html! {
            <section class="rows gap fill slider-pad">
                <section class="pad-sm">
                    <div class="btn-group">
                        <span class="btn btn-sm btn-input disabled">{"Knobs:"}</span>
                        {for controls}
                    </div>
                </section>

                <div class="columns columns-end push slider-gap">
                    {inner}
                </div>
            </section>
        }
    }
}
