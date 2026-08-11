use api::{BusId, ChannelMap, Direction, PortId};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, SampleSource, Toggle};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::ui::{OpenWindows, RoutingFilter};

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Something this component reads moved.
    Changed,
    /// Narrow the view to one part of the graph, in a window of its own. Never
    /// this window: a press naming what to look at has asked to see it beside
    /// what is already here, not instead of it.
    ShowRoutes(RoutingFilter),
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
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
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

        let (open_windows, _open_windows_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetOpenWindows))
            .expect_throw("missing open windows");

        Self {
            global,
            _global_handle,
            _ports,
            _buses,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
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
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Changed => true,
            Msg::ShowRoutes(filter) => {
                self.open_windows.show_routing(filter);
                false
            }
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
            if let Some(filter_bus) = filter_bus
                && bus.id != filter_bus {
                    return None;
                }

            let bus_id = bus.id;
            let channels = bus.channels().len();

            // **A stereo bus is named once, over the channels it is made of.**
            // "Main L" beside "Main R" is the name read twice and the side read
            // last, where what is being picked between those two columns is
            // which side of one bus. So the name stands over the pair as the
            // bus's own band, and each channel is left saying only which of them
            // it is: the same grouping the patchbay gives the ports of one node,
            // turned through ninety degrees where the bus is a column head.
            //
            // A mono bus has nothing to group. Its band *is* its channel, so it
            // keeps the name and the grid is one column narrower; the head would
            // otherwise be the same word standing over one copy of itself.
            let grouped = channels > 1;

            // The column a group head stands in, beside the rows it covers. It
            // is a column of the grid rather than a box around the rows, because
            // every row here stands in the same columns; see `.matrix`.
            let names = if grouped { 2 } else { 1 };

            // A bus is routed a side at a time (sources onto its channels, then
            // its channels onto destinations), and the two are independent:
            // nothing about a source reaches a destination except through the
            // bus mix.
            //
            // **Both sides are drawn in one grid all the same**, as many columns
            // wide as the wider of them, so that the column of names is one
            // width for both and every tick in the window stands in a column
            // that begins at the same place. Two grids are two column sets, and
            // the two sides of one bus reading as two ragged tables is the same
            // fact said twice in two shapes.
            let width = names + channels.max(outputs.len());

            // What carries a row past the column the group heads stand in. Only
            // the rows a head is actually *in* fill it, so every other row says
            // it is empty: auto-placement puts the first cell of a row in the
            // first column, and a row that skipped it would put its name where
            // the head belongs.
            let lead = || grouped.then(|| html! { <section class="matrix-cell" /> });

            // The bus's own band, spanning the channels it is made of. Written
            // as `bus.name` and not as a channel label because that is exactly
            // what a group head says: what these columns are, as opposed to
            // which of them is which.
            let group_head = grouped.then(|| html! {
                <section class="matrix-row">
                    {lead()}
                    <section class="matrix-cell" />
                    <section
                        class="matrix-cell matrix-group-head"
                        style={format!("grid-column: span {channels};")}>
                        <Channel
                            style={bus.style}
                            source={SampleSource::Bus(bus_id)}
                            title={bus.name.clone()}>
                            {bus.name.clone()}
                        </Channel>
                    </section>
                </section>
            });

            // The same head on the other side of the matrix, where the bus is
            // read down the side rather than across the top: it belongs to every
            // row of the group, so it is written in the first of them and spans
            // the rest.
            let out_rows = bus.channels().map(|bus_channel| {
                let ticks = outputs.iter().map(|&(to, to_channel)| {
                    let to_id = to.id;
                    let shown = bus.output_delivery(to);
                    let checked = shown.get(bus_channel, to_channel);
                    let channels = shown.with(bus_channel, to_channel, !checked);

                    let onclick = ctx.link().callback(move |()| {
                        Msg::SetOutputChannels(bus_id, to_id, channels)
                    });

                    html! {
                        <section class="matrix-cell route">
                            <Toggle {checked} {onclick} />
                        </section>
                    }
                }).collect::<Vec<_>>();

                html! {
                    <section class="matrix-row">
                        {(grouped && bus_channel == 0).then(|| html! {
                            <section
                                class="matrix-cell matrix-group-side"
                                style={format!("grid-row: span {channels};")}>
                                <Channel
                                    style={bus.style}
                                    source={SampleSource::Bus(bus_id)}
                                    title={bus.name.clone()}>
                                    {bus.name.clone()}
                                </Channel>
                            </section>
                        })}

                        <section class="matrix-cell matrix-side">
                            <Channel
                                style={bus.style}
                                source={SampleSource::Bus(bus_id)}
                                channel={bus_channel}>
                                {bus.channel_side(bus_channel)}
                            </Channel>
                        </section>

                        {for ticks}
                    </section>
                }
            }).collect::<Vec<_>>();

            // Gathered into a group only where there is a head to gather them
            // under: what the wrapper does is let the rows after the first begin
            // *beside* the head rather than being sent back to column one, and a
            // lone row has nothing standing beside it.
            let out_rows = if grouped {
                html! { <div class="matrix-group">{for out_rows}</div> }
            } else {
                html! { <>{for out_rows}</> }
            };

            let matrix = html! {
                <section
                    class="matrix"
                    style={format!("grid-template-columns: repeat({width}, max-content);")}>
                    {group_head}

                    <section class="matrix-row">
                        {lead()}
                        <section class="matrix-cell matrix-corner">
                            <span class="matrix-axis">{self.l10n.text("matrix-in")}</span>
                        </section>

                        {for bus.channels().map(|bus_channel| html! {
                            <section class="matrix-cell matrix-col">
                                <Channel
                                    vertical=true
                                    style={bus.style}
                                    source={SampleSource::Bus(bus_id)}
                                    channel={bus_channel}>
                                    <span class="name">{bus.channel_side(bus_channel)}</span>
                                </Channel>
                            </section>
                        })}
                    </section>

                    {for inputs.iter().map(|&(from, from_channel)| {
                        let from_id = from.id;
                        let shown = bus.input_delivery(from);

                        html! {
                            <section class="matrix-row">
                                {lead()}
                                <section class="matrix-cell matrix-side">
                                    <Channel
                                        onclick={ctx.link().callback(move |()| Msg::ShowRoutes(
                                            RoutingFilter::port(Direction::Input, from_id)
                                        ))}
                                        style={from.style}
                                        source={SampleSource::Port(from_id)}
                                        channel={from_channel}
                                        title={self.l10n.msg("routing-only", &args([("name", from.name.as_str())]))}>
                                        {from.channel_label(from_channel)}
                                    </Channel>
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
                                        <section class="matrix-cell route">
                                            <Toggle {checked} {onclick} />
                                        </section>
                                    }
                                })}
                            </section>
                        }
                    })}

                    <section class="matrix-row matrix-split">
                        {lead()}
                        <section class="matrix-cell matrix-corner">
                            <span class="matrix-axis">{self.l10n.text("matrix-out")}</span>
                        </section>

                        {for outputs.iter().map(|&(to, to_channel)| {
                            // Copied out of the borrow before the callback takes
                            // it: a callback outlives this render, so capturing
                            // the port itself would hold the model borrowed.
                            let to_id = to.id;

                            html! {
                            <section class="matrix-cell matrix-col">
                                <Channel
                                    vertical=true
                                    onclick={ctx.link().callback(move |()| Msg::ShowRoutes(
                                        RoutingFilter::port(Direction::Output, to_id)
                                    ))}
                                    style={to.style}
                                    source={SampleSource::Port(to_id)}
                                    channel={to_channel}
                                    title={self.l10n.msg("routing-only", &args([("name", to.name.as_str())]))}>
                                    <span class="name">{to.channel_label(to_channel)}</span>
                                </Channel>
                            </section>
                            }
                        })}
                    </section>

                    {out_rows}
                </section>
            };

            let content = html! {
                <div class="rows">
                    <h4 class="matrix-title">
                        // The whole bus rather than one channel of it: what this
                        // names is the bus the two matrices below are about, so
                        // its meter is the loudest of whatever it carries.
                        <Channel
                            onclick={ctx.link().callback(move |()| Msg::ShowRoutes(
                                RoutingFilter::bus(bus_id)
                            ))}
                            source={SampleSource::Bus(bus_id)}
                            title={self.l10n.text("routing-only-bus")}
                        >{bus.name.clone()}</Channel>

                        {bus.kind.is_stereo().then(|| html! {
                            <span class="btn btn-input disabled" title={self.l10n.text("routing-stereo-hint")}>{self.l10n.text("routing-stereo")}</span>
                        })}
                    </h4>

                    {matrix}
                </div>
            };

            Some(content)
        });

        html! {
            <div class="rows">
                {for buses}
            </div>
        }
    }
}
