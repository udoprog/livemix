use api::{BusId, ChannelMap, Direction, PortId, SampleTarget};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::components::{LineMeter, PortLink, Toggle};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::{Global, Route};

pub(crate) enum Msg {
    SetL10n(L10n),
    /// Something this component reads moved.
    Changed,
    /// Reassign which source channels feed which bus channels.
    SetInputChannels(BusId, PortId, ChannelMap),
    /// Reassign which bus channels feed which destination channels.
    SetOutputChannels(BusId, PortId, ChannelMap),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) filter_from: PortId,
    #[prop_or_default]
    pub(crate) filter_to: PortId,
    #[prop_or_default]
    pub(crate) filter_bus: Option<BusId>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Routing {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
}

impl Component for Routing {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        Self {
            global,
            _global_handle,
            _ports,
            _buses,
            l10n,
            _l10n_handle,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props().ready != old.ready
            || ctx.props().filter_from != old.filter_from
            || ctx.props().filter_to != old.filter_to
            || ctx.props().filter_bus != old.filter_bus
    }

    #[inline]
    fn update(&mut self, _ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Changed => true,
            Msg::SetInputChannels(bus_id, from_port, channels) => {
                self.global
                    .set_bus_input_channels(bus_id, from_port, channels);
                true
            }
            Msg::SetOutputChannels(bus_id, to_port, channels) => {
                self.global
                    .set_bus_output_channels(bus_id, to_port, channels);
                true
            }
        }
    }

    #[inline]
    fn rendered(&mut self, ctx: &Context<Self>, _first_render: bool) {
        if ctx.props().ready {
            crate::e2e::page("page-routing");
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();
        let filter_from = ctx.props().filter_from;
        let filter_to = ctx.props().filter_to;
        let filter_bus = ctx.props().filter_bus;

        // Both axes are expanded a channel at a time, so each side of a stereo
        // port is routed on its own, the same way the patchbay treats them.
        let inputs = ports
            .values()
            .filter(|p| p.direction == Direction::Input)
            .filter(|p| filter_from.is_empty() || p.id == filter_from)
            .flat_map(|p| p.channels().map(move |channel| (p, channel)))
            .collect::<Vec<_>>();

        let outputs = ports
            .values()
            .filter(|p| p.direction == Direction::Output)
            .filter(|p| filter_to.is_empty() || p.id == filter_to)
            .flat_map(|p| p.channels().map(move |channel| (p, channel)))
            .collect::<Vec<_>>();

        let buses = buses.values().flat_map(|bus| {
            if let Some(filter_bus) = filter_bus {
                if bus.id != filter_bus {
                    return None;
                }
            }

            let bus_id = bus.id;

            // A bus is routed a side at a time, so it gets a matrix per side:
            // sources onto its channels, then its channels onto destinations.
            // The two are independent: nothing about a source reaches a
            // destination except through the bus mix.
            let input_matrix = html! {
                <section class="table table-routing">
                    <section class="table-row">
                        <section class="table-cell corner">
                            <span class="btn btn-input disabled">{self.l10n.text("routing-in")}</span>
                        </section>

                        {for bus.channels().map(|bus_channel| html! {
                            <section class="table-cell column-header">
                                <port style={bus.style.port_style()}>
                                    {bus.channel_label(bus_channel)}

                                    <LineMeter
                                        target={SampleTarget::Bus { id: bus_id }}
                                        channel={bus_channel} />
                                </port>
                            </section>
                        })}
                    </section>

                    {for inputs.iter().map(|&(from, from_channel)| {
                        let from_id = from.id;
                        let shown = bus.input_delivery(from);

                        html! {
                            <section class="table-row">
                                <section class="table-cell row-header">
                                    <PortLink
                                        to={Route::PortRouting { direction: Direction::Input, port_id: from_id }}
                                        style={from.style.port_style()}
                                        title={self.l10n.msg("routing-only", &args([("name", from.name.as_str())]))}>
                                        {from.channel_label(from_channel)}

                                        <LineMeter
                                            target={SampleTarget::Port { id: from_id }}
                                            channel={from_channel} />
                                    </PortLink>
                                </section>

                                {for bus.channels().map(|bus_channel| {
                                    let checked = shown.get(from_channel, bus_channel);

                                    // Ticking the first cell of an unused route
                                    // brings it into the mix; unticking its last
                                    // one takes it back out.
                                    let channels = shown.with(from_channel, bus_channel, !checked);

                                    let onclick = ctx.link().callback(move |()| {
                                        Msg::SetInputChannels(bus_id, from_id, channels)
                                    });

                                    html! {
                                        <section class="table-cell middle route">
                                            <Toggle {checked} {onclick} />
                                        </section>
                                    }
                                })}
                            </section>
                        }
                    })}
                </section>
            };

            let output_matrix = html! {
                <section class="table table-routing">
                    <section class="table-row">
                        <section class="table-cell corner">
                            <span class="btn btn-input disabled">{self.l10n.text("routing-out")}</span>
                        </section>

                        {for outputs.iter().map(|&(to, to_channel)| html! {
                            <section class="table-cell column-header">
                                <PortLink
                                    to={Route::PortRouting { direction: Direction::Output, port_id: to.id }}
                                    style={to.style.port_style()}
                                    title={self.l10n.msg("routing-only", &args([("name", to.name.as_str())]))}>
                                    {to.channel_label(to_channel)}

                                    <LineMeter
                                        target={SampleTarget::Port { id: to.id }}
                                        channel={to_channel} />
                                </PortLink>
                            </section>
                        })}
                    </section>

                    {for bus.channels().map(|bus_channel| html! {
                        <section class="table-row">
                            <section class="table-cell row-header">
                                <port style={bus.style.port_style()}>
                                    {bus.channel_label(bus_channel)}

                                    <LineMeter
                                        target={SampleTarget::Bus { id: bus_id }}
                                        channel={bus_channel} />
                                </port>
                            </section>

                            {for outputs.iter().map(|&(to, to_channel)| {
                                let to_id = to.id;
                                let shown = bus.output_delivery(to);
                                let checked = shown.get(bus_channel, to_channel);
                                let channels = shown.with(bus_channel, to_channel, !checked);

                                let onclick = ctx.link().callback(move |()| {
                                    Msg::SetOutputChannels(bus_id, to_id, channels)
                                });

                                html! {
                                    <section class="table-cell middle route">
                                        <Toggle {checked} {onclick} />
                                    </section>
                                }
                            })}
                        </section>
                    })}
                </section>
            };

            let content = html! {
                <div class="rows">
                    <h4>
                        <PortLink to={Route::BusRouting { bus_id }} title={self.l10n.text("routing-only-bus")}>{bus.name.clone()}</PortLink>

                        {bus.kind.is_stereo().then(|| html! {
                            <span class="btn btn-input disabled" title={self.l10n.text("routing-stereo-hint")}>{self.l10n.text("routing-stereo")}</span>
                        })}
                    </h4>

                    {input_matrix}
                    {output_matrix}
                </div>
            };

            Some(content)
        });

        html! {
            <div class="page">
                {for buses}
            </div>
        }
    }
}
