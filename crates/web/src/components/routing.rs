use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    BusId, ChainHost, ChannelMap, ControllerId, Direction, Insertion, PluginId, PluginKind,
    PluginTap, PortId, Sidechain, Signal, Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{
    Channel, ConfigTarget, Note, PluginOutsWatch, SampleSource, TapSelect, Toggle, controllers,
};
use crate::l10n::{L10n, args};
use crate::state::{Bus, ById, Change, Listener, Port};
use crate::ui::{
    ContextMenu, OpenWindows, Opened, RoutingAxis, RoutingFilter, RoutingKind, RoutingKinds,
};

/// One tick of the matrix: the two ends it joins, and which channel of each, or
/// `None` for the whole of an end that has not been opened out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Cell {
    Input {
        bus: BusId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Output {
        bus: BusId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Direct {
        source: PortId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Key {
        host: ChainHost,
        plugin: PluginId,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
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
        return if on {
            ChannelMap::AUTO
        } else {
            ChannelMap::NONE
        };
    }

    write(shown, from, to, widths, on)
}

/// One end of a route: something the matrix gives an axis entry to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum End {
    Port(PortId),
    Bus(BusId),
    Out(ChainHost, PluginId, u8),
    Key(ChainHost, PluginId),
}

/// One line of an axis: a row of the matrix, or a column of it.
struct Line {
    end: End,
    channel: Option<usize>,
    width: usize,
    signal: Signal,
    control: bool,
    label: String,
    source: SampleSource,
    controller: Option<ControllerId>,
    slot: Option<Slot>,
}

/// One of a channel's effects, on a line of the matrix.
#[derive(Debug, Clone, Copy)]
struct Slot {
    host: ChainHost,
    plugin: PluginId,
    kind: PluginKind,
    enabled: bool,
    in_chain: bool,
    post_fader: bool,
    controls: bool,
}

/// What kind of thing a run is about. Drawn nowhere; it is what a browser test
/// finds a run by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Port,
    Bus,
}

impl RunKind {
    fn test(self) -> &'static str {
        match self {
            RunKind::Port => "port",
            RunKind::Bus => "bus",
        }
    }
}

/// A press on the cell carrying a run's name that opens part of it out.
#[derive(Debug, Clone, Copy)]
struct Opener {
    what: Opened,
    open: bool,
    empty: bool,
}

/// One channel's group on one axis, and the lines it is made of.
struct Run {
    kind: RunKind,
    name: String,
    style: Style,
    head: bool,
    filter: Option<RoutingFilter>,
    channels: Opener,
    effects: Opener,
    lines: Vec<Line>,
}

/// Where one source line meets one destination line.
enum Crossing {
    Route(Cell),
    Void(&'static str),
}

impl Crossing {
    /// What the model allows between two ends.
    fn of(from: &Line, to: &Line) -> Self {
        let (a, b) = (from.channel, to.channel);

        // Samples and messages do not join, so a crossing pair is not a route that
        // is refused when pressed — it is not a route. Voided rather than left out,
        // since a hole that size reads as the eye having lost its column.
        //
        // The control rule comes before the signal one: a control port carries MIDI,
        // so the signal rule answering first would explain its empty row as "these
        // carry different things", which is wrong about the row and says nothing
        // against a MIDI bus.
        if from.control || to.control {
            return Self::Void("routing-void-control");
        }

        if from.signal != to.signal {
            return Self::Void("routing-void-signal");
        }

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
fn run_cell() -> Html {
    html! { <section class="matrix-cell matrix-run" /> }
}

fn name_cell() -> Html {
    html! { <section class="matrix-cell matrix-name" /> }
}

/// An empty cell in the column of presses, which is the third of the three the
/// block of names is made of; see [`Routing::acts`].
fn acts_cell() -> Html {
    html! { <section class="matrix-cell matrix-acts" /> }
}

/// A spacer among the heads, which are placed by the flow: a run with no head
/// has none to stand over it, and the heads after it still have to land on their
/// own columns.
fn spacer() -> Html {
    html! { <section class="matrix-cell" /> }
}

/// One effect, and everything a matrix needs to draw both sides of it.
struct Effect {
    host: ChainHost,
    id: PluginId,
    kind: PluginKind,
    host_name: String,
    width: usize,
    sidechain: Sidechain,
    taps: Vec<PluginTap>,
    in_chain: bool,
    enabled: bool,
    post_fader: bool,
}

impl Effect {
    /// Which side of the effect a channel is, or the effect itself where it
    /// carries only one.
    fn side(&self, channel: usize) -> String {
        if self.width < 2 {
            return self.kind.tag().to_owned();
        }

        if channel == 0 { "L" } else { "R" }.to_owned()
    }
}

/// What one of an effect's outputs actually delivers into one port.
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
    Changed,
    ShowRoutes(RoutingFilter),
    Toggle(Cell),
    ToggleInChain(ChainHost, PluginId),
    TogglePluginEnabled(ChainHost, PluginId),
    ShowEffect(ChainHost, PluginId),
    ToggleMenu(Option<(ChainHost, PluginId, f64, f64)>),
    SetKeyInsertion(ChainHost, PluginId, Insertion),
    ToggleKind(RoutingAxis, RoutingKind),
    LineMenu(Option<(f64, f64, End)>),
    RemoveEnd(End),
    AddPort(Direction, api::Signal),
    AddBus(api::Signal),
    AddMenu(Option<(f64, f64, RoutingAxis)>),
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
    #[prop_or_default]
    pub(crate) filter_effect: Option<(ChainHost, PluginId)>,
    #[prop_or_default]
    pub(crate) kinds: RoutingKinds,
    #[prop_or_default]
    pub(crate) onkinds: Callback<RoutingKinds>,
    #[prop_or_default]
    pub(crate) open: Rc<BTreeSet<Opened>>,
    #[prop_or_default]
    pub(crate) onopen: Callback<Rc<BTreeSet<Opened>>>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct Routing {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    _configs: Listener<Change<api::ConfigKey>>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    presses: RefCell<HashMap<Cell, Callback<()>>>,
    open: BTreeSet<Opened>,
    menu: Option<(ChainHost, PluginId, f64, f64)>,
    line_at: Option<(f64, f64, End)>,
    add_at: Option<(f64, f64, RoutingAxis)>,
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
        // The controllers, which are config rows: what is on the two axes and what
        // every crosspoint against one says is read from them, so a controller
        // made or joined anywhere has to redraw this.
        let _configs = global.on_config(ctx.link().callback(|_| Msg::Changed));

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
            _configs,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            line_at: None,
            add_at: None,
            presses: RefCell::new(HashMap::new()),
            open: (*ctx.props().open).clone(),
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
            open,
            onopen: _,
            onwebsocketerror: _,
        } = ctx.props();

        // Adopted rather than reported back: it is already what the window
        // recorded. This is how a strip opened on another screen arrives, and
        // how a window rebuilt from a stored arrangement comes up unfolded as
        // far as it was left.
        let opened = *open != old.open;

        if opened {
            self.open = (**open).clone();
        }

        opened
            || *ready != old.ready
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
            Msg::LineMenu(at) => {
                self.line_at = at;
                true
            }
            Msg::RemoveEnd(end) => {
                match end {
                    End::Port(id) => {
                        let direction = self.global.ports().borrow().get(&id).map(|p| p.direction);

                        if let Some(direction) = direction {
                            self.global.remove_port(direction, id);
                        }
                    }
                    End::Bus(id) => self.global.remove_bus(id),
                    // Neither is a thing on the desk to remove: an effect's
                    // output and its detector are parts of a plugin, and the
                    // plugin is unmade where it was made. The menu on those
                    // lines is drawn disabled, so this is unreachable rather
                    // than merely unlikely.
                    End::Out(..) | End::Key(..) => {}
                }

                self.line_at = None;
                true
            }
            Msg::AddPort(direction, signal) => {
                self.add_at = None;
                self.global.add_port(direction, api::Kind::Mono, signal);
                true
            }
            // **A bus is made from here as well, and it is made once.** It
            // stands on both axes — the mix on the way in, what it delivers on
            // the way out — so there is one of it however many ghosts there are
            // to press, and the axis the press came from decides nothing. Stereo
            // like the mixer's own: a bus is a mix, and a mix is stereo unless
            // there is a reason for it not to be.
            Msg::AddBus(signal) => {
                self.add_at = None;
                self.global.add_bus(api::Kind::Stereo, signal);

                // **And it is shown.** A side with buses filtered off would
                // answer the press with nothing at all — a new bus on a matrix
                // that draws none, which reads exactly like an add that failed.
                let mut kinds = ctx.props().kinds;

                for axis in [RoutingAxis::From, RoutingAxis::To] {
                    if !kinds.shows(axis, RoutingKind::Buses) {
                        kinds = kinds.toggled(axis, RoutingKind::Buses);
                    }
                }

                if kinds != ctx.props().kinds {
                    ctx.props().onkinds.emit(kinds);
                }

                true
            }
            Msg::AddMenu(at) => {
                self.add_at = at;
                true
            }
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
            Msg::TogglePluginEnabled(host, plugin) => {
                let Some(effect) = self.effect_of(host, plugin) else {
                    return false;
                };

                self.global
                    .set_plugin_enabled(host, plugin, !effect.enabled);
                true
            }
            Msg::ToggleKind(axis, kind) => {
                // **Every press answers.** A side may be emptied outright: what
                // that draws is a matrix with one axis, which is a bar and a
                // note saying so, and the way back is the very press that did
                // it. Refusing the last kind on a side meant a button that was
                // either on and disabled or off — a control that has stopped
                // saying anything about what is on screen, which is worse than
                // the empty grid it was guarding against.
                ctx.props()
                    .onkinds
                    .emit(ctx.props().kinds.toggled(axis, kind));
                false
            }
            Msg::ToggleOpen(what) => {
                if !self.open.remove(&what) {
                    self.open.insert(what);
                }

                ctx.props().onopen.emit(Rc::new(self.open.clone()));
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
                        toggled(
                            effect.sidechain.channels.resolve(width, effect.width),
                            from,
                            to,
                            widths,
                        )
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

        let sources = self.axis(ctx, &ports, &buses, &effects, RoutingAxis::From);
        let destinations = self.axis(ctx, &ports, &buses, &effects, RoutingAxis::To);

        // The whole window is one grid, so its column count is settled before the
        // first row is drawn: two columns of names, the presses beside them, one per
        // destination line, and one for the ghost. Auto-placement in row flow never
        // creates a column.
        let width = 4 + destinations
            .iter()
            .map(|run| run.lines.len())
            .sum::<usize>();

        // The heads over the destinations, drawn only where any of them names a
        // run rather than being one line. A run with no head still contributes
        // the empty cell that carries the heads after it into the right columns.
        let heads = destinations.iter().any(|run| run.head).then(|| {
            html! {
                <section class="matrix-row">
                    {run_cell()}
                    {name_cell()}
                    {acts_cell()}

                    {for destinations.iter().map(|run| if run.head {
                        self.column_head(ctx, run)
                    } else {
                        html! { <>{for run.lines.iter().map(|_| spacer())}</> }
                    })}

                    // Nothing stands over the ghost: it is not a run and has no
                    // name to be headed by. The cell is here because a row one
                    // short lets the flow carry the next row's first cell into
                    // it.
                    {spacer()}
                </section>
            }
        });

        let corner = html! {
            <section class="matrix-row">
                {run_cell()}
                {name_cell()}

                // Which kinds the columns are, and the turned word they are read
                // under, filling the corner rather than standing in a column of
                // its own: the cell takes the column the row presses stand in and
                // spans this row and the band under it, so the run is as deep as
                // the columns it decides and ends where the ticks begin. A column
                // to itself would have been the same run over a gap running the
                // whole depth of the matrix. See [`Routing::filters`].
                {self.filters(ctx, RoutingAxis::To)}

                {for destinations.iter().map(|run| html! {
                    <>
                        {for run.lines.iter().enumerate().map(|(index, line)| {
                            self.column_line(ctx, run, line, index)
                        })}
                    </>
                })}

                {self.add_ghost(ctx, RoutingAxis::To)}
            </section>
        };

        // The presses that open the destination runs out, in a row of their own
        // between the column names and the ticks; see [`Routing::acts`].
        let column_acts = html! {
            <section class="matrix-row">

                // The last band before the rows begin, so which kinds the rows
                // are is said directly over the first of them; see
                // [`Routing::filters`].
                {self.filters(ctx, RoutingAxis::From)}

                {for destinations.iter().map(|run| self.acts(ctx, run, RoutingAxis::To))}
                {spacer()}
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

                            // Written into the first line of the run and
                            // spanning the rest, the way the head beside it is:
                            // the presses are the run's, and one per line would
                            // be the same press drawn as many times as the run
                            // is long.
                            if index == 0 {
                                {self.acts(ctx, run, RoutingAxis::From)}
                            }

                            {for ticks}

                            // Under the ghost column, where there is no
                            // crosspoint: the line it stands for does not exist
                            // yet, so there is nothing here to press.
                            {spacer()}
                        </section>
                    }
                });

                html! { <>{for lines}</> }
            })
            .collect::<Vec<_>>();

        // The row the next source will stand in. Its cells after the ghost are
        // empty for the reason the source rows' last one is: there is no line
        // yet, so there is no crosspoint against it.
        let ghost_row = html! {
            <section class="matrix-row">
                {run_cell()}
                {self.add_ghost(ctx, RoutingAxis::From)}
                {acts_cell()}
                {for (3..width).map(|_| spacer())}
            </section>
        };

        // A side may be empty, and what that draws is a sentence: an axis with
        // nothing on it has no crosspoints, and a rectangle of nothing reads as a
        // matrix that has failed. The run that emptied it is still on the grid,
        // at the head of the axis it narrowed, which is the way back out.
        let empty = sources.is_empty() || destinations.is_empty();

        html! {
            <div class="rows">

                // The sentence and the grid, not one or the other: the note says why
                // the matrix is empty, and the grid stays because the ghosts are how
                // a line is made.
                if empty {
                    <Note
                        text={self.l10n.text("routing-empty")}
                        detail={self.l10n.text("routing-empty-hint")}
                        test="routing-empty"
                    />
                }

                <section
                    class="matrix"
                    data-test="routing-matrix"
                    style={format!("grid-template-columns: repeat({width}, max-content);")}
                >
                    {heads}
                    {corner}
                    {column_acts}
                    {for rows}
                    {ghost_row}
                </section>

                // The ask behind the meters on an effect's output lines: while they
                // are on screen the backend renders every output, so a bar reads its
                // output whether or not anything is routed yet. Withdrawn with the
                // rows.
                {for effects.iter()
                    .filter(|effect| {
                        self.showing_effects(effect.host, props.filter_effect)
                    })
                    .map(|effect| html! {
                        <PluginOutsWatch host={effect.host} plugin={effect.id} />
                    })}

                {self.effect_menu(ctx)}
                {self.line_menu(ctx)}
                {self.add_menu(ctx)}
            </div>
        }
    }
}

impl Routing {
    /// One axis of the matrix: a group per channel, in the order the strips are
    /// read across the mixer, which is the order a route runs in — out of an
    /// input, through a bus, into an output.
    fn axis(
        &self,
        ctx: &Context<Self>,
        ports: &ById<PortId, Port>,
        buses: &ById<BusId, Bus>,
        effects: &[Effect],
        axis: RoutingAxis,
    ) -> Vec<Run> {
        let props = ctx.props();
        let mut runs = Vec::new();

        // Which side of the graph a port stands on: livemix's inputs are
        // sources and its outputs are destinations.
        let own = match axis {
            RoutingAxis::From => Direction::Input,
            RoutingAxis::To => Direction::Output,
        };

        let filter = match axis {
            RoutingAxis::From => props.filter_from,
            RoutingAxis::To => props.filter_to,
        };

        let port_run = |port: &Port, direction: Direction| {
            let host = ChainHost::Port { id: port.id };

            // Which switch on the bar answers for it: a port a controller is joined
            // to is not a channel of the desk, so it is narrowed to on its own.
            // Derived rather than stored — a port is a controller's because a
            // connection names it.
            let kind = match controllers::is_connected(&self.global, port.id) {
                true => RoutingKind::Control,
                false => RoutingKind::Ports,
            };

            // Its own line only on its own side, and only where the bar is
            // drawing that kind at all — but its *effects* either way, since the
            // press that revealed them is on the side the port does stand on.
            let lines = (direction == own
                && props.kinds.shows(axis, kind)
                && (filter.is_empty() || port.id == filter))
                .then(|| {
                    self.channel_lines(
                        host,
                        &port.name,
                        port.kind.channels(),
                        port.signal,
                        controllers::is_connected(&self.global, port.id),
                        |channel| port.channel_side(channel),
                        SampleSource::Port(port.id),
                    )
                });

            self.group(
                RunKind::Port,
                host,
                port.name.clone(),
                port.style,
                port.kind.channels(),
                RoutingFilter::port(direction, port.id),
                lines,
                effects,
                axis,
                self.showing_effects(host, props.filter_effect),
            )
        };

        for port in ports.values().filter(|p| p.direction == Direction::Input) {
            runs.extend(port_run(port, Direction::Input));
        }

        for bus in buses.values() {
            let host = ChainHost::Bus { id: bus.id };

            // A bus stands on both axes: the mix on the way in, what it delivers
            // on the way out. Left off entirely while the window is narrowed to
            // one effect, which is the one filter a bus has no end in.
            let lines = (props.kinds.shows(axis, RoutingKind::Buses)
                && props.filter_effect.is_none()
                && !props.filter_bus.is_some_and(|only| bus.id != only))
            .then(|| {
                self.channel_lines(
                    host,
                    &bus.name,
                    bus.kind.channels(),
                    bus.signal,
                    // A bus is a mix by definition, so it is never a control
                    // port; see `Line::control`.
                    false,
                    |channel| bus.channel_side(channel),
                    SampleSource::Bus(bus.id),
                )
            });

            runs.extend(self.group(
                RunKind::Bus,
                host,
                bus.name.clone(),
                bus.style,
                bus.kind.channels(),
                RoutingFilter::bus(bus.id),
                lines,
                effects,
                axis,
                self.showing_effects(host, props.filter_effect),
            ));
        }

        for port in ports.values().filter(|p| p.direction == Direction::Output) {
            runs.extend(port_run(port, Direction::Output));
        }

        runs
    }

    /// A channel's own lines: one for the whole of it, or one per channel once
    /// it has been opened out.
    fn channel_lines(
        &self,
        host: ChainHost,
        name: &str,
        width: usize,
        signal: Signal,
        control: bool,
        side: impl Fn(usize) -> String,
        source: SampleSource,
    ) -> Vec<Line> {
        let end = match host {
            ChainHost::Port { id } => End::Port(id),
            ChainHost::Bus { id } => End::Bus(id),
        };

        if !self.opened(Opened::Channels { host }) || width < 2 {
            return vec![Line {
                end,
                controller: None,
                channel: None,
                width,
                signal,
                control,
                label: name.to_owned(),
                source,
                slot: None,
            }];
        }

        (0..width)
            .map(|channel| Line {
                end,
                controller: None,
                channel: Some(channel),
                width,
                signal,
                control,
                label: side(channel),
                source,
                slot: None,
            })
            .collect()
    }

    /// One channel's group: its own lines, where it has any on this axis, and
    /// then the effects running on it.
    #[allow(clippy::too_many_arguments)]
    fn group(
        &self,
        kind: RunKind,
        host: ChainHost,
        name: String,
        style: Style,
        width: usize,
        filter: RoutingFilter,
        own: Option<Vec<Line>>,
        effects: &[Effect],
        axis: RoutingAxis,
        showing: bool,
    ) -> Option<Run> {
        let hosted = effects
            .iter()
            .filter(|effect| effect.host == host)
            .collect::<Vec<_>>();

        let has_own = own.is_some();
        let own_lines = own.as_ref().map_or(0, Vec::len);
        let mut lines = own.unwrap_or_default();

        if showing {
            // **The chain's own order, pre-fader run then post-fader**, which is
            // the order the strip's rail lists them in. What is being looked at
            // is a signal path, and a matrix listing one strip's effects in a
            // different order from its strip would be two answers to *what runs
            // first*.
            for post_fader in [false, true] {
                for effect in hosted.iter().filter(|e| e.post_fader == post_fader) {
                    lines.extend(self.effect_lines(effect, axis));
                }
            }
        }

        if lines.is_empty() {
            return None;
        }

        Some(Run {
            kind,
            name,
            style,
            // A head names what its lines cannot name for themselves, so the count is
            // of the channel's own lines: a collapsed channel showing its effects
            // already reads `input1 / Comp`, and a head over that says `input1`
            // twice. A group with no line of its own always has one, or an effect
            // stands on an axis with nothing saying whose it is.
            head: own_lines > 1 || !has_own,
            filter: Some(filter),
            channels: Opener {
                what: Opened::Channels { host },
                open: self.opened(Opened::Channels { host }),
                empty: !(has_own && width > 1),
            },
            effects: Opener {
                what: Opened::Effects { host },
                open: showing,
                empty: hosted.is_empty(),
            },
            lines,
        })
    }

    /// What one effect contributes to one axis: its outputs on the way out, its
    /// detector on the way in.
    fn effect_lines(&self, effect: &Effect, axis: RoutingAxis) -> Vec<Line> {
        let opened = self.opened(Opened::Channels { host: effect.host }) && effect.width > 1;
        let channels = if opened { effect.width } else { 1 };

        let slot = |controls| Slot {
            host: effect.host,
            plugin: effect.id,
            kind: effect.kind,
            enabled: effect.enabled,
            in_chain: effect.in_chain,
            post_fader: effect.post_fader,
            controls,
        };

        // The name is the effect's kind and nothing else: what strip it is on is
        // the head standing over the group, three characters above it.
        let named = |label: &str, channel: Option<usize>| match channel {
            Some(channel) => format!("{label} {}", effect.side(channel)),
            None => label.to_owned(),
        };

        match axis {
            RoutingAxis::To => {
                if !dsp::descriptor(effect.kind).takes_sidechain() {
                    return Vec::new();
                }

                (0..channels)
                    .map(|channel| Line {
                        end: End::Key(effect.host, effect.id),
                        controller: None,
                        channel: opened.then_some(channel),
                        width: effect.width,
                        // An effect runs over samples, and a MIDI strip carries
                        // no chain to host one — so an effect's ends are always
                        // audio, and a crossing with a MIDI line is voided by
                        // the same rule everything else is.
                        signal: Signal::Audio,
                        // An effect runs on a strip that is mixed, so it is
                        // never on a control port; see `Line::control`.
                        control: false,
                        label: named(effect.kind.tag(), opened.then_some(channel)),
                        // A detector is not metered: what it hears is the strip
                        // feeding it, which has a bar of its own on that row.
                        source: SampleSource::None,
                        slot: Some(slot(false)),
                    })
                    .collect()
            }
            RoutingAxis::From => {
                let outs = dsp::descriptor(effect.kind).outputs;

                outs.iter()
                    .enumerate()
                    .flat_map(|(index, out)| {
                        let output = index as u8;

                        (0..channels).map(move |channel| (output, out, channel))
                    })
                    .map(|(output, out, channel)| {
                        // Which output, where there is more than one to tell
                        // apart. A plugin with one is named by its kind alone.
                        let label = if outs.len() > 1 {
                            format!("{} {}", effect.kind.tag(), out.name)
                        } else {
                            effect.kind.tag().to_owned()
                        };

                        Line {
                            end: End::Out(effect.host, effect.id, output),
                            controller: None,
                            channel: opened.then_some(channel),
                            width: effect.width,
                            // Audio; see the detector above.
                            signal: Signal::Audio,
                            // See the detector above.
                            control: false,
                            label: named(&label, opened.then_some(channel)),
                            source: SampleSource::PluginOut(effect.host, effect.id, output),
                            slot: Some(slot(true)),
                        }
                    })
                    .collect()
            }
        }
    }

    /// Whether one channel's effects are on show.
    fn showing_effects(&self, host: ChainHost, only: Option<(ChainHost, PluginId)>) -> bool {
        only.is_some_and(|(narrowed, _)| narrowed == host)
            || self.open.contains(&Opened::Effects { host })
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
                // **The reason is on the cell as well as in its tooltip.** Every
                // void answers one selector, so a count of them cannot tell the
                // rule that made one from the rule beside it -- and the signal
                // rule is the one worth naming, since it voids whole rectangles
                // rather than single squares.
                <section
                    class="matrix-cell route matrix-void"
                    data-test="routing-void"
                    data-why={why}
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
                data-kind={self.line_kind(run, line)}
            >
                if let Some(slot) = line.slot {
                    {self.slot(ctx, slot, &line.label, true)}
                    // **Drawn on an effect's line too, and inert there.** Every
                    // cell of a kind carries it or the columns stop lining up;
                    // see `Routing::ellipsis`.
                    {self.ellipsis(ctx, line)}
                } else {
                    <Channel
                        vertical=true
                        // The press belongs to the head wherever there is one,
                        // or a run of channels would offer the same narrowing
                        // twice.
                        onclick={(!run.head).then(|| self.narrow(ctx, run)).flatten()}
                        style={run.style}
                        source={line.source}
                        controller={line.controller}
                        channel={line.channel}
                        midi={line.signal.is_midi()}
                        title={self.l10n.msg("routing-only", &args([("name", run.name.as_str())]))}
                    >
                        <span class="name">{line.label.clone()}</span>
                    </Channel>

                    {self.ellipsis(ctx, line)}
                }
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
                data-kind={self.line_kind(run, line)}
            >
                if let Some(slot) = line.slot {
                    {self.slot(ctx, slot, &line.label, false)}
                    {self.ellipsis(ctx, line)}
                } else {
                    <Channel
                        onclick={(!run.head).then(|| self.narrow(ctx, run)).flatten()}
                        style={run.style}
                        source={line.source}
                        controller={line.controller}
                        channel={line.channel}
                        midi={line.signal.is_midi()}
                        title={self.l10n.msg("routing-only", &args([("name", run.name.as_str())]))}
                    >
                        {line.label.clone()}
                    </Channel>

                    {self.ellipsis(ctx, line)}
                }
            </section>
        }
    }

    /// What a browser test finds one line by: the kind of the thing it is an end
    /// of, which for an effect's line is the effect rather than its host.
    fn line_kind(&self, run: &Run, line: &Line) -> &'static str {
        match line.slot {
            Some(_) => "effect",
            None => run.kind.test(),
        }
    }

    /// The presses that open one run out: its channels, and the effects running
    /// on it.
    fn acts(&self, ctx: &Context<Self>, run: &Run, axis: RoutingAxis) -> Html {
        let span = run.lines.len();

        let (class, seam, style) = match axis {
            RoutingAxis::From => (
                "matrix-acts",
                "matrix-shade-column",
                format!("grid-row: span {span}; {}", run.style.port_style()),
            ),
            RoutingAxis::To => (
                "matrix-acts matrix-acts-col",
                "matrix-shade-row",
                format!("grid-column: span {span}; {}", run.style.port_style()),
            ),
        };

        html! {
            <section
                class={classes!("matrix-cell", class, "matrix-shade", seam)}
                {style}
                data-test="routing-actions"
                data-axis={axis.test()}
                // The kind as well, since the presses are found by the run they
                // belong to and a bus stands on both axes: one thing is one
                // press wherever it stands, and the axis alone cannot tell two
                // of them apart.
                data-kind={run.kind.test()}
            >
                <div class="matrix-actions">
                    {self.opener(ctx, run.channels)}
                    {self.opener(ctx, run.effects)}
                </div>
            </section>
        }
    }

    /// The ellipsis one line of an axis carries.
    fn ellipsis(&self, ctx: &Context<Self>, line: &Line) -> Html {
        let end = line.end;

        let onclick = ctx.link().callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::LineMenu(Some((e.client_x() as f64, e.client_y() as f64, end)))
        });

        html! {
            <button
                type="button"
                class="matrix-open"
                data-test="routing-line-menu"
                // Kept, and now true of every line: what a test found the dead
                // ones by is a claim about the press rather than about the end,
                // and nothing here is dead any more.
                data-live="true"
                title={self.l10n.text("routing-line-menu")}
                {onclick}
            >
                <span class="icon ellipsis-horizontal" />
            </button>
        }
    }

    /// What that ellipsis opens: the settings of the thing the line is an end
    /// of, and the press that takes it off the desk.
    fn line_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((x, y, end)) = self.line_at else {
            return Html::default();
        };

        let link = ctx.link();

        // **A controller's line is the controller's, not its port's.** The port
        // was drawn by the desk and is named, coloured and unmade by the
        // controller alone, so a dialog offering to rename it and a press
        // offering to remove it are both about a thing nobody made: the removal
        // is refused by the server and the next reconcile pass would draw
        // another anyway.
        let owner = match end {
            End::Port(id) => controllers::owner(&self.global, id).map(|(id, _)| id),
            End::Bus(..) | End::Out(..) | End::Key(..) => None,
        };

        // **Only a line this desk made can be unmade from here.** A controller's
        // port is the controller's, and an effect's output and detector are a
        // plugin's: both are unmade where they were made, and a press offering
        // otherwise says something the server will refuse.
        let removable = owner.is_none() && matches!(end, End::Port(_) | End::Bus(_));

        // **Where the thing on this line is set up.** A port and a bus have a
        // settings dialog of their own, which is the same one their strip's cog
        // opens; a controller has one too now, aimed at the controller rather
        // than at the port it owns; and an effect's is its own window.
        let open_windows = self.open_windows.clone();

        let settings: Callback<MouseEvent> = match (end, owner) {
            (End::Port(_), Some(controller)) => {
                let target = ConfigTarget::Controller(controller);
                link.batch_callback(move |_: MouseEvent| {
                    open_windows.edit(target);
                    vec![Msg::LineMenu(None)]
                })
            }
            (End::Port(id), None) => {
                let target = ConfigTarget::Port(id);
                link.batch_callback(move |_: MouseEvent| {
                    open_windows.edit(target);
                    vec![Msg::LineMenu(None)]
                })
            }
            (End::Bus(id), _) => {
                let target = ConfigTarget::Bus(id);
                link.batch_callback(move |_: MouseEvent| {
                    open_windows.edit(target);
                    vec![Msg::LineMenu(None)]
                })
            }
            // **What an effect's line is set up in is the effect's own window**,
            // which is where a slot leads everywhere else on the desk. The
            // output and the detector are two ends of one plugin and open the
            // same one: which of them was pressed is a fact about the matrix,
            // not about the thing being opened.
            (End::Out(host, plugin, _) | End::Key(host, plugin), _) => {
                link.batch_callback(move |_: MouseEvent| {
                    vec![Msg::ShowEffect(host, plugin), Msg::LineMenu(None)]
                })
            }
        };

        html! {
            <ContextMenu
                icon="ellipsis-horizontal"
                prompt={self.l10n.text("routing-line-menu")}
                at={(x, y)}
                on_close={link.callback(|()| Msg::LineMenu(None))}
            >
                <div class="menu-list">
                    // **Everything a strip is, reached from where it is
                    // patched.** The MIDI settings among them, which is what
                    // the user asked this menu for -- and the same dialog the
                    // strip's own cog opens, rather than a second copy of those
                    // fields that could drift from the first.
                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-line-config"
                        onclick={settings}
                    >
                        <span class="icon cog-6-tooth" aria-hidden="true" />
                        <span>{self.l10n.text("routing-line-config")}</span>
                    </button>

                    if removable {
                        <button
                            type="button"
                            class="menu-option"
                            data-test="routing-line-remove"
                            onclick={link.callback(move |_: MouseEvent| Msg::RemoveEnd(end))}
                        >
                            <span class="icon trash" aria-hidden="true" />
                            <span>{self.l10n.text("routing-line-remove")}</span>
                        </button>
                    }
                </div>
            </ContextMenu>
        }
    }

    /// One of the channel and effect presses.
    fn opener(&self, ctx: &Context<Self>, opener: Opener) -> Html {
        let Opener { what, open, empty } = opener;
        let open = open && !empty;
        let (icon, title) = what.look(open);

        html! {
            <button
                type="button"
                class="matrix-open"
                data-test={what.test()}
                aria-pressed={open.to_string()}
                aria-disabled={empty.then_some("true")}
                title={self.l10n.text(if empty { "routing-open-none" } else { title })}
                onclick={(!empty).then(|| {
                    ctx.link().callback(move |_: MouseEvent| Msg::ToggleOpen(what))
                })}
            >
                <span class={classes!("icon", icon)} />
            </button>
        }
    }

    /// One effect on a line of the matrix, drawn as the strip's own rail draws
    /// it.
    fn slot(&self, ctx: &Context<Self>, slot: Slot, label: &str, turned: bool) -> Html {
        let Slot {
            host,
            plugin,
            kind,
            enabled,
            in_chain,
            post_fader,
            controls,
        } = slot;

        let link = ctx.link();

        // A press on a control inside the slot is that control's alone: without
        // stopping it the slot beneath takes it as well and opens the effect's
        // window under the hand. The same thing the rail's own power button
        // does, and for the same reason.
        let power = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::TogglePluginEnabled(host, plugin)
        });

        let chain = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::ToggleInChain(host, plugin)
        });

        let menu = link.callback(move |e: MouseEvent| {
            e.stop_propagation();

            Msg::ToggleMenu(Some((
                host,
                plugin,
                f64::from(e.client_x()),
                f64::from(e.client_y()),
            )))
        });

        let title = self.l10n.msg(
            if enabled {
                "strip-chain-slot-engaged"
            } else {
                "strip-chain-slot-bypassed"
            },
            &args([("effect", kind.label())]),
        );

        html! {
            <chain-slot
                class={classes!(
                    if post_fader { "post-fader" } else { "pre-fader" },
                    (!enabled).then_some("bypassed"),
                    turned.then_some("turned"),
                )}
                {title}
                onclick={link.callback(move |_: MouseEvent| Msg::ShowEffect(host, plugin))}
            >
                <button
                    type="button"
                    class="chain-power icon power"
                    data-test="routing-power"
                    aria-pressed={enabled.to_string()}
                    onclick={power}
                />

                <span class="chain-name">{label.to_owned()}</span>

                if controls {
                    // Whether the strip carries on with what this effect produced. In
                    // the slot rather than behind the `⋯`, being a switch thrown while
                    // working and one fact drawn in two rooms. Not a routing: it
                    // decides what the chain reads.
                    <button
                        type="button"
                        class={classes!("chain-power", "icon", if in_chain {
                            "link"
                        } else {
                            "arrow-turn-down-right"
                        })}
                        data-test="routing-in-chain"
                        aria-pressed={in_chain.to_string()}
                        title={self.l10n.text("routing-in-chain-hint")}
                        onclick={chain}
                    />

                    <button
                        type="button"
                        class="chain-power icon ellipsis-horizontal"
                        data-test="routing-effect-menu"
                        title={self.l10n.text("routing-effect-menu")}
                        onclick={menu}
                    />
                }
            </chain-slot>
        }
    }

    /// What one effect is called where it is named on its own, away from the
    /// group it belongs to: its kind, and the strip it runs on.
    fn effect_name(&self, effect: &Effect) -> String {
        self.l10n.msg(
            "routing-effect",
            &args([
                ("kind", effect.kind.label()),
                ("host", effect.host_name.as_str()),
            ]),
        )
    }

    /// Every effect there is, in the order the strips holding them are read
    /// across the controller.
    fn effects(&self) -> Vec<Effect> {
        let plugins = self.global.plugins().borrow();
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let mut found = Vec::new();

        for (host, chain) in plugins.all() {
            // No colours of its own: an effect is drawn inside its host
            // channel's group, in that channel's colour, which the group is
            // already painted with.
            let named = match host {
                ChainHost::Port { id } => {
                    ports.get(&id).map(|p| (p.name.clone(), p.kind.channels()))
                }
                ChainHost::Bus { id } => {
                    buses.get(&id).map(|b| (b.name.clone(), b.kind.channels()))
                }
            };

            let Some((host_name, width)) = named else {
                continue;
            };

            for plugin in chain.iter() {
                found.push(Effect {
                    host,
                    id: plugin.id,
                    kind: plugin.kind,
                    host_name: host_name.clone(),
                    width,
                    sidechain: plugin.sidechain,
                    taps: plugin.taps.clone(),
                    in_chain: plugin.in_chain,
                    enabled: plugin.enabled,
                    post_fader: plugin.insertion.is_post_fader(),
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

                // **What it is wired to is the matrix; what it *does* is its own
                // window** — and the way there is a press on the slot, which is
                // what a slot does on the strip's rail too. So there is no row
                // for it here: this menu holds what only it can hold.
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

    /// Which kinds of thing one axis of this window is drawing the routes of.
    ///
    /// **A cell of the grid against the run it narrows, not a bar over the
    /// matrix.** It was one row across the whole width, above every head and
    /// every name: a filter placed where it filters nothing, as far from the
    /// first row it decides as the header is deep. So the row filter stands in
    /// the last band before the rows begin and the column filter beside the
    /// first column name, each one snug with what it narrows.
    ///
    /// **And it is a run of glyphs.** Every toggle wore an eye and a word, so
    /// three of them were as wide as the names underneath and set the width of
    /// the block that names the rows; the eye said what the fill already says.
    /// One icon apiece leaves the run about as wide as a single name, which is
    /// what fits in the corner of a matrix.
    ///
    /// **The word for the axis is in the cell, at the end of the run.** Either
    /// axis is read from its own word outwards, and a run that stops short of it
    /// — the column filter ended at the block of names while the turned `To`
    /// stood a column further over, against the ticks — reads as a control
    /// belonging to the empty corner it floats in rather than to the axis it
    /// decides.
    fn filters(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Html {
        let kinds = ctx.props().kinds;
        let link = ctx.link();

        // Everything on the column axis is written the way that axis is read, the
        // turned `To` at the end of this very run included; a filter left
        // horizontal among them is the one thing on that side standing the wrong
        // way up.
        let turned = matches!(axis, RoutingAxis::To).then_some("turned");

        let kind = |which: RoutingKind| {
            let shown = kinds.shows(axis, which);
            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleKind(axis, which));

            html! {
                <button
                    type="button"
                    class={classes!("matrix-filter", turned, shown.then_some("active"))}
                    data-test={which.test(axis)}
                    aria-pressed={shown.to_string()}
                    title={self.l10n.text(which.key(axis))}
                    {onclick}
                >
                    <span class={classes!("icon", which.icon(axis))} aria-hidden="true" />
                    <span class="matrix-filter-name">
                        {self.l10n.text(which.short_key(axis))}
                    </span>
                </button>
            }
        };

        // **The two of them fill the corner between them**, which is the block
        // the header rows and the columns of names cross in and the one part of
        // the grid belonging to neither axis. The row filter takes the names, in
        // the band directly above the first source row; the column filter takes
        // the column beside them and the depth of both header rows, so it stands
        // against the columns it decides for the whole of their depth and ends
        // where the ticks begin.
        let (class, style) = match axis {
            RoutingAxis::From => ("matrix-filters-side", "grid-column: 1 / 3;"),
            RoutingAxis::To => ("matrix-filters-col", "grid-row: span 2;"),
        };

        html! {
            <section
                class={classes!("matrix-cell", "matrix-filters", class)}
                {style}
                data-test="routing-filter-side"
                data-axis={axis.test()}
            >
                // `From` leads its run and `To` closes it, each on the side its
                // own axis is read from: the rows run left to right out of the
                // word, and the columns run down out of it.
                if matches!(axis, RoutingAxis::From) {
                    <span class="matrix-axis">{self.l10n.text("matrix-from")}</span>
                }

                {for RoutingKind::ALL.into_iter().map(kind)}

                // `To` reads the way its axis does: turned, and standing at the
                // end of the run against the first column it heads.
                if matches!(axis, RoutingAxis::To) {
                    <span class="matrix-axis turned">{self.l10n.text("matrix-to")}</span>
                }
            </section>
        }
    }

    /// Where the next line on one axis will stand.
    fn add_ghost(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Html {
        let link = ctx.link();

        let (class, test, hint) = match axis {
            RoutingAxis::From => (
                "matrix-cell matrix-name matrix-ghost",
                "routing-add-from",
                self.l10n.text("routing-add-input"),
            ),
            RoutingAxis::To => (
                "matrix-cell matrix-col matrix-ghost",
                "routing-add-to",
                self.l10n.text("routing-add-output"),
            ),
        };

        html! {
            <button
                type="button"
                class={class}
                data-test={test}
                title={hint}
                onclick={link.callback(move |e: MouseEvent| {
                    Msg::AddMenu(Some((e.client_x() as f64, e.client_y() as f64, axis)))
                })}
            >
                <span class="icon plus" />
            </button>
        }
    }

    /// What can be made on the axis whose ghost was pressed.
    fn add_menu(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let Some((x, y, axis)) = self.add_at else {
            return Html::default();
        };

        let direction = axis.direction();

        // **Resolved at the call, not passed as a key.** The l10n suite reads
        // the keys the code asks for out of the source and can only see a
        // literal at the `text` call: a key handed through an argument is a key
        // nothing appears to ask for, which is how these strings came to be
        // deleted as orphans once already.
        let port = match direction {
            Direction::Input => self.l10n.text("routing-add-input"),
            Direction::Output => self.l10n.text("routing-add-output"),
        };

        html! {
            <ContextMenu
                icon="plus"
                prompt={self.l10n.text("routing-add")}
                at={(x, y)}
                on_close={link.callback(|()| Msg::AddMenu(None))}
            >
                <div class="menu-list">
                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-add-port"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::AddPort(direction, api::Signal::Audio)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{port}</span>
                    </button>

                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-add-midi"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::AddPort(direction, api::Signal::Midi)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{self.l10n.text("routing-add-midi")}</span>
                    </button>

                    // **A bus is one of the things that goes here.** Both axes
                    // of this matrix are mixed — a route runs out of an input,
                    // through a bus and into an output — so a window that can
                    // make the two ends of a route and not the middle of it sent
                    // anybody wanting a bus back to the mixer to make it and
                    // back here to patch it.
                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-add-bus"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::AddBus(api::Signal::Audio)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{self.l10n.text("routing-add-bus")}</span>
                    </button>

                    <button
                        type="button"
                        class="menu-option"
                        data-test="routing-add-midi-bus"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::AddBus(api::Signal::Midi)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{self.l10n.text("routing-add-midi-bus")}</span>
                    </button>
                </div>
            </ContextMenu>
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
