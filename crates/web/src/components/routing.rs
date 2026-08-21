use std::cell::RefCell;
use std::collections::HashMap;

use api::{
    BusId, ChainHost, ChannelMap, Direction, Insertion, PluginId, PluginKind, PortId, Sidechain,
    Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, PluginOutsWatch, SampleSource, TapSelect, Toggle};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener, Port};
use crate::ui::{ContextMenu, OpenWindows, RoutingFilter, RoutingKind, RoutingKinds};

/// One tick of a matrix: the two ends it joins, and which channel of each.
///
/// **This is the whole of what a press on a cell carries**, and it is why the
/// presses can be made once. A press used to carry the assignment it would
/// write, which meant working that assignment out for every cell of the grid on
/// every render, a `ChannelMap` copied and edited per tick, so that one of them
/// could eventually be used. What is written is now worked out when the
/// press arrives, against the model as it is at that moment, which is also the
/// more honest answer: a map computed at render time is a map from before
/// whatever else has happened since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Cell {
    /// A source channel feeding a bus channel.
    Input {
        bus: BusId,
        port: PortId,
        from: usize,
        to: usize,
    },
    /// A bus channel delivered to a destination channel.
    Output {
        bus: BusId,
        port: PortId,
        from: usize,
        to: usize,
    },
    /// A source channel delivered straight to a destination channel, with no
    /// bus in between. Two ports rather than a bus and a port, which is the
    /// whole of what makes a direct out a different kind of tick.
    Direct {
        source: PortId,
        port: PortId,
        from: usize,
        to: usize,
    },
    /// A source channel feeding one channel of an effect's detector.
    ///
    /// **One detector, so one source port.** Ticking a cell on a port the
    /// effect is not keyed off moves the key there rather than adding a second
    /// one; ticking one on the port it is already keyed off edits the fold.
    /// That is what the model allows, and a grid offering otherwise would be
    /// lying about it.
    Key {
        host: ChainHost,
        plugin: PluginId,
        port: PortId,
        from: usize,
        to: usize,
    },
    /// One channel of one of an effect's outputs delivered to a destination
    /// channel. Free toggles: an output is a source like any other, so it may
    /// feed as many destinations as it is pointed at.
    Tap {
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        port: PortId,
        from: usize,
        to: usize,
    },
}

/// An empty cell in the column of run heads, and one in the column of names.
///
/// Every row states which of the two columns each of its name cells stands in
/// (`.matrix-run`, `.matrix-name`) rather than leaving it to the flow: a grid is
/// as wide as the wider of the two matrices in it, so a shorter one's rows leave
/// room that auto-placement will happily fill with the row below.
fn run_cell() -> Html {
    html! { <section class="matrix-cell matrix-run" /> }
}

fn name_cell() -> Html {
    html! { <section class="matrix-cell matrix-name" /> }
}

/// A spacer among the ticks, which are placed by the flow: a run with one
/// channel has no head to stand over it, and the heads after it still have to
/// land on their own columns.
fn spacer() -> Html {
    html! { <section class="matrix-cell" /> }
}

/// One effect, and everything a matrix needs to draw both sides of it.
///
/// A plugin has no channel layout of its own and no colours of its own: it
/// processes whatever the strip hands it, so its detector and its outputs are
/// that strip's width, and it is drawn in that strip's colours — which is what
/// puts it in the same rectangle as the channel it is working on.
struct Effect {
    host: ChainHost,
    id: PluginId,
    kind: PluginKind,
    /// What the strip it runs on is called. A plugin's own name is its kind, and
    /// several strips have one of those.
    host_name: String,
    style: Style,
    width: usize,
    sidechain: Sidechain,
    /// Whether the chain carries on with what it produced; see
    /// [`api::SetPluginInChainRequest`].
    in_chain: bool,
}

impl Effect {
    /// Which side of the effect a channel is, or the effect itself where it
    /// carries only one.
    ///
    /// **Its own short name and not the strip's**, unlike a bus, whose mono
    /// channel is simply the bus: an effect stands in a section whose rows are
    /// the strips it can be fed by, and one of those strips is the one it runs
    /// on — so a mono detector named after its host is a column with the same
    /// name as a row.
    fn side(&self, channel: usize) -> String {
        if self.width < 2 {
            return self.kind.tag().to_owned();
        }

        if channel == 0 { "L" } else { "R" }.to_owned()
    }
}

/// One run of an axis: the port a stretch of channels belongs to, and how many
/// of them there are.
///
/// An axis is expanded a channel at a time, so each side of a stereo port is
/// routed on its own; what a run says is which of those channels belong to one
/// thing, which is what a group head stands over. They come out of the axis in
/// order and are contiguous by construction, since the axis is built port by
/// port.
struct Run<'a> {
    port: &'a Port,
    span: usize,
}

/// The runs one axis falls into.
fn runs<'a>(channels: &[(&'a Port, usize)]) -> Vec<Run<'a>> {
    let mut runs: Vec<Run<'a>> = Vec::new();

    for (port, _) in channels {
        match runs.last_mut() {
            Some(run) if run.port.id == port.id => run.span += 1,
            _ => runs.push(Run { port, span: 1 }),
        }
    }

    runs
}

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Something this component reads moved.
    Changed,
    /// Narrow the view to one part of the graph, in a window of its own. Never
    /// this window: a press naming what to look at has asked to see it beside
    /// what is already here, not instead of it.
    ShowRoutes(RoutingFilter),
    /// Make or break the assignment one cell stands for. Ticking the first cell
    /// of an unused route brings it into the mix; unticking its last one takes
    /// it back out.
    Toggle(Cell),
    /// Say whether the chain carries on with what one effect produced.
    ToggleInChain(ChainHost, PluginId),
    /// Open one effect's own window, which is where what it *does* is set.
    ShowEffect(ChainHost, PluginId),
    /// Put one effect's menu up where the pointer is, or take it down.
    ToggleMenu(Option<(ChainHost, PluginId, f64, f64)>),
    /// Move where one effect's key is tapped, leaving its source alone.
    SetKeyInsertion(ChainHost, PluginId, Insertion),
    /// Show or hide one kind of thing. Reported up rather than kept here: how
    /// much of the graph a window is drawing is the window's, so it survives
    /// being closed and comes back with it.
    ToggleKind(RoutingKind),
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
    /// Only this effect's own routes; see [`RoutingFilter::effect`].
    #[prop_or_default]
    pub(crate) filter_effect: Option<(ChainHost, PluginId)>,
    /// How much of the graph to draw; see [`RoutingKinds`].
    #[prop_or_default]
    pub(crate) kinds: RoutingKinds,
    /// Reports what the bar was set to, so the window can remember it.
    #[prop_or_default]
    pub(crate) onkinds: Callback<RoutingKinds>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Routing {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    /// The effects are as much of what this draws as the strips are: their
    /// sections, their keys and taps, and the in-chain switch in each title.
    /// Without this, a change made anywhere else — the plugin's own editor,
    /// another browser — left the matrix showing the old answer until
    /// something else happened to redraw it.
    _plugins: Listener<Change<ChainHost>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// The press each cell carries, made once per cell.
    ///
    /// A matrix is hundreds of ticks, and every one of them used to build a
    /// callback on every render, whether or not anything about that cell had
    /// moved. A press names its cell and nothing else now (see [`Cell`]), so it
    /// is the same press for as long as that cell is there and can simply be
    /// kept. Memoised the way the window manager memoises the callbacks it
    /// hands down, and for the same reason.
    ///
    /// Cells that go away leave their press behind, which costs a pointer each
    /// and is the same trade the node refs make: the alternative is walking the
    /// map against the model on every render, which is the work this is here to
    /// avoid.
    presses: RefCell<HashMap<Cell, Callback<()>>>,
    /// The effect whose menu is up, and where the pointer was when it was asked
    /// for. Placed at the pointer rather than anchored, for the reason a lane's
    /// menu is: a matrix is scrolled, so a row's *layout* box can be a long way
    /// off screen.
    menu: Option<(ChainHost, PluginId, f64, f64)>,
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
        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Changed));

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
            _plugins,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            presses: RefCell::new(HashMap::new()),
            menu: None,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Destructured rather than listed, so a prop added later cannot be left
        // off: nothing here is a callback whose identity moves per render.
        let Props {
            ready,
            filter_from,
            filter_to,
            filter_bus,
            filter_effect,
            kinds,
            onkinds: _,
            onwebsocketerror: _,
        } = ctx.props();

        *ready != old.ready
            || *filter_from != old.filter_from
            || *filter_to != old.filter_to
            || *filter_bus != old.filter_bus
            || *filter_effect != old.filter_effect
            || *kinds != old.kinds
    }

    #[inline]
    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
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
            Msg::ShowEffect(host, plugin) => {
                self.open_windows.open_at(host, plugin);
                false
            }
            Msg::ToggleMenu(menu) => {
                self.menu = menu;
                true
            }
            Msg::SetKeyInsertion(host, plugin, insertion) => {
                let Some(effect) = self.effect_of(host, plugin) else {
                    return false;
                };

                // The source and the fold are the matrix's; this is the third
                // thing a key carries and the one a cell has nowhere to say.
                let sidechain =
                    Sidechain::new(effect.sidechain.port, insertion, effect.sidechain.channels);

                self.global.set_plugin_sidechain(host, plugin, sidechain);
                self.menu = None;
                true
            }
            Msg::ToggleInChain(host, plugin) => {
                let Some(effect) = self.effect_of(host, plugin) else {
                    return false;
                };

                self.global
                    .set_plugin_in_chain(host, plugin, !effect.in_chain);
                true
            }
            Msg::ToggleKind(kind) => {
                let kinds = ctx.props().kinds.toggled(kind);

                // **Two of the three, always.** A route is a pairing, so a bar
                // that let the last two be turned off would be a window whose
                // answer to every press is a blank panel — and the way back
                // from it would be the very bar that is no longer saying
                // anything about what is on screen.
                if kinds.is_empty() {
                    return false;
                }

                ctx.props().onkinds.emit(kinds);
                false
            }
            // What the assignment *is* is read here rather than carried here:
            // the press names its cell, and the map it edits is whatever the
            // model says the moment it arrives. See [`Cell`].
            Msg::Toggle(cell) => {
                let buses = self.global.buses().borrow();
                let ports = self.global.ports().borrow();

                // A direct out joins two ports, so it is resolved on its own
                // rather than through the bus the other two share.
                if let Cell::Direct {
                    source,
                    port,
                    from,
                    to,
                } = cell
                {
                    let (Some(source), Some(port)) = (ports.get(&source), ports.get(&port)) else {
                        return false;
                    };

                    let shown = source.direct_delivery(port);
                    let channels = shown.with(from, to, !shown.get(from, to));
                    let (source_id, port_id) = (source.id, port.id);

                    drop(buses);
                    drop(ports);

                    self.global
                        .set_port_output_channels(source_id, port_id, channels);
                    return true;
                }

                // An effect's two sides are resolved on their own too: a key
                // names a plugin and a port, and a tap names a plugin's output
                // and a port, so neither has a bus to be read through.
                if let Cell::Key {
                    host,
                    plugin,
                    port,
                    from,
                    to,
                } = cell
                {
                    let (Some(source), Some(effect)) =
                        (ports.get(&port), self.effect_of(host, plugin))
                    else {
                        return false;
                    };

                    let width = source.kind.channels();

                    drop(buses);
                    drop(ports);

                    // Keyed off this port already, so the tick edits the fold.
                    // Keyed off another, or not at all, and the tick *moves* the
                    // key: one detector has one source, so this cell is the
                    // whole of the new one. See `Cell::Key`.
                    let channels = if effect.sidechain.port == port {
                        let shown = effect.sidechain.channels.resolve(width, effect.width);
                        shown.with(from, to, !shown.get(from, to))
                    } else {
                        ChannelMap::NONE.with(from, to, true)
                    };

                    // Unticking the last cell is how a key is broken, exactly as
                    // it is for every other route here.
                    let sidechain = if channels.is_empty(width, effect.width) {
                        Sidechain::NONE
                    } else {
                        Sidechain::new(port, effect.sidechain.insertion, channels)
                    };

                    self.global.set_plugin_sidechain(host, plugin, sidechain);
                    return true;
                }

                if let Cell::Tap {
                    host,
                    plugin,
                    output,
                    port,
                    from,
                    to,
                } = cell
                {
                    let (Some(to_port), Some(effect)) =
                        (ports.get(&port), self.effect_of(host, plugin))
                    else {
                        return false;
                    };

                    let width = to_port.kind.channels();

                    drop(buses);
                    drop(ports);

                    let shown = self.tap_delivery(&effect, output, port, width);
                    let channels = shown.with(from, to, !shown.get(from, to));

                    self.global
                        .set_plugin_tap(host, plugin, output, port, channels);
                    return true;
                }

                let (bus, port) = match cell {
                    Cell::Input { bus, port, .. } | Cell::Output { bus, port, .. } => (bus, port),
                    _ => return false,
                };

                let (Some(bus), Some(port)) = (buses.get(&bus), ports.get(&port)) else {
                    return false;
                };

                let shown = match cell {
                    Cell::Input { .. } => bus.input_delivery(port),
                    _ => bus.output_delivery(port),
                };

                let (from, to) = match cell {
                    Cell::Input { from, to, .. } | Cell::Output { from, to, .. } => (from, to),
                    _ => return false,
                };

                let channels = shown.with(from, to, !shown.get(from, to));
                let (bus_id, port_id) = (bus.id, port.id);

                drop(buses);
                drop(ports);

                match cell {
                    Cell::Input { .. } => self
                        .global
                        .set_bus_input_channels(bus_id, port_id, channels),
                    _ => self
                        .global
                        .set_bus_output_channels(bus_id, port_id, channels),
                }

                true
            }
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let press = |cell: Cell| self.press(ctx, cell);
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();
        let filter_from = ctx.props().filter_from;
        let filter_to = ctx.props().filter_to;
        let filter_bus = ctx.props().filter_bus;
        let filter_effect = ctx.props().filter_effect;

        // What the bar is letting through. Every section below is a pairing, so
        // each of them asks for both of its ends.
        let kinds = ctx.props().kinds;
        let show_inputs = kinds.shows(RoutingKind::Inputs);
        let show_outputs = kinds.shows(RoutingKind::Outputs);
        let show_buses = kinds.shows(RoutingKind::Buses);
        let show_effects = kinds.shows(RoutingKind::Effects);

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

        // **A stereo thing is named once, over the channels it is made of.**
        // "Main L" beside "Main R" is the name read twice and the side read
        // last, where what is being picked between those two columns is which
        // side of one bus. So the name stands over the run as one band, and each
        // channel is left saying only which of them it is.
        //
        // The same grouping the patchbay gives the ports of one node, and the
        // same on both axes and for both kinds of thing: a bus is a run of
        // columns on the way in and a run of rows on the way out, and an input
        // port and an output port are runs of the other one. A mono one is a run
        // of one, which has nothing to group: its band *is* its channel, so it
        // keeps its name and no head is drawn over it.
        //
        // See `.matrix-shade`, which is what makes a run one rectangle in that
        // thing's colour rather than a row of bands the same colour.
        //
        // Worked out once for the window rather than once per bus: the two axes
        // are the same axes in every matrix here, direct outs included.
        let input_runs = runs(&inputs);
        let output_runs = runs(&outputs);

        // The two columns of names, empty. Every row here says which of the two
        // each of its name cells stands in (`.matrix-run`, `.matrix-name`)
        // rather than leaving it to the flow: a grid is as wide as the wider of
        // the two matrices in it, so the shorter one's rows leave room that
        // auto-placement will happily fill with the row below.
        // The destinations, across the top. One row, shared by the direct matrix
        // and by every bus's output half, since all of them are routed onto the
        // same set of output ports. Drawn only if any destination has channels
        // to be grouped; a run of one contributes the empty cell that carries
        // the heads after it into the right columns.
        let output_head = || {
            output_runs.iter().any(|r| r.span > 1).then(|| {
                html! {
                    <section class="matrix-row matrix-split">
                        {run_cell()}
                        {name_cell()}

                        {for output_runs.iter().map(|r| if r.span > 1 {
                            self.column_head(
                                ctx,
                                &r.port.name,
                                r.port.style,
                                r.span,
                                Some(RoutingFilter::port(Direction::Output, r.port.id)),
                            )
                        } else {
                            spacer()
                        })}
                    </section>
                }
            })
        };

        // The row of destination channels the ticks stand under, shared for the
        // same reason the head above it is. `split` says whether the break
        // between two matrices falls here, which it does whenever the head that
        // would otherwise carry it was not drawn.
        let output_channels_row = |split: bool| self.output_channels_row(ctx, &outputs, split);

        // **The shortest path there is, drawn first.** A direct out is an input
        // delivered straight to an output with no bus in between, so it is one
        // matrix rather than two stacked: there is no mix in the middle for the
        // two halves to be independent across.
        //
        // Hidden while the window is filtered to a bus, which is the one filter
        // a direct out cannot satisfy — it has no bus to be shown under.
        let show_direct =
            filter_bus.is_none() && filter_effect.is_none() && show_inputs && show_outputs;

        let direct = show_direct.then(|| {
            let head = output_head();

            let rows = input_runs.iter().map(|run| {
                let from = run.port;
                let from_id = from.id;
                let filter = RoutingFilter::port(Direction::Input, from_id);

                let rows = (0..run.span).map(|channel| html! {
                    <section class="matrix-row">
                        if run.span > 1 {
                            if channel == 0 {
                                {self.side_head(ctx, &from.name, from.style, run.span, Some(filter))}
                            }
                        } else {
                            {run_cell()}
                        }

                        <section
                            class={classes!(
                                "matrix-cell",
                                "matrix-side",
                                "matrix-name",
                                "matrix-shade",
                                (run.span > 1).then_some("matrix-shade-column"),
                                (channel > 0).then_some("matrix-shade-row"),
                            )}
                            style={from.style.port_style()}
                        >
                            <Channel
                                onclick={(run.span == 1).then(|| ctx.link().callback(
                                    move |()| Msg::ShowRoutes(filter)
                                ))}
                                style={from.style}
                                source={SampleSource::Port(from_id)}
                                channel={channel}
                                title={self.l10n.msg("routing-only", &args([("name", from.name.as_str())]))}>
                                {from.channel_side(channel)}
                            </Channel>
                        </section>

                        {for outputs.iter().map(|&(to, to_channel)| {
                            let checked = from.direct_delivery(to).get(channel, to_channel);

                            let onclick = press(Cell::Direct {
                                source: from_id,
                                port: to.id,
                                from: channel,
                                to: to_channel,
                            });

                            html! {
                                <section class="matrix-cell route" data-test="routing-direct-cell">
                                    <Toggle {checked} {onclick} />
                                </section>
                            }
                        })}
                    </section>
                }).collect::<Vec<_>>();

                html! { <>{for rows}</> }
            }).collect::<Vec<_>>();

            html! {
                <section class="matrix-section" data-test="routing-direct">
                    // Named and explained on hover, exactly as the bus titles
                    // below explain their `stereo` chip: a sentence set under
                    // the name would be the widest thing in the window and would
                    // decide how wide the grid under it is drawn.
                    <h4 class="matrix-title">
                        <span title={self.l10n.text("routing-direct-hint")}>
                            {self.l10n.text("routing-direct")}
                        </span>
                    </h4>

                    {head.clone()}
                    {output_channels_row(head.is_none())}
                    {for rows}
                </section>
            }
        });

        // Every effect on screen, settled ahead of the sections because the
        // window is one grid and the effects hold columns of their own; the
        // markup for each is built further down, beside the buses'.
        let shown_effects = if show_effects {
            self.effects()
        } else {
            Vec::new()
        }
        .into_iter()
        .filter(|effect| match filter_bus {
            // A window narrowed to one bus shows the effects *on* that bus,
            // which are as much its routing as its sends are.
            Some(bus) => effect.host == ChainHost::Bus { id: bus },
            None => true,
        })
        // A window narrowed to one effect shows that effect and nothing else —
        // which is what the filter *is*, and what every press that opens the
        // routing through an effect asks for.
        .filter(|effect| match filter_effect {
            Some((host, id)) => effect.host == host && effect.id == id,
            None => true,
        })
        .collect::<Vec<_>>();

        // **The whole window is one grid**, so its column count is settled
        // before the first row of it is drawn: two columns of names, then as
        // many tick columns as the widest section on screen needs. One grid is
        // what lines every tick in the window up in columns that begin at the
        // same place — two grids are two column sets, however carefully they
        // are stacked. A section the bar has turned off is not a set of columns
        // the grid has to leave room for.
        let mut ticks = 0usize;

        if show_direct {
            ticks = ticks.max(outputs.len());
        }

        if show_buses && filter_effect.is_none() {
            for bus in buses.values() {
                if let Some(filter_bus) = filter_bus
                    && bus.id != filter_bus
                {
                    continue;
                }

                if show_inputs {
                    ticks = ticks.max(bus.channels().len());
                }

                if show_outputs {
                    ticks = ticks.max(outputs.len());
                }
            }
        }

        for effect in &shown_effects {
            if show_inputs && dsp::descriptor(effect.kind).takes_sidechain() {
                ticks = ticks.max(effect.width);
            }

            if show_outputs {
                ticks = ticks.max(outputs.len());
            }
        }

        let width = 2 + ticks;

        let buses = buses.values().flat_map(|bus| {
            if !show_buses || filter_effect.is_some() {
                return None;
            }

            if let Some(filter_bus) = filter_bus
                && bus.id != filter_bus {
                    return None;
                }

            let bus_id = bus.id;
            let channels = bus.channels().len();

            // Two columns of names, exactly as the patchbay has: what a run is,
            // and which channel of it a row stands for.
            //
            // A bus is routed a side at a time (sources onto its channels, then
            // its channels onto destinations), and the two are independent:
            // nothing about a source reaches a destination except through the
            // bus mix.
            //
            // **Both sides stand in the window's one grid**, so the column of
            // names is one width for both and every tick in the window stands
            // in a column that begins at the same place. Two grids are two
            // column sets, and the two sides of one bus reading as two ragged
            // tables is the same fact said twice in two shapes — which is as
            // true across sections as it was across the halves of one bus.

            // The bus, across the top, over the channels being routed into it.
            // A row of its own above the channel heads, and only where there is
            // more than one channel for it to stand over.
            let bus_head = (channels > 1 && show_inputs).then(|| html! {
                <section class="matrix-row">
                    {run_cell()}
                    {name_cell()}
                    {self.column_head(ctx, &bus.name, bus.style, channels, None)}
                </section>
            });

            // The destinations, across the top of the lower matrix. The same row
            // the direct matrix above is read against, since both are routed
            // onto the same set of output ports.
            let output_head = show_outputs.then(output_head).flatten();

            let out_rows = if !show_outputs {
                Vec::new()
            } else {
                bus.channels().map(|bus_channel| {
                let ticks = outputs.iter().map(|&(to, to_channel)| {
                    let checked = bus.output_delivery(to).get(bus_channel, to_channel);

                    let onclick = press(Cell::Output {
                        bus: bus_id,
                        port: to.id,
                        from: bus_channel,
                        to: to_channel,
                    });

                    html! {
                        <section class="matrix-cell route">
                            <Toggle {checked} {onclick} />
                        </section>
                    }
                }).collect::<Vec<_>>();

                html! {
                    <section class="matrix-row">
                        // The head belongs to every row of the run, so it is
                        // written in the first of them and spans the rest.
                        if channels > 1 {
                            if bus_channel == 0 {
                                {self.side_head(ctx, &bus.name, bus.style, channels, None)}
                            }
                        } else {
                            {run_cell()}
                        }

                        <section
                            class={classes!(
                                "matrix-cell",
                                "matrix-side",
                                "matrix-name",
                                "matrix-shade",
                                (channels > 1).then_some("matrix-shade-column"),
                                (bus_channel > 0).then_some("matrix-shade-row"),
                            )}
                            style={bus.style.port_style()}
                        >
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
            }).collect::<Vec<_>>()
            };

            let matrix = html! {
                <>
                    {bus_head}

                    if show_inputs {
                    <section class="matrix-row">
                        {run_cell()}
                        <section class="matrix-cell matrix-name matrix-corner">
                            <span class="matrix-axis">{self.l10n.text("matrix-in")}</span>
                        </section>

                        {for bus.channels().map(|bus_channel| html! {
                            // Shaded with the head above it and the channel
                            // beside it, so the bus reads as one rectangle
                            // rather than as three bands the same colour.
                            <section
                                class={classes!(
                                    "matrix-cell",
                                    "matrix-col",
                                    "matrix-shade",
                                    (channels > 1).then_some("matrix-shade-row"),
                                    (bus_channel > 0).then_some("matrix-shade-column"),
                                )}
                                style={bus.style.port_style()}
                            >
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

                    {for input_runs.iter().map(|run| {
                        let from = run.port;
                        let from_id = from.id;
                        let shown = bus.input_delivery(from);
                        let filter = RoutingFilter::port(Direction::Input, from_id);

                        let rows = (0..run.span).map(|channel| {
                            html! {
                                <section class="matrix-row">
                                    if run.span > 1 {
                                        if channel == 0 {
                                            {self.side_head(
                                                ctx,
                                                &from.name,
                                                from.style,
                                                run.span,
                                                Some(filter),
                                            )}
                                        }
                                    } else {
                                        {run_cell()}
                                    }

                                    <section
                                        class={classes!(
                                            "matrix-cell",
                                            "matrix-side",
                                            "matrix-name",
                                            "matrix-shade",
                                            (run.span > 1).then_some("matrix-shade-column"),
                                            (channel > 0).then_some("matrix-shade-row"),
                                        )}
                                        style={from.style.port_style()}
                                    >
                                        <Channel
                                            onclick={(run.span == 1).then(|| ctx.link().callback(
                                                move |()| Msg::ShowRoutes(filter)
                                            ))}
                                            style={from.style}
                                            source={SampleSource::Port(from_id)}
                                            channel={channel}
                                            title={self.l10n.msg("routing-only", &args([("name", from.name.as_str())]))}>
                                            {from.channel_side(channel)}
                                        </Channel>
                                    </section>

                                    {for bus.channels().map(|bus_channel| {
                                        let checked = shown.get(channel, bus_channel);

                                        let onclick = press(Cell::Input {
                                            bus: bus_id,
                                            port: from_id,
                                            from: channel,
                                            to: bus_channel,
                                        });

                                        html! {
                                            <section class="matrix-cell route">
                                                <Toggle {checked} {onclick} />
                                            </section>
                                        }
                                    })}
                                </section>
                            }
                        }).collect::<Vec<_>>();

                        html! { <>{for rows}</> }
                    })}
                    }

                    if show_outputs {
                    {output_head.clone()}

                    // The break between the two matrices goes on whichever row
                    // begins the lower one: with the destinations grouped that
                    // is their head row, and without it the row of channels.
                    // Never a break when the upper matrix is not on screen: what
                    // it would divide this from is nothing.
                    {output_channels_row(show_inputs && output_head.is_none())}

                    {for out_rows}
                    }
                </>
            };

            let content = html! {
                <section class="matrix-section" data-test="routing-bus">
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
                </section>
            };

            Some(content)
        });

        let buses = buses.collect::<Vec<_>>();

        // **An effect is a destination and a source of its own**, so it is drawn
        // exactly as a bus is: what is routed into its detector above, where its
        // outputs are delivered below, in one grid for the bus's reason — one
        // column of names, and every tick in the window standing in a column
        // that begins at the same place.
        //
        // It was two grids in a window of their own, one of them keys and the
        // other taps, and neither of them routed a *channel*: a stereo strip
        // could key a mono detector and there was nowhere to say how. They are
        // the same routing as everything else here and are read the same way.
        let effects = shown_effects
            .into_iter()
            .filter_map(|effect| {
                let outs = dsp::descriptor(effect.kind).outputs;
                let keyed = dsp::descriptor(effect.kind).takes_sidechain();

                // The detector, across the top, over the channels being routed
                // into it — and only where the effect has one to route into.
                let keys = (keyed && show_inputs)
                    .then(|| self.key_half(ctx, &effect, &inputs, &input_runs, press));

                let taps = show_outputs
                    .then(|| self.tap_half(ctx, &effect, outs, &outputs, output_head(), press));

                if keys.is_none() && taps.is_none() {
                    return None;
                }

                let (host, plugin) = (effect.host, effect.id);

                let name = self.l10n.msg(
                    "routing-effect",
                    &args([
                        ("kind", effect.kind.label()),
                        ("host", effect.host_name.as_str()),
                    ]),
                );

                Some(html! {
                    <section class="matrix-section" data-test="routing-effect">
                        <h4 class="matrix-title">
                            // The effect as a whole rather than a channel of it,
                            // like the bus title above: what this names is the thing
                            // the two matrices below are about.
                            //
                            // **A press opens its own window**, which is where what
                            // it *does* is set: its parameters, its curve, what it
                            // is called. What this window says is where it is wired,
                            // and somebody reading that who presses the name is
                            // asking about the effect. Narrowing to it is one row of
                            // the menu beside this.
                            <Channel
                                onclick={ctx.link().callback(move |()| Msg::ShowEffect(
                                    host, plugin,
                                ))}
                                style={effect.style}
                                title={self.l10n.text("routing-open-effect")}
                            >{name}</Channel>

                            // Under the name and on one line: what this effect is
                            // doing to the strip, and everything else about it.
                            <div class="matrix-title-actions">
                            // **Whether the strip carries on with what this effect
                            // produced.** Beside the effect's name rather than in
                            // the grids under it, because it is not a routing: it is
                            // the one thing about an effect that decides what the
                            // *chain* reads, and the two grids are about what leaves
                            // it and what feeds it. On until somebody says
                            // otherwise, which is what a plugin in a chain means.
                            <button
                                type="button"
                                class={classes!(
                                    "form-toggle",
                                    effect.in_chain.then_some("active"),
                                )}
                                data-test="routing-in-chain"
                                aria-pressed={effect.in_chain.to_string()}
                                title={self.l10n.text("routing-in-chain-hint")}
                                onclick={ctx.link().callback(move |_: MouseEvent| {
                                    Msg::ToggleInChain(host, plugin)
                                })}
                            >
                                <span class={classes!("icon", if effect.in_chain {
                                    "link"
                                } else {
                                    "arrow-turn-down-right"
                                })} />
                                <span>{self.l10n.text("routing-in-chain")}</span>
                            </button>

                            // Everything about this effect that is set once and
                            // left, which is the same place a strip keeps its own:
                            // one press away from a window somebody is reading
                            // across.
                            <button
                                type="button"
                                class="btn btn-input"
                                data-test="routing-effect-menu"
                                title={self.l10n.text("routing-effect-menu")}
                                onclick={ctx.link().callback(move |e: MouseEvent| {
                                    Msg::ToggleMenu(Some((
                                        host,
                                        plugin,
                                        f64::from(e.client_x()),
                                        f64::from(e.client_y()),
                                    )))
                                })}
                            >
                                <span class="icon ellipsis-horizontal" />
                            </button>
                            </div>
                        </h4>

                        {keys}
                        {taps}
                    </section>
                })
            })
            .collect::<Vec<_>>();

        html! {
            <div class="rows">
                {self.filter_bar(ctx)}
                <section
                    class="matrix"
                    data-test="routing-matrix"
                    style={format!("grid-template-columns: repeat({width}, max-content);")}
                >
                    {direct}
                    {for buses}
                    {for effects}
                </section>
                {self.effect_menu(ctx)}
            </div>
        }
    }
}

impl Routing {
    /// The row of destination channels the ticks stand under, shared by every
    /// matrix in the window: all of them are routed onto the same set of output
    /// ports, so all of them are read against one row of columns.
    ///
    /// `split` says whether the break between two matrices falls here, which it
    /// does whenever the head that would otherwise carry it was not drawn.
    fn output_channels_row(
        &self,
        ctx: &Context<Self>,
        outputs: &[(&Port, usize)],
        split: bool,
    ) -> Html {
        html! {
            <section class={classes!("matrix-row", split.then_some("matrix-split"))}>
                {run_cell()}
                <section class="matrix-cell matrix-name matrix-corner">
                    <span class="matrix-axis">{self.l10n.text("matrix-out")}</span>
                </section>

                {for outputs.iter().enumerate().map(|(index, &(to, to_channel))| {
                    html! {
                        <section
                            class={classes!(
                                "matrix-cell",
                                "matrix-col",
                                "matrix-shade",
                                (to.kind.channels() > 1).then_some("matrix-shade-row"),
                                (to_channel > 0).then_some("matrix-shade-column"),
                            )}
                            style={to.style.port_style()}
                            key={index}
                        >
                            <Channel
                                vertical=true
                                onclick={(to.kind.channels() == 1).then(|| {
                                    let to_id = to.id;

                                    ctx.link().callback(move |()| Msg::ShowRoutes(
                                        RoutingFilter::port(Direction::Output, to_id)
                                    ))
                                })}
                                style={to.style}
                                source={SampleSource::Port(to.id)}
                                channel={to_channel}
                                title={self.l10n.msg("routing-only", &args([("name", to.name.as_str())]))}>
                                <span class="name">{to.channel_side(to_channel)}</span>
                            </Channel>
                        </section>
                    }
                })}
            </section>
        }
    }

    /// What is routed into one effect's detector: sources down the side, the
    /// detector's channels across the top.
    ///
    /// One-hot at the *port*: a detector has one source, so a tick on a port the
    /// effect is not keyed off moves the key there. Within that port it is a
    /// routing like any other, which is what makes folding a stereo strip into a
    /// mono detector — or feeding one side of a stereo one — something that can
    /// be said at all.
    fn key_half(
        &self,
        ctx: &Context<Self>,
        effect: &Effect,
        inputs: &[(&Port, usize)],
        input_runs: &[Run<'_>],
        press: impl Fn(Cell) -> Callback<()>,
    ) -> Html {
        let _ = inputs;
        let channels = effect.width;
        let (host, plugin) = (effect.host, effect.id);

        // The effect, over the channels being routed into it. Only where there
        // is more than one for it to stand over, exactly as a bus's is.
        let head = (channels > 1).then(|| {
            html! {
                <section class="matrix-row">
                    {run_cell()}
                    {name_cell()}
                    {self.column_head(ctx, effect.kind.tag(), effect.style, channels, None)}
                </section>
            }
        });

        let rows = input_runs
            .iter()
            .map(|run| {
                let from = run.port;
                let from_id = from.id;
                let width = from.kind.channels();
                let shown = self.key_delivery(effect, from_id, width);

                // **Never the strip it runs on.** A detector reading the very signal
                // it is placed in is the plugin's own input, which is what it reads
                // when it is not keyed at all — so the cell is not a decision and is
                // drawn as the one thing on the row that cannot be pressed.
                let own = effect.host == (ChainHost::Port { id: from_id });
                let filter = RoutingFilter::port(Direction::Input, from_id);

                let rows = (0..run.span).map(|channel| html! {
                <section class="matrix-row">
                    if run.span > 1 {
                        if channel == 0 {
                            {self.side_head(ctx, &from.name, from.style, run.span, Some(filter))}
                        }
                    } else {
                        {run_cell()}
                    }

                    <section
                        class={classes!(
                            "matrix-cell",
                            "matrix-side",
                            "matrix-name",
                            "matrix-shade",
                            (run.span > 1).then_some("matrix-shade-column"),
                            (channel > 0).then_some("matrix-shade-row"),
                        )}
                        style={from.style.port_style()}
                    >
                        <Channel
                            style={from.style}
                            source={SampleSource::Port(from_id)}
                            channel={channel}>
                            {from.channel_side(channel)}
                        </Channel>
                    </section>

                    {for (0..channels).map(|to| {
                        // Removed rather than drawn inert, which is the rule
                        // every control here follows: what is left is the cell's
                        // own room, so the grid does not go ragged where a row
                        // has nothing to decide.
                        if own {
                            return html! { <section class="matrix-cell route" /> };
                        }

                        let checked = shown.get(channel, to);

                        let onclick = press(Cell::Key {
                            host,
                            plugin,
                            port: from_id,
                            from: channel,
                            to,
                        });

                        html! {
                            <section class="matrix-cell route" data-test="routing-key-cell">
                                <Toggle {checked} {onclick} />
                            </section>
                        }
                    })}
                </section>
            }).collect::<Vec<_>>();

                html! { <>{for rows}</> }
            })
            .collect::<Vec<_>>();

        html! {
            <>
                {head}

                <section class="matrix-row">
                    {run_cell()}
                    <section class="matrix-cell matrix-name matrix-corner">
                        <span class="matrix-axis">{self.l10n.text("matrix-in")}</span>
                    </section>

                    {for (0..channels).map(|channel| html! {
                        <section
                            class={classes!(
                                "matrix-cell",
                                "matrix-col",
                                "matrix-shade",
                                (channels > 1).then_some("matrix-shade-row"),
                                (channel > 0).then_some("matrix-shade-column"),
                            )}
                            style={effect.style.port_style()}
                        >
                            <Channel vertical=true style={effect.style}>
                                <span class="name">{effect.side(channel)}</span>
                            </Channel>
                        </section>
                    })}
                </section>

                {for rows}
            </>
        }
    }

    /// Where one effect's outputs are delivered: its own channels down the side,
    /// the destinations across the top.
    ///
    /// **An output is grouped like a port, and every channel of it is a row.** A
    /// reverb's dry and its wet go to different places, which is the whole reason
    /// for having both — and each side of either of them is its own decision, the
    /// same as everywhere else in this window.
    fn tap_half(
        &self,
        ctx: &Context<Self>,
        effect: &Effect,
        outs: &'static [dsp::OutputDesc],
        outputs: &[(&Port, usize)],
        head: Option<Html>,
        press: impl Fn(Cell) -> Callback<()>,
    ) -> Html {
        let (host, plugin) = (effect.host, effect.id);

        // Every channel of every output, which is what the effect stands over:
        // one run, so the name beside each row is which output and which side of
        // it rather than the effect's name said again.
        let span = outs.len() * effect.width;

        let rows = outs
            .iter()
            .enumerate()
            .flat_map(|(index, out)| {
                let output = index as u8;

                (0..effect.width).map(move |channel| (output, out, channel))
            })
            .enumerate()
            .map(|(row, (output, out, channel))| {
                let ticks = outputs
                    .iter()
                    .map(|&(to, to_channel)| {
                        let shown = self.tap_delivery(effect, output, to.id, to.kind.channels());
                        let checked = shown.get(channel, to_channel);

                        let onclick = press(Cell::Tap {
                            host,
                            plugin,
                            output,
                            port: to.id,
                            from: channel,
                            to: to_channel,
                        });

                        html! {
                            <section class="matrix-cell route" data-test="routing-tap-cell">
                                <Toggle {checked} {onclick} />
                            </section>
                        }
                    })
                    .collect::<Vec<_>>();

                // What this row is: the output, and which side of it where the
                // effect is carrying more than one channel.
                let name = if effect.width > 1 {
                    format!("{} {}", out.name, effect.side(channel))
                } else {
                    out.name.to_owned()
                };

                html! {
                    <section class="matrix-row">
                        if span > 1 {
                            if row == 0 {
                                {self.side_head(ctx, effect.kind.tag(), effect.style, span, None)}
                            }
                        } else {
                            {run_cell()}
                        }

                        <section
                            class={classes!(
                                "matrix-cell",
                                "matrix-side",
                                "matrix-name",
                                "matrix-shade",
                                (span > 1).then_some("matrix-shade-column"),
                                (row > 0).then_some("matrix-shade-row"),
                            )}
                            style={effect.style.port_style()}
                        >
                            // An output is a channel somebody routes, so it
                            // reads like one: what it is producing, beside its
                            // name. Only what is *rendered* — an output nothing
                            // carries on with and nothing taps is not computed
                            // at all, and reads the silence it is producing.
                            <Channel
                                style={effect.style}
                                source={SampleSource::PluginOut(host, plugin, output)}
                                channel={channel}
                            >{name}</Channel>
                        </section>

                        {for ticks}
                    </section>
                }
            })
            .collect::<Vec<_>>();

        html! {
            <>
                {head.clone()}
                {self.output_channels_row(ctx, outputs, head.is_none())}
                {for rows}
                // The ask behind the meters above: while these rows are on
                // screen the backend renders every output, so a bar reads what
                // its output is producing whether or not anything is routed
                // from it yet — which is exactly when somebody is here to wire
                // it. Withdrawn with the rows, so an unwatched output goes back
                // to costing nothing.
                <PluginOutsWatch host={host} plugin={plugin} />
            </>
        }
    }

    /// Every effect there is, in the order the strips holding them are read
    /// across the surface.
    ///
    /// A chain whose host this client has not been told about yet is skipped
    /// rather than drawn against a blank: a row nobody can name is a row nobody
    /// can aim at.
    fn effects(&self) -> Vec<Effect> {
        let plugins = self.global.plugins().borrow();
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let mut found = Vec::new();

        for (host, chain) in plugins.all() {
            let named = match host {
                ChainHost::Port { id } => ports
                    .get(&id)
                    .map(|p| (p.name.clone(), p.style, p.kind.channels())),
                ChainHost::Bus { id } => buses
                    .get(&id)
                    .map(|b| (b.name.clone(), b.style, b.kind.channels())),
            };

            let Some((host_name, style, width)) = named else {
                continue;
            };

            for plugin in chain.iter() {
                found.push(Effect {
                    host,
                    id: plugin.id,
                    kind: plugin.kind,
                    host_name: host_name.clone(),
                    style,
                    width,
                    sidechain: plugin.sidechain,
                    in_chain: plugin.in_chain,
                });
            }
        }

        found
    }

    /// One effect, read out of the model as it stands.
    fn effect_of(&self, host: ChainHost, plugin: PluginId) -> Option<Effect> {
        self.effects()
            .into_iter()
            .find(|effect| effect.host == host && effect.id == plugin)
    }

    /// What one of an effect's outputs actually delivers into one port.
    ///
    /// The resolved map, so the grid draws the fold a tap is taking rather than
    /// the sentinel that stands for it — and nothing at all where there is no
    /// tap, which is how a broken one reads.
    fn tap_delivery(&self, effect: &Effect, output: u8, port: PortId, width: usize) -> ChannelMap {
        let plugins = self.global.plugins().borrow();

        let Some(plugin) = plugins
            .chain(effect.host)
            .iter()
            .find(|plugin| plugin.id == effect.id)
        else {
            return ChannelMap::NONE;
        };

        match plugin.tap(output, port) {
            Some(channels) => channels.resolve(effect.width, width),
            None => ChannelMap::NONE,
        }
    }

    /// What one effect's detector actually reads from one port, which is nothing
    /// at all unless it is keyed off that port.
    fn key_delivery(&self, effect: &Effect, port: PortId, width: usize) -> ChannelMap {
        if effect.sidechain.port != port {
            return ChannelMap::NONE;
        }

        effect.sidechain.channels.resolve(width, effect.width)
    }

    /// Everything about one effect that is set once and left, put up where the
    /// pointer asked for it.
    ///
    /// **The two grids are where it is wired; this is the rest.** Which is one
    /// row and one control: where on the source strip its key is tapped, which
    /// is the third thing a key carries and the one a cell has nowhere to say.
    /// The same shape a strip's own menu takes — headed by what it is about,
    /// with the setting under a heading that says the question.
    fn effect_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((host, plugin, x, y)) = self.menu else {
            return Html::default();
        };

        let Some(effect) = self.effect_of(host, plugin) else {
            return Html::default();
        };

        let link = ctx.link();

        let name = self.l10n.msg(
            "routing-effect",
            &args([
                ("kind", effect.kind.label()),
                ("host", effect.host_name.as_str()),
            ]),
        );

        // Only where there is a key for a point to be taken on: a detector
        // reading its own input reads it where the plugin is, which is not one
        // of the four points on a *strip*.
        let tap = effect.sidechain.is_keyed().then(|| {
            html! {
                <>
                    <span class="form-hint">{self.l10n.text("routing-key-tap")}</span>
                    <TapSelect
                        current={effect.sidechain.insertion}
                        prompt={self.l10n.text("routing-key-tap")}
                        help={self.l10n.text("routing-key-tap-hint")}
                        test="routing-key-tap"
                        onchange={link.callback(move |insertion| {
                            Msg::SetKeyInsertion(host, plugin, insertion)
                        })} />
                </>
            }
        });

        html! {
            <ContextMenu
                icon="puzzle-piece"
                prompt={name}
                at={(x, y)}
                on_close={link.callback(|()| Msg::ToggleMenu(None))}
            >
                {tap}

                <div class="menu-list">
                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-only-effect"
                        onclick={link.batch_callback(move |_: MouseEvent| vec![
                            Msg::ShowRoutes(RoutingFilter::effect(host, plugin)),
                            Msg::ToggleMenu(None),
                        ])}
                    >
                        <span class="icon arrow-right-circle" aria-hidden="true" />
                        <span>{self.l10n.text("routing-only-effect")}</span>
                    </button>
                </div>
            </ContextMenu>
        }
    }

    /// Which kinds of thing this window is drawing the routes of.
    ///
    /// **A filter bar and not a run of choices**: these are three independent
    /// answers rather than one closed question, and each of them is either
    /// showing or not — which is the shape the mixer's own edit bar already
    /// gives to "which groups is this view holding", down to the eye.
    ///
    /// Above the matrices rather than in the titlebar, because what it decides
    /// is what is *under* it: a control in a titlebar is about the window, and
    /// this is about the page.
    fn filter_bar(&self, ctx: &Context<Self>) -> Html {
        let kinds = ctx.props().kinds;
        let link = ctx.link();

        let kind = |which: RoutingKind| {
            let shown = kinds.shows(which);
            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleKind(which));

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", shown.then_some("active"))}
                    data-test={which.test()}
                    aria-pressed={shown.to_string()}
                    // The last one standing cannot be turned off: two ends make
                    // a route, and a matrix with one of them is a column of
                    // names. See `Msg::ToggleKind`.
                    disabled={shown && kinds.without(which).is_empty()}
                    {onclick}
                >
                    <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                    <span>{self.l10n.text(which.key())}</span>
                </button>
            }
        };

        html! {
            <div class="matrix-filters">
                {for RoutingKind::ALL.into_iter().map(kind)}
            </div>
        }
    }

    /// A group head standing over a run of columns: what those columns are
    /// channels *of*, in that thing's own colours.
    ///
    /// **No meter.** Every channel under it has one, and a bar summarising two
    /// bars that are already on screen is a third reading of the same signal
    /// standing over them. It is a `SampleSource::None` for that reason and not
    /// because there is nothing to read; see `components::Channel`, where that
    /// is the one way to have a band without a meter.
    ///
    /// Turned, like every other column head, so the header stays as narrow as
    /// the ticks under it however the thing is named.
    fn column_head(
        &self,
        ctx: &Context<Self>,
        name: &str,
        style: Style,
        span: usize,
        filter: Option<RoutingFilter>,
    ) -> Html {
        html! {
            <section
                class="matrix-cell matrix-col matrix-group-head matrix-shade"
                style={format!("grid-column: span {span}; {}", style.port_style())}
            >
                <Channel
                    vertical=true
                    onclick={filter.map(|filter| {
                        ctx.link().callback(move |()| Msg::ShowRoutes(filter))
                    })}
                    {style}
                    title={self.l10n.msg("routing-only", &args([("name", name)]))}
                >
                    <span class="name">{name.to_owned()}</span>
                </Channel>
            </section>
        }
    }

    /// The same head standing beside a run of rows, which is the other way a run
    /// of channels falls. Unturned, because a row head is read across into the
    /// row it names, and unmetered for the reason [`Self::column_head`] is.
    fn side_head(
        &self,
        ctx: &Context<Self>,
        name: &str,
        style: Style,
        span: usize,
        filter: Option<RoutingFilter>,
    ) -> Html {
        html! {
            <section
                class="matrix-cell matrix-run matrix-group-side matrix-shade"
                style={format!("grid-row: span {span}; {}", style.port_style())}
            >
                <Channel
                    onclick={filter.map(|filter| {
                        ctx.link().callback(move |()| Msg::ShowRoutes(filter))
                    })}
                    {style}
                    title={self.l10n.msg("routing-only", &args([("name", name)]))}
                >
                    {name.to_owned()}
                </Channel>
            </section>
        }
    }

    /// The press one cell carries, made the first time that cell is drawn and
    /// handed out unchanged after that. See [`Routing::presses`].
    fn press(&self, ctx: &Context<Self>, cell: Cell) -> Callback<()> {
        self.presses
            .borrow_mut()
            .entry(cell)
            .or_insert_with(|| ctx.link().callback(move |()| Msg::Toggle(cell)))
            .clone()
    }
}
