use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    BusId, ChainHost, ChannelMap, ControllerId, Direction, GlobalId, GraphLinkId, GraphNode,
    GraphPort, Insertion, PluginId, PluginKind, PluginTap, PortId, Rule, Sidechain, Signal, Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::graph::{self, Action, Endpoints, Linked, backend_group};
use crate::components::{
    Channel, ConfigTarget, Confirm, Note, PluginOutsWatch, SampleSource, TapSelect, Toggle,
    controllers, nodes,
};
use crate::l10n::{L10n, args};
use crate::state::{Bus, ById, Change, GraphLink, Listener, Port};
use crate::ui::{
    ContextMenu, OpenWindows, Opened, RoutingAxis, RoutingFilter, RoutingKind, RoutingKinds,
    RoutingSignal, RulesFilter, WindowKind,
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
    /// **A crossing between this desk and the machine**, which is what the
    /// patchbay was a whole window of. One end out in the graph — a device, or
    /// one port of one — against one channel of one of livemix's own ports, or
    /// the whole of it where it has not been opened out.
    ///
    /// Unlike every variant above it, this is not an assignment in a
    /// [`ChannelMap`]: it is a `Rule` over what a port and its node publish, so
    /// what it holds is read and written through [`graph`] rather than off the
    /// two ends.
    Link {
        row: Endpoints,
        port: PortId,
        channel: Option<u32>,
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
            Cell::Link { .. } => "routing-link-cell",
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
    /// One end out in the graph, which is a whole device until it is opened and
    /// one of the ports it publishes after; see [`Endpoints`].
    Graph(Endpoints),
}

/// **The four readings of the graph, carried together.** They are borrowed
/// together and a single crossing with the machine needs all of them: which
/// device published what, what rules are written, and which links somebody else
/// made that this desk has not adopted.
struct Graphs<'a> {
    nodes: &'a BTreeMap<GlobalId, GraphNode>,
    ports: &'a BTreeMap<GlobalId, GraphPort>,
    links: &'a BTreeMap<GraphLinkId, GraphLink>,
    foreign: &'a HashMap<(PortId, u32, GlobalId), GlobalId>,
}

/// One line of an axis: a row of the matrix, or a column of it.
struct Line {
    end: End,
    /// **Which side of the desk a port line stands for**, and `None` for
    /// everything that is not one of livemix's own ports.
    ///
    /// It has to be said outright now that a port stands on *both* axes: an
    /// input is a source for everything downstream of it and a destination for
    /// what the machine publishes, and which of the two a given line is cannot
    /// be read off `End::Port` alone. Before the patchbay was folded in, the
    /// axis answered it — a port on `From` was an input because nothing else
    /// was put there.
    side: Option<Direction>,
    /// **How many links the machine has written on what this line covers.**
    ///
    /// Only ever counted on the line where a port *meets* the machine — its far
    /// side — because that is where the links it counts are made; on the side a
    /// port routes from, the same number would be a fact about somewhere else.
    /// Zero everywhere else, which is what keeps the badge off every other line.
    carried: usize,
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
    /// Something out in the graph, which is the one kind of run this desk did
    /// not make and cannot unmake.
    Device,
}

impl RunKind {
    fn test(self) -> &'static str {
        match self {
            RunKind::Port => "port",
            RunKind::Bus => "bus",
            RunKind::Device => "device",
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

/// **The second press a run's band carries**, which is a different question on
/// a device than it is on a channel of this desk.
///
/// A band of two is a band of two either way, which is the point: the openers
/// stand in one column and a finger runs down it. What the press beside them
/// asks is what changes.
enum Second {
    /// The effects running on this channel, revealed on the axis they stand on.
    Effects(Opener),
    /// What this device publishes, and the rule naming it — `None` where the
    /// device publishes no name, which is a device no rule could be written
    /// against and a press drawn greyed saying so.
    Inspect(Option<Rc<str>>),
}

/// One channel's group on one axis, and the lines it is made of.
struct Run {
    kind: RunKind,
    name: String,
    style: Style,
    head: bool,
    filter: Option<RoutingFilter>,
    channels: Opener,
    second: Second,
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
        // **Except across the machine**, which is where a controller is wired
        // from: a MIDI device reaching the port a controller is heard on is the
        // one crossing a controller exists to have. Voiding it left the desk
        // unable to connect a controller at all.
        //
        // Still before the signal rule for everything else, which is what the
        // paragraph above is about: a control row against this desk's own lines
        // explains itself as control rather than as a signal mismatch.
        let machine = matches!(from.end, End::Graph(..)) || matches!(to.end, End::Graph(..));

        if !machine && (from.control || to.control) {
            return Self::Void("routing-void-control");
        }

        if from.signal != to.signal {
            return Self::Void("routing-void-signal");
        }

        // **The crossings with the machine, answered before the desk's own.**
        // A device is not a channel of this desk, so none of the rules below it
        // can say anything true about one — and there are exactly two pairings
        // it takes part in, both of them at the edge of the flow: what the
        // machine publishes reaches a livemix *input*, and a livemix *output*
        // reaches what the machine is listening on.
        //
        // Which is why a port's side has to be read rather than assumed. Both
        // directions stand on both axes now, and the pairings that are not these
        // two — a device against an output on the way in, against a bus, against
        // a detector — are the same "there is no route here" the rest of the
        // rectangle is, said with their own reason.
        match (from.end, to.end) {
            (End::Graph(..), End::Graph(..)) => {
                return Self::Void("routing-void-devices");
            }
            (End::Graph(row), End::Port(port)) => {
                return match to.side {
                    Some(Direction::Input) => Self::Route(Cell::Link {
                        row,
                        port,
                        channel: b.map(|channel| channel as u32),
                    }),
                    _ => Self::Void("routing-void-capture"),
                };
            }
            (End::Port(port), End::Graph(row)) => {
                return match from.side {
                    Some(Direction::Output) => Self::Route(Cell::Link {
                        row,
                        port,
                        channel: a.map(|channel| channel as u32),
                    }),
                    _ => Self::Void("routing-void-playback"),
                };
            }
            (End::Graph(..), _) | (_, End::Graph(..)) => {
                return Self::Void("routing-void-device");
            }
            _ => {}
        }

        // **And a port only routes on the side it is on.** An input port stands
        // on `To` to be fed by the machine and an output stands on `From` to
        // feed it; neither of those appearances is a source or a destination for
        // anything else on the desk, and every arm below would otherwise answer
        // for one — reading a send *out of an output port*, or a tap delivering
        // *into an input*.
        if matches!(from.end, End::Port(_)) && from.side != Some(Direction::Input) {
            return Self::Void("routing-void-side");
        }

        if matches!(to.end, End::Port(_)) && to.side != Some(Direction::Output) {
            return Self::Void("routing-void-side");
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

/// **What a kind of thing looks like to [`Crossing::of`], on one axis.**
///
/// A kind is not always one line: a controller's port stands on both sides of
/// the desk under the one switch, and a crossing either of its lines can make is
/// a crossing that switch can produce. Only the fields a crossing is decided by
/// are set here; everything else is the emptiest value that will stand, which is
/// what keeps these probes from growing into a second model of the matrix.
fn probes(kind: RoutingKind) -> Vec<Line> {
    let line = |end, side, control| Line {
        end,
        side,
        carried: 0,
        channel: None,
        width: 1,
        signal: Signal::Audio,
        control,
        label: String::new(),
        source: SampleSource::None,
        controller: None,
        slot: None,
    };

    // Distinct ids throughout. The self-crossings `Crossing::of` voids — a
    // detector keyed off the port it is placed in, a tap back into the port it
    // runs on — are about one port being the *same* port, and a probe that
    // reused an id would be answering for those instead of for the kinds.
    let own = PortId::new(1);

    match kind {
        RoutingKind::Devices => vec![line(
            End::Graph(Endpoints::Node(GlobalId::new(1))),
            None,
            false,
        )],
        RoutingKind::Buses => vec![line(End::Bus(BusId::new(1)), None, false)],
        // The direction is the switch's own identity now, so a port kind is one
        // shape and the axis does not enter into it.
        RoutingKind::Ports(direction) => vec![line(End::Port(own), Some(direction), false)],
        // A controller's port is a port in every respect except the one the
        // crossing reads first, and it carries its direction for the same reason
        // a port does.
        RoutingKind::Control(direction) => vec![line(End::Port(own), Some(direction), true)],
    }
}

/// Whether anything of one kind on the rows routes to anything of another on
/// the columns, **asked of [`Crossing::of`] rather than derived a second time**.
///
/// The effect lines are left out because they cannot change the answer: an
/// `End::Out` or an `End::Key` is drawn under a run that is already a port or a
/// bus, so every crossing one takes part in is one this pairing has counted
/// under that run's own kind.
fn reaches(from: RoutingKind, to: RoutingKind) -> bool {
    let rows = probes(from);
    let columns = probes(to);

    rows.iter().any(|row| {
        columns
            .iter()
            .any(|column| matches!(Crossing::of(row, column), Crossing::Route(..)))
    })
}

/// **Whether a `To` switch can produce a column that is not wholly void**, given
/// what the rows are narrowed to.
///
/// The signal narrowing is no part of this and does not need to be: the signal
/// rule compares the two ends against each other rather than against the bar,
/// and both axes carry both signals, so which kinds can meet is the same
/// question whichever signals are shown.
fn reachable(kinds: RoutingKinds, to: RoutingKind) -> bool {
    RoutingKind::ALL
        .into_iter()
        .any(|from| kinds.shows(RoutingAxis::From, from) && reaches(from, to))
}

/// **Whether any selection of rows could reach this kind at all**, which is a
/// different question from whether the present one does: a switch the rows can
/// bring back is disabled and says so, where a kind no selection could ever
/// reach has nothing to say and no press that would change it.
///
/// Read off [`reaches`] rather than named, so it is the model that decides which
/// kinds those are. A controller is the only one today — the control rule voids
/// a crossing before any pairing is read — and if that rule ever narrows, the
/// switch comes back on its own.
fn ever_reachable(to: RoutingKind) -> bool {
    RoutingKind::ALL.into_iter().any(|from| reaches(from, to))
}

/// **What the bar offers on one axis.** The columns are derived from the rows,
/// so a kind no selection of rows could reach is left off the column bar
/// outright; the rows are what the derivation reads and are never narrowed by
/// it.
fn offered(axis: RoutingAxis, kind: RoutingKind) -> bool {
    matches!(axis, RoutingAxis::From) || ever_reachable(kind)
}

/// **Whether this axis is drawing this kind**, which is the switch and the
/// offering together.
///
/// A kind the bar does not offer is not drawn either, or the stored answer for
/// it would go on deciding a column with no control left anywhere to change it —
/// the far-side appearance's own defect, one axis over. Forced where the axis is
/// read and never in what is stored: a flag rewritten on load is a choice the
/// user did not make.
fn showing(kinds: RoutingKinds, axis: RoutingAxis, kind: RoutingKind) -> bool {
    offered(axis, kind) && kinds.shows(axis, kind)
}

/// What one of the machine's ports carries. A graph port says only whether it
/// is MIDI, where a line of the matrix is drawn and voided by a [`Signal`].
fn signal_of(port: &GraphPort) -> Signal {
    if port.is_midi() {
        Signal::Midi
    } else {
        Signal::Audio
    }
}

/// What to call the thing one end stands for, for a question asked about it.
fn end_name(global: &Global, end: End) -> Option<String> {
    match end {
        End::Port(id) => global.ports().borrow().get(&id).map(|p| p.name.clone()),
        End::Bus(id) => global.buses().borrow().get(&id).map(|b| b.name.clone()),
        End::Graph(row) => published_name(global, row),
        End::Out(..) | End::Key(..) => None,
    }
}

/// The name the device behind one line of the graph publishes.
///
/// Read at the moment of the press rather than carried with it, for the reason
/// everything else about a crossing is: a line drawn before the device was
/// unplugged is not a reason to write a row about nothing.
fn published_name(global: &Global, row: Endpoints) -> Option<String> {
    let nodes = global.graph_nodes().borrow();

    let id = match row {
        Endpoints::Node(id) => id,
        Endpoints::Port(id) => global.graph_ports().borrow().get(&id)?.node,
    };

    Some(nodes.get(&id)?.name()?.to_owned())
}

/// **Which side of the desk a port line stands for**, written on the cell.
///
/// Not decoration and not only for tests: a port stands on both axes now, so
/// `data-axis` no longer answers what a port *is*. A line on the column axis is
/// an output being delivered to, or an input being fed by the machine, and
/// nothing else on the cell tells those apart — which is a thing anybody reading
/// the matrix has to be able to do, and a thing an assertion about one of them
/// silently stops doing once it can match the other.
fn side_name(side: Direction) -> &'static str {
    match side {
        Direction::Input => "input",
        Direction::Output => "output",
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

/// The band a run without a head leaves empty, in the run's own colour.
///
/// An expanded run has a head there and a collapsed one does not, so without
/// this the two start at different edges and the expanded one reads as sticking
/// out of the matrix.
/// The room a press leaves on a line that does not carry one.
fn ellipsis_void() -> Html {
    html! { <span class="matrix-open matrix-open-void" aria-hidden="true" /> }
}

fn head_filler(run: &Run, class: &'static str, icon: Html) -> Html {
    html! {
        <section
            class={classes!("matrix-cell", class, "matrix-shade", "matrix-kind-cell")}
            style={run.style.port_style()}
        >
            {icon}
        </section>
    }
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
    ToggleSignal(RoutingAxis, RoutingSignal),
    LineMenu(Option<(f64, f64, End)>),
    RemoveEnd(End),
    ArmRemove(bool),
    /// What one device publishes, opened in the inspector by a rule naming it —
    /// the press the patchbay's rows carried, on the runs that were its rows.
    Inspect(Rc<str>),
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
    /// The device the window is narrowed to, if it is narrowed to one.
    #[prop_or_default]
    pub(crate) filter_device: Option<GlobalId>,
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

impl Props {
    /// The port one axis is narrowed to, empty where it is not narrowed.
    fn filter(&self, axis: RoutingAxis) -> PortId {
        match axis {
            RoutingAxis::From => self.filter_from,
            RoutingAxis::To => self.filter_to,
        }
    }
}

pub(crate) struct Routing {
    global: Global,
    _global_handle: ContextHandle<Global>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    /// **What the machine publishes, which the matrix draws two axes of.** It
    /// had no reason to watch this while the matrix was livemix's own strips
    /// alone; with the patchbay folded in, a device plugged in or unplugged is a
    /// row appearing or going and nothing else here would have said so.
    _graph: Listener<()>,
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
    /// The remove press in a line's menu, and whether it has been armed. A line
    /// is unmade for good, so it is asked about first.
    remove_anchor: NodeRef,
    arm_remove: bool,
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
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));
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
            _graph,
            _plugins,
            _configs,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            line_at: None,
            remove_anchor: NodeRef::default(),
            arm_remove: false,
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
            filter_device,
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
            || *filter_device != old.filter_device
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
                self.arm_remove = false;
                true
            }
            Msg::Inspect(rule) => {
                self.open_windows.inspect_rule(rule);
                false
            }
            Msg::ArmRemove(armed) => {
                self.arm_remove = armed;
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
                    // None of these is a thing on the desk to remove: an
                    // effect's output and its detector are parts of a plugin
                    // and the plugin is unmade where it was made, and a device
                    // is not this desk's at all. The menu on those lines offers
                    // no removal, so this is unreachable rather than merely
                    // unlikely.
                    End::Out(..) | End::Key(..) | End::Graph(..) => {}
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
            Msg::ToggleSignal(axis, which) => {
                ctx.props()
                    .onkinds
                    .emit(ctx.props().kinds.toggled_signal(axis, which));

                false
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

                // **A crossing with the machine is not an assignment**, so it
                // is resolved before any of the maps below are asked: what it
                // holds is a rule over what a device publishes, and what a
                // press on it means is read off the graph at the moment of the
                // press; see `graph::action`.
                if let Cell::Link { row, port, channel } = cell {
                    let Some(direction) = ports.get(&port).map(|p| p.direction) else {
                        return false;
                    };

                    let channels = ports.get(&port).map_or(1, |p| p.kind.channels());

                    let graph_ports = self.global.graph_ports().borrow();
                    let graph_nodes = self.global.graph_nodes().borrow();
                    let graph_links = self.global.graph_links().borrow();
                    let foreign = self.global.foreign_links().borrow();

                    let acted = graph::action(
                        &graph_ports,
                        &graph_nodes,
                        &graph_links,
                        &foreign,
                        row,
                        direction,
                        port,
                        channel,
                        channels,
                    );

                    drop(graph_ports);
                    drop(graph_nodes);
                    drop(graph_links);
                    drop(foreign);
                    drop(buses);
                    drop(ports);

                    match acted {
                        Some(Action::Remove(ids)) => {
                            for id in ids {
                                self.global.remove_graph_link(id);
                            }
                        }
                        // The rule that made this connection names other ports
                        // too, so it is not undone by unticking one of them.
                        // The rules window is where that is done.
                        Some(Action::Show(link)) => {
                            self.open_windows
                                .show(WindowKind::Rules(RulesFilter::Link(link)));

                            return false;
                        }
                        Some(Action::Add(writes)) => {
                            for (rule, channel) in writes {
                                self.global.add_graph_link(port, channel, rule);
                            }
                        }
                        None => return false,
                    }

                    return true;
                }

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

        // What the machine publishes, and what is already wired to it. Borrowed
        // for the whole of the draw because both axes and every crossing
        // between them read it; see [`Graphs`].
        let graph_nodes = self.global.graph_nodes().borrow();
        let graph_ports = self.global.graph_ports().borrow();
        let graph_links = self.global.graph_links().borrow();
        let foreign = self.global.foreign_links().borrow();

        let graphs = Graphs {
            nodes: &graph_nodes,
            ports: &graph_ports,
            links: &graph_links,
            foreign: &foreign,
        };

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

        let sources = self.axis(ctx, &ports, &buses, &effects, &graphs, RoutingAxis::From);
        let destinations = self.axis(ctx, &ports, &buses, &effects, &graphs, RoutingAxis::To);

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
        // Always drawn, because it is where a column's kind mark stands whether
        // or not anything is opened out. It was conditional while it held only
        // the names of opened runs.
        let heads = Some(()).map(|()| {
            html! {
                <section class="matrix-row">
                    {run_cell()}
                    {name_cell()}
                    {acts_cell()}

                    {for destinations.iter().map(|run| if run.head {
                        self.column_head(ctx, run)
                    } else {
                        html! { <>{for run.lines.iter().enumerate().map(|(at, line)| head_filler(
                            run,
                            "matrix-col",
                            match at {
                                0 => self.line_icon(run, line),
                                _ => Html::default(),
                            },
                        ))}</> }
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

                // The turned word the columns are read under, filling the corner
                // rather than standing in a column of its own: the cell takes
                // the column the row presses stand in and spans this row and the
                // band under it, so the word stands against the columns it heads
                // for the whole of their depth and ends where the ticks begin.
                // See [`Routing::axis_word`].
                {self.axis_word(RoutingAxis::To)}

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

                // The last band before the rows begin, so the word the rows are
                // read under stands directly over the first of them; see
                // [`Routing::axis_word`].
                {self.axis_word(RoutingAxis::From)}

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
                        .map(|to| self.tick(ctx, line, to, &ports, &buses, &effects, &graphs))
                        .collect::<Vec<_>>();

                    html! {
                        <section class="matrix-row">
                            if run.head {
                                if index == 0 {
                                    {self.side_head(ctx, run)}
                                }
                            } else {
                                {head_filler(
                                    run,
                                    "matrix-run",
                                    match index {
                                        0 => self.line_icon(run, line),
                                        _ => Html::default(),
                                    },
                                )}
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
                        detail={self.empty_detail(ctx, sources.is_empty())}
                        test="routing-empty"
                    />
                }

                // Over the matrix and outside it: what the window is showing is
                // asked of both axes at once, and neither axis of the grid is
                // where that question belongs. See [`Routing::filter_bar`].
                {self.filter_bar(ctx)}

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
        graphs: &Graphs<'_>,
        axis: RoutingAxis,
    ) -> Vec<Run> {
        let props = ctx.props();
        let mut runs = Vec::new();

        // **Settled before the ports, because it decides whether they have a far
        // side.** A device is what a port meets on the axis it does not route
        // from, so a port stands there for the devices or not at all; see
        // `port_run`.
        // **Narrowed to one thing means one thing.** A port filter hid the other
        // ports and left the buses and the machine standing beside it, so a
        // window narrowed to `input1` still drew most of a matrix and read as
        // not having filtered at all.
        // A narrowing that names something gone is no narrowing; see `filter`.
        let only = ports.get(&props.filter(axis)).is_some()
            || props.filter_bus.is_some_and(|id| buses.get(&id).is_some())
            || props.filter_device.is_some();

        // A device narrowing is the one that leaves the devices standing: it is
        // what is being singled out rather than what is being hidden.
        let mut devices = match only && props.filter_device.is_none() {
            true => Vec::new(),
            false => self.device_runs(ctx, graphs, axis),
        };

        let met = !devices.is_empty();

        // Which side of the graph a port stands on: livemix's inputs are
        // sources and its outputs are destinations.
        let own = axis.desk();

        // **A narrowing that names something gone is no narrowing.** A port can
        // be removed while a window is still narrowed to it, and the axis then
        // drew nothing at all: every port failed the match, and the buses and
        // the machine went with them. An empty grid that no press explains is
        // worse than the narrowing being dropped.
        let filter = match props.filter(axis) {
            id if id.is_empty() || ports.get(&id).is_some() => props.filter(axis),
            _ => PortId::default(),
        };

        let port_run = |port: &Port, direction: Direction| {
            let host = ChainHost::Port { id: port.id };

            // Which switch on the bar answers for it: a port a controller is joined
            // to is not a channel of the desk, so it is narrowed to on its own.
            // Derived rather than stored — a port is a controller's because a
            // connection names it.
            let kind = match controllers::is_connected(&self.global, port.id) {
                true => RoutingKind::Control(direction),
                false => RoutingKind::Ports(direction),
            };

            // Its own line on its own side — but its *effects* either way, since
            // the press that revealed them is on the side the port does stand
            // on.
            //
            // **And a line on the far side as well, to meet the machine.** An
            // input is a destination for what a device publishes and an output
            // is a source for what a device is listening on, which is the half
            // of a port the patchbay drew in a window of its own.
            let own_side = direction == own;

            // **Both sides answer to a switch of their own**, which is what `In`
            // and `Out` standing on either axis are for: the far-side appearance
            // was governed by whether any device existed, so it could be neither
            // turned off nor turned on deliberately, and the only lever on it
            // was the devices toggle it was coupled to by accident.
            //
            // `met` is kept, but only as the guard it was actually good at: a
            // switch on with no device to meet would draw a line of pure voids,
            // since nothing else on this desk meets a port from that side.
            let shown = showing(props.kinds, axis, kind) && (own_side || met);

            let lines =
                (shown && props.filter_bus.is_none() && (filter.is_empty() || port.id == filter))
                    .then(|| {
                        self.channel_lines(
                            host,
                            &port.name,
                            port.kind.channels(),
                            port.signal,
                            controllers::is_connected(&self.global, port.id),
                            |channel| port.channel_side(channel),
                            SampleSource::Port(port.id),
                            Some(direction),
                            // **Counted only where the port meets the machine.** On the
                            // side it routes from, the same number would be a count of
                            // links made somewhere else on the grid, which is a true
                            // number in the wrong place.
                            |channel| match own_side {
                                true => 0,
                                false => span(channel, port.kind.channels())
                                    .map(|channel| {
                                        graph::carried(graphs.links, port.id, channel as u32)
                                    })
                                    .sum(),
                            },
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

        // **The machine leads the rows and closes the columns**, because that
        // is where it stands in the flow: what a device publishes is where a
        // signal enters this desk, and what a device is listening on is where it
        // leaves. Read across, the axes are one order — in from the machine,
        // through the desk, back out to it — and every crossing the model allows
        // runs forward along it.
        if matches!(axis, RoutingAxis::From) {
            runs.append(&mut devices);
        }

        for port in ports.values().filter(|p| p.direction == Direction::Input) {
            runs.extend(port_run(port, Direction::Input));
        }

        for bus in buses.values() {
            let host = ChainHost::Bus { id: bus.id };

            // A bus stands on both axes: the mix on the way in, what it delivers
            // on the way out. Left off entirely while the window is narrowed to
            // one effect, which is the one filter a bus has no end in.
            let lines = (showing(props.kinds, axis, RoutingKind::Buses)
                && props.filter_effect.is_none()
                && props.filter(axis).is_empty()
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
                    // A bus is inside the desk and stands on neither side of it.
                    None,
                    // And nothing out in the machine is written on one: a graph
                    // link names a port.
                    |_| 0,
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

        if matches!(axis, RoutingAxis::To) {
            runs.append(&mut devices);
        }

        // Device runs only; see `RoutingSignal`. Per line, since one device can
        // publish both audio and MIDI ports. A device left with no lines is
        // dropped just below.
        let signals = ctx.props().kinds;

        for run in runs.iter_mut().filter(|run| run.kind == RunKind::Device) {
            run.lines.retain(|line| signals.carries(axis, line.signal));
        }

        runs.retain(|run| !run.lines.is_empty());

        runs
    }

    /// **What the machine publishes into this axis**, a run per device, which is
    /// the patchbay's rows and columns arriving as runs of the one matrix.
    ///
    /// A device is one line until it is opened, exactly as a strip is: the run
    /// stands for the whole of it, and a tick against it wires every port it
    /// publishes by the natural fold. Opened, it is a line per port under a head
    /// naming the device once.
    fn device_runs(&self, ctx: &Context<Self>, graphs: &Graphs<'_>, axis: RoutingAxis) -> Vec<Run> {
        let narrowed = ctx.props().filter_device;

        // No switch of its own. What a device carries is the only question the
        // bar asks about one, and a device left with no lines is dropped with
        // the rest, so both signals off is already no devices.
        let wanted = axis.machine();

        let mut by_node: BTreeMap<GlobalId, Vec<&GraphPort>> = BTreeMap::new();

        for port in graphs.ports.values().filter(|p| p.direction == wanted) {
            if graphs.nodes.contains_key(&port.node) {
                by_node.entry(port.node).or_default().push(port);
            }
        }

        let mut runs = Vec::new();

        // The backend leads the order, so one backend's devices are a contiguous
        // run and the same machine comes up in the same place every time; see
        // `graph::backend_group`.
        let mut nodes = by_node.into_iter().collect::<Vec<_>>();

        nodes.sort_by_key(|(id, _)| {
            let node = &graphs.nodes[id];
            (backend_group(node), node.label(), id.get())
        });

        for (id, mut node_ports) in nodes {
            // Narrowed to one device shows that device, as narrowing to a port
            // shows that port.
            if narrowed.is_some_and(|only| only != id) {
                continue;
            }

            let node = &graphs.nodes[&id];

            node_ports.sort_by_key(|port| port.label());

            // **What this desk calls it and draws it in**, which is a thing
            // this desk holds rather than a thing the graph publishes: a device
            // arrives with a name it chose for itself and no colour at all. Both
            // fall back to what the published name seeds, so a device nobody has
            // said anything about still reads as itself; see `components::nodes`.
            let published = node.name().unwrap_or_default();
            let name = nodes::label(&self.global, published, &node.label());
            let style = nodes::style(&self.global, published);
            let opened = self.opened_node(&node_ports, node);

            // What a rule naming this device would say, which is the press
            // beside the opener; `None` where the device publishes no name and
            // there is nothing a rule could be written against.
            let rule: Option<Rc<str>> = node
                .name()
                .map(|name| Rule::equals("node.name", name).to_string().into());

            // A device carries no channels of its own: what livemix does with
            // one is decided on the *port's* side of the crossing, and a device
            // publishing two ports is two things rather than one thing twice.
            let line = |end: End, label: String, signal: Signal| Line {
                end,
                side: None,
                carried: 0,
                controller: None,
                channel: None,
                width: 1,
                signal,
                // A device's port carries what it carries; nothing out in the
                // graph is a control port of this desk's.
                control: false,
                label,
                source: SampleSource::None,
                slot: None,
            };

            let lines = if opened {
                node_ports
                    .iter()
                    .map(|port| {
                        line(
                            End::Graph(Endpoints::Port(port.id)),
                            port.label().to_string(),
                            signal_of(port),
                        )
                    })
                    .collect::<Vec<_>>()
            } else {
                // Collapsed, the run is the whole device, and what it carries is
                // what its ports carry -- which is one answer only because a
                // device mixing MIDI and audio on one node is drawn opened; see
                // `Routing::opened_node`.
                vec![line(
                    End::Graph(Endpoints::Node(id)),
                    name.clone(),
                    node_ports.first().map_or(Signal::Audio, |p| signal_of(p)),
                )]
            };

            runs.push(Run {
                kind: RunKind::Device,
                name,
                style,
                // **A head names what its lines cannot name for themselves.**
                // Opened, the lines are port names and the head is the only
                // thing saying whose ports they are — which includes a device
                // publishing exactly one port, since that arrives opened too and
                // would otherwise be a bare port name belonging to nobody.
                // Collapsed, the one line already says the device.
                head: opened,
                // **Narrowed to like anything else with a name.** It used to
                // be that a device could not be, so pressing one did nothing
                // while pressing a port beside it worked, which read as the
                // press being broken rather than as the kind being exempt.
                filter: Some(RoutingFilter {
                    device: Some(id),
                    ..RoutingFilter::default()
                }),
                channels: Opener {
                    what: Opened::Node { id },
                    open: opened,
                    // A device publishing one port is already the whole of what
                    // a line stands for. Drawn and greyed rather than left out,
                    // or the press beside it moves into the missing one's place.
                    empty: node_ports.len() < 2,
                },
                second: Second::Inspect(rule),
                lines,
            });
        }

        runs
    }

    /// **Which way a device comes, before anybody has said otherwise.** A run of
    /// audio ports on one node is one device said many times, so it arrives
    /// closed; MIDI is the other way round, a bridge publishing one node with
    /// every keyboard hung off it, so it arrives open. The same reading the
    /// patchbay was built on, and the set says only which devices are *not* as
    /// they come — read as the whole answer, the press would be inert on every
    /// MIDI bridge.
    fn opened_node(&self, node_ports: &[&GraphPort], node: &GraphNode) -> bool {
        if node_ports.len() < 2 {
            return true;
        }

        let default = node_ports.iter().any(|port| port.is_midi());
        let held = self.opened(Opened::Node { id: node.id });

        default != held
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
        named: impl Fn(usize) -> String,
        source: SampleSource,
        side: Option<Direction>,
        carried: impl Fn(Option<usize>) -> usize,
    ) -> Vec<Line> {
        let end = match host {
            ChainHost::Port { id } => End::Port(id),
            ChainHost::Bus { id } => End::Bus(id),
        };

        if !self.opened(Opened::Channels { host }) || width < 2 {
            return vec![Line {
                end,
                side,
                carried: carried(None),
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
                side,
                carried: carried(Some(channel)),
                controller: None,
                channel: Some(channel),
                width,
                signal,
                control,
                label: named(channel),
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
            second: Second::Effects(Opener {
                what: Opened::Effects { host },
                open: showing,
                empty: hosted.is_empty(),
            }),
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
                        side: None,
                        carried: 0,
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
                            side: None,
                            carried: 0,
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
    #[allow(clippy::too_many_arguments)]
    fn tick(
        &self,
        ctx: &Context<Self>,
        from: &Line,
        to: &Line,
        ports: &ById<PortId, Port>,
        buses: &ById<BusId, Bus>,
        effects: &[Effect],
        graphs: &Graphs<'_>,
    ) -> Html {
        match Crossing::of(from, to) {
            // **A link carries three states where a route carries one.** It can
            // be held by a rule wider than this crossing, which is a tick that
            // cannot be taken back by pressing it, and it can be a connection
            // somebody else made that this desk has not adopted. Both are the
            // patchbay's own vocabulary and both come over with it: a tick
            // drawn plainly here would be a matrix quietly claiming to have
            // made things it did not.
            Crossing::Route(cell @ Cell::Link { row, port, channel }) => {
                let held = self.linked(graphs, ports, row, port, channel);

                let checked = matches!(held, Linked::Exact(_) | Linked::ByRule(_));
                let by_rule = matches!(held, Linked::ByRule(_));
                let unadopted = matches!(held, Linked::Foreign);

                html! {
                    <section class="matrix-cell route" data-test={cell.test()}>
                        <Toggle
                            {checked}
                            {by_rule}
                            {unadopted}
                            onclick={self.press(ctx, cell)} />
                    </section>
                }
            }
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

    /// What one crossing with the machine currently holds, read over everything
    /// the cell covers: a collapsed device is every port it publishes, and a
    /// collapsed strip is every channel of it.
    fn linked(
        &self,
        graphs: &Graphs<'_>,
        ports: &ById<PortId, Port>,
        row: Endpoints,
        port: PortId,
        channel: Option<u32>,
    ) -> Linked {
        let Some(livemix) = ports.get(&port) else {
            return Linked::Open;
        };

        let endpoints = graph::endpoints(graphs.ports, graphs.nodes, row, livemix.direction);

        graph::cell_over(
            graphs.links,
            graphs.foreign,
            &endpoints,
            port,
            channel,
            livemix.kind.channels(),
        )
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
            // Answered before this, in `Routing::tick`: what a link holds is a
            // rule rather than a rectangle of assignments, and it carries two
            // states this cannot say — held by a wider rule, and made by
            // somebody else and not yet adopted.
            Cell::Link { .. } => return false,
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
                class="matrix-cell matrix-col matrix-group-head matrix-shade matrix-kind-cell"
                style={format!("grid-column: span {}; {}", run.lines.len(), run.style.port_style())}
                data-test="routing-head"
                data-axis="to"
                data-kind={run.kind.test()}
            >
                {self.head_icon(run)}
                <Channel
                    vertical=true
                    onclick={self.narrow(ctx, run)}
                    style={run.style}
                    title={run.name.clone()}
                >
                    <span class="name">{run.name.clone()}</span>
                </Channel>

                // See `Routing::side_head`: the head is the entity, so the menu
                // stands against the whole of it rather than against one channel.
                if let Some(line) = run.lines.first() {
                    {self.ellipsis(ctx, run, line, 0)}
                }
            </section>
        }
    }

    /// The same head standing beside a run of rows, which is the other way a run
    /// of channels falls. Unturned, because a row head is read across into the
    /// row it names, and unmetered for the reason [`Self::column_head`] is.
    fn side_head(&self, ctx: &Context<Self>, run: &Run) -> Html {
        html! {
            <section
                class="matrix-cell matrix-run matrix-group-side matrix-shade matrix-kind-cell"
                style={format!("grid-row: span {}; {}", run.lines.len(), run.style.port_style())}
                data-test="routing-head"
                data-axis="from"
                data-kind={run.kind.test()}
            >
                {self.head_icon(run)}
                <Channel
                    // **A device's name is the one head here that runs to
                    // several lines**, and `graph-node` is what caps it to the
                    // column, sets it against the right and wraps the rest
                    // rather than cutting it. The class came off with the
                    // patchbay and the stylesheet kept the rule, so the
                    // treatment was dead while still being described.
                    //
                    // On the channel rather than inside it, because the cell is
                    // what `align-self` there places the box against.
                    class={classes!(matches!(run.kind, RunKind::Device).then_some("graph-node"))}
                    onclick={self.narrow(ctx, run)}
                    style={run.style}
                    title={run.name.clone()}
                >
                    <span>{run.name.clone()}</span>
                </Channel>

                // **The run's menu belongs to the run's head.** Drawn on the
                // first line instead, it stood against the top channel of an
                // opened port rather than against the thing it acts on.
                if let Some(line) = run.lines.first() {
                    {self.ellipsis(ctx, run, line, 0)}
                }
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
                    "matrix-shade-row",
                    (index > 0).then_some("matrix-shade-column"),
                )}
                style={run.style.port_style()}
                data-test="routing-line"
                data-axis="to"
                data-kind={self.line_kind(run, line)}
                data-side={line.side.map(side_name)}
                data-node={self.node_name(run)}
            >
                if let Some(slot) = line.slot {
                    {self.slot(ctx, slot, &line.label, true)}
                    // **Drawn on an effect's line too, and inert there.** Every
                    // cell of a kind carries it or the columns stop lining up;
                    // see `Routing::ellipsis`.
                    {self.ellipsis(ctx, run, line, index)}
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
                        title={line.label.clone()}
                    >
                        <span class="name">{line.label.clone()}</span>
                        {self.carried(line)}
                    </Channel>

                    // The run's own menu is on its head where it has one, but
                    // the room stays: an effect's line beside this one carries a
                    // press, and a cell without one is a different shape.
                    if run.head {
                        {ellipsis_void()}
                    } else {
                        {self.ellipsis(ctx, run, line, index)}
                    }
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
                    "matrix-shade-column",
                    (index > 0).then_some("matrix-shade-row"),
                )}
                style={run.style.port_style()}
                data-test="routing-line"
                data-axis="from"
                data-kind={self.line_kind(run, line)}
                data-side={line.side.map(side_name)}
                data-node={self.node_name(run)}
            >
                if let Some(slot) = line.slot {
                    {self.slot(ctx, slot, &line.label, false)}
                    {self.ellipsis(ctx, run, line, index)}
                } else {
                    <Channel
                        onclick={(!run.head).then(|| self.narrow(ctx, run)).flatten()}
                        style={run.style}
                        source={line.source}
                        controller={line.controller}
                        channel={line.channel}
                        midi={line.signal.is_midi()}
                        title={line.label.clone()}
                    >
                        {line.label.clone()}
                        {self.carried(line)}
                    </Channel>

                    // The run's own menu is on its head where it has one, but
                    // the room stays: an effect's line beside this one carries a
                    // press, and a cell without one is a different shape.
                    if run.head {
                        {ellipsis_void()}
                    } else {
                        {self.ellipsis(ctx, run, line, index)}
                    }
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

    /// **The device a line belongs to, named for a machine rather than an eye.**
    /// `None` on this desk's own runs, where a name would say what the line
    /// already says by its kind.
    ///
    /// The patchbay carried this and the matrix that replaced it did not, which
    /// left `a_peers_ports_are_drawn_on_both_sides` reading an absent attribute
    /// on both axes and comparing two empty strings — a claim that passed by
    /// meaning nothing, caught only by the guard beneath it.
    fn node_name(&self, run: &Run) -> Option<String> {
        matches!(run.kind, RunKind::Device).then(|| run.name.clone())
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
                // Which side of the desk the run is, where it is one of this
                // desk's ports: a port stands on both axes, so the axis alone
                // no longer says what the run is. See `side_name`.
                data-side={run.lines.first().and_then(|line| line.side).map(side_name)}
                // The kind as well, since the presses are found by the run they
                // belong to and a bus stands on both axes: one thing is one
                // press wherever it stands, and the axis alone cannot tell two
                // of them apart.
                data-kind={run.kind.test()}
            >
                <div class="matrix-actions">
                    {self.opener(ctx, run.channels)}
                    {self.second(ctx, &run.second)}
                </div>
            </section>
        }
    }

    /// **What a channel already carries, said on the channel itself.**
    ///
    /// Nothing else on the matrix says it: a strip that picked up five links
    /// because five patching attempts each left one behind looks exactly like
    /// one that was meant to have them. Only past one, since one link on a
    /// channel is the ordinary case and a badge on every line would say nothing.
    ///
    /// Summed over the channels the line covers, because that is what it is
    /// drawn for: a collapsed stereo port carrying one link on each side has
    /// picked up two things, and this is the only place that is said.
    fn carried(&self, line: &Line) -> Html {
        if line.carried < 2 {
            return Html::default();
        }

        html! {
            <span
                class="matrix-carried"
                data-test="routing-carried"
                title={self.l10n.msg("graph-carried", &args([("count", line.carried)]))}
            >
                {line.carried.to_string()}
            </span>
        }
    }

    /// The glyph for what a line stands for, which is the switch's own: a reader
    /// who has learned the bar has learned the grid.
    fn kind_icon(&self, run: &Run, line: &Line) -> &'static str {
        // **A device wears what it carries, not what it is.** There is no
        // devices switch any more: the pair that decides them is `Aud` and
        // `MIDI`, so those are the glyphs a device is read by, and the bar goes
        // on teaching the grid.
        if matches!(run.kind, RunKind::Device) {
            return RoutingSignal::of(line.signal).icon();
        }

        let kind = match (run.kind, line.side) {
            (RunKind::Device, _) => RoutingKind::Devices,
            (RunKind::Bus, _) => RoutingKind::Buses,
            (RunKind::Port, Some(direction)) if line.control => RoutingKind::Control(direction),
            (RunKind::Port, Some(direction)) => RoutingKind::Ports(direction),
            // An effect's line stands under a run that is already a port or a
            // bus, and is not a kind of its own.
            (RunKind::Port, None) => RoutingKind::Ports(Direction::Input),
        };

        kind.icon()
    }

    /// The glyph a run's head carries, which is what the whole run is.
    fn head_icon(&self, run: &Run) -> Html {
        // On a device too, now the glyph is the cell's rather than the
        // channel's: it was left off because a mark in front of the name joined
        // `.graph-node`'s flex and pulled the wrapping name off its edge, and
        // outside the channel it does not.
        let icon = match run.kind {
            RunKind::Device => match run.lines.first() {
                Some(line) => RoutingSignal::of(line.signal).icon(),
                None => RoutingSignal::Audio.icon(),
            },
            RunKind::Bus => RoutingKind::Buses.icon(),
            // A port's head names the port, and its lines are its channels, so
            // the direction is the run's rather than any one line's.
            RunKind::Port => match run.lines.first().and_then(|line| line.side) {
                Some(direction) if run.lines.first().is_some_and(|line| line.control) => {
                    RoutingKind::Control(direction).icon()
                }
                Some(direction) => RoutingKind::Ports(direction).icon(),
                None => RoutingKind::Ports(Direction::Input).icon(),
            },
        };

        html! { <span class={classes!("icon", icon, "matrix-kind")} aria-hidden="true" /> }
    }

    /// The glyph a line carries where its run has no head to carry one.
    fn line_icon(&self, run: &Run, line: &Line) -> Html {
        let icon = self.kind_icon(run, line);
        html! { <span class={classes!("icon", icon, "matrix-kind")} aria-hidden="true" /> }
    }

    /// The ellipsis one line of an axis carries.
    ///
    /// One per distinct end rather than one per line. A stereo port's channels
    /// are all the same port, so a menu on each is the same menu drawn twice; a
    /// device's ports are different ends and keep their own. The lines that do
    /// not carry it keep its room, or the cells of a run stop lining up.
    fn ellipsis(&self, ctx: &Context<Self>, run: &Run, line: &Line, index: usize) -> Html {
        let end = line.end;

        if index > 0 && run.lines[index - 1].end == end {
            return ellipsis_void();
        }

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
                title={line.label.clone()}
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
            End::Bus(..) | End::Out(..) | End::Key(..) | End::Graph(..) => None,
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

        let name = end_name(&self.global, end).unwrap_or_default();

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
            // **A device has settings after all, and they are this desk's
            // opinion of it.** Not what the device *is* -- that is the graph's
            // and is read through the inspector -- but what to call it here and
            // what colour to draw it, which are the two things a desk gets to
            // say about a thing it did not make. The row is minted by opening
            // this, which is why the press has to write before it navigates.
            (End::Graph(row), _) => {
                let global = self.global.clone();
                let open_windows = self.open_windows.clone();

                link.batch_callback(move |_: MouseEvent| {
                    let Some(node) = published_name(&global, row) else {
                        return vec![Msg::LineMenu(None)];
                    };

                    let target = ConfigTarget::Node(nodes::ensure(&global, &node));
                    open_windows.edit(target);
                    vec![Msg::LineMenu(None)]
                })
            }
        };

        html! {
            <ContextMenu
                icon="ellipsis-horizontal"
                prompt={name.clone()}
                at={(x, y)}
                on_close={link.callback(|()| Msg::LineMenu(None))}
            >
                <menu-group>
                    // **Everything a strip is, reached from where it is
                    // patched.** The MIDI settings among them, which is what
                    // the user asked this menu for -- and the same dialog the
                    // strip's own cog opens, rather than a second copy of those
                    // fields that could drift from the first.
                    <button
                        type="button"
                        class="menu-item"
                        data-test="routing-line-config"
                        onclick={settings}
                    >
                        <span class="icon cog-6-tooth" aria-hidden="true" />
                        <span>{self.l10n.text("routing-line-config")}</span>
                    </button>

                    if removable {
                        <button
                            type="button"
                            class="menu-item"
                            data-test="routing-line-remove"
                            ref={self.remove_anchor.clone()}
                            onclick={link.callback(|_: MouseEvent| Msg::ArmRemove(true))}
                        >
                            <span class="icon trash" aria-hidden="true" />
                            <span>{self.l10n.text("routing-line-remove")}</span>
                        </button>
                    }
                </menu-group>

                // **Asked before it happens.** A line is unmade for good and
                // the press is one of two in a menu, so it is armed rather than
                // done. What it costs is said for the kind it is: a bus stands
                // on both axes, so unmaking one takes two lines with it.
                if self.arm_remove {
                    <Confirm
                        prompt={self.l10n.msg(
                            "routing-line-remove-prompt",
                            &args([("name", name.as_str())]),
                        )}
                        cost={self.l10n.text(match end {
                            End::Bus(_) => "routing-line-remove-bus-cost",
                            _ => "routing-line-remove-cost",
                        })}
                        action={self.l10n.text("routing-line-remove")}
                        anchor={self.remove_anchor.clone()}
                        onconfirm={link.callback(move |()| Msg::RemoveEnd(end))}
                        oncancel={link.callback(|()| Msg::ArmRemove(false))}
                        test="routing-line-remove-confirm"
                    />
                }
            </ContextMenu>
        }
    }

    /// The second of the two, whichever question this run's kind asks.
    fn second(&self, ctx: &Context<Self>, second: &Second) -> Html {
        match second {
            Second::Effects(opener) => self.opener(ctx, *opener),
            // Drawn whether or not there is a rule to write, as the opener
            // beside it is: a band that leaves a control out moves its other
            // press into the missing one's place. `aria-disabled` and no
            // handler rather than `disabled`, which is dropped from hit-testing
            // and would put the explaining `title` out of reach.
            Second::Inspect(rule) => {
                let rule = rule.clone();

                html! {
                    <button
                        type="button"
                        class="matrix-open"
                        data-test="routing-inspect"
                        aria-disabled={rule.is_none().then_some("true")}
                        title={self.l10n.text(match rule {
                            Some(_) => "graph-inspect",
                            None => "graph-inspect-none",
                        })}
                        onclick={rule.map(|rule| {
                            ctx.link().callback(move |_: MouseEvent| {
                                Msg::Inspect(rule.clone())
                            })
                        })}
                    >
                        <span class={classes!("icon", WindowKind::Inspector.icon())} />
                    </button>
                }
            }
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
                <menu-group>
                    <button
                        type="button"
                        class="menu-item"
                        data-test="routing-only-effect"
                        onclick={link.batch_callback(move |_: MouseEvent| vec![
                            Msg::ShowRoutes(RoutingFilter::effect(host, plugin)),
                            Msg::ToggleMenu(None),
                        ])}
                    >
                        <span class="icon arrow-right-circle" aria-hidden="true" />
                        <span>{self.l10n.text("routing-only-effect")}</span>
                    </button>
                </menu-group>
            </ContextMenu>
        }
    }

    /// Which kinds of thing one axis of this window is drawing the routes of.
    ///
    /// **One group of the `Filters` section over the matrix**, named by the
    /// axis it narrows. Each axis keeps its own switches, so the two groups are
    /// one question asked twice rather than one run of six.
    ///
    /// **And it is a run of glyphs.** Every toggle wore an eye and a word, so
    /// three of them were as wide as the names underneath and set the width of
    /// the block that names the rows; the eye said what the fill already says.
    /// One icon apiece and about three letters is a group read across in a
    /// line.
    ///
    /// **Nothing in it is turned.** The `To` run stood on its side because it
    /// stood against the columns it decided; above the matrix both groups run
    /// across, and the only thing still written the way its axis is read is the
    /// `To` word left behind on the grid. See [`Routing::axis_word`].
    fn filters(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Html {
        let props = ctx.props();
        let kinds = props.kinds;
        let link = ctx.link();

        let kind = |which: RoutingKind| {
            let shown = kinds.shows(axis, which);

            // **A switch the rows could bring back says so as a switch**, rather
            // than by going: a control that disappears when the axis beside it
            // moves is a bar that changes shape under the hand. Disabled with
            // the reason on the `title` is how the matrix already explains a
            // void, said about the control instead of about the cell.
            //
            // A kind no selection could *ever* reach is a different case and is
            // not here at all; see `offered`. That absence is constant, so it is
            // not the bar changing shape under the hand.
            //
            // Only the columns are narrowed this way. The rows are what the
            // columns are derived *from*, so there is nothing above them to
            // decide what they may show.
            let empty = matches!(axis, RoutingAxis::To) && !reachable(kinds, which);

            // Said in how it looks, never by refusing the press. A switch that
            // is on and unpressable cannot be turned off, which is the state
            // `Msg::ToggleKind` already refuses to create for the last kind on a
            // side, and for the same reason.
            let title = match empty {
                true => self.l10n.text("routing-unreachable"),
                false => self.l10n.text(which.key(axis)),
            };

            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleKind(axis, which));

            html! {
                <button
                    type="button"
                    class={classes!(
                        "matrix-filter",
                        shown.then_some("active"),
                        empty.then_some("unreachable"),
                    )}
                    data-test={which.test(axis)}
                    data-unreachable={empty.to_string()}
                    aria-pressed={shown.to_string()}
                    {title}
                    {onclick}
                >
                    <span class={classes!("icon", which.icon())} aria-hidden="true" />
                    <span class="matrix-filter-name">
                        {self.l10n.text(which.short_key(axis))}
                    </span>
                </button>
            }
        };

        // **What a line carries, beside what kind of thing it is.** Two runs and
        // not one: *which kinds am I looking at* and *what do they carry* are
        // different questions, and folding them together would make a desk with
        // a sequencer bridge on it unreadable — that is a line per endpoint per
        // device, and the audio half of it stands in the way of the MIDI half.
        //
        // The patchbay asked this of its external side alone. Here it narrows
        // the whole axis, which is more than it did and is right: what is on the
        // other end of a MIDI crossing is a MIDI channel of this desk, so an
        // axis narrowed to one signal against an axis showing both is a
        // rectangle the signal rule has already voided most of.
        let signal = |which: RoutingSignal| {
            let carried = match which {
                RoutingSignal::Audio => Signal::Audio,
                RoutingSignal::Midi => Signal::Midi,
            };

            let shown = kinds.carries(axis, carried);
            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleSignal(axis, which));

            html! {
                <button
                    type="button"
                    class={classes!("matrix-filter", shown.then_some("active"))}
                    data-test={which.test(axis)}
                    aria-pressed={shown.to_string()}
                    title={self.l10n.text(which.key())}
                    {onclick}
                >
                    <span class={classes!("icon", which.icon())} aria-hidden="true" />
                    <span class="matrix-filter-name">{self.l10n.text(which.short_key())}</span>
                </button>
            }
        };

        // Always drawn, not tied to the devices switch. They were hidden with
        // it for a while, which read as the pair going missing rather than as
        // them belonging to it.
        let signals = || html! { <>{for RoutingSignal::ALL.into_iter().map(&signal)}</> };

        // **The way back out of a narrowing, at the head of the axis it
        // emptied.** A routing window is narrowed by a press on a name *in the
        // grid* — a run's own name, or a line menu's "only this" — and the one
        // control that undid it stood in the titlebar among the window's own
        // buttons. It belongs with the filters, which are the other controls
        // answering what this matrix is showing; the patchbay settled the same
        // question in `3931ba4d`.
        //
        // A narrowing to a bus or to an effect is about neither axis, since both
        // stand on both, so it is offered with the rows: a row head is what the
        // matrix is read across from.
        let narrowed = !props.filter(axis).is_empty()
            || (matches!(axis, RoutingAxis::From)
                && (props.filter_bus.is_some()
                    || props.filter_effect.is_some()
                    || props.filter_device.is_some()));

        // **What it is narrowed to, named.** A window showing one row of a
        // matrix that usually has ten is the same window, and nothing on the bar
        // said which row it was. The chip is drawn in the thing's own colour,
        // which is how it is drawn everywhere else on the desk.
        let narrowed_to = narrowed
            .then(|| self.narrowed_name(ctx, axis))
            .flatten()
            .map(|(name, style)| {
                html! {
                    <span
                        class="matrix-filter-chip"
                        style={style.port_style()}
                        data-test="routing-filter-chip"
                        data-axis={axis.test()}
                        title={name.clone()}
                    >
                        {name}
                    </span>
                }
            });

        // A glyph and no word, where the toggles beside it wear both: those are
        // states and say which they hold, this is an act and happens once.
        let clear = narrowed.then(|| {
            html! {
                <button
                    type="button"
                    class="matrix-filter matrix-filter-act"
                    data-test="routing-clear-filter"
                    title={self.l10n.text("window-clear-filter")}
                    onclick={link.callback(|_: MouseEvent| {
                        Msg::ShowRoutes(RoutingFilter::default())
                    })}
                >
                    <span class="icon backspace" aria-hidden="true" />
                </button>
            }
        });

        // **Named by the axis it narrows, in the word the grid heads that axis
        // with.** The same word twice is wanted here: on the grid it says which
        // run is which, and here it says which run this group decides. A group
        // of switches with no name is one the reader has to press to find the
        // meaning of.
        let name = match axis {
            RoutingAxis::From => "matrix-from",
            RoutingAxis::To => "matrix-to",
        };

        html! {
            <div
                class="matrix-filter-group"
                data-test="routing-filters"
                data-axis={axis.test()}
            >
                <span class="matrix-filter-group-name">{self.l10n.text(name)}</span>

                // The machine first, as it is first in the grid under this: what
                // a device publishes is where a signal enters the desk. Set
                // apart because it is the only run here about things the desk
                // does not own, and the signal pair goes with it because what it
                // narrows is what a device carries.
                <div class="matrix-filter-set matrix-filter-set-external">
                    // A label and not a switch. Selecting a signal without
                    // selecting devices made no sense, and turning devices off
                    // said the same thing as turning both signals off, so what
                    // is left is the word for what these two narrow.
                    <span class="matrix-filter-set-name">
                        {self.l10n.text("routing-show-devices-short")}
                    </span>
                    {signals()}
                </div>

                // Then the desk's own, in the order a route runs through them.
                <div class="matrix-filter-set matrix-filter-set-internal">
                    {for RoutingKind::ALL
                        .into_iter()
                        .filter(|&which| {
                            !matches!(which, RoutingKind::Devices) && offered(axis, which)
                        })
                        .map(&kind)}
                </div>

                {narrowed_to}
                {clear}
            </div>
        }
    }

    /// **What this window is showing, on both axes, in one place over the
    /// matrix.**
    ///
    /// The two runs were fitted into the corner of the grid, that being the one
    /// block belonging to neither axis and so the only room there was for them.
    /// Fitting them there is what each of them paid for: the column run stood on
    /// its side, the row run was capped at the width of the block of names, and
    /// neither could carry so much as the word for what it was. A section of its
    /// own is answerable to nothing but what is in it, and both groups run the
    /// same way in it.
    ///
    /// **The words the axes are read by did not come with them.** They stay at
    /// the head of the grid, which is the only place they say anything; see
    /// [`Routing::axis_word`].
    fn filter_bar(&self, ctx: &Context<Self>) -> Html {
        html! {
            <section class="matrix-filter-bar" data-test="routing-filter-bar">
                {self.filters(ctx, RoutingAxis::From)}
                {self.filters(ctx, RoutingAxis::To)}
            </section>
        }
    }

    /// What this axis is narrowed to, and the colour to draw it in.
    ///
    /// A bus and an effect are about neither axis, since both stand on both, so
    /// they are named with the rows: a row head is what a matrix is read across
    /// from.
    fn narrowed_name(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Option<(String, Style)> {
        let props = ctx.props();

        let port = props.filter(axis);

        if !port.is_empty() {
            let ports = self.global.ports().borrow();
            let port = ports.get(&port)?;
            return Some((port.name.clone(), port.style));
        }

        if matches!(axis, RoutingAxis::To) {
            return None;
        }

        if let Some(bus) = props.filter_bus {
            let buses = self.global.buses().borrow();
            let bus = buses.get(&bus)?;
            return Some((bus.name.clone(), bus.style));
        }

        // A device is named as the matrix names it, which is this desk's word
        // for it rather than the one the machine publishes.
        if let Some(id) = props.filter_device {
            let nodes_ref = self.global.graph_nodes().borrow();
            let node = nodes_ref.get(&id)?;
            let published = node.name().unwrap_or_default();
            return Some((
                nodes::label(&self.global, published, &node.label()),
                Style::EMPTY,
            ));
        }

        // An effect is named by the channel it runs on, which is what it is
        // known by everywhere else: a compressor on `input1` is `input1`'s.
        let (host, plugin) = props.filter_effect?;
        let effect = self.effect_of(host, plugin)?;
        Some((effect.host_name.clone(), Style::EMPTY))
    }

    /// **Why this matrix is empty, in the words of the bar that emptied it.**
    ///
    /// The note used to say only that a side had nothing on it, which is the
    /// one thing already visible. What a reader needs is which side and what is
    /// hiding it, since the answer is always a switch that is off or a narrowing
    /// still in force, and neither announces itself once the grid is bare.
    fn empty_detail(&self, ctx: &Context<Self>, rows: bool) -> String {
        let props = ctx.props();

        let axis = match rows {
            true => RoutingAxis::From,
            false => RoutingAxis::To,
        };

        let side = self.l10n.text(match axis {
            RoutingAxis::From => "matrix-from",
            RoutingAxis::To => "matrix-to",
        });

        let off = RoutingKind::ALL
            .into_iter()
            .filter(|&kind| offered(axis, kind) && !showing(props.kinds, axis, kind))
            .map(|kind| self.l10n.text(kind.short_key(axis)).to_string())
            .collect::<Vec<_>>();

        let narrowed = !props.filter(axis).is_empty()
            || props.filter_bus.is_some()
            || props.filter_device.is_some()
            || props.filter_effect.is_some();

        if narrowed {
            return self
                .l10n
                .msg("routing-empty-narrowed", &args([("axis", side.as_ref())]))
                .to_string();
        }

        if off.is_empty() {
            return self.l10n.text("routing-empty-hint").to_string();
        }

        self.l10n
            .msg(
                "routing-empty-off",
                &args([("axis", side.as_ref()), ("kinds", off.join(", ").as_str())]),
            )
            .to_string()
    }

    /// The word one axis of the grid is read by, at the head of that axis.
    ///
    /// **It stayed behind when the switches left.** A matrix is read by finding
    /// the cell two names meet at, and which of the two runs is the sources and
    /// which the destinations is said by these two words and by nothing else on
    /// the grid. Carried up into the section above they would name a group of
    /// switches instead of the axis they are the only label for.
    ///
    /// Each takes the cell its axis's run of filters used to hold: `From` the
    /// band of names directly over the first source row, `To` the column beside
    /// them for the depth of both header rows, so it ends where the ticks begin.
    fn axis_word(&self, axis: RoutingAxis) -> Html {
        let (key, class, style, turned) = match axis {
            RoutingAxis::From => (
                "matrix-from",
                "matrix-axis-side",
                "grid-column: 1 / 3;",
                None,
            ),
            RoutingAxis::To => (
                "matrix-to",
                "matrix-axis-col",
                "grid-row: span 2;",
                Some("turned"),
            ),
        };

        html! {
            // Found by a test, because *where this word is* is half of what the
            // section above was asked for and the only half no press can catch:
            // every switch would go on answering with the whole run back in the
            // corner of the grid, the words carried along with it.
            <section
                class={classes!("matrix-cell", "matrix-axis-cell", class)}
                {style}
                data-test="routing-axis"
                data-axis={axis.test()}
            >
                <span class={classes!("matrix-axis", turned)}>{self.l10n.text(key)}</span>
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

        let direction = axis.desk();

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
                <menu-group>
                    <button
                        type="button"
                        class="menu-item"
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
                        class="menu-item"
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
                        class="menu-item"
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
                        class="menu-item"
                        data-test="routing-add-midi-bus"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::AddBus(api::Signal::Midi)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{self.l10n.text("routing-add-midi-bus")}</span>
                    </button>
                </menu-group>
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

#[cfg(test)]
mod tests {
    use api::{BusId, Direction, GlobalId, PortId, Signal};

    use super::{
        Cell, Crossing, End, Line, SampleSource, ever_reachable, offered, reachable, reaches,
        showing,
    };
    use crate::components::graph::Endpoints;
    use crate::ui::{RoutingAxis, RoutingKind, RoutingKinds};

    /// A bar with these kinds shown on the rows and the rest turned off. Every
    /// switch starts on, so the narrowing is written as what was pressed away.
    fn rows(shown: &[RoutingKind]) -> RoutingKinds {
        RoutingKind::ALL
            .into_iter()
            .filter(|kind| !shown.contains(kind))
            .fold(RoutingKinds::default(), |kinds, kind| {
                kinds.toggled(RoutingAxis::From, kind)
            })
    }

    /// The kinds a `To` switch could be, in the order the bar names them.
    fn columns(kinds: RoutingKinds) -> Vec<RoutingKind> {
        RoutingKind::ALL
            .into_iter()
            .filter(|&to| reachable(kinds, to))
            .collect()
    }

    /// One line of an axis, with only the fields a crossing is decided by.
    fn line(end: End, side: Option<Direction>) -> Line {
        Line {
            end,
            side,
            carried: 0,
            channel: None,
            width: 1,
            signal: Signal::Audio,
            control: false,
            label: String::new(),
            source: SampleSource::None,
            controller: None,
            slot: None,
        }
    }

    fn port(id: u64, side: Direction) -> Line {
        line(End::Port(PortId::new(id)), Some(side))
    }

    fn device() -> Line {
        line(End::Graph(Endpoints::Node(GlobalId::new(7))), None)
    }

    fn bus() -> Line {
        line(End::Bus(BusId::new(1)), None)
    }

    /// What `Crossing::of` answered, as the reason alone: a route is told from a
    /// void by which of the two it is, and two voids by what they say.
    fn why(from: &Line, to: &Line) -> Result<Cell, &'static str> {
        match Crossing::of(from, to) {
            Crossing::Route(cell) => Ok(cell),
            Crossing::Void(why) => Err(why),
        }
    }

    /// **The two pairings the machine takes part in**, which are the ends of the
    /// flow: what a device publishes is captured on an input, and what this desk
    /// sends leaves through an output.
    #[test]
    fn a_device_meets_the_desk_at_a_port() {
        assert!(matches!(
            why(&device(), &port(1, Direction::Input)),
            Ok(Cell::Link { .. })
        ));

        assert!(matches!(
            why(&port(2, Direction::Output), &device()),
            Ok(Cell::Link { .. })
        ));
    }

    /// **And at no other pairing.** Each is refused for its own reason, because
    /// a void that cannot say why is a hole in the drawing: the two below are
    /// wrong about the *direction* the signal would have to run, which is a
    /// different thing to say than "there is no route between these kinds".
    #[test]
    fn a_device_does_not_meet_the_wrong_side_of_a_port() {
        assert_eq!(
            why(&device(), &port(1, Direction::Output)),
            Err("routing-void-capture")
        );

        assert_eq!(
            why(&port(2, Direction::Input), &device()),
            Err("routing-void-playback")
        );
    }

    /// A device is not a channel of this desk, so nothing inside the desk meets
    /// one — and two of the machine's own ports are wired to each other
    /// somewhere that is not livemix.
    #[test]
    fn a_device_meets_neither_a_bus_nor_another_device() {
        assert_eq!(why(&device(), &bus()), Err("routing-void-device"));
        assert_eq!(why(&bus(), &device()), Err("routing-void-device"));
        assert_eq!(why(&device(), &device()), Err("routing-void-devices"));
    }

    /// **A port routes only from the side it is on**, which is the rule that had
    /// no reason to exist while a port stood on one axis. An output port is on
    /// `From` to feed the machine and nothing else: reading a send out of one
    /// would be the matrix inventing a route the desk has never had.
    #[test]
    fn a_port_on_its_far_side_routes_to_nothing_on_the_desk() {
        assert_eq!(
            why(&port(1, Direction::Output), &bus()),
            Err("routing-void-side")
        );

        assert_eq!(
            why(&bus(), &port(2, Direction::Input)),
            Err("routing-void-side")
        );

        // And the side it *is* on still routes, which is what says the rule
        // above narrowed the matrix rather than emptying it.
        assert!(matches!(
            why(&port(1, Direction::Input), &bus()),
            Ok(Cell::Input { .. })
        ));

        assert!(matches!(
            why(&bus(), &port(2, Direction::Output)),
            Ok(Cell::Output { .. })
        ));
    }

    /// A direct out is still one input against one output, which is the pairing
    /// the side rule has to leave alone.
    #[test]
    fn a_direct_out_survives_the_side_rule() {
        assert!(matches!(
            why(&port(1, Direction::Input), &port(2, Direction::Output)),
            Ok(Cell::Direct { .. })
        ));
    }

    /// **The rows narrowed to the machine leave one column standing**, which is
    /// a livemix port on the side it meets the machine on. A device against a
    /// bus, against a detector or against another device is voided outright, so
    /// a bar offering those columns is offering an empty rectangle.
    #[test]
    fn devices_on_the_rows_reach_a_port_and_a_controller() {
        assert_eq!(
            columns(rows(&[RoutingKind::Devices])),
            [
                RoutingKind::Ports(Direction::Input),
                RoutingKind::Control(Direction::Input)
            ]
        );
    }

    /// A bus delivers into an output port and into nothing else on the far
    /// axis: it is inside the desk, and the machine is not.
    #[test]
    fn buses_on_the_rows_reach_a_port_and_nothing_else() {
        assert_eq!(
            columns(rows(&[RoutingKind::Buses])),
            [RoutingKind::Ports(Direction::Output)]
        );
    }

    /// **A port reaches the whole desk and the machine besides**, because it is
    /// the one kind standing on both sides of the flow: its own line feeds a bus
    /// or another port, and the line it shows the machine feeds a device.
    #[test]
    fn ports_on_the_rows_reach_everything_but_the_controllers() {
        assert_eq!(
            columns(rows(&[
                RoutingKind::Ports(Direction::Input),
                RoutingKind::Ports(Direction::Output)
            ])),
            [
                RoutingKind::Devices,
                RoutingKind::Buses,
                RoutingKind::Ports(Direction::Output)
            ]
        );
    }

    /// **The finding this derivation was written to settle.** A controller voids
    /// its crossing before any pairing is read, on either end, so no selection
    /// of rows makes a `Control` column reachable and a `Control` row reaches no
    /// column at all. A `To` bar derived faithfully drops the controllers.
    #[test]
    fn a_controller_is_reached_from_the_machine_and_from_nothing_else() {
        let ear = RoutingKind::Control(Direction::Input);
        let mouth = RoutingKind::Control(Direction::Output);

        // **The crossing a controller exists to have.** A MIDI device reaching
        // the port a controller is heard on is how one is wired at all; this
        // was voided until the control rule was narrowed to the desk's own.
        assert!(reaches(RoutingKind::Devices, ear));

        // And nothing else reaches it, nor it anything: a controller is not a
        // channel of this desk.
        // And the way back out: the port a controller is told through feeds the
        // device that listens on it. The pair is symmetric, one direction each.
        assert!(reaches(mouth, RoutingKind::Devices));

        // Nothing else on either side. A controller is not a channel of this
        // desk, so it crosses the machine and nothing but.
        for kind in RoutingKind::ALL {
            assert!(!reaches(ear, kind), "{kind:?} from the ear");
            assert!(!reaches(kind, mouth), "{kind:?} to the mouth");

            if kind != RoutingKind::Devices {
                assert!(!reaches(kind, ear), "{kind:?} to the ear");
                assert!(!reaches(mouth, kind), "{kind:?} from the mouth");
            }
        }

        assert_eq!(
            columns(rows(&RoutingKind::ALL)),
            [
                RoutingKind::Devices,
                RoutingKind::Ports(Direction::Input),
                RoutingKind::Buses,
                RoutingKind::Ports(Direction::Output),
                ear,
            ]
        );
    }

    /// One switch per row kind, so the columns are the union of what each
    /// reaches rather than what the last one does.
    #[test]
    fn the_columns_are_the_union_of_what_the_rows_reach() {
        assert_eq!(
            columns(rows(&[RoutingKind::Devices, RoutingKind::Buses])),
            [
                RoutingKind::Ports(Direction::Input),
                RoutingKind::Ports(Direction::Output),
                RoutingKind::Control(Direction::Input)
            ]
        );
    }

    /// **The one kind no selection of rows could ever reach.** A controller's
    /// ear is reached from the machine, which is how one is wired; its mouth is
    /// reached from nowhere, since a device listening on it is a crossing the
    /// graph pairing refuses on the wrong side.
    #[test]
    fn a_controllers_mouth_is_the_one_kind_no_selection_could_reach() {
        for kind in RoutingKind::ALL {
            assert_eq!(
                ever_reachable(kind),
                kind != RoutingKind::Control(Direction::Output),
                "{kind:?}"
            );
        }

        // Which is a fact about it as a *column*. As a row it feeds the machine,
        // and that is the direction a controller is told through.
        assert!(reaches(
            RoutingKind::Control(Direction::Output),
            RoutingKind::Devices
        ));
    }

    /// It is left off the columns and kept on the rows: the rows are what the
    /// derivation reads, so nothing above them narrows them.
    #[test]
    fn a_kind_nothing_could_reach_is_offered_on_the_rows_alone() {
        assert!(offered(
            RoutingAxis::From,
            RoutingKind::Control(Direction::Output)
        ));
        assert!(!offered(
            RoutingAxis::To,
            RoutingKind::Control(Direction::Output)
        ));

        for kind in RoutingKind::ALL {
            assert!(offered(RoutingAxis::From, kind), "{kind:?} on the rows");
        }
    }

    /// **The forcing is on the drawing and not on what is stored.** A column the
    /// bar no longer offers is not drawn, or its stored answer would go on
    /// deciding a column with no control left to change it — but the answer
    /// itself is left exactly as the user set it, since a flag rewritten on load
    /// is a choice they did not make.
    #[test]
    fn a_kind_the_bar_does_not_offer_is_not_drawn_and_is_not_rewritten() {
        let kinds = RoutingKinds::default();

        let mouth = RoutingKind::Control(Direction::Output);

        assert!(
            kinds.shows(RoutingAxis::To, mouth),
            "the stored answer was rewritten"
        );

        assert!(!showing(kinds, RoutingAxis::To, mouth));
        assert!(showing(kinds, RoutingAxis::From, mouth));
    }

    /// Rows narrowed to nothing reach nothing, which is a bar of disabled
    /// switches rather than a bar that has gone.
    #[test]
    fn empty_rows_reach_nothing() {
        assert!(columns(rows(&[])).is_empty());
    }
}
