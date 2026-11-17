use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    BusId, ChainHost, ChainPorts, ChannelMap, ControllerId, Direction, GlobalId, GraphLinkId,
    GraphNode, GraphPort, Insertion, Kind, PluginId, PluginKey, PluginKind, PluginTap, PortId,
    Rule, Signal, Style, TapTarget,
};
use musli_web::web03::prelude::*;

use plinth::{Align, Gap, Justify, PanelGround, cluster, stack};
use yew::prelude::*;

use crate::Global;
use crate::class;
use crate::components::graph::{self, Action, Endpoints, Linked, backend_group};
use crate::components::{
    BarHost, ConfigTarget, Confirm, InlineToggle, LineMeter, LinkToggle, Meter, PluginOutsWatch,
    RelatedItem, RelatedToolbar, SampleSource, Toggle, channel_side, controllers, nodes,
    plugin_icon,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Bus, ById, Change, GraphLink, Listener, Port};
use crate::ui::{
    ContextMenu, MenuItem, OpenWindows, Opened, RoutingAxis, RoutingEnd, RoutingFilter,
    RoutingKind, RoutingKinds, RoutingOrigin, RoutingSignal, RulesFilter, WindowKind,
    graph_end_name, press,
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
        input: u8,
        port: PortId,
        from: Option<usize>,
        to: Option<usize>,
    },
    Tap {
        host: ChainHost,
        plugin: PluginId,
        output: u8,
        target: TapTarget,
        from: Option<usize>,
        to: Option<usize>,
    },
    /// One of a plugin's own ports against the chain it stands in, which is an
    /// end of the matrix like any other and carries the strip's width.
    Chain {
        host: ChainHost,
        plugin: PluginId,
        side: Direction,
        index: u8,
        from: Option<usize>,
        to: Option<usize>,
    },
    /// One output of an earlier effect feeding an input of a later one in the
    /// same chain.
    Feed {
        host: ChainHost,
        source: PluginId,
        output: u8,
        plugin: PluginId,
        input: u8,
        from: Option<usize>,
        to: Option<usize>,
    },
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
            Cell::Chain { .. } => "routing-chain-cell",
            Cell::Feed { .. } => "routing-feed-cell",
            Cell::Link { .. } => "routing-link-cell",
        }
    }
}

/// Whether any of the assignments a tick covers is made, which is what draws it
/// as connected. The arithmetic is `ChannelMap`'s, shared with the server since
/// a mapping can name a crossing too.
fn any(map: ChannelMap, from: Option<usize>, to: Option<usize>, widths: (usize, usize)) -> bool {
    map.covers(from, to, widths)
}

/// One end of a route: something the matrix gives an axis entry to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum End {
    Port(PortId),
    Bus(BusId),
    Out(ChainHost, PluginId, u8),
    In(ChainHost, PluginId, u8),
    /// **The chain running through a strip, as an end of its own.** What an
    /// effect's port is joined to when it is "in chain" is a signal at the
    /// strip's width, and joining one to it is a route like any other -- so it
    /// stands on the axis its ports do not, and is wired the same way.
    Chain(ChainHost),
    Graph(Endpoints),
}

impl End {
    /// The picture of what this end is, which is what a menu belonging to it
    /// wears rather than an ellipsis saying only that a menu exists.
    fn icon(self) -> &'static str {
        match self {
            End::Port(_) => "arrow-right-end-on-rectangle",
            End::Bus(_) => "rectangle-stack",
            End::Out(..) | End::In(..) => "puzzle-piece",
            End::Chain(_) => "link",
            End::Graph(_) => "cpu-chip",
        }
    }

    /// The end the strip hosting a chain stands as, which is what a chain line
    /// borrows its name from: the chain is the strip's own signal.
    fn from_host(host: ChainHost) -> Self {
        match host {
            ChainHost::Port { id } => End::Port(id),
            ChainHost::Bus { id } => End::Bus(id),
        }
    }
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

impl Graphs<'_> {
    /// A strip's far side meets devices on the opposite axis, not this one's
    /// device run. Read the inventory so narrowing either axis cannot hide it.
    fn meets(&self, axis: RoutingAxis) -> bool {
        self.ports.values().any(|port| {
            port.direction == axis.opposite().machine() && self.nodes.contains_key(&port.node)
        })
    }
}

/// One line of an axis: a row of the matrix, or a column of it.
struct Line {
    end: End,
    side: Option<Direction>,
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
    side: Direction,
    index: u8,
    joined: bool,
    post_fader: bool,
    /// Which side of the desk the strip hosting this effect stands on, where it
    /// is a port at all. An effect's own line has no `side` of its own -- it is
    /// a port of the plugin, not of the desk -- so the one thing that says a tap
    /// may reach a bus has to be carried here. See `Crossing::of`.
    hosted_on: Option<Direction>,
}

/// What kind of thing a run is about. Drawn nowhere; it is what a browser test
/// finds a run by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Port,
    Bus,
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
struct Run {
    kind: RunKind,
    name: String,
    style: Style,
    narrows: Option<RoutingEnd>,
    channels: Opener,
    second: Option<Opener>,
    lines: Vec<Line>,
}

/// What [`api::RouteAddress::void`] is told of a crossing by the two lines
/// meeting at it, and by `feeds` of the chain they stand in.
struct LineFacts<'a, F> {
    lines: [&'a Line; 2],
    feeds: F,
}

impl<F> api::RouteFacts for LineFacts<'_, F>
where
    F: Fn(ChainHost, PluginId, u8, PluginId) -> bool,
{
    /// A port's own line says its side; failing that, an effect's line says
    /// the side of the strip hosting it.
    fn direction(&self, port: PortId) -> Option<Direction> {
        let own = self.lines.iter().find_map(|line| match line.end {
            End::Port(id) if id == port => Some(line.side),
            _ => None,
        });

        if let Some(side) = own {
            return side;
        }

        self.lines.iter().find_map(|line| match line.end {
            End::Out(ChainHost::Port { id }, ..) | End::In(ChainHost::Port { id }, ..)
                if id == port =>
            {
                line.slot.and_then(|slot| slot.hosted_on)
            }
            _ => None,
        })
    }

    fn feed_holds(&self, host: ChainHost, source: PluginId, output: u8, plugin: PluginId) -> bool {
        (self.feeds)(host, source, output, plugin)
    }

    fn notes_input(&self, host: ChainHost, plugin: PluginId, input: u8) -> bool {
        self.lines
            .iter()
            .any(|line| line.end == End::In(host, plugin, input) && line.signal.is_midi())
    }
}

/// Where one source line meets one destination line.
enum Crossing {
    Route(Cell),
    Void(&'static str),
}

impl Crossing {
    /// What the model allows between two ends.
    ///
    /// **A bus is the one end that is not a wire**, and that is what the signal
    /// rule turns on. Everything else here — a port of this desk, a port of the
    /// machine, a port of a plugin — has a format negotiated once and carries
    /// that and nothing else, so joining an audio one to a MIDI one is a route
    /// that could never carry anything and stays void. A bus is livemix's own
    /// summing point: it holds samples and events side by side, takes whichever
    /// half a source gives it and hands a destination the half that
    /// destination's wire is. So a send and a bus output cross the signals and
    /// a direct out does not.
    ///
    /// Which assignment crossings exist at all is [`api::RouteAddress::void`]'s
    /// to say, the one rule the server refuses writes by; this only forms the
    /// cell it is asked of. Every feed is taken to hold here, where no chain is
    /// at hand; [`Self::fed`] answers that from one.
    fn of(from: &Line, to: &Line) -> Self {
        Self::fed(from, to, |_, _, _, _| true)
    }

    /// [`Self::of`], with `feeds` saying whether a feed between two effects in
    /// one chain holds there.
    fn fed(
        from: &Line,
        to: &Line,
        feeds: impl Fn(ChainHost, PluginId, u8, PluginId) -> bool,
    ) -> Self {
        let crossing = Self::formed(from, to);

        let Crossing::Route(cell) = crossing else {
            return crossing;
        };

        if matches!(cell, Cell::Link { .. }) {
            return crossing;
        }

        let facts = LineFacts {
            lines: [from, to],
            feeds,
        };

        match cell.address().void(&facts) {
            Some(void) => Crossing::Void(void.key()),
            None => crossing,
        }
    }

    /// The cell two ends would make, or why they make none at all.
    fn formed(from: &Line, to: &Line) -> Self {
        let (a, b) = (from.channel, to.channel);

        let machine = matches!(from.end, End::Graph(..)) || matches!(to.end, End::Graph(..));

        if !machine && (from.control || to.control) {
            return Self::Void("routing-void-control");
        }

        let bus = matches!(from.end, End::Bus(_)) || matches!(to.end, End::Bus(_));

        if !bus && from.signal != to.signal {
            return Self::Void("routing-void-signal");
        }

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

        let (a, b) = if from.signal.is_midi() || to.signal.is_midi() {
            (None, None)
        } else {
            (a, b)
        };

        // The chain reaches the ports of the effects standing in *it* and
        // nothing else: it is not a place a signal can be sent from one strip to
        // another, it is the strip's own signal where the effect sits.
        match (from.end, to.end) {
            (End::Chain(chain), End::In(host, plugin, input)) if chain == host => {
                return Self::Route(Cell::Chain {
                    host,
                    plugin,
                    side: Direction::Input,
                    index: input,
                    from: a,
                    to: b,
                });
            }
            (End::Out(host, plugin, output), End::Chain(chain)) if chain == host => {
                return Self::Route(Cell::Chain {
                    host,
                    plugin,
                    side: Direction::Output,
                    index: output,
                    from: a,
                    to: b,
                });
            }
            (End::Chain(..), _) | (_, End::Chain(..)) => {
                return Self::Void("routing-void-chain");
            }
            _ => {}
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
            (End::Port(port), End::In(host, plugin, input)) => Self::Route(Cell::Key {
                host,
                plugin,
                input,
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
            (End::Out(host, plugin, output), End::Port(port)) => Self::Route(Cell::Tap {
                host,
                plugin,
                output,
                target: TapTarget::Port { id: port },
                from: a,
                to: b,
            }),
            (End::Out(host, plugin, output), End::Bus(bus)) => Self::Route(Cell::Tap {
                host,
                plugin,
                output,
                target: TapTarget::Bus { id: bus },
                from: a,
                to: b,
            }),
            (End::Out(from_host, ..), End::In(to_host, ..)) if from_host != to_host => {
                Self::Void("routing-void-feed-across")
            }
            (End::Out(host, source, output), End::In(_, plugin, input)) => {
                Self::Route(Cell::Feed {
                    host,
                    source,
                    output,
                    plugin,
                    input,
                    from: a,
                    to: b,
                })
            }
            _ => Self::Void("routing-void"),
        }
    }
}

/// **What a kind of thing looks like to [`Crossing::of`], on one axis.**
fn probes(kind: RoutingKind) -> Vec<Line> {
    let line = |end, side, control| Line {
        end,
        side,
        channel: None,
        width: 1,
        signal: Signal::Audio,
        control,
        label: String::new(),
        source: SampleSource::None,
        controller: None,
        slot: None,
    };

    let own = |direction| match direction {
        Direction::Input => PortId::new(1),
        Direction::Output => PortId::new(2),
    };

    match kind {
        RoutingKind::Devices => vec![line(
            End::Graph(Endpoints::Node {
                id: GlobalId::new(1),
            }),
            None,
            false,
        )],
        RoutingKind::Buses => vec![line(End::Bus(BusId::new(1)), None, false)],
        RoutingKind::Ports(direction) => {
            vec![line(End::Port(own(direction)), Some(direction), false)]
        }
        RoutingKind::Control(direction) => {
            vec![line(End::Port(own(direction)), Some(direction), true)]
        }
    }
}

/// Whether anything of one kind on the rows routes to anything of another on
/// the columns, **asked of [`Crossing::of`] rather than derived a second time**.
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
fn reachable(kinds: RoutingKinds, to: RoutingKind) -> bool {
    RoutingKind::ALL
        .into_iter()
        .any(|from| showing(kinds, RoutingAxis::From, from) && reaches(from, to))
}

/// **Whether any selection of rows could reach this kind at all**, which is a
/// different question from whether the present one does: a switch the rows can
/// bring back is disabled and says so, where a kind no selection could ever
/// reach has nothing to say and no press that would change it.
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

/// **Whether this axis is drawing this kind**, which is the switch, the offering
/// and the origin run together. A device is asked its origin a node at a time
/// and so answers `None` here; everything else is livemix's own and goes with
/// the Internal switch.
fn showing(kinds: RoutingKinds, axis: RoutingAxis, kind: RoutingKind) -> bool {
    offered(axis, kind)
        && kinds.shows(axis, kind)
        && kind.origin().is_none_or(|origin| kinds.made(axis, origin))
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
        End::Out(..) | End::In(..) | End::Chain(..) => None,
    }
}

/// **The desk port a device line is heard on**, or nothing where the line is
/// wired to none of them.
fn heard_on<'a>(
    graphs: &Graphs<'_>,
    ports: impl IntoIterator<Item = &'a Port>,
    row: Endpoints,
) -> Option<PortId> {
    ports.into_iter().find_map(|port| {
        if port.direction != Direction::Input || !port.midi_enabled {
            return None;
        }

        let endpoints = graph::endpoints(graphs.ports, graphs.nodes, row, port.direction);

        graph::cell_over(
            graphs.ports,
            graphs.links,
            graphs.foreign,
            &endpoints,
            port.id,
            Some(port.kind.channels() as u32),
            port.endpoint_count(),
        )
        .is_on()
        .then_some(port.id)
    })
}

/// The name the device behind one line of the graph publishes.
fn published_name(global: &Global, row: Endpoints) -> Option<String> {
    let nodes = global.graph_nodes().borrow();

    let id = match row {
        Endpoints::Node { id } => id,
        Endpoints::Port { id } => global.graph_ports().borrow().get(&id)?.node,
    };

    Some(nodes.get(&id)?.name()?.to_owned())
}

/// Which way a name drifts when it is too long for its box: along the axis it
/// is written on.
fn drift(axis: RoutingAxis) -> &'static str {
    match axis {
        RoutingAxis::From => class::RUN_DRIFT_X,
        RoutingAxis::To => class::RUN_DRIFT_Y,
    }
}

/// An empty cell in the column of run heads, and one in the column of names.
fn run_cell() -> Html {
    html! { <section class={classes!(class::MATRIX_CELL, class::MATRIX_RUN)} /> }
}

fn name_cell() -> Html {
    html! { <section class={classes!(class::MATRIX_CELL, class::MATRIX_NAME)} /> }
}

/// An empty cell in the column of presses, which is the third of the three the
/// block of names is made of; see [`Routing::acts`].
fn acts_cell() -> Html {
    html! { <section class={classes!(class::MATRIX_CELL, class::MATRIX_ACTS)} /> }
}

/// A spacer among the heads, which are placed by the flow: a run with no head
/// has none to stand over it, and the heads after it still have to land on their
/// own columns.
fn spacer() -> Html {
    html! { <section class={class::MATRIX_CELL} /> }
}

/// One effect, and everything a matrix needs to draw both sides of it.
struct Effect {
    host: ChainHost,
    id: PluginId,
    kind: PluginKind,
    /// What the effect is called on a line: its own name where it has one, and
    /// the kind's short tag otherwise.
    name: String,
    host_name: String,
    /// How wide the *plugin* runs, which is its own width where it has been
    /// given one and the strip's otherwise.
    width: usize,
    /// How wide the *strip* is, which is what the chain carries and so the width
    /// of the chain's own line.
    chain: usize,
    /// Which side of the desk the strip stands on, where it is a port. The one
    /// thing that says whether a tap from here may reach a bus.
    hosted_on: Option<Direction>,
    keys: Vec<PluginKey>,
    taps: Vec<PluginTap>,
    ports: ChainPorts,
    enabled: bool,
    post_fader: bool,
}

/// What one of an effect's outputs actually delivers into one destination.
fn tap_delivery(effect: &Effect, output: u8, target: TapTarget, width: usize) -> ChannelMap {
    match effect
        .taps
        .iter()
        .find(|tap| tap.output == output && tap.to == target)
    {
        Some(tap) => tap.channels.resolve(effect.width, width),
        None => ChannelMap::NONE,
    }
}

/// What the chain actually crosses into or out of one of an effect's own ports,
/// which is nothing at all unless the port is joined to it.
fn chain_delivery(
    effect: &Effect,
    side: Direction,
    index: u8,
    widths: (usize, usize),
) -> ChannelMap {
    match effect.ports.joined(side, usize::from(index)) {
        true => effect
            .ports
            .channels(side, usize::from(index))
            .resolve(widths.0, widths.1),
        false => ChannelMap::NONE,
    }
}

/// What one of an effect's inputs actually reads from one port, which is
/// nothing at all unless it is keyed off that port.
fn key_delivery(effect: &Effect, input: u8, port: PortId, width: usize) -> ChannelMap {
    match effect
        .keys
        .iter()
        .find(|key| key.input == input && key.port == port)
    {
        Some(key) => key.channels.resolve(width, effect.width),
        None => ChannelMap::NONE,
    }
}

/// What one of an effect's inputs reads from one output of an earlier effect.
fn feed_delivery(
    effect: &Effect,
    input: u8,
    source: PluginId,
    output: u8,
    widths: (usize, usize),
) -> ChannelMap {
    match effect
        .keys
        .iter()
        .find(|key| key.input == input && key.plugin == source && key.output == Some(output))
    {
        Some(key) => key.channels.resolve(widths.0, widths.1),
        None => ChannelMap::NONE,
    }
}

/// **Whether `source` may feed `plugin` in `host`'s chain**: it runs earlier on
/// the same side of the fader and declares `output`. See [`api::feed_holds`].
fn feed_forward(
    global: &Global,
    host: ChainHost,
    source: PluginId,
    output: u8,
    plugin: PluginId,
) -> bool {
    let plugins = global.plugins().borrow();

    api::feed_holds(
        plugins.chain(host),
        plugin,
        api::KeySource::from_output(source, output, ChannelMap::AUTO),
        |p| dsp::descriptor(p.kind).outputs.len(),
    )
}

/// **A crossing, as an address that can be stored and learned.**
impl Cell {
    pub(crate) fn address(self) -> api::RouteAddress {
        match self {
            Cell::Input {
                bus,
                port,
                from,
                to,
            } => api::RouteAddress::Send {
                bus,
                port,
                from,
                to,
            },
            Cell::Output {
                bus,
                port,
                from,
                to,
            } => api::RouteAddress::Deliver {
                bus,
                port,
                from,
                to,
            },
            Cell::Direct {
                source,
                port,
                from,
                to,
            } => api::RouteAddress::Direct {
                source,
                port,
                from,
                to,
            },
            Cell::Key {
                host,
                plugin,
                input,
                port,
                from,
                to,
            } => api::RouteAddress::Key {
                host,
                plugin,
                input,
                port,
                from,
                to,
            },
            Cell::Tap {
                host,
                plugin,
                output,
                target,
                from,
                to,
            } => api::RouteAddress::Tap {
                host,
                plugin,
                output,
                target,
                from,
                to,
            },
            Cell::Chain {
                host,
                plugin,
                side,
                index,
                from,
                to,
            } => api::RouteAddress::Chain {
                host,
                plugin,
                side,
                index,
                from,
                to,
            },
            Cell::Feed {
                host,
                source,
                output,
                plugin,
                input,
                from,
                to,
            } => api::RouteAddress::Feed {
                host,
                source,
                output,
                plugin,
                input,
                from,
                to,
            },
            Cell::Link { row, port, channel } => api::RouteAddress::Link { row, port, channel },
        }
    }
}

/// What one assignment crossing is delivering now, and the two widths its map
/// runs between. `None` where either end has gone, or where the crossing is one
/// with the machine and holds a rule rather than a map.
fn route_delivery(
    global: &Global,
    route: api::RouteAddress,
) -> Option<(ChannelMap, (usize, usize))> {
    let ports = global.ports().borrow();
    let buses = global.buses().borrow();

    match route {
        api::RouteAddress::Send { bus, port, .. } => {
            let (bus, port) = (buses.get(&bus)?, ports.get(&port)?);
            let widths = (port.kind.channels().max(1), bus.kind.channels().max(1));
            let map = bus
                .inputs
                .get(&port.id)
                .filter(|input| input.enabled)
                .map_or(ChannelMap::NONE, |input| {
                    input.channels.resolve(widths.0, widths.1)
                });

            Some((map, widths))
        }
        api::RouteAddress::Deliver { bus, port, .. } => {
            let (bus, port) = (buses.get(&bus)?, ports.get(&port)?);
            let widths = (bus.kind.channels().max(1), port.kind.channels().max(1));
            let map = bus
                .outputs
                .get(&port.id)
                .map_or(ChannelMap::NONE, |output| {
                    output.channels.resolve(widths.0, widths.1)
                });

            Some((map, widths))
        }
        api::RouteAddress::Direct { source, port, .. } => {
            let (source, port) = (ports.get(&source)?, ports.get(&port)?);
            let widths = (source.kind.channels().max(1), port.kind.channels().max(1));
            let map = source
                .outputs
                .get(&port.id)
                .map_or(ChannelMap::NONE, |output| {
                    output.channels.resolve(widths.0, widths.1)
                });

            Some((map, widths))
        }
        api::RouteAddress::Key {
            host,
            plugin,
            input,
            port,
            ..
        } => {
            let width = chain_width(&ports, &buses, host)?;
            let source = ports.get(&port)?.kind.channels();

            let plugins = global.plugins().borrow();
            let effect = plugins.chain(host).iter().find(|p| p.id == plugin)?;

            let map = match effect
                .key(usize::from(input))
                .filter(|key| key.port == port)
            {
                Some(key) => key.channels.resolve(source, width),
                None => ChannelMap::NONE,
            };

            Some((map, (source, width)))
        }
        api::RouteAddress::Tap {
            host,
            plugin,
            output,
            target,
            ..
        } => {
            let chain = chain_width(&ports, &buses, host)?;

            let destination = match target {
                TapTarget::Port { id } => ports.get(&id)?.kind.channels(),
                TapTarget::Bus { id } => buses.get(&id)?.kind.channels(),
            };

            let plugins = global.plugins().borrow();
            let effect = plugins.chain(host).iter().find(|p| p.id == plugin)?;
            let width = effect.width.resolve(chain);

            let map = match effect
                .taps
                .iter()
                .find(|tap| tap.output == output && tap.to == target)
            {
                Some(tap) => tap.channels.resolve(width, destination),
                None => ChannelMap::NONE,
            };

            Some((map, (width, destination)))
        }
        api::RouteAddress::Chain {
            host,
            plugin,
            side,
            index,
            ..
        } => {
            let chain = chain_width(&ports, &buses, host)?;

            let plugins = global.plugins().borrow();
            let effect = plugins.chain(host).iter().find(|p| p.id == plugin)?;
            let width = effect.width.resolve(chain);

            // The chain stands on the axis the port does not: it is the source
            // of an input and the destination of an output.
            //
            // **A MIDI port is one endpoint on both sides of the crossing**, not
            // the strip's width and not the plugin's. Read at the audio widths
            // it would go off as soon as either was zero -- a bus carrying only
            // events, say -- and a press could then never latch it on, which is
            // the switch appearing to do nothing. `Crossing::of` collapses a
            // MIDI crossing to the whole of each end for the same reason.
            let widths = match (effect.port_signal(side, usize::from(index)).is_midi(), side) {
                (true, _) => (1, 1),
                (false, Direction::Input) => (chain, width),
                (false, Direction::Output) => (width, chain),
            };

            let map = match effect.ports.joined(side, usize::from(index)) {
                true => effect
                    .ports
                    .channels(side, usize::from(index))
                    .resolve(widths.0, widths.1),
                false => ChannelMap::NONE,
            };

            Some((map, widths))
        }
        api::RouteAddress::Feed {
            host,
            source,
            output,
            plugin,
            input,
            ..
        } => {
            let chain = chain_width(&ports, &buses, host)?;

            let plugins = global.plugins().borrow();
            let effects = plugins.chain(host);
            let from = effects.iter().find(|p| p.id == source)?;
            let effect = effects.iter().find(|p| p.id == plugin)?;
            let widths = (from.width.resolve(chain), effect.width.resolve(chain));

            let map = match effect.keys.iter().find(|key| {
                key.input == input && key.plugin == source && key.output == Some(output)
            }) {
                Some(key) => key.channels.resolve(widths.0, widths.1),
                None => ChannelMap::NONE,
            };

            Some((map, widths))
        }
        api::RouteAddress::Link { .. } => None,
    }
}

/// How wide the signal running through one chain is, which is the width of the
/// strip hosting it.
fn chain_width(
    ports: &ById<PortId, Port>,
    buses: &ById<BusId, Bus>,
    host: ChainHost,
) -> Option<usize> {
    Some(match host {
        ChainHost::Port { id } => ports.get(&id)?.kind.channels(),
        ChainHost::Bus { id } => buses.get(&id)?.kind.channels(),
    })
}

/// **Whether one crossing is carrying anything**, whichever of the six kinds it
/// is. What a mapping naming a crossing is read as.
pub(crate) fn route_on(global: &Global, route: api::RouteAddress) -> Option<bool> {
    if let api::RouteAddress::Link { row, port, channel } = route {
        let (direction, kind, midi_enabled) = {
            let ports = global.ports().borrow();
            let livemix = ports.get(&port)?;
            (livemix.direction, livemix.kind, livemix.midi_enabled)
        };

        let graph_ports = global.graph_ports().borrow();
        let graph_nodes = global.graph_nodes().borrow();
        let graph_links = global.graph_links().borrow();
        let foreign = global.foreign_links().borrow();

        let mut endpoints = graph::endpoints(&graph_ports, &graph_nodes, row, direction);
        let (channel, channels) =
            api::crossing::scope(&mut endpoints, kind, midi_enabled, channel)?;

        let held = graph::cell_over(
            &graph_ports,
            &graph_links,
            &foreign,
            &endpoints,
            port,
            channel,
            channels,
        );
        return Some(held.is_on());
    }

    let (map, widths) = route_delivery(global, route)?;
    let (from, to) = route.channels();

    Some(map.covers(from, to, widths))
}

/// **Set one crossing, on or off.**
pub(crate) fn write_route(
    global: &Global,
    route: api::RouteAddress,
    on: bool,
) -> Option<GraphLinkId> {
    if route_on(global, route) == Some(on) {
        return None;
    }

    if let api::RouteAddress::Link { row, port, channel } = route {
        let (direction, kind, midi_enabled) = {
            let ports = global.ports().borrow();
            let livemix = ports.get(&port)?;
            (livemix.direction, livemix.kind, livemix.midi_enabled)
        };

        let acted = {
            let graph_ports = global.graph_ports().borrow();
            let graph_nodes = global.graph_nodes().borrow();
            let graph_links = global.graph_links().borrow();
            let foreign = global.foreign_links().borrow();

            graph::action(
                &graph_ports,
                &graph_nodes,
                &graph_links,
                &foreign,
                row,
                direction,
                port,
                channel,
                kind,
                midi_enabled,
            )
        };

        match acted? {
            Action::Remove(ids) => {
                for id in ids {
                    global.remove_graph_link(id);
                }
            }
            Action::Add(writes) => {
                for (rule, channel) in writes {
                    global.add_graph_link(port, channel, rule);
                }
            }
            Action::AddNode(rule) => {
                global.add_graph_link_target(
                    port,
                    api::LinkTarget::Node {
                        layout: api::Layout::Auto,
                    },
                    rule,
                );
            }
            Action::Remap { link, node, toggle } => {
                global.remap_graph_link(link, node, toggle);
            }
            Action::Show(link) => return Some(link),
        }

        return None;
    }

    let (map, widths) = route_delivery(global, route)?;
    let (from, to) = route.channels();
    let channels = if from.is_none() && to.is_none() {
        if on {
            ChannelMap::AUTO
        } else {
            ChannelMap::NONE
        }
    } else {
        map.toggled(from, to, widths)
    };

    match route {
        api::RouteAddress::Send { bus, port, .. } => {
            global.set_bus_input_channels(bus, port, channels)
        }
        api::RouteAddress::Deliver { bus, port, .. } => {
            global.set_bus_output_channels(bus, port, channels)
        }
        api::RouteAddress::Direct { source, port, .. } => {
            global.set_port_output_channels(source, port, channels)
        }
        api::RouteAddress::Key {
            host,
            plugin,
            input,
            port,
            ..
        } => {
            let insertion = global
                .plugins()
                .borrow()
                .chain(host)
                .iter()
                .find(|p| p.id == plugin)
                .map(|p| {
                    p.key(usize::from(input))
                        .map_or(Insertion::PostFader, |key| key.insertion)
                })?;

            let channels = if map != ChannelMap::NONE {
                channels
            } else if from.is_none() && to.is_none() {
                ChannelMap::AUTO
            } else {
                ChannelMap::NONE.crossed(from, to, widths, true)
            };

            let key = if channels
                .resolve(widths.0, widths.1)
                .is_empty(widths.0, widths.1)
            {
                PluginKey::new(input, PortId::EMPTY, insertion, channels)
            } else {
                PluginKey::new(input, port, insertion, channels)
            };

            global.set_plugin_key(host, plugin, key)
        }
        api::RouteAddress::Tap {
            host,
            plugin,
            output,
            target,
            ..
        } => global.set_plugin_tap(host, plugin, output, target, channels),
        api::RouteAddress::Chain {
            host,
            plugin,
            side,
            index,
            ..
        } => {
            // A port the chain crosses nothing on is a port the chain does not
            // run through, so the join follows the map rather than being a
            // second press.
            let joined = !channels
                .resolve(widths.0, widths.1)
                .is_empty(widths.0, widths.1);

            global.set_plugin_chain_crossing(host, plugin, side, index, joined, channels);
        }
        api::RouteAddress::Feed {
            host,
            source,
            output,
            plugin,
            input,
            ..
        } => {
            let channels = if map != ChannelMap::NONE {
                channels
            } else if from.is_none() && to.is_none() {
                ChannelMap::AUTO
            } else {
                ChannelMap::NONE.crossed(from, to, widths, true)
            };

            let key = if channels
                .resolve(widths.0, widths.1)
                .is_empty(widths.0, widths.1)
            {
                PluginKey::new(input, PortId::EMPTY, Insertion::PostFader, channels)
            } else {
                PluginKey::from_output(input, source, output, channels)
            };

            global.set_plugin_key(host, plugin, key)
        }
        api::RouteAddress::Link { .. } => {}
    }

    None
}

/// The token a crossing carries in the DOM, which is how a right-click on one
/// resolves to the control it is.
fn address(cell: Cell) -> String {
    api::ControlAddress::Route {
        route: cell.address(),
    }
    .to_string()
}

/// **What a crossing is called**, which is what it joins: the source, then the
/// destination. Read wherever a mapping has to say what it moves.
pub(crate) fn route_label(global: &Global, l10n: &Phrases, route: api::RouteAddress) -> String {
    let ports = global.ports().borrow();
    let buses = global.buses().borrow();

    let port = |id: PortId| {
        ports
            .get(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    let bus = |id: BusId| {
        buses
            .get(&id)
            .map(|b| b.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    let host = |host: ChainHost| match host {
        ChainHost::Port { id } => port(id),
        ChainHost::Bus { id } => bus(id),
    };

    let (from, to) = match route {
        api::RouteAddress::Send {
            bus: b, port: p, ..
        } => (port(p), bus(b)),
        api::RouteAddress::Deliver {
            bus: b, port: p, ..
        } => (bus(b), port(p)),
        api::RouteAddress::Direct {
            source, port: p, ..
        } => (port(source), port(p)),
        api::RouteAddress::Key {
            host: h, port: p, ..
        } => (port(p), host(h)),
        api::RouteAddress::Tap {
            host: h, target, ..
        } => (
            host(h),
            match target {
                TapTarget::Port { id } => port(id),
                TapTarget::Bus { id } => bus(id),
            },
        ),
        api::RouteAddress::Chain {
            host: h,
            plugin,
            side,
            index,
            ..
        } => {
            let plugins = global.plugins().borrow();

            let named = plugins
                .chain(h)
                .iter()
                .find(|p| p.id == plugin)
                .and_then(|p| {
                    let name = p.port_name(side, usize::from(index))?;
                    Some(format!("{} {name}", p.tag(l10n)))
                })
                .unwrap_or_else(|| plugin.to_string());

            let chain = format!("{} chain", host(h));

            match side {
                Direction::Input => (chain, named),
                Direction::Output => (named, chain),
            }
        }
        api::RouteAddress::Feed {
            host: h,
            source,
            output,
            plugin,
            input,
            ..
        } => {
            let plugins = global.plugins().borrow();

            let named = |id: PluginId, side: Direction, index: u8| {
                plugins
                    .chain(h)
                    .iter()
                    .find(|p| p.id == id)
                    .and_then(|p| {
                        let name = p.port_name(side, usize::from(index))?;
                        Some(format!("{} {name}", p.tag(l10n)))
                    })
                    .unwrap_or_else(|| id.to_string())
            };

            (
                named(source, Direction::Output, output),
                named(plugin, Direction::Input, input),
            )
        }
        api::RouteAddress::Link { row, port: p, .. } => {
            let nodes = global.graph_nodes().borrow();
            let graph_ports = global.graph_ports().borrow();

            let out = match row {
                api::Endpoints::Node { id } => nodes
                    .get(&id)
                    .and_then(|node| node.name())
                    .map(str::to_owned),
                api::Endpoints::Port { id } => graph_ports.get(&id).map(|gp| gp.label().to_owned()),
            };

            (out.unwrap_or_else(|| row.to_string()), port(p))
        }
    };

    format!("{from} -> {to}")
}

pub(crate) enum Msg {
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    Changed,
    Narrow(RoutingAxis, RoutingEnd),
    Widen(RoutingAxis),
    OnlyEffect(ChainHost, PluginId),
    Toggle(Cell),
    ToggleChainPort(ChainHost, PluginId, Direction, u8),
    TogglePluginEnabled(ChainHost, PluginId),
    ShowEffect(ChainHost, PluginId),
    ToggleKind(RoutingAxis, RoutingKind),
    ToggleSignal(RoutingAxis, RoutingSignal),
    ToggleOrigin(RoutingAxis, RoutingOrigin),
    LineMenu(Option<(f64, f64, End)>),
    CellMenu(Option<(f64, f64, RulesFilter)>),
    RemoveEnd(End),
    ArmRemove(bool),
    Inspect(Rc<str>),
    ToggleWatch(PortId),
    AddPort(Direction, api::Signal),
    AddBus(api::Signal),
    AddMenu(Option<(f64, f64, RoutingAxis)>),
    ToggleOpen(Opened),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    #[prop_or_default]
    pub(crate) filter_from: RoutingEnd,
    #[prop_or_default]
    pub(crate) filter_to: RoutingEnd,
    #[prop_or_default]
    pub(crate) filter_effect: Option<(ChainHost, PluginId)>,
    #[prop_or_default]
    pub(crate) filter_chain: Option<ChainHost>,
    #[prop_or_default]
    pub(crate) kinds: RoutingKinds,
    #[prop_or_default]
    pub(crate) onkinds: Callback<RoutingKinds>,
    #[prop_or_default]
    pub(crate) open: Rc<BTreeSet<Opened>>,
    #[prop_or_default]
    pub(crate) onopen: Callback<Rc<BTreeSet<Opened>>>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
    /// The window's own related-toolbar squares -- the inspector, and a
    /// clear-filter when this is showing a part of the matrix rather than the
    /// whole. Built by the window manager, which alone knows what "whole"
    /// means for this window.
    #[prop_or_default]
    pub(crate) tools: Vec<RelatedItem>,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

impl Props {
    /// What one axis is narrowed to.
    fn end(&self, axis: RoutingAxis) -> RoutingEnd {
        match axis {
            RoutingAxis::From => self.filter_from,
            RoutingAxis::To => self.filter_to,
        }
    }

    /// The whole narrowing, as the window holds it: what a press composes
    /// against, so that narrowing one axis leaves the other where it was.
    fn filter(&self) -> RoutingFilter {
        RoutingFilter {
            from: self.filter_from,
            to: self.filter_to,
            effect: self.filter_effect,
            chain: self.filter_chain,
            seed: None,
        }
    }
}

/// **Whether a host's chain has a MIDI endpoint to offer.** A bus merges
/// events from everything sent to it, so it always has one; a port has one
/// only where it is itself MIDI-enabled and has an audio width, because that
/// width is where the endpoint's own chain would render what it hears - a
/// MIDI-enabled port with no audio width stays silent whatever reaches it, so
/// offering the endpoint there would be a route nothing could ever be
/// delivered through.
fn chain_carries_midi(host: ChainHost, width: usize, midi_enabled: bool) -> bool {
    match host {
        ChainHost::Bus { .. } => true,
        ChainHost::Port { .. } => width > 0 && midi_enabled,
    }
}

pub(crate) struct Routing {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    _graph: Listener<()>,
    _configs: Listener<Change<api::ConfigKey>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    presses: RefCell<HashMap<Cell, Callback<()>>>,
    open: BTreeSet<Opened>,
    line_at: Option<(f64, f64, End)>,
    cell_at: Option<(f64, f64, RulesFilter)>,
    add_at: Option<(f64, f64, RoutingAxis)>,
    remove_anchor: NodeRef,
    arm_remove: bool,
}

impl Component for Routing {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));
        let _plugins = global.on_plugins(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));
        let _configs = global.on_config(ctx.link().callback(|_| Msg::Changed));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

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
            cell_at: None,
            remove_anchor: NodeRef::default(),
            arm_remove: false,
            add_at: None,
            presses: RefCell::new(HashMap::new()),
            open: (*ctx.props().open).clone(),
        }
    }

    /// `tools` stays ignored on purpose. The squares this page stands are a
    /// function of the narrowing alone, which is compared here, and each is
    /// rebuilt with a fresh callback every render -- so comparing them would
    /// re-render the matrix for every render of the window manager. `menus` is
    /// compared, since the band those squares are portalled into is not.
    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        let Props {
            ready,
            filter_from,
            filter_to,
            filter_effect,
            filter_chain,
            kinds,
            onkinds: _,
            open,
            onopen: _,
            onwebsocketerror: _,
            tools: _,
            menus,
        } = ctx.props();

        let opened = *open != old.open;

        if opened {
            self.open = (**open).clone();
        }

        opened
            || *ready != old.ready
            || *filter_from != old.filter_from
            || *filter_to != old.filter_to
            || *filter_effect != old.filter_effect
            || *filter_chain != old.filter_chain
            || *kinds != old.kinds
            || *menus != old.menus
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
            Msg::CellMenu(at) => {
                self.cell_at = at;
                true
            }
            Msg::Inspect(rule) => {
                self.open_windows.inspect_rule(rule);
                false
            }
            Msg::ToggleWatch(port) => {
                let watching = api::MidiWatchTarget::Port { id: port };
                let key = api::MidiWatch::key(watching);

                if self.watched(port) {
                    self.global.remove_config(key, api::MidiWatch::SCOPE);
                } else if let Some(payload) = api::MidiWatch.encode() {
                    self.global.set_config(key, payload, api::MidiWatch::SCOPE);

                    self.open_windows.show(WindowKind::MidiMonitor(None));
                }

                self.line_at = None;
                true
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
                    End::Out(..) | End::In(..) | End::Chain(..) | End::Graph(..) => {}
                }

                self.line_at = None;
                true
            }
            Msg::AddPort(direction, signal) => {
                self.add_at = None;
                self.global.add_port(direction, api::Kind::Stereo, signal);
                true
            }
            Msg::AddBus(signal) => {
                self.add_at = None;
                self.global.add_bus(api::Kind::Stereo, signal);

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
            Msg::Narrow(axis, end) => {
                self.open_windows
                    .show_routing(ctx.props().filter().with_end(axis, end));
                false
            }
            Msg::Widen(axis) => {
                let filter = RoutingFilter {
                    effect: None,
                    chain: None,
                    ..ctx.props().filter()
                };

                self.open_windows
                    .show_routing(filter.with_end(axis, RoutingEnd::All));
                false
            }
            Msg::OnlyEffect(host, plugin) => {
                self.open_windows
                    .show_routing(RoutingFilter::effect(host, plugin));
                false
            }
            Msg::ShowEffect(host, plugin) => {
                self.open_windows.open_at(host, plugin);
                false
            }
            Msg::ToggleChainPort(host, plugin, side, index) => {
                let Some(effect) = self.effect_of(host, plugin) else {
                    return false;
                };

                let joined = effect.ports.joined(side, usize::from(index));

                self.global
                    .set_plugin_chain_port(host, plugin, side, index, !joined);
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
            Msg::ToggleOrigin(axis, which) => {
                ctx.props()
                    .onkinds
                    .emit(ctx.props().kinds.toggled_origin(axis, which));

                false
            }
            Msg::ToggleKind(axis, kind) => {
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
            Msg::Toggle(cell) => {
                let route = cell.address();

                let Some(on) = route_on(&self.global, route) else {
                    return false;
                };

                if let Some(link) = write_route(&self.global, route, !on) {
                    self.open_windows
                        .show(WindowKind::Rules(RulesFilter::Link(link)));
                    return false;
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

        let narrowed = props.filter().narrowed_host();

        let effects = self
            .effects()
            .into_iter()
            .filter(|effect| {
                props.filter_from.allows_host(effect.host)
                    || props.filter_to.allows_host(effect.host)
            })
            .filter(|effect| match (props.filter_effect, props.filter_chain) {
                (Some((host, id)), _) => effect.host == host && effect.id == id,
                (None, Some(host)) => effect.host == host,
                (None, None) => true,
            })
            .collect::<Vec<_>>();

        let sources = self.axis(ctx, &ports, &buses, &effects, &graphs, RoutingAxis::From);
        let destinations = self.axis(ctx, &ports, &buses, &effects, &graphs, RoutingAxis::To);

        let width = 4 + destinations
            .iter()
            .map(|run| run.lines.len())
            .sum::<usize>();

        let heads = Some(()).map(|()| {
            html! {
                <section class={class::MATRIX_ROW}>
                    {run_cell()}
                    {name_cell()}
                    {acts_cell()}

                    {for destinations.iter().map(|run| self.head(ctx, run, RoutingAxis::To))}
                    {self.add_ghost(ctx, RoutingAxis::To)}
                </section>
            }
        });

        let corner = html! {
            <section class={class::MATRIX_ROW}>
                {run_cell()}
                {name_cell()}

                {self.axis_word(RoutingAxis::To)}

                {for destinations.iter().map(|run| html! {
                    <>
                        {for run.lines.iter().enumerate().map(|(index, line)| {
                            self.line(ctx, run, line, index, RoutingAxis::To)
                        })}
                    </>
                })}
            </section>
        };

        let column_acts = html! {
            <section class={class::MATRIX_ROW}>
                {self.axis_word(RoutingAxis::From)}

                {for destinations.iter().map(|run| self.acts(ctx, run, RoutingAxis::To))}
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
                        <section class={class::MATRIX_ROW}>
                            if index == 0 {
                                {self.head(ctx, run, RoutingAxis::From)}
                            }

                            {self.line(ctx, run, line, index, RoutingAxis::From)}

                            if index == 0 {
                                {self.acts(ctx, run, RoutingAxis::From)}
                            }

                            {for ticks}

                            {spacer()}
                        </section>
                    }
                });

                html! { <>{for lines}</> }
            })
            .collect::<Vec<_>>();

        let ghost_row = html! {
            <section class={class::MATRIX_ROW}>
                {self.add_ghost(ctx, RoutingAxis::From)}
                {for (3..width).map(|_| spacer())}
            </section>
        };

        html! {
            <div class={stack(Gap::Tight)}>
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={props.menus.clone()}
                    items={props.tools.clone()}
                />
                {self.filter_bar(ctx)}

                <section
                    class={class::MATRIX}
                    data-test="routing-matrix"
                    style={format!("grid-template-columns: repeat({width}, max-content);")}
                >
                    {heads}
                    {corner}
                    {column_acts}
                    {for rows}
                    {ghost_row}
                </section>
                {for effects.iter()
                    .filter(|effect| {
                        self.showing_effects(ctx, effect.host, RoutingAxis::From, narrowed)
                            || self.showing_effects(ctx, effect.host, RoutingAxis::To, narrowed)
                    })
                    .map(|effect| html! {
                        <PluginOutsWatch host={effect.host} plugin={effect.id} />
                    })}

                {self.line_menu(ctx)}
                {self.cell_menu(ctx)}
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
        let narrowed = props.filter().narrowed_host();
        let mut runs = Vec::new();

        let end = match props.end(axis) {
            RoutingEnd::Port(id) if ports.get(&id).is_none() => RoutingEnd::All,
            RoutingEnd::Bus(id) if buses.get(&id).is_none() => RoutingEnd::All,
            RoutingEnd::Device(id) if !graphs.nodes.contains_key(&id) => RoutingEnd::All,
            end => end,
        };

        let mut devices = match end {
            RoutingEnd::All | RoutingEnd::Device(_) => {
                self.device_runs(end, graphs, axis, props.kinds)
            }
            RoutingEnd::Port(_) | RoutingEnd::Bus(_) => Vec::new(),
        };

        let met = graphs.meets(axis);

        let own = axis.desk();

        let port_run = |port: &Port, direction: Direction| {
            let host = ChainHost::Port { id: port.id };

            let kind = match controllers::is_connected(&self.global, port.id) {
                true => RoutingKind::Control(direction),
                false => RoutingKind::Ports(direction),
            };

            let own_side = direction == own;

            let shown = showing(props.kinds, axis, kind) && (own_side || met);

            let lines = (shown && end.allows(RoutingEnd::Port(port.id))).then(|| {
                let mut lines = self.channel_lines(
                    host,
                    port.kind,
                    Signal::Audio,
                    controllers::is_connected(&self.global, port.id),
                    SampleSource::Port(port.id),
                    Some(direction),
                );

                if port.midi_enabled {
                    lines.push(Line {
                        end: End::Port(port.id),
                        side: Some(direction),
                        controller: None,
                        channel: Some(port.kind.channels()),
                        width: 1,
                        signal: Signal::Midi,
                        control: controllers::is_connected(&self.global, port.id),
                        label: self.l10n.text("kind-midi").to_string(),
                        source: SampleSource::Port(port.id),
                        slot: None,
                    });
                }

                lines
            });

            self.group(
                RunKind::Port,
                host,
                port.name.clone(),
                port.style,
                port.kind.channels(),
                RoutingEnd::Port(port.id),
                lines,
                effects,
                axis,
                self.showing_effects(ctx, host, axis, narrowed),
                self.showing_effects(ctx, host, axis.opposite(), narrowed),
            )
        };

        if matches!(axis, RoutingAxis::From) {
            runs.append(&mut devices);
        }

        for port in ports.values().filter(|p| p.direction == Direction::Input) {
            runs.extend(port_run(port, Direction::Input));
        }

        for bus in buses.values() {
            let host = ChainHost::Bus { id: bus.id };

            let lines = (showing(props.kinds, axis, RoutingKind::Buses)
                && narrowed.is_none()
                && end.allows(RoutingEnd::Bus(bus.id)))
            .then(|| {
                let mut lines = self.channel_lines(
                    host,
                    bus.kind,
                    Signal::Audio,
                    false,
                    SampleSource::Bus(bus.id),
                    None,
                );

                if bus.midi_enabled {
                    lines.push(Line {
                        end: End::Bus(bus.id),
                        side: None,
                        controller: None,
                        channel: Some(bus.kind.channels()),
                        width: 1,
                        signal: Signal::Midi,
                        control: false,
                        label: self.l10n.text("kind-midi").to_string(),
                        source: SampleSource::Bus(bus.id),
                        slot: None,
                    });
                }

                lines
            });

            runs.extend(self.group(
                RunKind::Bus,
                host,
                bus.name.clone(),
                bus.style,
                bus.kind.channels(),
                RoutingEnd::Bus(bus.id),
                lines,
                effects,
                axis,
                self.showing_effects(ctx, host, axis, narrowed),
                self.showing_effects(ctx, host, axis.opposite(), narrowed),
            ));
        }

        for port in ports.values().filter(|p| p.direction == Direction::Output) {
            runs.extend(port_run(port, Direction::Output));
        }

        if matches!(axis, RoutingAxis::To) {
            runs.append(&mut devices);
        }

        let signals = ctx.props().kinds;

        for run in runs.iter_mut().filter(|run| run.kind == RunKind::Device) {
            run.lines.retain(|line| signals.carries(axis, line.signal));
        }

        runs.retain(|run| !run.lines.is_empty());

        runs
    }

    /// **What the machine publishes into this axis**, a run per device, which is
    /// the patchbay's rows and columns arriving as runs of the one matrix.
    fn device_runs(
        &self,
        end: RoutingEnd,
        graphs: &Graphs<'_>,
        axis: RoutingAxis,
        kinds: RoutingKinds,
    ) -> Vec<Run> {
        let wanted = axis.machine();

        let mut by_node: BTreeMap<GlobalId, Vec<&GraphPort>> = BTreeMap::new();

        for port in graphs.ports.values().filter(|p| p.direction == wanted) {
            if graphs.nodes.contains_key(&port.node) {
                by_node.entry(port.node).or_default().push(port);
            }
        }

        let mut runs = Vec::new();

        let mut nodes = by_node.into_iter().collect::<Vec<_>>();

        nodes.sort_by_key(|(id, _)| {
            let node = &graphs.nodes[id];
            (backend_group(node), node.label(), id.get())
        });

        for (id, mut node_ports) in nodes {
            if !end.allows(RoutingEnd::Device(id)) {
                continue;
            }

            if !kinds.made(axis, RoutingOrigin::of(id)) {
                continue;
            }

            let node = &graphs.nodes[&id];

            node_ports.sort_by(|a, b| api::crossing::device_order(a, b));

            let published = node.name().unwrap_or_default();
            let name = nodes::label(&self.global, published, &node.label());
            let style = nodes::style(&self.global, published);
            let opened = self.opened_node(&node_ports, node);

            let line = |end: End, label: String, signal: Signal| Line {
                end,
                side: None,
                controller: None,
                channel: None,
                width: 1,
                signal,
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
                            End::Graph(Endpoints::Port { id: port.id }),
                            port.label().to_string(),
                            signal_of(port),
                        )
                    })
                    .collect::<Vec<_>>()
            } else {
                vec![line(
                    End::Graph(Endpoints::Node { id }),
                    String::new(),
                    node_ports.first().map_or(Signal::Audio, |p| signal_of(p)),
                )]
            };

            runs.push(Run {
                kind: RunKind::Device,
                name,
                style,
                narrows: Some(RoutingEnd::Device(id)),
                channels: Opener {
                    what: Opened::Node { id },
                    open: opened,
                    empty: node_ports.len() < 2,
                },
                second: None,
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
        kind: Kind,
        signal: Signal,
        control: bool,
        source: SampleSource,
        side: Option<Direction>,
    ) -> Vec<Line> {
        let width = kind.channels();
        if width == 0 {
            return Vec::new();
        }
        let end = match host {
            ChainHost::Port { id } => End::Port(id),
            ChainHost::Bus { id } => End::Bus(id),
        };

        if !self.opened(Opened::Channels { host }) || width < 2 {
            return vec![Line {
                end,
                side,
                controller: None,
                channel: None,
                width,
                signal,
                control,
                label: self
                    .l10n
                    .text(match (signal, kind) {
                        (Signal::Midi, _) => "kind-midi",
                        (_, Kind::Stereo) => "kind-stereo",
                        (_, Kind::Mono | Kind::Unknown) => "kind-mono",
                        (_, Kind::None) => "kind-none",
                    })
                    .to_string(),
                source,
                slot: None,
            }];
        }

        (0..width)
            .map(|channel| Line {
                end,
                side,
                controller: None,
                channel: Some(channel),
                width,
                signal,
                control,
                label: channel_side(channel, width).to_owned(),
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
        narrows: RoutingEnd,
        own: Option<Vec<Line>>,
        effects: &[Effect],
        axis: RoutingAxis,
        showing: bool,
        chain: bool,
    ) -> Option<Run> {
        let hosted = effects
            .iter()
            .filter(|effect| effect.host == host)
            .collect::<Vec<_>>();

        let has_own = own.is_some();
        let mut lines = own.unwrap_or_default();

        // **The chain is drawn on the axis whose *opposite* is showing this
        // host's ports**, which is the axis the ports are not on. Pressing one
        // port opens the matrix with that strip pinned to the port's own axis
        // and the other axis left whole — so a chain line that waited for its
        // own axis to be asked would be missing from the one press that most
        // wants it. It goes first, because it is what the effects below it are
        // standing in rather than one more thing beside them.
        if chain && let Some(effect) = hosted.first() {
            lines.extend(self.chain_lines(host, effect.chain, axis));
        }

        if showing {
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
            narrows: Some(narrows),
            channels: Opener {
                what: Opened::Channels { host },
                open: self.opened(Opened::Channels { host }),
                empty: !(has_own && width > 1),
            },
            second: Some(Opener {
                what: Opened::Effects { host, axis },
                open: showing,
                empty: hosted.is_empty(),
            }),
            lines,
        })
    }

    /// What one effect contributes to one axis: every output it declares on the
    /// way out, and every input on the way in. A port the chain does not run
    /// through is wired here or it is wired nowhere, so all of them stand on the
    /// matrix rather than the detector alone.
    /// **The chain itself, as lines of the matrix.** A port joined to the chain
    /// is joined to a signal at the strip's width, so the chain stands on the
    /// axis the effects' ports do not and is opened out per channel like any
    /// other end. One line per host rather than one per effect: it is the same
    /// chain every effect in the strip is standing in.
    ///
    /// **Which of the chain's two signals the line meters is the axis it stands
    /// on.** One end, two signals: a row feeds the effects' inputs and so reads
    /// what the strip handed the chain, while a column collects their outputs
    /// and so reads what the chain hands on. See [`Crossing::of`], which pairs
    /// the same two ways round.
    ///
    /// **A chain carries one MIDI endpoint after its audio channels**, the way
    /// a port's own endpoints are laid out. A bus always has one, because a bus
    /// is where events are merged; a port has one only where the port itself
    /// is MIDI-enabled and has an audio width to sound through - the width its
    /// own chain would render into, same as a generator does with nothing
    /// routed in. See [`chain_carries_midi`] and *A synthesizer converts a
    /// kind, and a bus is still the adapter*.
    fn chain_lines(&self, host: ChainHost, width: usize, axis: RoutingAxis) -> Vec<Line> {
        let opened = self.opened(Opened::Channels { host }) && width > 1;
        let channels = if opened { width } else { 1 };
        let label = self.l10n.text("routing-chain");

        let source = match axis {
            RoutingAxis::From => SampleSource::ChainIn(host),
            RoutingAxis::To => SampleSource::ChainOut(host),
        };

        let mut lines: Vec<Line> = (0..channels)
            .map(|channel| Line {
                end: End::Chain(host),
                side: None,
                controller: None,
                channel: opened.then_some(channel),
                width,
                signal: Signal::Audio,
                control: false,
                label: match opened {
                    true => format!("{label} {}", channel_side(channel, width)),
                    false => label.to_string(),
                },
                source,
                slot: None,
            })
            .collect();

        let midi_enabled = match host {
            ChainHost::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .is_some_and(|port| port.midi_enabled),
            ChainHost::Bus { .. } => false,
        };

        if chain_carries_midi(host, width, midi_enabled) {
            lines.push(Line {
                end: End::Chain(host),
                side: None,
                controller: None,
                channel: None,
                width: 1,
                signal: Signal::Midi,
                control: false,
                label: format!("{label} {}", self.l10n.text("kind-midi")),
                source,
                slot: None,
            });
        }

        lines
    }

    fn effect_lines(&self, effect: &Effect, axis: RoutingAxis) -> Vec<Line> {
        let opened = self.opened(Opened::Channels { host: effect.host }) && effect.width > 1;
        let channels = if opened { effect.width } else { 1 };

        let side = axis.desk().opposite();

        let named = |label: &str, channel: Option<usize>| match channel {
            Some(channel) => format!("{label} {}", channel_side(channel, effect.width)),
            None => label.to_owned(),
        };

        let descriptor = dsp::descriptor(effect.kind);

        let ports: Vec<(&'static str, Signal)> = match side {
            Direction::Input => descriptor
                .inputs
                .iter()
                .map(|input| {
                    let signal = match input.role.is_midi() {
                        true => Signal::Midi,
                        false => Signal::Audio,
                    };

                    (input.name, signal)
                })
                .collect(),
            Direction::Output => descriptor
                .outputs
                .iter()
                .map(|out| (out.name, Signal::Audio))
                .collect(),
        };

        ports
            .into_iter()
            .enumerate()
            .flat_map(|(index, (name, signal))| {
                let index = index as u8;
                let spread = if signal.is_midi() { 1 } else { channels };
                (0..spread).map(move |channel| (index, name, signal, channel))
            })
            .map(|(index, name, signal, channel)| {
                let opened = opened && !signal.is_midi();
                let width = if signal.is_midi() { 1 } else { effect.width };
                let label = format!("{} {name}", effect.name);

                let end = match side {
                    Direction::Input => End::In(effect.host, effect.id, index),
                    Direction::Output => End::Out(effect.host, effect.id, index),
                };

                let source = match side {
                    Direction::Input => SampleSource::PluginIn(effect.host, effect.id, index),
                    Direction::Output => SampleSource::PluginOut(effect.host, effect.id, index),
                };

                Line {
                    end,
                    side: None,
                    controller: None,
                    channel: opened.then_some(channel),
                    width,
                    signal,
                    control: false,
                    label: named(&label, opened.then_some(channel)),
                    source,
                    slot: Some(Slot {
                        host: effect.host,
                        plugin: effect.id,
                        kind: effect.kind,
                        enabled: effect.enabled,
                        side,
                        index,
                        joined: effect.ports.joined(side, usize::from(index)),
                        post_fader: effect.post_fader,
                        hosted_on: effect.hosted_on,
                    }),
                }
            })
            .collect()
    }

    /// **Whether one channel's effects are on show on this axis.** A window
    /// narrowed to one effect shows its ports without being asked -- on the axis
    /// pinned to the strip it runs on where one is, which is what a press on a
    /// single port opens, and on both where neither is, which is what asking for
    /// the whole effect opens.
    fn showing_effects(
        &self,
        ctx: &Context<Self>,
        host: ChainHost,
        axis: RoutingAxis,
        only: Option<ChainHost>,
    ) -> bool {
        if only == Some(host) {
            let props = ctx.props();

            let pinned = |axis: RoutingAxis| {
                let end = props.end(axis);
                !end.is_all() && end.allows_host(host)
            };

            return match pinned(axis) || pinned(axis.opposite()) {
                true => pinned(axis),
                false => true,
            };
        }

        self.open.contains(&Opened::Effects { host, axis })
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
        let crossing = Crossing::fed(from, to, |host, source, output, plugin| {
            feed_forward(&self.global, host, source, output, plugin)
        });

        match crossing {
            Crossing::Route(cell @ Cell::Link { row, port, channel }) => {
                let held = self.linked(graphs, ports, row, port, channel);

                let checked = held.is_on();
                let by_rule = matches!(held, Linked::ByRule(_));
                let unadopted = matches!(held, Linked::Foreign);

                html! {
                    <section
                        class={classes!(class::MATRIX_CELL, class::ROUTE)}
                        data-test={cell.test()}
                        data-control={address(cell)}
                        oncontextmenu={self.cell_press(ctx, row, port, channel)}
                    >
                        <LinkToggle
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
                    <section
                        class={classes!(class::MATRIX_CELL, class::ROUTE)}
                        data-test={cell.test()}
                        data-control={address(cell)}
                    >
                        <LinkToggle {checked} onclick={self.press(ctx, cell)} />
                    </section>
                }
            }
            Crossing::Void(why) => html! {
                <section
                    class={classes!(class::MATRIX_CELL, class::ROUTE, class::MATRIX_VOID)}
                    data-test="routing-void"
                    data-why={why}
                    title={self.l10n.text(why)}
                >
                    <icon name="minus-small" />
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

        let mut endpoints = graph::endpoints(graphs.ports, graphs.nodes, row, livemix.direction);
        let Some((channel, channels)) =
            api::crossing::scope(&mut endpoints, livemix.kind, livemix.midi_enabled, channel)
        else {
            return Linked::Open;
        };

        graph::cell_over(
            graphs.ports,
            graphs.links,
            graphs.foreign,
            &endpoints,
            port,
            channel,
            channels,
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
        if from.signal.is_midi() || to.signal.is_midi() {
            return route_on(&self.global, cell.address()).unwrap_or(false);
        }

        let effect = |host, id| {
            effects
                .iter()
                .find(|effect: &&Effect| effect.host == host && effect.id == id)
        };

        let widths = (from.width, to.width);

        let map = match cell {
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
                host,
                plugin,
                input,
                port,
                ..
            } => {
                let Some(effect) = effect(host, plugin) else {
                    return false;
                };

                key_delivery(effect, input, port, widths.0)
            }
            Cell::Tap {
                host,
                plugin,
                output,
                target,
                ..
            } => {
                let Some(effect) = effect(host, plugin) else {
                    return false;
                };

                tap_delivery(effect, output, target, widths.1)
            }
            Cell::Chain {
                host,
                plugin,
                side,
                index,
                ..
            } => {
                let Some(effect) = effect(host, plugin) else {
                    return false;
                };

                chain_delivery(effect, side, index, widths)
            }
            Cell::Feed {
                host,
                source,
                output,
                plugin,
                input,
                ..
            } => {
                let Some(effect) = effect(host, plugin) else {
                    return false;
                };

                feed_delivery(effect, input, source, output, widths)
            }
        };

        any(map, from.channel, to.channel, widths)
    }

    /// Whether one thing on an axis is opened out into its channels.
    fn opened(&self, what: Opened) -> bool {
        self.open.contains(&what)
    }

    /// **Where a press on a run's head narrows the window to, if anywhere.**
    fn narrow(&self, ctx: &Context<Self>, run: &Run, axis: RoutingAxis) -> Option<Callback<()>> {
        let end = run.narrows?;
        Some(ctx.link().callback(move |()| Msg::Narrow(axis, end)))
    }

    /// **One run's heading, on either axis.**
    fn head(&self, ctx: &Context<Self>, run: &Run, axis: RoutingAxis) -> Html {
        let span = run.lines.len();
        let narrow = self.narrow(ctx, run, axis);
        let pressable = narrow.is_some();

        let menu = run
            .lines
            .first()
            .filter(|line| line.slot.is_none())
            .map(|line| self.menu_press(ctx, line.end));

        let grid = match axis {
            RoutingAxis::From => format!("grid-row: span {span};"),
            RoutingAxis::To => format!("grid-column: span {span};"),
        };

        html! {
            <section
                class={classes!(
                    class::MATRIX_CELL,
                    class::MATRIX_SHADE,
                    matches!(axis, RoutingAxis::From).then_some(class::MATRIX_RUN),
                )}
                style={format!("{grid} {}", run.style.port_style())}
                data-test="routing-head"
                data-slot="head"
                data-axis={axis.test()}
                data-kind={run.kind.test()}
                data-side={run.lines.first().and_then(|line| line.side).map(Direction::port_name)}
            >
                {self.head_icon(run, axis)}

                <run-name
                    class={classes!(
                        class::HEAD_NAME,
                        matches!(run.kind, RunKind::Device).then_some(class::GRAPH_NODE),
                    )}
                    title={run.name.clone()}
                    data-test={menu.is_some().then_some("routing-line-menu")}
                    role={pressable.then_some("button")}
                    tabindex={pressable.then_some("0")}
                    oncontextmenu={menu}
                    onclick={narrow.map(|narrow| {
                        Callback::from(move |_: MouseEvent| narrow.emit(()))
                    })}
                    onkeydown={pressable.then(press)}
                >
                    <span class={classes!(class::NAME, class::RUN_DRIFT, drift(axis))}>
                        {run.name.clone()}
                    </span>
                </run-name>
            </section>
        }
    }

    /// **What a line is carrying, wherever the line stands.** A row reads its
    /// meter along the foot of the band and a column down the side of it, and an
    /// effect's port is a port like any other, so both kinds of band ask here.
    fn meter(&self, line: &Line, axis: RoutingAxis) -> Option<Html> {
        let turned = matches!(axis, RoutingAxis::To);

        if let Some(controller) = line.controller {
            return Some(html! {
                <controllers::ControllerMeters {controller} line={!turned} />
            });
        }

        let target = line.source.target()?;

        Some(match turned {
            true => html! {
                <Meter
                    class={class::RUN_METER_COLUMN}
                    sample_source={line.source}
                    channel={line.channel}
                    midi={line.signal.is_midi()} />
            },
            false => html! {
                <LineMeter
                    class={class::RUN_METER_LINE}
                    target={Some(target)}
                    channel={line.channel}
                    midi={line.signal.is_midi()} />
            },
        })
    }

    /// **One band of a run: a name, what it already carries, and its meter.**
    fn band(&self, ctx: &Context<Self>, run: &Run, line: &Line, axis: RoutingAxis) -> Html {
        html! {
            <run-band
                style={run.style.port_style()}
                title={line.label.clone()}
                data-test="routing-line-menu"
                oncontextmenu={self.menu_press(ctx, line.end)}
            >
                <run-name class={class::RUN_BAND_NAME}>
                    <span class={classes!(class::NAME, class::RUN_DRIFT, drift(axis))}>
                        {line.label.clone()}
                    </span>
                </run-name>
                {self.meter(line, axis)}
            </run-band>
        }
    }

    /// **One line of a run, on either axis.** See [`Routing::head`]: one
    /// function, and the axis is data rather than a second copy of it.
    fn line(
        &self,
        ctx: &Context<Self>,
        run: &Run,
        line: &Line,
        index: usize,
        axis: RoutingAxis,
    ) -> Html {
        let (along, across) = match axis {
            RoutingAxis::From => (class::MATRIX_SHADE_COLUMN, class::MATRIX_SHADE_ROW),
            RoutingAxis::To => (class::MATRIX_SHADE_ROW, class::MATRIX_SHADE_COLUMN),
        };

        html! {
            <section
                class={classes!(
                    class::MATRIX_CELL,
                    class::MATRIX_SHADE,
                    matches!(axis, RoutingAxis::From).then_some(class::MATRIX_NAME),
                    along,
                    (index > 0).then_some(across),
                )}
                style={run.style.port_style()}
                data-test="routing-line"
                data-slot="line"
                data-axis={axis.test()}
                data-kind={self.line_kind(run, line)}
                data-signal={if line.signal.is_midi() { "midi" } else { "audio" }}
                data-channel={line.channel.map(|channel| channel.to_string())}
                data-side={line.side.map(Direction::port_name)}
                data-node={self.node_name(run)}
            >
                if let Some(slot) = line.slot {
                    {self.slot(ctx, line, slot, axis)}
                } else {
                    {self.band(ctx, run, line, axis)}
                }
            </section>
        }
    }

    /// What a browser test finds one line by: the kind of the thing it is an end
    /// of, which for an effect's line is the effect rather than its host.
    fn line_kind(&self, run: &Run, line: &Line) -> &'static str {
        match (line.end, line.slot) {
            (End::Chain(..), _) => "chain",
            (_, Some(_)) => "effect",
            (_, None) => run.kind.test(),
        }
    }

    /// **The device a line belongs to, named for a machine rather than an eye.**
    /// `None` on this desk's own runs, where a name would say what the line
    /// already says by its kind.
    fn node_name(&self, run: &Run) -> Option<String> {
        matches!(run.kind, RunKind::Device).then(|| run.name.clone())
    }

    /// The presses that open one run out: its channels, and the effects running
    /// on it.
    fn acts(&self, ctx: &Context<Self>, run: &Run, axis: RoutingAxis) -> Html {
        let span = run.lines.len();

        let (class, seam, style, stacked) = match axis {
            RoutingAxis::From => (
                class::MATRIX_ACTS,
                class::MATRIX_SHADE_COLUMN,
                format!("grid-row: span {span}; {}", run.style.port_style()),
                false,
            ),
            RoutingAxis::To => (
                "livemix-matrix-acts livemix-matrix-acts-col",
                class::MATRIX_SHADE_ROW,
                format!("grid-column: span {span}; {}", run.style.port_style()),
                true,
            ),
        };

        html! {
            <section
                class={classes!(class::MATRIX_CELL, class, class::MATRIX_SHADE, seam)}
                {style}
                data-test="routing-actions"
                data-axis={axis.test()}
                data-side={run.lines.first().and_then(|line| line.side).map(Direction::port_name)}
                data-kind={run.kind.test()}
            >
                <div class={classes!(
                    class::ACTIONS,
                    class::CENTERED,
                    stacked.then_some(class::STACKED),
                )}>
                    {self.opener(ctx, run.channels)}
                    if let Some(second) = run.second {
                        {self.opener(ctx, second)}
                    }
                </div>
            </section>
        }
    }

    /// The glyph a run's head carries, which is what the whole run is.
    fn head_icon(&self, run: &Run, axis: RoutingAxis) -> Html {
        let icon = match run.kind {
            RunKind::Device => match run.lines.first() {
                Some(line) => RoutingSignal::of(line.signal).icon(),
                None => RoutingSignal::Audio.icon(),
            },
            RunKind::Bus => RoutingKind::Buses.icon(),
            RunKind::Port => match run.lines.first().and_then(|line| line.side) {
                Some(direction) if run.lines.first().is_some_and(|line| line.control) => {
                    RoutingKind::Control(direction).icon()
                }
                Some(direction) => RoutingKind::Ports(direction).icon(),
                None => RoutingKind::Ports(Direction::Input).icon(),
            },
        };

        let side = match axis {
            RoutingAxis::From => class::MATRIX_KIND_FROM,
            RoutingAxis::To => class::MATRIX_KIND_TO,
        };

        html! {
            <icon name={icon} class={classes!(class::MATRIX_KIND, side)} aria-hidden="true" />
        }
    }

    /// One effect's band: what it is, the presses that bypass it and take the
    /// port this line stands for out of the chain, and a press on the band
    /// itself that opens its window.
    fn slot(&self, ctx: &Context<Self>, line: &Line, slot: Slot, axis: RoutingAxis) -> Html {
        let Slot {
            host,
            plugin,
            kind,
            enabled,
            side,
            index,
            joined,
            post_fader,
            hosted_on: _,
        } = slot;

        let link = ctx.link();

        let power = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::TogglePluginEnabled(host, plugin)
        });

        let chain = link.callback(move |e: MouseEvent| {
            e.stop_propagation();
            Msg::ToggleChainPort(host, plugin, side, index)
        });

        let engaged = api::ControlAddress::Plugin {
            host,
            plugin,
            control: api::PluginControl::Enabled,
        };

        let title = self.l10n.msg(
            if enabled {
                "strip-chain-slot-engaged"
            } else {
                "strip-chain-slot-bypassed"
            },
            &args([
                ("effect", self.l10n.text(kind.label()).to_string()),
                (
                    "position",
                    self.l10n
                        .text(if post_fader {
                            "strip-chain-after-fader"
                        } else {
                            "strip-chain-before-fader"
                        })
                        .to_string(),
                ),
            ]),
        );

        html! {
            <run-band
                class={classes!(
                    class::EFFECT,
                    if post_fader { class::POST_FADER } else { class::PRE_FADER },
                    (!enabled).then_some(class::BYPASSED),
                )}
                {title}
                role="button"
                tabindex="0"
                data-test="routing-line-menu"
                oncontextmenu={self.menu_press(ctx, line.end)}
                onclick={link.callback(move |_: MouseEvent| Msg::ShowEffect(host, plugin))}
                onkeydown={press()}
            >
                <InlineToggle
                    class={class::RUN_EFFECT_POWER}
                    test="routing-power"
                    control={engaged.to_string()}
                    pressed={enabled}
                    onclick={power}
                >
                    <icon name="power" />
                </InlineToggle>
                <span class={classes!(class::NAME, class::RUN_EFFECT_NAME)}>{line.label.clone()}</span>
                <InlineToggle
                    test="routing-in-chain"
                    pressed={joined}
                    title={self.l10n.text("routing-in-chain-hint")}
                    onclick={chain}
                >
                    <icon name={if joined { "link" } else { "arrow-turn-down-right" }} />
                </InlineToggle>
                {self.meter(line, axis)}
            </run-band>
        }
    }

    /// **The right button, on the name of the thing a menu belongs to.** There
    /// is no glyph standing for it, so the whole band answers rather than the
    /// word inside it, and the browser's own menu is refused.
    fn menu_press(&self, ctx: &Context<Self>, end: End) -> Callback<MouseEvent> {
        ctx.link().callback(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();

            Msg::LineMenu(Some((
                f64::from(e.client_x()),
                f64::from(e.client_y()),
                end,
            )))
        })
    }

    /// **The right button on a crossing with the machine**, which opens the
    /// crossing's own menu the way a line's name opens the line's.
    fn cell_press(
        &self,
        ctx: &Context<Self>,
        end: Endpoints,
        port: PortId,
        channel: Option<u32>,
    ) -> Callback<MouseEvent> {
        ctx.link().callback(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();

            Msg::CellMenu(Some((
                f64::from(e.client_x()),
                f64::from(e.client_y()),
                RulesFilter::Crossing { port, channel, end },
            )))
        })
    }

    /// The menu of one crossing with the machine: the rules that make or could
    /// make it.
    fn cell_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((x, y, filter)) = self.cell_at else {
            return Html::default();
        };

        let RulesFilter::Crossing { port, end, .. } = filter else {
            return Html::default();
        };

        let link = ctx.link();
        let window = WindowKind::Rules(filter);

        let prompt = match (
            self.global
                .ports()
                .borrow()
                .get(&port)
                .map(|p| p.name.clone()),
            graph_end_name(&self.global, end),
        ) {
            (Some(name), Some(device)) => self
                .l10n
                .msg(
                    "routing-cell-prompt",
                    &args([("device", device), ("name", name)]),
                )
                .to_string(),
            _ => String::new(),
        };

        let open_windows = self.open_windows.clone();

        let onclick = link.batch_callback(move |_: MouseEvent| {
            open_windows.show(window);
            vec![Msg::CellMenu(None)]
        });

        html! {
            <ContextMenu
                icon={window.icon()}
                {prompt}
                at={(x, y)}
                on_close={link.callback(|()| Msg::CellMenu(None))}
            >
                <MenuItem test="routing-cell-rules" {onclick}>
                    <icon name={window.icon()} class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("routing-cell-rules")}</span>
                </MenuItem>
            </ContextMenu>
        }
    }

    /// Whether the desk is already listening on this port.
    fn watched(&self, port: PortId) -> bool {
        self.global
            .configs()
            .borrow()
            .get(&api::MidiWatch::key(api::MidiWatchTarget::Port {
                id: port,
            }))
            .and_then(api::MidiWatch::decode)
            .is_some()
    }

    /// of, and the press that takes it off the desk.
    fn line_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((x, y, end)) = self.line_at else {
            return Html::default();
        };

        let link = ctx.link();

        let owner = match end {
            End::Port(id) => controllers::owner(&self.global, id).map(|(id, _)| id),
            End::Bus(..) | End::Out(..) | End::In(..) | End::Chain(..) | End::Graph(..) => None,
        };

        let removable = owner.is_none() && matches!(end, End::Port(_) | End::Bus(_));

        let open_windows = self.open_windows.clone();

        let name = match end {
            End::Out(host, plugin, _) | End::In(host, plugin, _) => self
                .effect_of(host, plugin)
                .map(|effect| self.effect_name(&effect)),
            End::Chain(host) => end_name(&self.global, End::from_host(host)),
            End::Port(_) | End::Bus(_) | End::Graph(_) => end_name(&self.global, end),
        }
        .unwrap_or_default();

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
            (End::Out(host, plugin, _) | End::In(host, plugin, _), _) => {
                link.batch_callback(move |_: MouseEvent| {
                    vec![Msg::ShowEffect(host, plugin), Msg::LineMenu(None)]
                })
            }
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
            // The chain is the strip's own signal, so its settings are the
            // strip's.
            (End::Chain(host), _) => {
                let target = match host {
                    ChainHost::Port { id } => ConfigTarget::Port(id),
                    ChainHost::Bus { id } => ConfigTarget::Bus(id),
                };

                link.batch_callback(move |_: MouseEvent| {
                    open_windows.edit(target);
                    vec![Msg::LineMenu(None)]
                })
            }
        };

        let only_effect = match end {
            End::Out(host, plugin, _) | End::In(host, plugin, _) => {
                Some(link.batch_callback(move |_: MouseEvent| {
                    vec![Msg::OnlyEffect(host, plugin), Msg::LineMenu(None)]
                }))
            }
            End::Port(_) | End::Bus(_) | End::Chain(_) | End::Graph(_) => None,
        };

        let rules = match end {
            End::Port(id) => Some((
                WindowKind::Rules(RulesFilter::port(id)),
                "routing-line-rules",
            )),
            End::Graph(row) => {
                let node = match row {
                    Endpoints::Node { id } => Some(id),
                    Endpoints::Port { id } => {
                        self.global.graph_ports().borrow().get(&id).map(|p| p.node)
                    }
                };

                node.map(|node| {
                    (
                        WindowKind::Rules(RulesFilter::Device(node)),
                        "routing-line-rules-device",
                    )
                })
            }
            End::Bus(_) | End::Out(..) | End::In(..) | End::Chain(..) => None,
        };

        let rules = rules.map(|(window, key)| {
            let open_windows = self.open_windows.clone();
            let icon = window.icon();

            let onclick = link.batch_callback(move |_: MouseEvent| {
                open_windows.show(window);
                vec![Msg::LineMenu(None)]
            });

            (onclick, self.l10n.text(key), icon)
        });

        let watch = match end {
            End::Graph(row) => {
                let ports = self.global.ports().borrow();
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

                heard_on(&graphs, ports.values(), row).map(|port| {
                    let watched = self.watched(port);

                    let onclick =
                        link.batch_callback(move |_: MouseEvent| vec![Msg::ToggleWatch(port)]);

                    (onclick, watched)
                })
            }
            End::Port(_) | End::Bus(_) | End::Out(..) | End::In(..) | End::Chain(..) => None,
        };

        let inspect = match end {
            End::Graph(row) => published_name(&self.global, row).map(|name| {
                let rule: Rc<str> = Rule::equals("node.name", &name).to_string().into();

                link.batch_callback(move |_: MouseEvent| {
                    vec![Msg::Inspect(rule.clone()), Msg::LineMenu(None)]
                })
            }),
            End::Port(_) | End::Bus(_) | End::Out(..) | End::In(..) | End::Chain(..) => None,
        };

        html! {
            <ContextMenu
                icon={end.icon()}
                prompt={name.clone()}
                at={(x, y)}
                on_close={link.callback(|()| Msg::LineMenu(None))}
            >
                if let Some(onclick) = only_effect {
                    <MenuItem test="routing-only-effect" {onclick}>
                        <icon name="funnel" class={class::MENU_GLYPH} aria-hidden="true" />
                        <span>{self.l10n.text("routing-only-effect")}</span>
                    </MenuItem>
                }

                <MenuItem test="routing-line-config" onclick={settings}>
                    <icon name="cog-6-tooth" class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("routing-line-config")}</span>
                </MenuItem>
                if let Some((onclick, label, icon)) = rules {
                    <MenuItem test="routing-line-rules" {onclick}>
                        <icon name={icon} class={class::MENU_GLYPH} aria-hidden="true" />
                        <span>{label}</span>
                    </MenuItem>
                }
                if let Some((onclick, watched)) = watch {
                    <MenuItem
                        test="routing-watch-midi"
                        title={self.l10n.text("routing-watch-midi")}
                        pressed={watched}
                        {onclick}
                    >
                        <icon
                            name={WindowKind::MidiMonitor(None).icon()} class={class::MENU_GLYPH}
                            aria-hidden="true"
                        />
                        <span>{self.l10n.text(match watched {
                            true => "routing-watch-midi-off",
                            false => "routing-watch-midi-on",
                        })}</span>
                    </MenuItem>
                }
                if let Some(onclick) = inspect {
                    <MenuItem
                        test="routing-inspect"
                        title={self.l10n.text("graph-inspect")}
                        {onclick}
                    >
                        <icon
                            name={WindowKind::Inspector.icon()} class={class::MENU_GLYPH}
                            aria-hidden="true"
                        />
                        <span>{self.l10n.text("routing-line-inspect")}</span>
                    </MenuItem>
                }

                if removable {
                    <MenuItem
                        danger=true
                        test="routing-line-remove"
                        node_ref={self.remove_anchor.clone()}
                        onclick={link.callback(|_: MouseEvent| Msg::ArmRemove(true))}
                    >
                        <icon name="trash" class={classes!(class::MENU_GLYPH, class::DANGER)} aria-hidden="true" />
                        <span>{self.l10n.text("routing-line-remove")}</span>
                    </MenuItem>
                }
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

    /// One of the channel and effect presses.
    fn opener(&self, ctx: &Context<Self>, opener: Opener) -> Html {
        let Opener { what, open, empty } = opener;
        let open = open && !empty;
        let (icon, title) = what.look(open);

        html! {
            <InlineToggle
                test={what.test()}
                pressed={open}
                aria_disabled={empty}
                title={self.l10n.text(if empty { "routing-open-none" } else { title })}
                onclick={(!empty).then(|| {
                    ctx.link().callback(move |_: MouseEvent| Msg::ToggleOpen(what))
                })}
            >
                <icon name={icon} />
            </InlineToggle>
        }
    }

    /// What one effect is called where it is named on its own, away from the
    /// group it belongs to: its kind, and the strip it runs on.
    fn effect_name(&self, effect: &Effect) -> String {
        self.l10n.msg(
            "routing-effect",
            &args([
                ("kind", effect.name.as_str()),
                ("host", effect.host_name.as_str()),
            ]),
        )
    }

    /// Every effect there is, in the order the strips holding them are read
    /// across the desk.
    fn effects(&self) -> Vec<Effect> {
        let plugins = self.global.plugins().borrow();
        let ports = self.global.ports().borrow();
        let buses = self.global.buses().borrow();

        let mut found = Vec::new();

        for (host, chain) in plugins.all() {
            let named = match host {
                ChainHost::Port { id } => ports
                    .get(&id)
                    .map(|p| (p.name.clone(), p.kind.channels(), Some(p.direction))),
                ChainHost::Bus { id } => buses
                    .get(&id)
                    .map(|b| (b.name.clone(), b.kind.channels(), None)),
            };

            let Some((host_name, width, hosted_on)) = named else {
                continue;
            };

            for plugin in chain.iter() {
                found.push(Effect {
                    host,
                    id: plugin.id,
                    kind: plugin.kind,
                    name: plugin.tag(&self.l10n).to_string(),
                    host_name: host_name.clone(),
                    width: plugin.width.resolve(width),
                    chain: width,
                    hosted_on,
                    keys: plugin.keys.clone(),
                    taps: plugin.taps.clone(),
                    ports: plugin.ports,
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

    /// Which kinds of thing one axis of this window is drawing the routes of.
    fn filters(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Html {
        let props = ctx.props();
        let kinds = props.kinds;
        let link = ctx.link();

        let kind = |which: RoutingKind| {
            let shown = kinds.shows(axis, which);

            let hidden = which
                .origin()
                .is_some_and(|origin| !kinds.made(axis, origin));

            let empty = hidden || (matches!(axis, RoutingAxis::To) && !reachable(kinds, which));

            let title = match (hidden, empty) {
                (true, _) => self.l10n.text("routing-origin-hidden"),
                (_, true) => self.l10n.text("routing-unreachable"),
                _ => self.l10n.text(which.key(axis)),
            };

            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleKind(axis, which));

            html! {
                <Toggle
                    class={classes!(
                        class::MATRIX_FILTER,
                        shown.then_some(class::ACTIVE),
                        empty.then_some(class::UNREACHABLE),
                    )}
                    test={which.test(axis)}
                    unreachable={empty}
                    pressed={shown}
                    {title}
                    {onclick}
                >
                    <icon
                        name={which.icon()} class={class::MATRIX_FILTER_ICON}
                        aria-hidden="true"
                    />
                    <span class={class::MATRIX_FILTER_NAME}>
                        {self.l10n.text(which.short_key(axis))}
                    </span>
                </Toggle>
            }
        };

        let signal = |which: RoutingSignal| {
            let carried = match which {
                RoutingSignal::Audio => Signal::Audio,
                RoutingSignal::Midi => Signal::Midi,
            };

            let shown = kinds.carries(axis, carried);
            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleSignal(axis, which));

            html! {
                <Toggle
                    class={classes!(class::MATRIX_FILTER, shown.then_some(class::ACTIVE))}
                    test={which.test(axis)}
                    pressed={shown}
                    title={self.l10n.text(which.key())}
                    {onclick}
                >
                    <icon
                        name={which.icon()} class={class::MATRIX_FILTER_ICON}
                        aria-hidden="true"
                    />
                    <span class={class::MATRIX_FILTER_NAME}>{self.l10n.text(which.short_key())}</span>
                </Toggle>
            }
        };

        let signals = || html! { <>{for RoutingSignal::ALL.into_iter().map(&signal)}</> };

        let origin = |which: RoutingOrigin| {
            let shown = kinds.made(axis, which);
            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleOrigin(axis, which));

            html! {
                <Toggle
                    class={classes!(class::MATRIX_FILTER, shown.then_some(class::ACTIVE))}
                    test={which.test(axis)}
                    pressed={shown}
                    title={self.l10n.text(which.key())}
                    {onclick}
                >
                    <icon
                        name={which.icon()} class={class::MATRIX_FILTER_ICON}
                        aria-hidden="true"
                    />
                    <span class={class::MATRIX_FILTER_NAME}>{self.l10n.text(which.short_key())}</span>
                </Toggle>
            }
        };

        let chip = |name: String, style: Style, glyph: Option<&'static str>, test: &'static str| {
            html! {
                <span
                    class={classes!(class::ENTITY_TAG, glyph.is_some().then_some(class::MATRIX_FILTER_EFFECT))}
                    style={style.port_style()}
                    data-test={test}
                    data-axis={axis.test()}
                    title={name.clone()}
                >
                    if let Some(glyph) = glyph {
                        <icon
                            name={glyph} class={class::MATRIX_FILTER_EFFECT_ICON}
                            aria-hidden="true"
                        />
                        <span class={class::MATRIX_FILTER_EFFECT_NAME}>{name}</span>
                    } else {
                        {name}
                    }
                </span>
            }
        };

        let narrowed_to = self
            .narrowed_name(ctx, axis)
            .map(|(name, style)| chip(name, style, None, "routing-filter-chip"));

        let narrowed_effect = self.effect_narrowed(ctx, axis).map(|(name, glyph, style)| {
            chip(name, style, Some(glyph), "routing-filter-effect-chip")
        });

        let narrowed_chain = self.chain_narrowed(ctx, axis).map(|(name, style)| {
            chip(
                name,
                style,
                Some("puzzle-piece"),
                "routing-filter-chain-chip",
            )
        });

        let narrowed =
            narrowed_to.is_some() || narrowed_effect.is_some() || narrowed_chain.is_some();

        let clear = narrowed.then(|| {
            html! {
                <button
                    type="button"
                    class={classes!(class::MATRIX_FILTER, class::MATRIX_FILTER_ACT)}
                    data-test="routing-clear-filter"
                    data-axis={axis.test()}
                    title={self.l10n.text("window-clear-filter")}
                    onclick={link.callback(move |_: MouseEvent| Msg::Widen(axis))}
                >
                    <icon
                        name="backspace" class={classes!(class::MATRIX_FILTER_ICON, class::MATRIX_FILTER_ACT_ICON)}
                        aria-hidden="true"
                    />
                </button>
            }
        });

        let name = match axis {
            RoutingAxis::From => "matrix-from",
            RoutingAxis::To => "matrix-to",
        };

        html! {
            <div
                class={cluster(Gap::Snug, Justify::Start, Align::Center, true, false)}
                data-test="routing-filters"
                data-axis={axis.test()}
            >
                <span class={class::MATRIX_FILTER_GROUP_NAME}>{self.l10n.text(name)}</span>
                <div class={class::MATRIX_FILTER_SET}>
                    {for RoutingOrigin::ALL.into_iter().map(&origin)}
                </div>
                <div class={class::MATRIX_FILTER_SET}>
                    <span class={class::MATRIX_FILTER_SET_NAME}>
                        {self.l10n.text("routing-show-devices-short")}
                    </span>
                    {signals()}
                </div>
                <div class={class::MATRIX_FILTER_SET}>
                    {for RoutingKind::ALL
                        .into_iter()
                        .filter(|&which| {
                            !matches!(
                                which,
                                RoutingKind::Devices | RoutingKind::Control(Direction::Output)
                            ) && offered(axis, which)
                        })
                        .map(&kind)}
                </div>
                {narrowed_to}
                {narrowed_effect}
                {narrowed_chain}
                {clear}
            </div>
        }
    }

    /// **What this window is showing, on both axes, in one place over the
    /// matrix.** It is the one filter bar in the app that stays centred: the
    /// matrix it stands over is centred too, and the two read as one block.
    /// Everywhere else the bar sits over content left-aligned at the page's
    /// inset and is left-aligned with it.
    fn filter_bar(&self, ctx: &Context<Self>) -> Html {
        html! {
            <section class={classes!(plinth::panel(PanelGround::Bare, false, true), plinth::class::SMALL)} data-test="routing-filter-bar">
                {self.filters(ctx, RoutingAxis::From)}
                {self.filters(ctx, RoutingAxis::To)}
            </section>
        }
    }

    /// **What this axis is narrowed to, and the colour to draw it in.**
    fn narrowed_name(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Option<(String, Style)> {
        match ctx.props().end(axis) {
            RoutingEnd::All => None,
            RoutingEnd::Port(id) => {
                let ports = self.global.ports().borrow();
                let port = ports.get(&id)?;
                Some((port.name.clone(), port.style))
            }
            RoutingEnd::Bus(id) => {
                let buses = self.global.buses().borrow();
                let bus = buses.get(&id)?;
                Some((bus.name.clone(), bus.style))
            }
            RoutingEnd::Device(id) => {
                let nodes_ref = self.global.graph_nodes().borrow();
                let node = nodes_ref.get(&id)?;
                let published = node.name().unwrap_or_default();
                Some((
                    nodes::label(&self.global, published, &node.label()),
                    Style::EMPTY,
                ))
            }
        }
    }

    /// The strip whose chain this window is narrowed to, on an axis that opens
    /// its effects, as [`Routing::effect_narrowed`] names one effect.
    fn chain_narrowed(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Option<(String, Style)> {
        let props = ctx.props();
        let host = props
            .filter_chain
            .filter(|_| props.filter_effect.is_none())?;

        if !self.showing_effects(ctx, host, axis, Some(host)) {
            return None;
        }

        match host {
            ChainHost::Port { id } => {
                let ports = self.global.ports().borrow();
                let port = ports.get(&id)?;
                Some((port.name.clone(), port.style))
            }
            ChainHost::Bus { id } => {
                let buses = self.global.buses().borrow();
                let bus = buses.get(&id)?;
                Some((bus.name.clone(), bus.style))
            }
        }
    }

    /// The effect this window is narrowed to, on an axis that opens its ports:
    /// what the effect is called on its own, the glyph its kind is known by, and
    /// the colour of the strip it runs on. An axis the narrowing leaves shut
    /// names nothing, so the chip and the matrix say the same thing.
    fn effect_narrowed(
        &self,
        ctx: &Context<Self>,
        axis: RoutingAxis,
    ) -> Option<(String, &'static str, Style)> {
        let only = ctx.props().filter_effect?;
        let (host, plugin) = only;

        if !self.showing_effects(ctx, host, axis, Some(host)) {
            return None;
        }

        let effect = self.effect_of(host, plugin)?;

        let style = match host {
            ChainHost::Port { id } => self.global.ports().borrow().get(&id).map(|port| port.style),
            ChainHost::Bus { id } => self.global.buses().borrow().get(&id).map(|bus| bus.style),
        };

        Some((
            self.effect_name(&effect),
            plugin_icon(effect.kind),
            style.unwrap_or(Style::EMPTY),
        ))
    }

    /// The word one axis of the grid is read by, at the head of that axis.
    fn axis_word(&self, axis: RoutingAxis) -> Html {
        let (key, class, style, turned) = match axis {
            RoutingAxis::From => (
                "matrix-from",
                class::MATRIX_AXIS_SIDE,
                "grid-column: 1 / 3;",
                None,
            ),
            RoutingAxis::To => (
                "matrix-to",
                class::MATRIX_AXIS_COL,
                "grid-row: span 2;",
                Some(class::TURNED),
            ),
        };

        html! {
            <section
                class={classes!(class::MATRIX_CELL, class::MATRIX_AXIS_CELL, class)}
                {style}
                data-test="routing-axis"
                data-axis={axis.test()}
            >
                <span class={classes!(class::MATRIX_AXIS, turned)}>{self.l10n.text(key)}</span>
            </section>
        }
    }

    /// Where the next line on one axis will stand.
    fn add_ghost(&self, ctx: &Context<Self>, axis: RoutingAxis) -> Html {
        let link = ctx.link();

        let (class, test, hint, style) = match axis {
            RoutingAxis::From => (
                "livemix-matrix-cell livemix-matrix-name livemix-matrix-ghost",
                "routing-add-from",
                self.l10n.text("routing-add-input"),
                "grid-column: 1 / 4;",
            ),
            RoutingAxis::To => (
                "livemix-matrix-cell matrix-col livemix-matrix-ghost",
                "routing-add-to",
                self.l10n.text("routing-add-output"),
                "grid-row: span 3;",
            ),
        };

        html! {
            <button
                type="button"
                class={class}
                {style}
                data-test={test}
                title={hint}
                onclick={link.callback(move |e: MouseEvent| {
                    Msg::AddMenu(Some((e.client_x() as f64, e.client_y() as f64, axis)))
                })}
            >
                <icon name="plus" />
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
                <MenuItem
                    test="routing-add-port"
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::AddPort(direction, api::Signal::Audio)
                    })}
                >
                    <icon name="plus" class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{port}</span>
                </MenuItem>
                <MenuItem
                    test="routing-add-midi"
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::AddPort(direction, api::Signal::Midi)
                    })}
                >
                    <icon name="plus" class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("routing-add-midi")}</span>
                </MenuItem>
                <MenuItem
                    test="routing-add-bus"
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::AddBus(api::Signal::Audio)
                    })}
                >
                    <icon name="plus" class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("routing-add-bus")}</span>
                </MenuItem>
                <MenuItem
                    test="routing-add-midi-bus"
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::AddBus(api::Signal::Midi)
                    })}
                >
                    <icon name="plus" class={class::MENU_GLYPH} aria-hidden="true" />
                    <span>{self.l10n.text("routing-add-midi-bus")}</span>
                </MenuItem>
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
    use std::collections::{BTreeMap, HashMap};

    use api::{
        BusId, ChainHost, Channel, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort,
        Insertion, Kind, PluginId, Polarity, PortId, Props, Rule, Signal, Style,
    };

    use super::{
        Cell, Crossing, End, Graphs, Line, SampleSource, chain_carries_midi, ever_reachable,
        heard_on, offered, reachable, reaches, showing,
    };
    use crate::components::graph::Endpoints;
    use crate::state::{Fader, GraphLink, Port};
    use crate::ui::{RoutingAxis, RoutingKind, RoutingKinds, RoutingOrigin};

    /// One of this desk's ports, as the browser holds it.
    fn desk_port(id: u64, direction: Direction, signal: Signal) -> Port {
        Port {
            direction,
            id: PortId::new(id),
            order: 0,
            name: String::new(),
            channel: Channel::default(),
            kind: if signal.is_midi() {
                Kind::None
            } else {
                Kind::Mono
            },
            midi_enabled: signal.is_midi(),
            carries: api::Carries::of(signal),
            style: Style::default(),
            controllers: Vec::new(),
            analyze: false,
            meter: Insertion::PostFaderEffects,
            trim: 1.0,
            output_gain: 1.0,
            output_delay: 0,
            report_latency: None,
            auto_output_delay: false,
            polarity: Polarity::default(),
            balance: 0.0,
            monitor: false,
            connected: true,
            disconnectable: false,
            record: false,
            desktop: false,
            device: false,
            app_hold: api::AppHold::Suggest,
            fader: Fader::default(),
            width: api::STRIP_UNITS,
            layout: None,
            outputs: HashMap::new(),
        }
    }

    fn one_device_meets_the_opposite_axis(direction: Direction, axis: RoutingAxis) {
        let node_id = GlobalId::new(10);
        let port_id = GlobalId::new(11);
        let nodes = BTreeMap::from([(
            node_id,
            GraphNode {
                id: node_id,
                props: Props::new(),
            },
        )]);
        let ports = BTreeMap::from([(
            port_id,
            GraphPort {
                id: port_id,
                node: node_id,
                direction,
                props: Props::new(),
            },
        )]);
        let links = BTreeMap::new();
        let foreign = HashMap::new();
        let mut graphs = Graphs {
            nodes: &nodes,
            ports: &ports,
            links: &links,
            foreign: &foreign,
        };

        assert!(graphs.meets(axis));
        assert!(!graphs.meets(axis.opposite()));

        let empty_nodes = BTreeMap::new();
        graphs.nodes = &empty_nodes;
        assert!(!graphs.meets(axis), "an orphan graph port is not a device");

        let empty_ports = BTreeMap::new();
        graphs.nodes = &nodes;
        graphs.ports = &empty_ports;
        assert!(
            !graphs.meets(axis),
            "a device without ports meets neither axis"
        );
        assert!(!graphs.meets(axis.opposite()));
    }

    #[test]
    fn a_source_only_device_exposes_input_destinations() {
        one_device_meets_the_opposite_axis(Direction::Output, RoutingAxis::To);
    }

    #[test]
    fn a_sink_only_device_exposes_output_sources() {
        one_device_meets_the_opposite_axis(Direction::Input, RoutingAxis::From);
    }

    /// **A device line answers with the desk port its traffic arrives on**,
    /// which is what a watch opened from that line has to listen to.
    #[test]
    fn a_device_line_is_heard_on_the_port_it_is_wired_to() {
        let node_id = GlobalId::new(10);
        let out_id = GlobalId::new(11);

        let mut node_props = Props::new();
        node_props.insert("node.name", "Minilab3");

        let nodes = BTreeMap::from([(
            node_id,
            GraphNode {
                id: node_id,
                props: node_props,
            },
        )]);

        let mut port_props = Props::new();
        port_props.insert("port.alias", "Minilab3:MIDI");

        let graph_ports = BTreeMap::from([(
            out_id,
            GraphPort {
                id: out_id,
                node: node_id,
                direction: Direction::Output,
                props: port_props,
            },
        )]);

        let midi_in = PortId::new(1);

        let links = BTreeMap::from([(
            GraphLinkId::new(1),
            GraphLink {
                port: midi_in,
                target: api::LinkTarget::Port { channel: 0 },
                direction: api::Direction::Input,
                rule: Rule::equals("node.name", "Minilab3"),
                enabled: true,
                exclusive: false,
                failed: false,
                links_itself: false,
                also_linked: Vec::new(),
                seen: 0,
            },
        )]);

        let foreign = HashMap::new();

        let graphs = Graphs {
            nodes: &nodes,
            ports: &graph_ports,
            links: &links,
            foreign: &foreign,
        };

        let ports = [
            desk_port(2, Direction::Input, Signal::Audio),
            desk_port(3, Direction::Output, Signal::Midi),
            desk_port(1, Direction::Input, Signal::Midi),
        ];

        let row = Endpoints::Node { id: node_id };

        assert_eq!(heard_on(&graphs, ports.iter(), row), Some(midi_in));

        assert_eq!(
            heard_on(&graphs, ports.iter(), Endpoints::Port { id: out_id }),
            Some(midi_in)
        );

        let bare = BTreeMap::new();

        let unwired = Graphs {
            nodes: &nodes,
            ports: &graph_ports,
            links: &bare,
            foreign: &foreign,
        };

        assert_eq!(heard_on(&unwired, ports.iter(), row), None);

        let audio_only = [desk_port(2, Direction::Input, Signal::Audio)];
        assert_eq!(heard_on(&graphs, audio_only.iter(), row), None);
    }

    /// A bar with these kinds shown on the rows and the rest turned off. Every
    /// switch starts on, so the narrowing is written as what was pressed away.
    /// Only the switch the bar offers is pressed: a controller's two sides share
    /// one answer, and pressing both would toggle it twice.
    fn rows(shown: &[RoutingKind]) -> RoutingKinds {
        RoutingKind::ALL
            .into_iter()
            .filter(|kind| !matches!(kind, RoutingKind::Control(Direction::Output)))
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

    /// **An effect's output crosses a later effect's input as a feed in its own
    /// chain and nowhere else.** Which of the two runs first is the chain's to
    /// say and is decided where the cell is drawn, so both ways round are a
    /// feed here; another chain's effect is void.
    #[test]
    fn an_effects_output_feeds_an_input_in_its_own_chain_only() {
        let host = ChainHost::Port { id: PortId::new(1) };
        let other = ChainHost::Port { id: PortId::new(2) };
        let (reverb, compressor) = (PluginId::new(10), PluginId::new(11));

        let wet = line(End::Out(host, reverb, 2), None);
        let key = line(End::In(host, compressor, 1), None);

        assert!(matches!(
            why(&wet, &key),
            Ok(Cell::Feed {
                source,
                output: 2,
                plugin,
                input: 1,
                ..
            }) if source == reverb && plugin == compressor
        ));

        assert_eq!(
            why(&wet, &line(End::In(other, compressor, 1), None)),
            Err("routing-void-feed-across")
        );
    }

    fn device() -> Line {
        line(
            End::Graph(Endpoints::Node {
                id: GlobalId::new(7),
            }),
            None,
        )
    }

    fn bus() -> Line {
        line(End::Bus(BusId::new(1)), None)
    }

    /// The same line carrying the other signal, which is the only field the
    /// signal rule reads.
    fn midi(mut line: Line) -> Line {
        line.signal = Signal::Midi;
        line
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

    #[test]
    fn a_midi_endpoint_after_stereo_audio_targets_its_own_graph_channel() {
        let mut input = midi(port(1, Direction::Input));
        input.channel = Some(2);

        assert!(matches!(
            why(&midi(device()), &input),
            Ok(Cell::Link {
                channel: Some(2),
                ..
            })
        ));
        assert_eq!(why(&device(), &input), Err("routing-void-signal"));

        let mut output = midi(port(2, Direction::Output));
        output.channel = Some(1);
        assert!(matches!(
            why(&output, &midi(device())),
            Ok(Cell::Link {
                channel: Some(1),
                ..
            })
        ));
        assert!(matches!(
            why(&input, &output),
            Ok(Cell::Direct {
                from: None,
                to: None,
                ..
            })
        ));
        assert!(matches!(
            why(&input, &bus()),
            Ok(Cell::Input {
                from: None,
                to: None,
                ..
            })
        ));
    }

    /// **A synthesizer's notes input is fed by the chain it stands in.** The
    /// pairing that has to work is the bus's chain against the plugin's MIDI
    /// input, whole-end on both sides because a MIDI endpoint has no channels
    /// to open out; and the pairing that must not is a keyboard straight into
    /// that input, which would resolve as a detector key and deliver nothing.
    #[test]
    fn a_notes_input_is_wired_from_the_chain_and_never_from_a_port() {
        let host = ChainHost::Bus { id: BusId::new(1) };
        let plugin = PluginId::new(5);

        let chain = midi(line(End::Chain(host), None));
        let notes = midi(line(End::In(host, plugin, 1), None));

        assert!(matches!(
            why(&chain, &notes),
            Ok(Cell::Chain {
                side: Direction::Input,
                index: 1,
                from: None,
                to: None,
                ..
            })
        ));

        assert_eq!(
            why(&midi(port(1, Direction::Input)), &notes),
            Err("routing-void-notes-key")
        );

        // The audio input beside it is still a key from a port, and the chain
        // still reaches it: declaring the notes endpoint took nothing away.
        let audio = line(End::In(host, plugin, 0), None);

        assert!(matches!(
            why(&port(1, Direction::Input), &audio),
            Ok(Cell::Key { input: 0, .. })
        ));

        assert!(matches!(
            why(&line(End::Chain(host), None), &audio),
            Ok(Cell::Chain {
                side: Direction::Input,
                index: 0,
                ..
            })
        ));
    }

    /// **A bus always carries a MIDI endpoint; a port carries one only where it
    /// is itself MIDI-enabled and has an audio width to sound through.** A
    /// MIDI-enabled port with no audio width would offer a route nothing could
    /// ever be delivered through, which is why width alone, or `midi_enabled`
    /// alone, is not enough.
    #[test]
    fn a_ports_chain_carries_midi_only_with_an_audio_width_and_midi_enabled() {
        let port = ChainHost::Port { id: PortId::new(3) };

        assert!(
            !chain_carries_midi(port, 0, true),
            "a MIDI-enabled port with no audio width offered an endpoint nothing could sound through"
        );
        assert!(
            !chain_carries_midi(port, 2, false),
            "a port with an audio width but MIDI disabled offered an endpoint it has no messages for"
        );
        assert!(
            chain_carries_midi(port, 2, true),
            "a MIDI-enabled port with an audio width did not offer its endpoint"
        );

        let bus = ChainHost::Bus { id: BusId::new(1) };
        assert!(
            chain_carries_midi(bus, 0, false),
            "a bus did not offer its endpoint, though a bus always merges events"
        );
    }

    /// **A port's chain feeds a notes input on the same footing as a bus's**,
    /// once the port's own chain actually carries a MIDI endpoint -
    /// `chain_lines` draws one exactly where [`chain_carries_midi`] says to.
    /// Without that endpoint the crossing is a plain signal mismatch, the same
    /// void a bus with nothing wired into it would give.
    #[test]
    fn a_ports_chain_feeds_a_notes_input_once_it_carries_midi() {
        let host = ChainHost::Port { id: PortId::new(3) };
        let plugin = PluginId::new(5);

        let chain = midi(line(End::Chain(host), None));
        let notes = midi(line(End::In(host, plugin, 1), None));

        assert!(matches!(
            why(&chain, &notes),
            Ok(Cell::Chain {
                side: Direction::Input,
                index: 1,
                from: None,
                to: None,
                ..
            })
        ));

        let silent = line(End::Chain(host), None);
        assert_eq!(why(&silent, &notes), Err("routing-void-signal"));
    }

    #[test]
    fn a_mixed_channels_wiring_press_offers_audio_and_midi_devices() {
        let filter = crate::components::strip::Wired::Port(Direction::Input, PortId::new(1))
            .matrix(
                RoutingAxis::To,
                api::Carries::configured(Kind::Stereo, true),
            );
        let seed = filter.seed.expect("wiring seeds its device filters");

        assert!(seed.from.devices);
        assert!(seed.from.audio);
        assert!(seed.from.midi);
        assert_eq!(filter.to, crate::ui::RoutingEnd::Port(PortId::new(1)));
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

    /// **A bus takes either signal and gives back either**, which is what makes
    /// a MIDI channel reachable on a desk whose buses were all made as audio.
    /// Both directions, because MIDI that can be sent into a bus and never
    /// delivered out of one has not gone anywhere.
    #[test]
    fn a_bus_crosses_both_signals() {
        assert!(matches!(
            why(&midi(port(1, Direction::Input)), &bus()),
            Ok(Cell::Input { .. })
        ));

        assert!(matches!(
            why(&port(1, Direction::Input), &midi(bus())),
            Ok(Cell::Input { .. })
        ));

        assert!(matches!(
            why(&midi(bus()), &port(2, Direction::Output)),
            Ok(Cell::Output { .. })
        ));

        assert!(matches!(
            why(&bus(), &midi(port(2, Direction::Output))),
            Ok(Cell::Output { .. })
        ));
    }

    /// **And nothing else does**, because every other end of this matrix is a
    /// port with one negotiated format. A direct out is the pairing the user
    /// meets: two wires and nothing in between to hold both, so it stays void
    /// and keeps the reason worth reading.
    #[test]
    fn two_wires_carrying_different_signals_still_do_not_join() {
        assert_eq!(
            why(
                &midi(port(1, Direction::Input)),
                &port(2, Direction::Output)
            ),
            Err("routing-void-signal")
        );

        assert_eq!(
            why(
                &port(1, Direction::Input),
                &midi(port(2, Direction::Output))
            ),
            Err("routing-void-signal")
        );

        assert_eq!(
            why(&midi(device()), &port(1, Direction::Input)),
            Err("routing-void-signal")
        );

        assert_eq!(
            why(&port(2, Direction::Output), &midi(device())),
            Err("routing-void-signal")
        );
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

        assert!(reaches(RoutingKind::Devices, ear));

        assert!(reaches(mouth, RoutingKind::Devices));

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

    /// **Turning off what livemix supplies takes this desk with it**, which is
    /// the whole of what the origin run means: every end but a device is
    /// livemix's own, so nothing but the device run is left standing. The device
    /// run answers a node at a time and so is not decided here at all.
    #[test]
    fn hiding_what_livemix_supplies_takes_the_desk_with_it() {
        let kinds =
            RoutingKinds::default().toggled_origin(RoutingAxis::From, RoutingOrigin::Internal);

        for kind in RoutingKind::ALL {
            assert_eq!(
                showing(kinds, RoutingAxis::From, kind),
                kind == RoutingKind::Devices,
                "{kind:?} with what livemix supplies hidden"
            );

            assert!(
                kinds.shows(RoutingAxis::From, kind),
                "{kind:?} lost the answer the user set"
            );
        }

        assert!(
            showing(kinds, RoutingAxis::To, RoutingKind::Buses),
            "the other side went with it"
        );
    }

    /// **Hiding what came from outside leaves the desk alone**, which is the
    /// direction a person presses far more often.
    #[test]
    fn hiding_what_came_from_outside_leaves_the_desk_alone() {
        let kinds =
            RoutingKinds::default().toggled_origin(RoutingAxis::From, RoutingOrigin::External);

        for kind in RoutingKind::ALL {
            assert!(
                showing(kinds, RoutingAxis::From, kind),
                "{kind:?} went with the hardware"
            );
        }
    }

    /// `Ctrl` names both of a controller's ports, so pressing it takes the one
    /// heard from and the one written to off the rows together.
    #[test]
    fn one_switch_governs_both_of_a_controllers_sides() {
        let ear = RoutingKind::Control(Direction::Input);
        let mouth = RoutingKind::Control(Direction::Output);

        let kinds = RoutingKinds::default().toggled(RoutingAxis::From, ear);

        assert!(!kinds.shows(RoutingAxis::From, ear));
        assert!(!kinds.shows(RoutingAxis::From, mouth), "the feedback side");
    }

    /// Rows narrowed to nothing reach nothing, which is a bar of disabled
    /// switches rather than a bar that has gone.
    #[test]
    fn empty_rows_reach_nothing() {
        assert!(columns(rows(&[])).is_empty());
    }
}
