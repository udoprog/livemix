use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use api::{
    BusId, ChainHost, ChannelMap, Direction, Insertion, PluginId, PluginKind, PluginTap, PortId,
    Sidechain, Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, PluginOutsWatch, SampleSource, TapSelect, Toggle};
use crate::l10n::{L10n, args};
use crate::state::{Bus, ById, Change, Listener, Port};
use crate::ui::{ContextMenu, OpenWindows, RoutingAxis, RoutingFilter, RoutingKind, RoutingKinds};

/// One tick of the matrix: the two ends it joins, and which channel of each, or
/// `None` for the whole of an end that has not been opened out.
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
        from: Option<usize>,
        to: Option<usize>,
    },
    /// A bus channel delivered to a destination channel.
    Output {
        bus: BusId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    /// A source channel delivered straight to a destination channel, with no
    /// bus in between. Two ports rather than a bus and a port, which is the
    /// whole of what makes a direct out a different kind of tick.
    Direct {
        source: PortId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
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
        from: Option<usize>,
        to: Option<usize>,
    },
    /// One channel of one of an effect's outputs delivered to a destination
    /// channel. Free toggles: an output is a source like any other, so it may
    /// feed as many destinations as it is pointed at.
    Tap {
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
}

impl Cell {
    /// What a browser test finds this kind of tick by.
    ///
    /// The matrix is one rectangle now, so a test cannot name a *section* to
    /// find a kind of route in: what tells a send from a direct out is the two
    /// ends the cell joins, which is exactly what this says.
    fn test(self) -> &'static str {
        match self {
            Cell::Input { .. } => "routing-send-cell",
            Cell::Output { .. } => "routing-deliver-cell",
            Cell::Direct { .. } => "routing-direct-cell",
            Cell::Key { .. } => "routing-key-cell",
            Cell::Tap { .. } => "routing-tap-cell",
        }
    }
}

/// The channels one end of a tick covers: the one it names, or the whole of it
/// where it has not been opened out.
fn span(channel: Option<usize>, width: usize) -> std::ops::Range<usize> {
    match channel {
        Some(channel) => channel..channel + 1,
        None => 0..width,
    }
}

/// Whether any of the assignments a tick covers is made, which is what draws it
/// as connected.
fn any(map: ChannelMap, from: Option<usize>, to: Option<usize>, widths: (usize, usize)) -> bool {
    span(from, widths.0).any(|f| span(to, widths.1).any(|t| map.get(f, t)))
}

/// One tick's rectangle of assignments, written on or off.
///
/// **Filling means the natural fold restricted to the rectangle.** A tick
/// covering more than one assignment is asking for the obvious route between the
/// two things, not for every pairing inside it: a whole stereo port against a
/// whole stereo bus is a diagonal, and filling the square would put both sides
/// of the source on both sides of the destination.
///
/// Where the fold has nothing in the rectangle at all — the third channel of a
/// wide source against a narrower destination, say — the whole of it is filled
/// instead, because a press has to do something. That fallback is also what
/// makes an opened cell off the diagonal work: one assignment the fold does not
/// make is exactly a hard pan, which is half of what this matrix is for.
fn write(
    map: ChannelMap,
    from: Option<usize>,
    to: Option<usize>,
    widths: (usize, usize),
    on: bool,
) -> ChannelMap {
    let fold = ChannelMap::fold(widths.0, widths.1);
    let natural = any(fold, from, to, widths);

    let mut out = map;

    for f in span(from, widths.0) {
        for t in span(to, widths.1) {
            out = out.with(f, t, on && (!natural || fold.get(f, t)));
        }
    }

    out
}

/// The map a press on one tick writes, read against what that route is
/// delivering now.
fn toggled(
    shown: ChannelMap,
    from: Option<usize>,
    to: Option<usize>,
    widths: (usize, usize),
) -> ChannelMap {
    let on = !any(shown, from, to, widths);

    // **Both ends whole, so the tick is the whole route**: `AUTO` rather than
    // the fold written out, because `AUTO` *is* the fold and is also unset — a
    // port widened later then routes its new channel, where an explicit map
    // would leave it silent. `NONE` the other way, since off here is a chosen
    // `0` as it is everywhere else.
    if from.is_none() && to.is_none() {
        return if on { ChannelMap::AUTO } else { ChannelMap::NONE };
    }

    write(shown, from, to, widths, on)
}

/// One end of a route: something the matrix gives an axis entry to.
///
/// A port is only ever on one of the two axes — livemix's inputs are sources and
/// its outputs are destinations — so which one it is on is the axis's business
/// rather than the end's. A bus is on both: the mix on the way in, what it
/// delivers on the way out. So is an effect, and its two sides are two different
/// things, which is why they are two variants rather than one carrying a
/// direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum End {
    Port(PortId),
    Bus(BusId),
    /// One of an effect's outputs, which is a source.
    Out(ChainHost, PluginId, u8),
    /// An effect's detector, which is a destination.
    Key(ChainHost, PluginId),
}

/// One line of an axis: a row of the matrix, or a column of it.
struct Line {
    /// What this line is an end of, and which of that end's channels it stands
    /// for — or the whole of it, where the run has not been opened out.
    end: End,
    channel: Option<usize>,
    /// How many channels that end carries, which is what a [`ChannelMap`] on a
    /// route to or from it is resolved against. Kept on the line so a cell can
    /// be read without looking either end up again.
    width: usize,
    /// What this line is called under the head that groups it, or on its own
    /// where its run is one line.
    label: String,
    /// What the band on it reads.
    source: SampleSource,
}

/// What kind of thing a run is about. Drawn nowhere; it is what a browser test
/// finds a run by, since one axis now holds three kinds at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Port,
    Bus,
    Effect,
}

impl RunKind {
    fn test(self) -> &'static str {
        match self {
            RunKind::Port => "port",
            RunKind::Bus => "bus",
            RunKind::Effect => "effect",
        }
    }
}

/// A thing on an axis that can be opened out into its channels.
///
/// An effect is named by its plugin alone, which is enough: a `PluginId` is
/// drawn at random and is unique across every chain. The answer is the thing's
/// and not the axis's, so a bus opened as a destination is opened as a source
/// too — which is what somebody opening a bus is asking about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Opened {
    Port(PortId),
    Bus(BusId),
    Effect(PluginId),
}

/// One thing on an axis, and the lines it is made of.
///
/// **A thing is one line until it is opened.** Both axes used to be expanded a
/// channel at a time, so a desk of stereo channels was a matrix with twice as
/// many rows and columns as it had things in it, and the commonest routing there
/// is — join these two, the obvious way — was four presses in a quadrant. A
/// collapsed line stands for the whole of its end, and a tick on one writes
/// `ChannelMap::AUTO`; see [`toggled`].
///
/// **Opened, the thing is named once over the channels it is made of.** "Main L"
/// beside "Main R" is the name read twice and the side read last, where what is
/// being picked between those two columns is which side of one bus. So the name
/// stands over the run as one band, and each channel is left saying only which
/// of them it is.
///
/// See `.matrix-shade`, which is what makes a run one rectangle in that thing's
/// colour rather than a row of bands the same colour.
struct Run {
    kind: RunKind,
    /// What the run is called, on the head where it has one.
    name: String,
    style: Style,
    /// Whether the run is named once over its lines rather than by them.
    ///
    /// **An effect always is**, where a port or a bus is only once it has been
    /// opened: an effect is named after the strip it runs on and its kind, which
    /// an output's own name ("Dry") cannot carry, and it is the one thing on an
    /// axis with settings of its own.
    head: bool,
    /// What a press on the run narrows the window to.
    filter: Option<RoutingFilter>,
    /// What opening it out would name, or `None` where there is nothing to open:
    /// one channel.
    open: Option<Opened>,
    /// Whether it is opened out at the moment.
    opened: bool,
    /// What its head carries besides the name; see [`Routing::effect_actions`].
    /// Set on an effect's *outputs* alone, so the one effect does not offer the
    /// same controls twice from two axes.
    actions: Option<Actions>,
    lines: Vec<Line>,
}

/// What an effect's head carries besides its name; see
/// [`Routing::effect_actions`].
#[derive(Debug, Clone, Copy)]
struct Actions {
    host: ChainHost,
    plugin: PluginId,
    /// Whether the chain carries on with what the effect produced.
    in_chain: bool,
}

impl Run {
    /// A port, on the axis its direction puts it on.
    fn port(port: &Port, direction: Direction, opened: bool) -> Self {
        let width = port.kind.channels();
        let opened = opened && width > 1;

        let lines = if opened {
            port.channels()
                .map(|channel| Line {
                    end: End::Port(port.id),
                    channel: Some(channel),
                    width,
                    label: port.channel_side(channel),
                    source: SampleSource::Port(port.id),
                })
                .collect()
        } else {
            vec![Line {
                end: End::Port(port.id),
                channel: None,
                width,
                label: port.name.clone(),
                source: SampleSource::Port(port.id),
            }]
        };

        Self {
            kind: RunKind::Port,
            name: port.name.clone(),
            style: port.style,
            head: opened,
            filter: Some(RoutingFilter::port(direction, port.id)),
            open: (width > 1).then_some(Opened::Port(port.id)),
            opened,
            actions: None,
            lines,
        }
    }

    /// A bus, which is the same run on either axis: the mix on the way in, what
    /// it delivers on the way out. Both sides of it are its own channels, so
    /// there is one shape to build.
    fn bus(bus: &Bus, opened: bool) -> Self {
        let width = bus.kind.channels();
        let opened = opened && width > 1;

        let lines = if opened {
            bus.channels()
                .map(|channel| Line {
                    end: End::Bus(bus.id),
                    channel: Some(channel),
                    width,
                    label: bus.channel_side(channel),
                    source: SampleSource::Bus(bus.id),
                })
                .collect()
        } else {
            vec![Line {
                end: End::Bus(bus.id),
                channel: None,
                width,
                label: bus.name.clone(),
                source: SampleSource::Bus(bus.id),
            }]
        };

        Self {
            kind: RunKind::Bus,
            name: bus.name.clone(),
            style: bus.style,
            head: opened,
            filter: Some(RoutingFilter::bus(bus.id)),
            open: (width > 1).then_some(Opened::Bus(bus.id)),
            opened,
            actions: None,
            lines,
        }
    }
}

/// Where one source line meets one destination line.
enum Crossing {
    /// A route that can be made or broken here.
    Route(Cell),
    /// Nothing joins these two ends, and the sentence saying why.
    ///
    /// **Drawn rather than left out.** A hole in a rectangle this size is read
    /// as a place the eye has lost its column; a greyed cell is an answer. And
    /// it is a different answer in each of the three cases, which is why the
    /// reason travels with it: the model has no such route at all, an effect
    /// already reads the strip it runs on, or a tap back into the port its
    /// effect runs on would be a feedback path.
    Void(&'static str),
}

impl Crossing {
    /// What the model allows between two ends.
    ///
    /// The whole of the rule, in one place: an input port reaches a bus (a
    /// send), an output port (a direct out) or a detector (a key); a bus reaches
    /// an output port; an effect's output reaches an output port. A tap has no
    /// fader, so it never reaches a bus, and a detector reads a *port*, so
    /// nothing but one ever reaches it.
    fn of(from: &Line, to: &Line) -> Self {
        let (a, b) = (from.channel, to.channel);

        match (from.end, to.end) {
            (End::Port(port), End::Bus(bus)) => Self::Route(Cell::Input {
                bus,
                port,
                from: a,
                to: b,
            }),
            (End::Port(source), End::Port(port)) => Self::Route(Cell::Direct {
                source,
                port,
                from: a,
                to: b,
            }),
            // `shared::keyable`: a detector reading the very signal it is placed
            // in is what it reads when it is not keyed at all, so this is not a
            // decision.
            (End::Port(port), End::Key(host, _)) if host == (ChainHost::Port { id: port }) => {
                Self::Void("routing-void-key")
            }
            (End::Port(port), End::Key(host, plugin)) => Self::Route(Cell::Key {
                host,
                plugin,
                port,
                from: a,
                to: b,
            }),
            (End::Bus(bus), End::Port(port)) => Self::Route(Cell::Output {
                bus,
                port,
                from: a,
                to: b,
            }),
            // `shared::tappable`: an output port's chains run after everything
            // has been mixed into it, so a tap out of one and back into it is a
            // loop with a block of delay in it and no gain anywhere to hold it
            // down.
            (End::Out(host, ..), End::Port(port)) if host == (ChainHost::Port { id: port }) => {
                Self::Void("routing-void-tap")
            }
            (End::Out(host, plugin, output), End::Port(port)) => Self::Route(Cell::Tap {
                host,
                plugin,
                output,
                port,
                from: a,
                to: b,
            }),
            _ => Self::Void("routing-void"),
        }
    }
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

/// A spacer among the heads, which are placed by the flow: a run with no head
/// has none to stand over it, and the heads after it still have to land on their
/// own columns.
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
    /// Where each of its outputs is delivered. Carried rather than looked up per
    /// cell: the matrix asks once per crossing, and every one of those asks used
    /// to borrow the whole chain map again.
    taps: Vec<PluginTap>,
    /// Whether the chain carries on with what it produced; see
    /// [`api::SetPluginInChainRequest`].
    in_chain: bool,
}

impl Effect {
    /// Which side of the effect a channel is, or the effect itself where it
    /// carries only one.
    ///
    /// **Its own short name and not the strip's**, unlike a bus, whose mono
    /// channel is simply the bus: an effect's detector stands in a column whose
    /// rows are the strips it can be fed by, and one of those strips is the one
    /// it runs on — so a mono detector named after its host is a column with the
    /// same name as a row.
    fn side(&self, channel: usize) -> String {
        if self.width < 2 {
            return self.kind.tag().to_owned();
        }

        if channel == 0 { "L" } else { "R" }.to_owned()
    }
}

/// What one of an effect's outputs actually delivers into one port.
///
/// The resolved map, so the grid draws the fold a tap is taking rather than the
/// sentinel that stands for it — and nothing at all where there is no tap, which
/// is how a broken one reads.
fn tap_delivery(effect: &Effect, output: u8, port: PortId, width: usize) -> ChannelMap {
    match effect
        .taps
        .iter()
        .find(|tap| tap.output == output && tap.port == port)
    {
        Some(tap) => tap.channels.resolve(effect.width, width),
        None => ChannelMap::NONE,
    }
}

/// What one effect's detector actually reads from one port, which is nothing at
/// all unless it is keyed off that port.
fn key_delivery(effect: &Effect, port: PortId, width: usize) -> ChannelMap {
    if effect.sidechain.port != port {
        return ChannelMap::NONE;
    }

    effect.sidechain.channels.resolve(width, effect.width)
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
    /// Show or hide one kind of thing on one side of the matrix. Reported up
    /// rather than kept here: how much of the graph a window is drawing is the
    /// window's, so it survives being closed and comes back with it.
    ToggleKind(RoutingAxis, RoutingKind),
    /// Open one thing on an axis out into its channels, or put them back.
    ///
    /// **Kept here and stored nowhere**, unlike the kinds beside it: what a
    /// window is *drawing* travels with the session, where how far one of them
    /// has been unfolded is working state. Same answer the DSP panel's groups
    /// and the analyzer's sections give, and for the same reason.
    ToggleOpen(Opened),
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
    /// lines, their keys and taps, and the in-chain switch in each menu.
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
    /// What has been opened out into its channels; see [`Msg::ToggleOpen`].
    open: HashSet<Opened>,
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
            open: HashSet::new(),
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
            Msg::ToggleKind(axis, kind) => {
                let kinds = ctx.props().kinds.toggled(axis, kind);

                // **One kind on each side, always.** A route is a pairing, so a
                // side that gave up its last kind would be a matrix with one
                // axis — and the way back from it would be the very bar that is
                // no longer saying anything about what is on screen. The rule is
                // now per side, which is what makes the bar answer at all: it
                // used to be arithmetic across both ends of every matrix in a
                // stack, and with exactly two kinds showing neither of them
                // could be turned off.
                if kinds.side(axis).is_empty() {
                    return false;
                }

                ctx.props().onkinds.emit(kinds);
                false
            }
            Msg::ToggleOpen(what) => {
                if !self.open.remove(&what) {
                    self.open.insert(what);
                }

                true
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

                    let widths = (source.kind.channels(), port.kind.channels());
                    let channels = toggled(source.direct_delivery(port), from, to, widths);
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
                    let widths = (width, effect.width);

                    drop(buses);
                    drop(ports);

                    // Keyed off this port already, so the tick edits the fold.
                    // Keyed off another, or not at all, and the tick *moves* the
                    // key: one detector has one source, so this cell is the
                    // whole of the new one. See `Cell::Key`.
                    let channels = if effect.sidechain.port == port {
                        toggled(effect.sidechain.channels.resolve(width, effect.width), from, to, widths)
                    } else if from.is_none() && to.is_none() {
                        ChannelMap::AUTO
                    } else {
                        write(ChannelMap::NONE, from, to, widths, true)
                    };

                    // Unticking the last cell is how a key is broken, exactly as
                    // it is for every other route here. Asked of the *resolved*
                    // map: `AUTO` has no bits set and is the natural fold, so an
                    // unresolved one reads as silence and would break the key
                    // the press had just made.
                    let sidechain = if channels
                        .resolve(width, effect.width)
                        .is_empty(width, effect.width)
                    {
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

                    let widths = (effect.width, to_port.kind.channels());

                    drop(buses);
                    drop(ports);

                    let shown = tap_delivery(&effect, output, port, widths.1);
                    let channels = toggled(shown, from, to, widths);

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

                let (shown, widths) = match cell {
                    Cell::Input { .. } => (
                        bus.input_delivery(port),
                        (port.kind.channels(), bus.kind.channels()),
                    ),
                    _ => (
                        bus.output_delivery(port),
                        (bus.kind.channels(), port.kind.channels()),
                    ),
                };

                let (from, to) = match cell {
                    Cell::Input { from, to, .. } | Cell::Output { from, to, .. } => (from, to),
                    _ => return false,
                };

                let channels = toggled(shown, from, to, widths);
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

    /// **One matrix, and what cannot be joined is drawn inert.**
    ///
    /// It was a stack of them — one for direct outs, two per bus, two per effect
    /// — each with axes of its own, and the bar above them was one set of kinds
    /// answering for *both* ends of every one. Turning a kind off took a row off
    /// one matrix and a column off the next, which is what made the bar's own
    /// last-one-standing rule read as a bar that had stopped working.
    ///
    /// So: every source down the side, every destination across the top, in
    /// signal order, and the model decides which pairings are routes. The rest
    /// of the rectangle is greyed, with the reason on it; see [`Crossing`].
    ///
    /// **A filter narrows the axes, and what is left is whatever the two of them
    /// make.** A window aimed at one effect draws every input port (they can key
    /// it) and every output port (its taps go there), so the crosspoints where
    /// those two meet — direct outs, nothing to do with the effect — are on
    /// screen too. That is the honest consequence of one rectangle: hiding them
    /// would mean a third state between *a route* and *no such route*.
    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();
        let props = ctx.props();

        // Every effect the *filters* leave, settled ahead of the axes because an
        // effect has an end on both of them and each side answers for itself:
        // an effect can be a source of taps without being a detector to key.
        let effects = self
            .effects()
            .into_iter()
            // A window narrowed to one bus shows the effects *on* that bus, which
            // are as much its routing as its sends are.
            .filter(|effect| match props.filter_bus {
                Some(bus) => effect.host == ChainHost::Bus { id: bus },
                None => true,
            })
            // A window narrowed to one effect shows that effect and nothing else
            // — which is what the filter *is*, and what every press that opens
            // the routing through an effect asks for.
            .filter(|effect| match props.filter_effect {
                Some((host, id)) => effect.host == host && effect.id == id,
                None => true,
            })
            .collect::<Vec<_>>();

        let sources = self.sources(ctx, &ports, &buses, &effects);
        let destinations = self.destinations(ctx, &ports, &buses, &effects);

        // **The whole window is one grid**, so its column count is settled
        // before the first row of it is drawn: two columns of names, then one
        // per destination line. Auto-placement in row flow never *creates* a
        // column, so the count has to be written out.
        let width = 2 + destinations.iter().map(|run| run.lines.len()).sum::<usize>();

        // The heads over the destinations, drawn only where any of them names a
        // run rather than being one line. A run with no head still contributes
        // the empty cell that carries the heads after it into the right columns.
        let heads = destinations.iter().any(|run| run.head).then(|| {
            html! {
                <section class="matrix-row">
                    {run_cell()}
                    {name_cell()}

                    {for destinations.iter().map(|run| if run.head {
                        self.column_head(ctx, run)
                    } else {
                        html! { <>{for run.lines.iter().map(|_| spacer())}</> }
                    })}
                </section>
            }
        });

        let corner = html! {
            <section class="matrix-row">
                // Two chips, not one. This is the only matrix here whose axes
                // are both mixed — ports, buses and effects on each — so which
                // way a cell is read has to be said outright. Each stands at the
                // head of what it names: `From` over the two columns of source
                // names, `To` immediately before the row of destination names.
                <section class="matrix-cell matrix-run matrix-corner">
                    <span class="matrix-axis">{self.l10n.text("matrix-from")}</span>
                </section>

                <section class="matrix-cell matrix-name matrix-corner">
                    <span class="matrix-axis">{self.l10n.text("matrix-to")}</span>
                </section>

                {for destinations.iter().map(|run| html! {
                    <>
                        {for run.lines.iter().enumerate().map(|(index, line)| {
                            self.column_line(ctx, run, line, index)
                        })}
                    </>
                })}
            </section>
        };

        let rows = sources
            .iter()
            .map(|run| {
                let lines = run.lines.iter().enumerate().map(|(index, line)| {
                    let ticks = destinations
                        .iter()
                        .flat_map(|run| run.lines.iter())
                        .map(|to| self.tick(ctx, line, to, &ports, &buses, &effects))
                        .collect::<Vec<_>>();

                    html! {
                        <section class="matrix-row">
                            if run.head {
                                if index == 0 {
                                    {self.side_head(ctx, run)}
                                }
                            } else {
                                {run_cell()}
                            }

                            {self.side_line(ctx, run, line, index)}
                            {for ticks}
                        </section>
                    }
                });

                html! { <>{for lines}</> }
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
                    {heads}
                    {corner}
                    {for rows}
                </section>

                // The ask behind the meters on an effect's output lines: while
                // they are on screen the backend renders every output, so a bar
                // reads what its output is producing whether or not anything is
                // routed from it yet — which is exactly when somebody is here to
                // wire it. Withdrawn with the rows, so an unwatched output goes
                // back to costing nothing — including when the bar has taken
                // the effects off the source axis, which is where those rows
                // are.
                if props.kinds.shows(RoutingAxis::From, RoutingKind::Effects) {
                    {for effects.iter().map(|effect| html! {
                        <PluginOutsWatch host={effect.host} plugin={effect.id} />
                    })}
                }

                {self.effect_menu(ctx)}
            </div>
        }
    }
}

impl Routing {
    /// Everything that can be the *source* of a route, in signal order: out of
    /// an input, out of a bus, out of an effect.
    fn sources(
        &self,
        ctx: &Context<Self>,
        ports: &ById<PortId, Port>,
        buses: &ById<BusId, Bus>,
        effects: &[Effect],
    ) -> Vec<Run> {
        let props = ctx.props();
        let mut runs = Vec::new();

        if props.kinds.shows(RoutingAxis::From, RoutingKind::Ports) {
            for port in ports.values() {
                if port.direction != Direction::Input {
                    continue;
                }

                if !props.filter_from.is_empty() && port.id != props.filter_from {
                    continue;
                }

                runs.push(Run::port(
                    port,
                    Direction::Input,
                    self.opened(Opened::Port(port.id)),
                ));
            }
        }

        // Left off entirely while the window is narrowed to one effect, which is
        // the one filter a bus has no end in.
        if props.kinds.shows(RoutingAxis::From, RoutingKind::Buses)
            && props.filter_effect.is_none()
        {
            for bus in buses.values() {
                if props.filter_bus.is_some_and(|only| bus.id != only) {
                    continue;
                }

                runs.push(Run::bus(bus, self.opened(Opened::Bus(bus.id))));
            }
        }

        if props.kinds.shows(RoutingAxis::From, RoutingKind::Effects) {
            for effect in effects {
                runs.push(self.effect_outs(effect, self.opened(Opened::Effect(effect.id))));
            }
        }

        runs
    }

    /// Everything that can be the *destination* of one, in the same order: into
    /// a bus, into a detector, into an output.
    fn destinations(
        &self,
        ctx: &Context<Self>,
        ports: &ById<PortId, Port>,
        buses: &ById<BusId, Bus>,
        effects: &[Effect],
    ) -> Vec<Run> {
        let props = ctx.props();
        let mut runs = Vec::new();

        if props.kinds.shows(RoutingAxis::To, RoutingKind::Buses) && props.filter_effect.is_none() {
            for bus in buses.values() {
                if props.filter_bus.is_some_and(|only| bus.id != only) {
                    continue;
                }

                runs.push(Run::bus(bus, self.opened(Opened::Bus(bus.id))));
            }
        }

        if props.kinds.shows(RoutingAxis::To, RoutingKind::Effects) {
            // **The controls an effect carries live on the one head there is.**
            // They belong to its outputs' head, which every effect has; a bar
            // that has taken the effects off the *source* axis leaves the
            // detector's column as the only place the effect is named at all.
            let actions = !props.kinds.shows(RoutingAxis::From, RoutingKind::Effects);

            for effect in effects {
                if dsp::descriptor(effect.kind).takes_sidechain() {
                    runs.push(self.effect_key(
                        effect,
                        self.opened(Opened::Effect(effect.id)),
                        actions,
                    ));
                }
            }
        }

        if props.kinds.shows(RoutingAxis::To, RoutingKind::Ports) {
            for port in ports.values() {
                if port.direction != Direction::Output {
                    continue;
                }

                if !props.filter_to.is_empty() && port.id != props.filter_to {
                    continue;
                }

                runs.push(Run::port(
                    port,
                    Direction::Output,
                    self.opened(Opened::Port(port.id)),
                ));
            }
        }

        runs
    }

    /// An effect's outputs, which are sources.
    ///
    /// **An output is a line whether or not the effect is opened**: a reverb's
    /// dry and its wet go to different places, which is the whole reason for
    /// having both, so they are two things rather than two channels of one.
    /// Opening an effect is opening its *channels*, exactly as for a port.
    fn effect_outs(&self, effect: &Effect, opened: bool) -> Run {
        let outs = dsp::descriptor(effect.kind).outputs;
        let opened = opened && effect.width > 1;

        let lines = outs
            .iter()
            .enumerate()
            .flat_map(|(index, out)| {
                let output = index as u8;
                let channels = if opened { effect.width } else { 1 };

                (0..channels).map(move |channel| (output, out, opened.then_some(channel)))
            })
            .map(|(output, out, channel)| Line {
                end: End::Out(effect.host, effect.id, output),
                channel,
                width: effect.width,
                // What this line is: the output, and which side of it once the
                // effect has been opened out.
                label: match channel {
                    Some(channel) => format!("{} {}", out.name, effect.side(channel)),
                    None => out.name.to_owned(),
                },
                source: SampleSource::PluginOut(effect.host, effect.id, output),
            })
            .collect();

        Run {
            kind: RunKind::Effect,
            name: self.effect_name(effect),
            style: effect.style,
            head: true,
            filter: Some(RoutingFilter::effect(effect.host, effect.id)),
            open: (effect.width > 1).then_some(Opened::Effect(effect.id)),
            opened,
            actions: Some(Actions {
                host: effect.host,
                plugin: effect.id,
                in_chain: effect.in_chain,
            }),
            lines,
        }
    }

    /// An effect's detector, which is a destination.
    ///
    /// `actions` says whether this head is the one carrying the effect's own
    /// controls, which is true only where its outputs are not on screen to carry
    /// them; see [`Routing::destinations`].
    fn effect_key(&self, effect: &Effect, opened: bool, actions: bool) -> Run {
        let opened = opened && effect.width > 1;

        let lines = if opened {
            (0..effect.width)
                .map(|channel| Line {
                    end: End::Key(effect.host, effect.id),
                    channel: Some(channel),
                    width: effect.width,
                    label: effect.side(channel),
                    // A detector is not metered: what it hears is the strip
                    // feeding it, which has a bar of its own on the row.
                    source: SampleSource::None,
                })
                .collect()
        } else {
            vec![Line {
                end: End::Key(effect.host, effect.id),
                channel: None,
                width: effect.width,
                label: effect.kind.tag().to_owned(),
                source: SampleSource::None,
            }]
        };

        Run {
            kind: RunKind::Effect,
            name: self.effect_name(effect),
            style: effect.style,
            head: true,
            filter: Some(RoutingFilter::effect(effect.host, effect.id)),
            // Opened out with its outputs, and by the one press on their head:
            // an effect is one thing, and its detector and its outputs are the
            // same channels of it. Which leaves this head with no press of its
            // own unless it is the only head the effect has.
            open: (actions && effect.width > 1).then_some(Opened::Effect(effect.id)),
            opened,
            actions: actions.then_some(Actions {
                host: effect.host,
                plugin: effect.id,
                in_chain: effect.in_chain,
            }),
            lines,
        }
    }

    /// What an effect is called on an axis: its kind, and the strip it runs on.
    /// A plugin's own name is its kind, and several strips have one of those.
    fn effect_name(&self, effect: &Effect) -> String {
        self.l10n.msg(
            "routing-effect",
            &args([
                ("kind", effect.kind.label()),
                ("host", effect.host_name.as_str()),
            ]),
        )
    }

    /// One crosspoint: the route it makes, or the grey saying there is none.
    fn tick(
        &self,
        ctx: &Context<Self>,
        from: &Line,
        to: &Line,
        ports: &ById<PortId, Port>,
        buses: &ById<BusId, Bus>,
        effects: &[Effect],
    ) -> Html {
        match Crossing::of(from, to) {
            Crossing::Route(cell) => {
                let checked = self.ticked(cell, from, to, ports, buses, effects);

                html! {
                    <section class="matrix-cell route" data-test={cell.test()}>
                        <Toggle {checked} onclick={self.press(ctx, cell)} />
                    </section>
                }
            }
            Crossing::Void(why) => html! {
                <section
                    class="matrix-cell route matrix-void"
                    data-test="routing-void"
                    title={self.l10n.text(why)}
                >
                    <span class="icon minus-small" />
                </section>
            },
        }
    }

    /// Whether the route a tick stands for is carrying any of the assignments
    /// that tick covers, which is one where both ends are opened out and the
    /// whole rectangle behind it where either is not.
    ///
    /// The two widths are the *lines'* own, and they are the right pair for
    /// every kind of cell by construction: a line is one end of a route, so the
    /// source line's width is the map's `from` and the destination line's is its
    /// `to`, whichever of the five kinds the crossing turned out to be.
    fn ticked(
        &self,
        cell: Cell,
        from: &Line,
        to: &Line,
        ports: &ById<PortId, Port>,
        buses: &ById<BusId, Bus>,
        effects: &[Effect],
    ) -> bool {
        let effect = |host, id| {
            effects
                .iter()
                .find(|effect: &&Effect| effect.host == host && effect.id == id)
        };

        let widths = (from.width, to.width);

        let map = match cell {
            Cell::Input { bus, port, .. } => {
                let (Some(bus), Some(port)) = (buses.get(&bus), ports.get(&port)) else {
                    return false;
                };

                bus.input_delivery(port)
            }
            Cell::Output { bus, port, .. } => {
                let (Some(bus), Some(port)) = (buses.get(&bus), ports.get(&port)) else {
                    return false;
                };

                bus.output_delivery(port)
            }
            Cell::Direct { source, port, .. } => {
                let (Some(source), Some(port)) = (ports.get(&source), ports.get(&port)) else {
                    return false;
                };

                source.direct_delivery(port)
            }
            Cell::Key {
                host, plugin, port, ..
            } => {
                let Some(effect) = effect(host, plugin) else {
                    return false;
                };

                key_delivery(effect, port, widths.0)
            }
            Cell::Tap {
                host,
                plugin,
                output,
                port,
                ..
            } => {
                let Some(effect) = effect(host, plugin) else {
                    return false;
                };

                tap_delivery(effect, output, port, widths.1)
            }
        };

        any(map, from.channel, to.channel, widths)
    }

    /// Whether one thing on an axis is opened out into its channels.
    fn opened(&self, what: Opened) -> bool {
        self.open.contains(&what)
    }

    /// Where a press on a run narrows the window to, if anywhere.
    fn narrow(&self, ctx: &Context<Self>, run: &Run) -> Option<Callback<()>> {
        let filter = run.filter?;
        Some(ctx.link().callback(move |()| Msg::ShowRoutes(filter)))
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
    fn column_head(&self, ctx: &Context<Self>, run: &Run) -> Html {
        html! {
            <section
                class="matrix-cell matrix-col matrix-group-head matrix-shade"
                style={format!("grid-column: span {}; {}", run.lines.len(), run.style.port_style())}
                data-test="routing-head"
                data-axis="to"
                data-kind={run.kind.test()}
            >
                <Channel
                    vertical=true
                    onclick={self.narrow(ctx, run)}
                    style={run.style}
                    title={self.l10n.msg("routing-only", &args([("name", run.name.as_str())]))}
                >
                    <span class="name">{run.name.clone()}</span>
                </Channel>

                {self.extras(ctx, run, true)}
            </section>
        }
    }

    /// The same head standing beside a run of rows, which is the other way a run
    /// of channels falls. Unturned, because a row head is read across into the
    /// row it names, and unmetered for the reason [`Self::column_head`] is.
    fn side_head(&self, ctx: &Context<Self>, run: &Run) -> Html {
        html! {
            <section
                class="matrix-cell matrix-run matrix-group-side matrix-shade"
                style={format!("grid-row: span {}; {}", run.lines.len(), run.style.port_style())}
                data-test="routing-head"
                data-axis="from"
                data-kind={run.kind.test()}
            >
                <Channel
                    onclick={self.narrow(ctx, run)}
                    style={run.style}
                    title={self.l10n.msg("routing-only", &args([("name", run.name.as_str())]))}
                >
                    {run.name.clone()}
                </Channel>

                {self.extras(ctx, run, true)}
            </section>
        }
    }

    /// One destination, across the top of the matrix.
    fn column_line(&self, ctx: &Context<Self>, run: &Run, line: &Line, index: usize) -> Html {
        html! {
            <section
                class={classes!(
                    "matrix-cell",
                    "matrix-col",
                    "matrix-shade",
                    run.head.then_some("matrix-shade-row"),
                    (index > 0).then_some("matrix-shade-column"),
                )}
                style={run.style.port_style()}
                data-test="routing-line"
                data-axis="to"
                data-kind={run.kind.test()}
            >
                <Channel
                    vertical=true
                    // The press belongs to the head wherever there is one, or a
                    // run of channels would offer the same narrowing twice.
                    onclick={(!run.head).then(|| self.narrow(ctx, run)).flatten()}
                    style={run.style}
                    source={line.source}
                    channel={line.channel}
                    title={self.l10n.msg("routing-only", &args([("name", run.name.as_str())]))}
                >
                    <span class="name">{line.label.clone()}</span>
                </Channel>

                {self.extras(ctx, run, false)}
            </section>
        }
    }

    /// One source, down the side of it.
    fn side_line(&self, ctx: &Context<Self>, run: &Run, line: &Line, index: usize) -> Html {
        html! {
            <section
                class={classes!(
                    "matrix-cell",
                    "matrix-side",
                    "matrix-name",
                    "matrix-shade",
                    run.head.then_some("matrix-shade-column"),
                    (index > 0).then_some("matrix-shade-row"),
                )}
                style={run.style.port_style()}
                data-test="routing-line"
                data-axis="from"
                data-kind={run.kind.test()}
            >
                <Channel
                    onclick={(!run.head).then(|| self.narrow(ctx, run)).flatten()}
                    style={run.style}
                    source={line.source}
                    channel={line.channel}
                    title={self.l10n.msg("routing-only", &args([("name", run.name.as_str())]))}
                >
                    {line.label.clone()}
                </Channel>

                {self.extras(ctx, run, false)}
            </section>
        }
    }

    /// What an effect's head carries besides its name.
    ///
    /// **Where its section's title used to be.** One matrix has no titles to
    /// hang controls from, and an effect is the one thing on an axis that is
    /// more than a name. Two of them: whether the chain carries on with what it
    /// produced, and the `⋯` holding everything about it that is set once and
    /// left.
    ///
    /// On its outputs' head alone, since an effect stands on both axes and one
    /// control offered twice is two ways to one answer. That head is also the
    /// one every effect has: a plugin without a detector has no column.
    ///
    /// Drawn beside the press that opens the run out, which every kind of run
    /// has; `in_head` says whether this is the cell carrying the run's *name*,
    /// which is where that press belongs — the head where there is one, the
    /// line's own band where the run is collapsed to one.
    fn extras(&self, ctx: &Context<Self>, run: &Run, in_head: bool) -> Html {
        let open = (in_head == run.head).then(|| self.open_press(ctx, run)).flatten();

        let effect = in_head.then(|| self.effect_actions(ctx, run)).flatten();

        if open.is_none() && effect.is_none() {
            return Html::default();
        }

        html! {
            <div class="matrix-actions">
                {open}
                {effect}
            </div>
        }
    }

    /// The press that opens one run out into its channels, or puts them back.
    ///
    /// Nothing at all where there is one channel: a mono port is already the
    /// whole of itself, and a control that can only say what is already true is
    /// one more thing in a column of names.
    fn open_press(&self, ctx: &Context<Self>, run: &Run) -> Option<Html> {
        let what = run.open?;

        let (icon, title) = if run.opened {
            ("arrows-pointing-in", "routing-close")
        } else {
            ("arrows-pointing-out", "routing-open")
        };

        Some(html! {
            <button
                type="button"
                class="matrix-open"
                data-test="routing-open"
                aria-pressed={run.opened.to_string()}
                title={self.l10n.text(title)}
                onclick={ctx.link().callback(move |_: MouseEvent| Msg::ToggleOpen(what))}
            >
                <span class={classes!("icon", icon)} />
            </button>
        })
    }

    /// The controls an effect's head carries; see [`Routing::extras`].
    fn effect_actions(&self, ctx: &Context<Self>, run: &Run) -> Option<Html> {
        let Actions {
            host,
            plugin,
            in_chain,
        } = run.actions?;

        let link = ctx.link();

        Some(html! {
            <>
                // **Whether the strip carries on with what this effect
                // produced.** Beside its name rather than among the ticks,
                // because it is not a routing: it is the one thing about an
                // effect that decides what the *chain* reads, where every tick
                // in the matrix is about what feeds it and what leaves it. On
                // until somebody says otherwise, which is what a plugin in a
                // chain means. In the head rather than behind the `⋯` because
                // it is a switch somebody throws while working, and because it
                // is one fact drawn in two rooms: the effect's own editor shows
                // the same one, and a switch put away in a menu could not be
                // watched following it.
                <button
                    type="button"
                    class={classes!("form-toggle", in_chain.then_some("active"))}
                    data-test="routing-in-chain"
                    aria-pressed={in_chain.to_string()}
                    title={self.l10n.text("routing-in-chain-hint")}
                    onclick={link.callback(move |_: MouseEvent| Msg::ToggleInChain(host, plugin))}
                >
                    <span class={classes!("icon", if in_chain {
                        "link"
                    } else {
                        "arrow-turn-down-right"
                    })} />
                </button>

                <button
                    type="button"
                    class="btn btn-input"
                    data-test="routing-effect-menu"
                    title={self.l10n.text("routing-effect-menu")}
                    onclick={link.callback(move |e: MouseEvent| {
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
            </>
        })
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
                    taps: plugin.taps.clone(),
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

    /// Everything about one effect that is set once and left, put up where the
    /// pointer asked for it.
    ///
    /// **The matrix is where it is wired; this is the rest.** The way through to
    /// its own window, whether the strip carries on with what it produced, where
    /// on the source strip its key is tapped, and the way to a window about this
    /// effect alone. The same shape a strip's own menu takes — headed by what it
    /// is about, with each setting under a heading that says the question.
    ///
    /// A press that **opens a window** takes the menu down with it; a press that
    /// *sets* something leaves it standing.
    fn effect_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((host, plugin, x, y)) = self.menu else {
            return Html::default();
        };

        let Some(effect) = self.effect_of(host, plugin) else {
            return Html::default();
        };

        let link = ctx.link();
        let name = self.effect_name(&effect);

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
                    // **What it is wired to is the matrix; what it *does* is its
                    // own window.** So the way there is a row of this menu,
                    // where it used to be the name over the effect's section.
                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-open-effect"
                        onclick={link.batch_callback(move |_: MouseEvent| vec![
                            Msg::ShowEffect(host, plugin),
                            Msg::ToggleMenu(None),
                        ])}
                    >
                        <span class="icon puzzle-piece" aria-hidden="true" />
                        <span>{self.l10n.text("routing-open-effect")}</span>
                    </button>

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
    /// **A filter bar and not a run of choices**: these are independent answers
    /// rather than one closed question, and each of them is either showing or
    /// not — which is the shape the mixer's own edit bar already gives to "which
    /// groups is this view holding", down to the eye.
    ///
    /// Above the matrix rather than in the titlebar, because what it decides is
    /// what is *under* it: a control in a titlebar is about the window, and this
    /// is about the page.
    fn filter_bar(&self, ctx: &Context<Self>) -> Html {
        let kinds = ctx.props().kinds;
        let link = ctx.link();

        let kind = move |axis: RoutingAxis, which: RoutingKind| {
            let shown = kinds.shows(axis, which);
            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleKind(axis, which));

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", shown.then_some("active"))}
                    data-test={which.test(axis)}
                    aria-pressed={shown.to_string()}
                    // The last one standing on a side cannot be turned off: two
                    // ends make a route, and a matrix with one of them is a
                    // column of names. See `Msg::ToggleKind`.
                    disabled={shown && kinds.toggled(axis, which).side(axis).is_empty()}
                    {onclick}
                >
                    <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                    <span>{self.l10n.text(which.key(axis))}</span>
                </button>
            }
        };

        html! {
            <div class="matrix-filters">
                {for RoutingAxis::ALL.into_iter().map(|axis| html! {
                    // Headed by the same word the matrix's own corner uses for
                    // that axis, since the run under it decides exactly what
                    // stands there.
                    <div class="matrix-filter-side" data-test="routing-filter-side">
                        <span class="matrix-axis">{self.l10n.text(axis.key())}</span>
                        {for RoutingKind::ALL.into_iter().map(|which| kind(axis, which))}
                    </div>
                })}
            </div>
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
