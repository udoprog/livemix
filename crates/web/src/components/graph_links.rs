use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use api::{
    AudioBackendKind, ChainHost, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, PortId,
    Rule, Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, SampleSource, Toggle, controllers};
use crate::l10n::{L10n, args};
use crate::state::{Change, GraphLink, Listener};
use crate::ui::{ContextMenu, GraphFilter, OpenWindows, Opened, RulesFilter, WindowKind};

/// A row in the matrix: one port out in the graph, and the node that owns it.
///
/// One row per *port*, not per name. Two identical devices publish the same
/// `node.name` and the same `port.name`, and used to collapse into one row
/// because a link named exactly that pair and reached both. A link is a rule
/// now, and a rule can tell them apart (by `object.path`, by which card they
/// are on), so a row that stood for both would be a row whose tick was true
/// of one of them and a guess about the other.
struct Endpoint<'a> {
    port: &'a GraphPort,
    node: &'a GraphNode,
}

impl Endpoint<'_> {
    /// The rule a press on an empty cell writes: this port, of this node, and
    /// nothing else.
    ///
    /// Written in names rather than in the ids that are to hand, because the
    /// ids are this session's and the link outlives it. It is also the rule
    /// somebody would have typed, which matters when they open it to widen it.
    fn exact(&self) -> Option<Rule> {
        Some(Rule::all([
            Rule::equals("node.name", self.node.name()?),
            Rule::equals("port.name", self.port.name()?),
        ]))
    }
}

/// What one cell of the matrix currently says: the first link on this channel
/// whose rule reaches this endpoint.
///
/// Exact when the rule is the one a press here would have written, which is
/// what decides whether a press can take it away again.
///
/// **Asked in one place and answered twice**: once as the grid is drawn, to say
/// what the cell looks like, and once when a press arrives, to say what it
/// does. A press used to carry the answer with it, which meant every cell of
/// the grid cloned a `Rule` on every render so that one of them might eventually
/// be pressed. Reading it again on the press is also the more honest of the two:
/// what a cell said when it was drawn is not necessarily true by the time it is
/// pressed.
fn cell_at(
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    endpoint: &Endpoint<'_>,
    port: PortId,
    channel: u32,
) -> Cell {
    // What a rule is asked about: this port's properties over its node's, which
    // is the same question the server answers when it decides what to connect.
    let props = endpoint.port.matched(endpoint.node);
    let exact = endpoint.exact();

    let mut cell = Cell::Open;

    for (&id, gl) in graph_links.iter() {
        if gl.port != port || gl.channel != channel || !gl.rule.is_match(&props) {
            continue;
        }

        // An exact match is the most specific thing that can be said about this
        // cell, so nothing later can improve on it.
        if exact.as_ref() == Some(&gl.rule) {
            return Cell::Exact(id);
        }

        cell = Cell::ByRule(id);
    }

    // Only where no rule answered for the cell. A rule and a hand-made link on
    // one pairing is a state the reconciler is already in the middle of ending
    // — it takes the hand-made one down as it makes the rule's own — so drawing
    // the question mark there would be offering to adopt something that is
    // going anyway.
    if let (Cell::Open, true) = (
        cell,
        foreign.contains_key(&(port, channel, endpoint.port.id)),
    ) {
        return Cell::Foreign;
    }

    cell
}

/// What one cell says over everything it covers: every port of the row against
/// every channel of the column, either of which may be a whole thing that has
/// not been opened out.
///
/// **Most specific, not most common.** The states are not equal answers: a
/// pairing held by a rule that names more than this port is the one thing a
/// press here must not quietly change, so it outranks everything and the press
/// opens the rules window. An exact link outranks a hand-made one for the same
/// reason a tick outranks a question mark: it is what livemix itself put there,
/// and it is what a press can take away again.
fn cell_over(
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    endpoints: &[Endpoint<'_>],
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Cell {
    let mut out = Cell::Open;

    for endpoint in endpoints {
        for channel in span(channel, channels) {
            out = match (out, cell_at(graph_links, foreign, endpoint, port, channel)) {
                (Cell::ByRule(id), _) | (_, Cell::ByRule(id)) => Cell::ByRule(id),
                (Cell::Exact(id), _) | (_, Cell::Exact(id)) => Cell::Exact(id),
                (Cell::Foreign, _) | (_, Cell::Foreign) => Cell::Foreign,
                (Cell::Open, Cell::Open) => Cell::Open,
            };
        }
    }

    out
}

/// Whether the natural fold joins the `from`th of `n` ports to the `to`th of
/// `m` channels.
///
/// **[`api::ChannelMap::fold`]'s own rule, said without its two-channel cap.**
/// A mono source reaches every destination channel, a mono destination takes
/// every source, and otherwise they line up one to one — which is what the
/// mixer does before a map is set on a link, and so what "wire these two
/// together" already means everywhere else in livemix. It cannot be that map:
/// `MAX_CHANNELS` is two, where a node out in the graph publishes as many ports
/// as it likes.
///
/// A device wider than the strip it is aimed at therefore lands its first
/// channels and leaves the rest, which is the honest answer for a pairing
/// nobody has been precise about: opening either side is how it is said
/// exactly.
fn folds(from: usize, n: usize, to: usize, m: usize) -> bool {
    n == 1 || m == 1 || from == to
}

/// The graph ports one row covers, in the order the matrix draws them.
///
/// **The same order the rows are sorted in**, which is what makes the fold mean
/// anything: a node's ports are paired against a strip's channels by where they
/// stand, so the pairing a press writes is the one somebody reading the matrix
/// would draw with a finger. See the sort in [`GraphLinks::view`].
fn endpoints<'a>(
    graph_ports: &'a BTreeMap<GlobalId, GraphPort>,
    graph_nodes: &'a BTreeMap<GlobalId, GraphNode>,
    row: Endpoints,
    direction: Direction,
) -> Vec<Endpoint<'a>> {
    match row {
        Endpoints::Port(id) => {
            let Some(port) = graph_ports.get(&id) else {
                return Vec::new();
            };

            let Some(node) = graph_nodes.get(&port.node) else {
                return Vec::new();
            };

            vec![Endpoint { port, node }]
        }
        Endpoints::Node(id) => {
            let Some(node) = graph_nodes.get(&id) else {
                return Vec::new();
            };

            // The side this window wires to, which is the opposite of its own:
            // a livemix input captures from external outputs. The row was drawn
            // from exactly this set, so the press acts on exactly what is on
            // screen.
            let wanted = direction.opposite();

            let mut ports = graph_ports
                .values()
                .filter(|port| port.node == id && port.direction == wanted)
                .map(|port| Endpoint { port, node })
                .collect::<Vec<_>>();

            ports.sort_by_key(|endpoint| endpoint.port.label());
            ports
        }
    }
}

/// How many links are written on one channel of one livemix port.
///
/// **Links, not endpoints.** One rule reaching five devices is one thing
/// somebody wrote and should read as one; five rules each reaching one are five
/// patching attempts that each left something behind, which is the state this is
/// here to show. Summing several sources into a channel is a real thing to want,
/// so the count is shown rather than warned about — what was missing was any
/// sign at all that a channel carries more than one thing.
fn carried(graph_links: &BTreeMap<GraphLinkId, GraphLink>, port: PortId, channel: u32) -> usize {
    graph_links
        .values()
        .filter(|gl| gl.port == port && gl.channel == channel)
        .count()
}

/// The colour one run of rows is drawn in — a node's ports, or a backend's
/// nodes — as the property every name cell in a matrix is shaded from.
///
/// A node out in the graph has no colour anybody chose, so it is given one from
/// its name: the same device is the same colour between runs, where its id is
/// this session's. It is what tells one run of ports from the next in a window
/// where the names alone are `playback_FL`, `playback_FR`, `capture_FL`. A
/// backend's run is shaded the same way and from the same names, so the two
/// levels of grouping read as one thing rather than two conventions.
///
/// **Opaque, and dark enough to be a background.** It shades the cells naming
/// the ports and nothing else: the ticks are the matrix, and a wash across those
/// is a colour laid over the one thing being read. Opaque because the seams
/// between a run's cells are painted by overlapping shadows of this very colour,
/// and translucency turns each overlap into a shade of its own.
fn node_color(node_name: &str) -> String {
    // FNV-1a hash of the name folded into a hue.
    let mut h: u32 = 2166136261;

    for b in node_name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }

    let hue = h % 360;
    format!("--port-color: hsl({hue}, 38%, 24%);")
}

/// Which backend's run a row belongs to: where that run stands, and the name it
/// stands under.
///
/// **Sorted in [`AudioBackendKind::ALL`] order rather than alphabetically**, so
/// the backends come out in the order they are preferred in — which is the order
/// somebody reading a settings page has already seen them in. A name this build
/// has never heard of follows all of them, since it was written by a newer
/// livemix and there is nothing better to say about where it belongs, and a node
/// carrying no name at all is last: it predates the key, so nobody said.
///
/// Read off [`GraphNode::backend`] rather than the parsed kind alone, because two
/// names this build cannot resolve are still two different backends and must not
/// be folded into one run.
fn backend_group(node: &GraphNode) -> (usize, &str) {
    let Some(name) = node.backend() else {
        return (AudioBackendKind::ALL.len() + 1, "");
    };

    let at = match node.backend_kind() {
        Some(kind) => AudioBackendKind::ALL
            .iter()
            .position(|&k| k == kind)
            .unwrap_or(AudioBackendKind::ALL.len()),
        None => AudioBackendKind::ALL.len(),
    };

    (at, name)
}

/// A column in a matrix: one channel of one livemix port, with its label and
/// the colours that port is drawn with. A stereo port contributes a column per
/// channel, so each side can be patched independently.
///
/// It carries what the *port* is called as well as which channel this is,
/// because the two are said in two places: the name stands once over the run of
/// channels it belongs to, and each column under it says only which of them it
/// is. See `.matrix-group-head`, and `components/routing.rs`, which groups both
/// of its axes the same way.
struct Column {
    /// The controller that owns this port, where one does. Such a column is
    /// drawn as the controller: its name, its colour, and its own pair of
    /// meters in place of the port's single bar.
    controller: Option<api::ControllerId>,
    port: PortId,
    /// Which channel of the port this stands for, or `None` for the whole of a
    /// port that has not been opened out.
    ///
    /// **A port is one column until it is opened**, exactly as a thing on an
    /// axis of the routing matrix is one line until it is: a desk of stereo
    /// ports was a patchbay with twice as many columns as it had strips, and
    /// wiring a stereo device into one of them was two presses in two columns
    /// that are only ever pressed together. See [`Opened`].
    channel: Option<u32>,
    /// What this column is called: which channel of the port it is, or the
    /// port's own name where it stands for the whole of it.
    label: String,
    /// What the port is called, which the head over an opened run says.
    name: String,
    /// How many channels the port has, and so how far that head reaches and how
    /// many links a press on a collapsed column writes.
    channels: usize,
    style: Style,
}

/// The channels one column covers: the one it names, or the whole of the port
/// where it has not been opened out.
///
/// The same answer the routing matrix's own `span` gives, for the same reason:
/// a collapsed line stands for every channel under it, whether it is being read
/// or pressed.
fn span(channel: Option<u32>, channels: usize) -> std::ops::Range<u32> {
    match channel {
        Some(channel) => channel..channel + 1,
        None => 0..channels as u32,
    }
}

/// What one row of the matrix stands for.
///
/// **A node is one row until it is opened**, the way one of livemix's own ports
/// is one column until it is: a machine of stereo devices was a matrix as many
/// rows deep as it had endpoints, on the axis that is usually the longer of the
/// two, and patching a stereo device into a strip was two presses in two rows
/// that are only ever pressed together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Endpoints {
    /// One port out in the graph, by the id the daemon gave it.
    Port(GlobalId),
    /// Every port one node publishes on this side, which is what a row that has
    /// not been opened out stands for. Named by the node rather than by the
    /// ports it holds, since what the row *is* is the node: which ports that
    /// comes to is the model's answer when the press arrives.
    Node(GlobalId),
}

/// What a press on a cell turns out to mean, once the model has been asked.
///
/// Named so that the borrows the question needed are let go of before the answer
/// is acted on: every one of these writes to the model.
enum Action {
    /// Every link the press takes away, which is one per channel the column
    /// covers: a collapsed run is unwired as one thing, exactly as it is wired
    /// as one thing.
    Remove(Vec<GraphLinkId>),
    Show(GraphLinkId),
    /// Every link the press writes: the rule naming one port out in the graph,
    /// and the channel of livemix's own port it is written on. One per pairing
    /// the natural fold makes across the rectangle; see [`folds`].
    Add(Vec<(Rule, u32)>),
}

/// What a cell in the matrix currently says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    /// Nothing links this channel to this port. A press writes the exact rule.
    Open,
    /// Wired, but by somebody else — a patchbay, `pw-link`, a session manager
    /// putting a device back. Livemix has no rule saying so, which is why it is
    /// a third state and not a tick: nothing here survives the far end being
    /// unplugged, and livemix will not put it back.
    ///
    /// A press **adopts** it: the exact rule is written, and the reconciler
    /// takes the hand-made link down as it makes the rule's own. So the way out
    /// of this state is the same press that makes an empty cell, which is the
    /// point — what a rule is for is not having to make this link again.
    Foreign,
    /// Linked by a rule that names this port and nothing else, so a press can
    /// take it away again.
    Exact(GraphLinkId),
    /// Linked by a rule that names more than this port. A press opens the rules
    /// window rather than quietly deleting or narrowing what somebody wrote.
    ByRule(GraphLinkId),
}

pub(crate) enum Msg {
    /// Show all signals on the external side, or only one kind.
    Signals(SignalKind),
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Something this component reads moved.
    Changed,
    /// A press on one cell of the matrix, which names the two ends it joins and
    /// nothing about what it would do.
    ///
    /// What it does is worked out here (see [`cell_at`]): an empty cell writes
    /// the exact rule, a cell held by that rule takes it away again, and a cell
    /// held by a wider one opens the rules window rather than quietly deleting
    /// or narrowing what somebody wrote.
    Cell {
        /// The livemix port the column stands for, and which channel of it —
        /// or the whole of it, where the column has not been opened out. A
        /// press on a collapsed column is a press on every channel under it.
        port: PortId,
        channel: Option<u32>,
        /// What the row stands for: one port out in the graph, or the whole of
        /// a node that has not been opened out.
        row: Endpoints,
    },
    /// Narrow this window to one of livemix's own ports.
    Filter(PortId),
    /// Open the inspector on whatever a rule catches, which for a row of this
    /// matrix is the one device it names.
    Inspect(Rc<str>),
    /// Open one port out into its channels, or put them back.
    ///
    /// Reported up rather than kept here, like everything else a window is
    /// showing: the layout is the session's, so a port opened here is opened on
    /// every screen looking through this window and is still open the next time
    /// the window is. The same press, the same set and the same storage the
    /// routing matrix uses; see [`Opened`].
    ToggleOpen(Opened),
    /// Ask what to make on the column axis, or put the question away.
    ///
    /// **One press and a menu, not a button per kind.** The three things this
    /// desk can put on the column axis are an input, an output and a controller;
    /// as a ghost in the grid there is one place they go, and the menu is what
    /// says which of them goes there.
    AddMenu(Option<(f64, f64)>),
    /// Make a port of this window's own direction.
    AddPort(api::Signal),
    /// Make a controller, which the server gives its ports; see
    /// `controllers::add`.
    AddController,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    /// Which livemix ports this view manages: `Input` shows the capture matrix
    /// (external outputs to livemix inputs), `Output` the playback matrix
    /// (livemix outputs to external inputs).
    pub(crate) direction: Direction,
    /// Show only this port's column, or [`PortId::EMPTY`] for the whole side.
    ///
    /// The matrix is as wide as the side has ports, and one strip's wiring is a
    /// column of it: narrowing to that column is the same act as filtering the
    /// routing matrix to one bus, and is what the strip's own button asks for.
    #[prop_or(PortId::EMPTY)]
    pub(crate) filter_port: PortId,
    /// Which of livemix's ports are opened out into their channels; see
    /// [`Opened`].
    ///
    /// A starting point rather than a controlled value (what is unfolded is this
    /// matrix's own business while it is up), but every change is reported back
    /// through [`Self::onopen`], so what the window remembers is what the matrix
    /// decided.
    #[prop_or_default]
    pub(crate) open: Rc<BTreeSet<Opened>>,
    /// Reports what is opened out now, so the window can remember it.
    #[prop_or_default]
    pub(crate) onopen: Callback<Rc<BTreeSet<Opened>>>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

/// Which signals the external side of the matrix is showing.
///
/// **A desk with a bridge on it grows a row per endpoint per device**, now that
/// MIDI ports are never collapsed — and somebody wiring audio does not want to
/// read past a keyboard's four aliases to reach an interface. The uncollapsing
/// is what makes MIDI namable; this is what keeps the list worth reading.
///
/// Not stored and not on the window's identity: it is what somebody is doing
/// *now*, like the traffic window's narrowing, and a filter that outlived the
/// look would be a matrix that opened half empty with no way to tell why.
/// **Two independent answers, not one closed question.** It was a segmented
/// `All / Audio / Midi`, which made this the odd control out: the routing
/// matrix asks the same kind of question of its own axes — *which kinds am I
/// looking at* — with a run of toggles, each either showing or not, and two
/// matrices asking one question in two controls is one decision drawn twice.
///
/// So `All` is gone: it was the state where neither had been switched off,
/// which two toggles say by both being on. Both off is an empty side, which
/// `graph-no-ports` already covers, and the run survives emptying the view it
/// stands over — see [`GraphLinks::signals`], which learned that once already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Signals {
    audio: bool,
    midi: bool,
}

impl Default for Signals {
    /// Everything, which is what a window nobody has narrowed is showing.
    fn default() -> Self {
        Self {
            audio: true,
            midi: true,
        }
    }
}

impl Signals {
    /// Both of them, in the order the run draws them.
    const ALL: [SignalKind; 2] = [SignalKind::Audio, SignalKind::Midi];

    /// Whether a port of the graph is one this is showing.
    fn shows(self, port: &GraphPort) -> bool {
        if port.is_midi() { self.midi } else { self.audio }
    }

    /// Whether one kind is on show.
    fn kind(self, which: SignalKind) -> bool {
        match which {
            SignalKind::Audio => self.audio,
            SignalKind::Midi => self.midi,
        }
    }

    /// The same, with one kind turned over.
    fn toggled(self, which: SignalKind) -> Self {
        match which {
            SignalKind::Audio => Self {
                audio: !self.audio,
                ..self
            },
            SignalKind::Midi => Self {
                midi: !self.midi,
                ..self
            },
        }
    }
}

/// One of the two kinds of signal the external side carries.
///
/// Its own type rather than `api::Signal`, which is what a *port* carries: this
/// is a switch on a window, and the two happen to have the same two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignalKind {
    Audio,
    Midi,
}

impl SignalKind {
    /// What a browser test finds this toggle by, and what the run calls it.
    fn test(self) -> &'static str {
        match self {
            SignalKind::Audio => "graph-signals-audio",
            SignalKind::Midi => "graph-signals-midi",
        }
    }
}

pub(crate) struct GraphLinks {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _ports: Listener<Change<PortId>>,
    _graph: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// Which signals the external side is showing; see [`Signals`].
    signals: Signals,
    /// The press each cell of the matrix carries, made once per cell.
    ///
    /// The patchbay is the widest grid in the application, and every tick in it
    /// used to build a callback, and clone a `Rule` into it, on every render.
    /// A press names its two ends and nothing else now (see [`Msg::Cell`]), so
    /// it is the same press for as long as that cell is there. The same memo the
    /// routing matrix keeps, for the same reason.
    presses: RefCell<HashMap<(PortId, Option<u32>, Endpoints), Callback<()>>>,
    /// Which of livemix's ports are opened out into their channels.
    ///
    /// Held here as well as reported up, the way the routing matrix holds the
    /// same set: this is what the columns are built from, and the window's row
    /// is what it is adopted from whenever that moves — another screen opening
    /// a port, or this window being rebuilt from a stored arrangement.
    open: BTreeSet<Opened>,
    /// Where the pointer was when the ghost was pressed. Placed at the pointer
    /// rather than anchored, for the reason the routing matrix's menus are: a
    /// matrix is scrolled, so a cell's layout box can be a long way off screen.
    add_at: Option<(f64, f64)>,
}

impl Component for GraphLinks {
    type Message = Msg;
    type Properties = Props;

    #[inline]
    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _graph = global.on_graph(ctx.link().callback(|()| Msg::Changed));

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
            signals: Signals::default(),
            _global_handle,
            _ports,
            _graph,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            presses: RefCell::new(HashMap::new()),
            open: (*ctx.props().open).clone(),
            add_at: None,
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // Adopted rather than reported back: it is already what the window
        // recorded. This is how a port opened on another screen arrives, and how
        // a window rebuilt from a stored arrangement comes up unfolded as far as
        // it was left.
        let opened = ctx.props().open != old.open;

        if opened {
            self.open = (*ctx.props().open).clone();
        }

        opened
            || ctx.props().ready != old.ready
            || ctx.props().direction != old.direction
            || ctx.props().filter_port != old.filter_port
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
            Msg::Cell { port, channel, row } => {
                let graph_ports = self.global.graph_ports().borrow();
                let graph_nodes = self.global.graph_nodes().borrow();
                let graph_links = self.global.graph_links().borrow();
                let foreign = self.global.foreign_links().borrow();

                // What the row covers, read now rather than carried with the
                // press: a node that has published another port since the grid
                // was drawn is a wider row, and the press is on the row.
                let endpoints = endpoints(&graph_ports, &graph_nodes, row, ctx.props().direction);

                // A row whose ports have gone since the grid was drawn is a
                // press with nothing left to act on.
                if endpoints.is_empty() {
                    return false;
                }

                // The same again for the column, for the same reason: how wide
                // the strip is is the model's answer at this moment, and a
                // column drawn before it was widened is not a reason to write
                // half its channels.
                let channels = self
                    .global
                    .ports()
                    .borrow()
                    .get(&port)
                    .map_or(1, |port| port.kind.channels());

                let acted =
                    match cell_over(&graph_links, &foreign, &endpoints, port, channel, channels) {
                        // Every exact link the cell covers, since what is being
                        // unwired is the cell: a rectangle that came on with one
                        // press goes off with one.
                        Cell::Exact(_) => {
                            let mut ids = Vec::new();

                            for endpoint in &endpoints {
                                for channel in span(channel, channels) {
                                    if let Cell::Exact(id) =
                                        cell_at(&graph_links, &foreign, endpoint, port, channel)
                                    {
                                        ids.push(id);
                                    }
                                }
                            }

                            Some(Action::Remove(ids))
                        }
                        // Not undone here: the rule that made this connection names
                        // other ports too, and unticking one of them would be
                        // deleting or narrowing something somebody wrote. The rules
                        // window is where that is done, so that is where this goes,
                        // opened on the rule that answers for this cell.
                        Cell::ByRule(link) => Some(Action::Show(link)),
                        // **Adopting is the same press as making one**, and that is
                        // the whole of it here: the rule goes in, and the server
                        // takes the hand-made link down as it makes the rule's own.
                        // Nothing asks for the removal from this end — a client that
                        // did would be undoing somebody's wiring on the strength of
                        // a rule the server has not accepted yet.
                        //
                        // **The natural fold over the rectangle**, which is what
                        // one press on a collapsed pairing has always meant here
                        // and in the routing matrix: a stereo device into a
                        // stereo strip lands FL on L and FR on R, and either end
                        // standing alone reaches the whole of the other. See
                        // [`folds`].
                        Cell::Open | Cell::Foreign => {
                            // The rectangle is what the two ends *cover*, not
                            // how wide they are: an opened column is one channel
                            // of a stereo strip, and pairing against it is the
                            // one-to-one case rather than the stereo one.
                            let width = span(channel, channels).len();
                            let mut writes = Vec::new();

                            for (from, endpoint) in endpoints.iter().enumerate() {
                                let Some(rule) = endpoint.exact() else {
                                    continue;
                                };

                                for (to, channel) in span(channel, channels).enumerate() {
                                    if folds(from, endpoints.len(), to, width) {
                                        writes.push((rule.clone(), channel));
                                    }
                                }
                            }

                            Some(Action::Add(writes))
                        }
                    };

                drop(graph_ports);
                drop(graph_nodes);
                drop(graph_links);
                drop(foreign);

                match acted {
                    Some(Action::Remove(ids)) => {
                        for id in ids {
                            self.global.remove_graph_link(id);
                        }
                    }
                    Some(Action::Show(link)) => {
                        self.open_windows
                            .show(WindowKind::Rules(RulesFilter::Link(link)));

                        return false;
                    }
                    Some(Action::Add(writes)) => {
                        if writes.is_empty() {
                            return false;
                        }

                        for (rule, channel) in writes {
                            self.global.add_graph_link(port, channel, rule);
                        }
                    }
                    None => return false,
                }

                true
            }
            Msg::ToggleOpen(what) => {
                if !self.open.remove(&what) {
                    self.open.insert(what);
                }

                ctx.props().onopen.emit(Rc::new(self.open.clone()));
                true
            }
            Msg::AddMenu(at) => {
                self.add_at = at;
                true
            }
            Msg::AddPort(signal) => {
                self.add_at = None;
                self.global
                    .add_port(ctx.props().direction, api::Kind::Mono, signal);
                true
            }
            Msg::AddController => {
                self.add_at = None;
                controllers::add(&self.global);
                true
            }
            Msg::Filter(port) => {
                // The same panel showing less of the graph, not a second one
                // beside it: there is one links window per side, so asking to
                // see one port of it is that window being navigated. It is
                // `show` that says so, once, for every window that filters.
                let direction = ctx.props().direction;

                self.open_windows
                    .show(WindowKind::Graph(GraphFilter::port(direction, port)));

                false
            }
            Msg::Signals(which) => {
                self.signals = self.signals.toggled(which);
                true
            }
            Msg::Inspect(rule) => {
                self.open_windows.inspect_rule(rule);
                false
            }
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let direction = ctx.props().direction;

        let ports = self.global.ports().borrow();
        let graph_links = self.global.graph_links().borrow();
        let graph_nodes = self.global.graph_nodes().borrow();
        let graph_ports = self.global.graph_ports().borrow();
        let foreign = self.global.foreign_links().borrow();

        // Livemix ports in this view's direction become the columns: **one per
        // port until it is opened out**, and one per channel after that. Each
        // channel of a stereo port is a PipeWire port of its own and is patched
        // separately, which is why they can be opened at all; it is not a reason
        // for every desk to be read two columns at a time, since wiring a stereo
        // device into a stereo strip is the commonest thing here and both of its
        // sides go to the same place.
        //
        // Narrowed to one port when the window is showing one; see
        // `Props::filter_port`. The whole of that port either way: which of its
        // channels are on show is this window's own answer, and a filter is
        // about which port is being looked at.
        let filter_port = ctx.props().filter_port;

        let cols = ports
            .values()
            .filter(|p| p.direction == direction)
            .filter(|p| filter_port.is_empty() || p.id == filter_port)
            .flat_map(|p| {
                // **A controller's port is drawn as the controller.** Nobody
                // made that port and nobody named it: it exists because a
                // controller owns it, so the name and the colour a person knows
                // it by are the controller's. This is the whole of "an external
                // node is patched straight into a controller" on screen — the
                // row is the hardware, the column is the controller, and the
                // port between them is livemix's own business.
                let owner = controllers::owner(&self.global, p.id);

                let (name, style) = match &owner {
                    Some((id, held)) => (controllers::label(*id, held), held.style()),
                    None => (p.name.clone(), p.style),
                };

                let controller = owner.map(|(id, _)| id);

                if !self.opened(p.id) || p.kind.channels() < 2 {
                    return vec![Column {
                        port: p.id,
                        controller,
                        channel: None,
                        label: name.clone(),
                        name,
                        channels: p.kind.channels(),
                        style,
                    }];
                }

                p.channels()
                    .map(|channel| Column {
                        port: p.id,
                        controller,
                        channel: Some(channel as u32),
                        label: p.channel_side(channel),
                        name: name.clone(),
                        channels: p.kind.channels(),
                        style,
                    })
                    .collect()
            })
            .collect::<Vec<_>>();

        // A livemix input captures from external outputs; a livemix output
        // feeds external inputs. So the external rows are of the opposite
        // direction, the same rule the server applies when it decides what a
        // link may reach.
        let wanted = direction.opposite();

        // One row per port out in the graph, of the direction this side wires
        // to. Sorted by which backend published the node and then by what the
        // node is *called*, so the rows group the way a reader expects; the model
        // underneath is in the order the daemon built the graph in, which is
        // nobody's idea of alphabetical.
        let mut rows = Vec::new();

        for port in graph_ports.values() {
            if port.direction != wanted {
                continue;
            }

            // Every port's node is known: the server sends a node before its
            // ports and removes it after them.
            let Some(node) = graph_nodes.get(&port.node) else {
                continue;
            };

            if !self.signals.shows(port) {
                continue;
            }

            rows.push(Endpoint { port, node });
        }

        // The backend leads the key, so a backend's nodes are one contiguous run
        // and the runs of ports inside it are contiguous too — which is what lets
        // the matrix below draw both as spans rather than working either out.
        rows.sort_by_key(|e| {
            (
                backend_group(e.node),
                e.node.label(),
                e.node.id.get(),
                e.port.label(),
            )
        });

        // For outputs the signal leaves livemix towards the external node, so
        // put the external labels on the right; for inputs they stay on the
        // left.
        let row_header_right = direction == Direction::Output;

        self.matrix(ctx, &rows, &cols, &graph_links, &foreign, row_header_right)
    }
}

impl GraphLinks {
    /// Whether one of livemix's ports is opened out into its channels.
    fn opened(&self, port: PortId) -> bool {
        self.open.contains(&Opened::Channels {
            host: ChainHost::Port { id: port },
        })
    }

    /// Whether one node's run of ports is drawn a port at a time.
    ///
    /// A node publishing one port is *always* opened, whatever the set says:
    /// there is nothing to collapse, and a row standing for a single port that
    /// called itself the whole device would be a name saying less than the one
    /// it replaced.
    fn opened_node(&self, group: &[Endpoint<'_>]) -> bool {
        // **A node's MIDI ports are never collapsed, and the reason is what
        // collapsing is *for*.** A run of audio ports on one node is one device
        // said many times — eight channels of an interface, which nobody wires
        // one at a time — so the row stands for the node and opens when somebody
        // wants the parts.
        //
        // MIDI is the other way round. Every MIDI device on a Linux machine
        // arrives as ports *on* a node: the sequencer bridge publishes one
        // `Midi-Bridge` and hangs every keyboard and control surface off it, so
        // the node is not a device and the ports are. Collapsing them hides
        // exactly the distinction that makes them nameable, and the row it
        // leaves behind stands for something nobody owns.
        //
        // The same reading `midi_devices::offers` is built on, where it is what
        // splits a bridge back into the devices on it.
        if group.iter().any(|endpoint| endpoint.port.is_midi()) {
            return true;
        }

        group.len() < 2
            || self.open.contains(&Opened::Node {
                id: group[0].node.id,
            })
    }

    /// The press one cell carries, made the first time that cell is drawn and
    /// handed out unchanged after that. See [`GraphLinks::presses`].
    fn press(
        &self,
        ctx: &Context<Self>,
        port: PortId,
        channel: Option<u32>,
        row: Endpoints,
    ) -> Callback<()> {
        self.presses
            .borrow_mut()
            .entry((port, channel, row))
            .or_insert_with(|| {
                ctx.link()
                    .callback(move |()| Msg::Cell { port, channel, row })
            })
            .clone()
    }

    /// The press that opens one thing on an axis out, and puts it back: one of
    /// livemix's ports into its channels, one node out in the graph into the
    /// ports it publishes.
    ///
    /// The same control the routing matrix carries, down to the glyph and the
    /// sentence on it: it is the same question about the same thing, asked in
    /// the window beside it, so a hand that has found one of them has found
    /// both. It stands in the cell carrying the name — the head where the run is
    /// opened, the row's or column's own band where it is not — and says which
    /// axis it is on, since a test cannot tell two identical presses apart by
    /// anything else.
    ///
    /// A column carries this press and nothing else, so a column with nothing to
    /// open draws none at all: there is no second control for a missing one to
    /// stand in the place of, which is the whole of why a *row* keeps its (see
    /// [`GraphLinks::open_press`]).
    fn opener(&self, ctx: &Context<Self>, what: Opened, open: bool, axis: &'static str) -> Html {
        html! {
            <div class="matrix-actions">{self.open_press(ctx, what, open, axis, false)}</div>
        }
    }

    /// That press on its own, for the axis whose cell carries a second one
    /// beside it; see [`GraphLinks::acts`].
    ///
    /// `empty` is a thing with nothing inside it — a node publishing one port —
    /// and the press is drawn all the same, greyed and saying why. It stands
    /// beside the press that reaches the inspector, and a column of controls is
    /// read by running a finger down it: a row that left the gap out moved its
    /// *other* press into this one's place, so the one thing every row has was
    /// the one thing that stood somewhere different on each of them. The
    /// question is asked of the row either way and the answer is *no*, which is
    /// a true thing to draw.
    ///
    /// **Not `disabled`, which is the attribute that would say this.** A
    /// disabled control is dropped from the hit-testing, so the sentence
    /// explaining why it is disabled is the one thing a hand cannot reach: the
    /// `title` never comes up. `aria-disabled` says the same word to a screen
    /// reader, and the press is inert because nothing is listening rather than
    /// because the browser refused to deliver it.
    fn open_press(
        &self,
        ctx: &Context<Self>,
        what: Opened,
        open: bool,
        axis: &'static str,
        empty: bool,
    ) -> Html {
        // **It offers to open, never to close.** A node publishing one port is
        // drawn a port at a time whatever the set says (see
        // [`GraphLinks::opened_node`]), so it arrives here *open* — and a greyed
        // press wearing the close glyph reads as a way back that has been taken
        // away, where what is true is that there was never anywhere to go. The
        // question the row is being asked is the one it would be asked if it had
        // something in it, and the answer is no.
        let open = open && !empty;

        let (icon, title) = what.look(open);
        let title = if empty { "routing-open-none" } else { title };

        html! {
            <button
                type="button"
                class="matrix-open"
                data-test={what.test()}
                data-axis={axis}
                aria-pressed={open.to_string()}
                aria-disabled={empty.then_some("true")}
                title={self.l10n.text(title)}
                onclick={(!empty).then(|| {
                    ctx.link().callback(move |_: MouseEvent| Msg::ToggleOpen(what))
                })}
            >
                <span class={classes!("icon", icon)} />
            </button>
        }
    }

    /// Where the next thing this desk owns will stand, at the end of the run of
    /// columns.
    ///
    /// **On the column axis and nowhere else.** The columns are livemix's own
    /// ports and the rows are whatever the machine is offering: an input, an
    /// output and a controller are things this desk makes, and there is nothing
    /// down the other axis to add because somebody else's hardware is not
    /// livemix's to make.
    fn add_ghost(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        html! {
            <button
                type="button"
                class="matrix-cell matrix-col matrix-ghost"
                data-test="graph-add"
                title={self.l10n.text("graph-add")}
                onclick={link.callback(move |e: MouseEvent| {
                    Msg::AddMenu(Some((e.client_x() as f64, e.client_y() as f64)))
                })}
            >
                <span class="icon plus" />
            </button>
        }
    }

    /// What can be made on the column axis.
    ///
    /// A controller among them, because a controller *is* a column here: it owns
    /// a control port and, with feedback on, a mouth, and those are what the
    /// hardware is patched to. See `controllers::owner`, which is what draws
    /// such a column under the controller's own name.
    fn add_menu(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let Some((x, y)) = self.add_at else {
            return Html::default();
        };

        // **Resolved at the call, not passed as a key.** The l10n suite reads
        // the keys the code asks for out of the source and can only see a
        // literal at the `text` call.
        let port = match ctx.props().direction {
            Direction::Input => self.l10n.text("routing-add-input"),
            Direction::Output => self.l10n.text("routing-add-output"),
        };

        html! {
            <ContextMenu
                icon="plus"
                prompt={self.l10n.text("graph-add")}
                at={(x, y)}
                on_close={link.callback(|()| Msg::AddMenu(None))}
            >
                <div class="menu-list">
                    <button
                        type="button"
                        class="menu-option"
                        data-test="graph-add-port"
                        onclick={link.callback(|_: MouseEvent| {
                            Msg::AddPort(api::Signal::Audio)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{port}</span>
                    </button>

                    <button
                        type="button"
                        class="menu-option"
                        data-test="graph-add-midi"
                        onclick={link.callback(|_: MouseEvent| {
                            Msg::AddPort(api::Signal::Midi)
                        })}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{self.l10n.text("routing-add-midi")}</span>
                    </button>

                    <button
                        type="button"
                        class="menu-option"
                        data-test="graph-add-controller"
                        onclick={link.callback(|_: MouseEvent| Msg::AddController)}
                    >
                        <span class="icon plus" aria-hidden="true" />
                        <span>{self.l10n.text("graph-add-controller")}</span>
                    </button>
                </div>
            </ContextMenu>
        }
    }

    /// The presses a row of the matrix carries: the one that opens the device
    /// out into its ports, and the one that goes and asks what the device
    /// actually *says* about itself.
    ///
    /// **A patchbay draws conclusions and the inspector draws the reasons.** A
    /// row here is a name and a run of ticks; what a rule has to be written
    /// against is the properties behind that name, and reaching them meant
    /// opening the inspector by hand and finding the same device again in a list
    /// of everything on the machine. The press carries a rule naming it, so the
    /// window it opens is narrowed to that device and the rule is already
    /// written — which is the thing somebody came to write.
    ///
    /// **By its name, not by its id.** A rule naming `node.id` would catch this
    /// device in this run of the daemon and nothing else ever again, and the
    /// field it lands in has a press beside it offering to *store* it. A node
    /// publishing no name at all gets no press: there is nothing a rule could
    /// say about it, which is a true thing for the absence to say.
    ///
    /// The opener stays nearest the ticks, which is the whole rule about where
    /// these stand, so the order in the cell turns over with the matrix.
    fn acts(
        &self,
        ctx: &Context<Self>,
        node: &GraphNode,
        opener: Html,
        row_header_right: bool,
    ) -> Html {
        // **Drawn whether or not there is a rule to write, for the reason
        // [`GraphLinks::open_press`] draws its own press on a row with nothing
        // to open**: a column of controls is read by running a finger down it,
        // and a row that leaves one out moves its other press into the missing
        // one's place. So the row that has nothing to inspect was the row whose
        // opener stood somewhere different from every other row's.
        //
        // The user's rule for the matrices, and it is the same argument: *"if
        // you add a context menu on one, add it to all of them. If you can't
        // come up with something that should be on the context menu ... then it
        // should be disabled."* Disabled, not absent.
        //
        // `aria-disabled` and no handler rather than `disabled`, exactly as the
        // opener does it: a `disabled` button is dropped from hit-testing, so
        // the `title` explaining why it is inert is the one thing a hand cannot
        // reach.
        let name = node.name();

        let inspect = {
            let rule: Option<Rc<str>> =
                name.map(|name| Rule::equals("node.name", name).to_string().into());

            html! {
                <button
                    type="button"
                    class="matrix-open"
                    data-test="graph-inspect"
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
        };

        let mut presses = [inspect, opener].into_iter().collect::<Vec<_>>();

        if row_header_right {
            presses.reverse();
        }

        html! { <div class="matrix-actions">{for presses}</div> }
    }

    /// What to call the backend a node came out of, over the run of rows its
    /// nodes make.
    ///
    /// The title where this build knows the backend, and the raw name where it
    /// does not: a name written by a newer livemix is still the only true thing
    /// there is to say about that run, and showing it is what lets somebody
    /// reading the matrix tell that a group is there at all. A node from before
    /// the key says so in words rather than standing under a blank.
    fn backend_label(&self, node: &GraphNode) -> AttrValue {
        match node.backend_kind() {
            Some(kind) => AttrValue::from(kind.title()),
            None => match node.backend() {
                Some(name) => AttrValue::from(name.to_owned()),
                None => self.l10n.text("graph-backend-unknown"),
            },
        }
    }

    /// Render one connection matrix: livemix ports are the columns across the
    /// top, external ports the rows, and a tick at each intersection makes or
    /// takes away a link. Every port of one node is a run, headed by the node's
    /// name standing beside each of its rows.
    ///
    /// The same `.matrix` the routing and sidechain grids are drawn in, in the
    /// same classes: this *is* that grid, with links in the cells, and a node's
    /// ports are grouped exactly as a strip's channels are.
    ///
    /// **What a node's colour shades is its names, not the matrix.** It used to
    /// wash every cell of its rows, ticks and all, which put a colour over the
    /// one thing those cells are read for; the run of names is what the colour
    /// is telling apart. See [`node_color`], which is the property every name
    /// cell in every matrix is shaded from.
    /// Which signals the external side is showing, as the control that says so.
    ///
    /// **Drawn in the empty state as well as over the matrix, and that is not a
    /// detail.** Narrowing a side to a kind it has none of empties it, and the
    /// empty state used to be a warning and nothing else — so the filter could
    /// hide the only control that would undo it, and the way out was to close
    /// the window. A filter that can empty a view has to survive emptying it.
    fn signals(&self, ctx: &Context<Self>) -> Html {
        let choices = Signals::ALL.into_iter().map(|which| {
            let shown = self.signals.kind(which);

            html! {
                <button
                    type="button"
                    class={classes!("form-toggle", shown.then_some("active"))}
                    data-test={which.test()}
                    aria-pressed={shown.to_string()}
                    onclick={ctx.link().callback(move |_: MouseEvent| Msg::Signals(which))}
                >
                    <span class={classes!("icon", if shown { "eye" } else { "eye-slash" })} />
                    <span>{self.l10n.text(match which {
                        // A literal in each arm because the l10n suite reads the
                        // keys the code asks for out of the source and cannot
                        // see one that is worked out.
                        SignalKind::Audio => "graph-signals-audio",
                        SignalKind::Midi => "graph-signals-midi",
                    })}</span>
                </button>
            }
        });

        html! { <>{ for choices }</> }
    }

    fn matrix(
        &self,
        ctx: &Context<Self>,
        rows: &[Endpoint<'_>],
        cols: &[Column],
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
        row_header_right: bool,
    ) -> Html {
        if rows.is_empty() || cols.is_empty() {
            return html! {
                <div class="rows">
                    <span class="btn btn-warning">{self.l10n.text("graph-no-ports")}</span>

                    // **The way back out.** Narrowing to a kind this side has
                    // none of is one of the ways to arrive here, and without
                    // this the filter would have hidden the control that undoes
                    // it -- leaving the window as the only way out of a press.
                    // There is no grid to stand on here, so it is a bar; on the
                    // matrix it is a cell at the head of the rows it narrows.
                    <div class="matrix-filters">{self.signals(ctx)}</div>
                </div>
            };
        }

        // Whether the rows come from more than one backend, and so whether there
        // is anything for a column naming them to tell apart. **Only then**: a
        // column repeating the same word down the whole matrix says nothing and
        // costs the width to say it, and one backend is what every machine
        // running livemix today has.
        //
        // Read off the sorted rows, so it is a comparison of neighbours rather
        // than a set built to be counted.
        let by_backend = rows
            .windows(2)
            .any(|w| backend_group(w[0].node) != backend_group(w[1].node));

        // Two columns of names beside the ticks: which node a row is on, and
        // which of that node's ports it is — three where the backends are being
        // told apart as well — and a fourth for the presses that open a run out.
        let by = usize::from(by_backend);

        // **Plus one for the ghost.** The column where the next thing this desk
        // owns will stand is a column of the grid like any other, which is what
        // "the add is a ghost where the line goes" means here. On the column
        // axis only: the rows are the machine's own hardware, and there is
        // nothing down that side for livemix to make.
        let width = cols.len() + 4 + by;

        // **Which column each of those stands in, said outright.**
        //
        // A row of this matrix is not always the whole of it: a node opened out
        // is one row carrying its head and a row per port after that, and those
        // later rows have nothing but a port's name to put in the run of name
        // columns. Auto-placement would start each of them at the first column
        // of the grid, which is where the head it belongs to already is.
        //
        // Said here rather than by `.matrix-run`/`.matrix-name`, which pin two
        // columns at fixed numbers: this matrix has three of them, or four
        // where there is a backend to tell apart, and only the model knows
        // which.
        //
        // The openers are the **innermost** of them on either side, against the
        // ticks: a press is read as being about the thing it stands beside, and
        // what it opens out is the run of ticks it is next to. The names widen
        // outwards from there — the port, the node it is on, the backend that
        // published it — so the run of names is a block that grows away from
        // the grid and the presses stay against it, on the right of the names
        // where the names lead the ticks and on the left where they follow.
        // Being a column of its own is what keeps it off the names' own edge:
        // a press *inside* the name cell moved the edge every name ends on for
        // the rows carrying one.
        //
        // **The ghost is one of the columns they are counted off**, which is
        // why the run of names begins at `c + 2` and not at `c + 1`. Where the
        // names follow the ticks it stands between the two — the ticks end, the
        // place the next column goes is after them, and the names are outside
        // that — so a number counted from the end of the ticks alone puts the
        // presses in the ghost's own column and every name one short of its
        // cell. Where the names lead there is nothing to say: the ghost is the
        // last column of the grid and these are counted from the first.
        let c = cols.len();

        let (acts_col, backend_col, node_col, port_col) = if row_header_right {
            (c + 2, c + 5, c + 4, c + 3)
        } else {
            (3 + by, 1, 1 + by, 2 + by)
        };

        // Where a name covering both of the columns that name a thing begins,
        // which is the leftmost of the two whichever way round the matrix is.
        let span_col = node_col.min(port_col);

        // **The run of names is one rectangle of the node's colour**, presses
        // included, and the gaps inside it are painted over from the trailing
        // side of each cell (see `.matrix-shade-column`). So every cell in the
        // run paints its own left gap *except* the one at the left-hand end of
        // it, whose left gap is the panel where the names lead the ticks and
        // the grid where they follow. That end is the backend's head, or the
        // node's where there is no backend to tell apart; on the other side it
        // is the presses, which stand against the ticks.
        let head_seam = row_header_right || by_backend;

        // The column heads: our own ports, one band per channel. A stereo port
        // is named once over its pair (see `Column`), so a head down here says
        // only which side it is, and the press that narrows this window to a
        // port is on the name that stands over them.
        let mut head = Vec::with_capacity(cols.len());
        let mut names = Vec::with_capacity(cols.len());

        // **The presses that open a column out, in a band of their own between
        // the column names and the ticks.** They stood inside the head cell, so
        // where each was drawn was decided by how long that port's name is — the
        // same fault the *row* openers were taken out of their name cell for
        // (`9b3140a6`, `bd9df36b`), one axis over. A band of the grid puts every
        // one of them on one line against the ticks, which is what a run of
        // controls is read by.
        //
        // The routing matrix draws the same band from the same class; see
        // `Routing::acts`.
        let mut col_acts = Vec::with_capacity(cols.len());

        for col in cols {
            let port = col.port;

            // A head over the run exactly where there is a run to head: a port
            // opened out into its channels. Collapsed, and mono, the column is
            // the whole of the port and says the port's own name.
            let grouped = col.channel.is_some() && col.channels > 1;
            let onclick = ctx.link().callback(move |()| Msg::Filter(port));

            // The press that opens the port out, and puts it back. Drawn only
            // where there is something to open, for the reason the routing
            // matrix draws none on a mono channel: a control that can only say
            // what is already true is one more thing standing in a column of
            // names.
            let opener = (col.channels > 1).then(|| {
                self.opener(
                    ctx,
                    Opened::Channels {
                        host: ChainHost::Port { id: port },
                    },
                    self.opened(port),
                    "port",
                )
            });

            // **What a channel already carries, said on the channel itself.**
            // Nothing else in the matrix says it: a strip that picked up five
            // links because five patching attempts each left one behind looked
            // exactly like one that was meant to. Only past one, since one link
            // on a channel is the ordinary case and a badge on every column would
            // say nothing.
            //
            // Summed over the channels the column covers, since that is what it
            // is drawn for: a collapsed stereo port carrying one link on each
            // side has picked up two things, and the badge is the only place
            // that is said.
            let carried = span(col.channel, col.channels)
                .map(|channel| carried(graph_links, col.port, channel))
                .sum::<usize>();

            let carried = (carried > 1).then(|| {
                html! {
                    <span
                        class="matrix-carried"
                        title={self.l10n.msg("graph-carried", &args([("count", carried)]))}
                    >
                        {carried.to_string()}
                    </span>
                }
            });

            head.push(html! {
                <section
                    class={classes!(
                        "matrix-cell",
                        "matrix-col",
                        "matrix-shade",
                        grouped.then_some("matrix-shade-row"),
                        col.channel.is_some_and(|channel| channel > 0)
                            .then_some("matrix-shade-column"),
                    )}
                    style={col.style.port_style()}
                    data-test="graph-column"
                >
                    <Channel
                        vertical=true
                        onclick={(!grouped).then(|| onclick.clone())}
                        style={col.style}
                        source={SampleSource::Port(port)}
                        controller={col.controller}
                        channel={col.channel.map(|channel| channel as usize)}
                        title={self.l10n.text("graph-filter-port")}>
                        <span class="name">{col.label.clone()}</span>
                        {carried}
                    </Channel>

                </section>
            });

            // One cell per column of the band, and the press written into the
            // first of a run and spanning the rest: the press belongs to the run
            // it opens, and one per channel would be the same press drawn as
            // many times as the port is wide. See `Routing::acts`, which is the
            // same rule on the same band.
            col_acts.push(match (grouped, col.channel) {
                (true, Some(0)) => html! {
                    <section
                        class="matrix-cell matrix-acts matrix-acts-col matrix-shade matrix-shade-row"
                        style={format!(
                            "grid-column: span {}; {}",
                            col.channels,
                            col.style.port_style(),
                        )}
                        data-test="graph-column-actions"
                    >
                        <div class="matrix-actions">{opener.clone()}</div>
                    </section>
                },
                (true, _) => html! {},
                (false, _) => html! {
                    <section
                        class="matrix-cell matrix-acts matrix-acts-col matrix-shade matrix-shade-row"
                        style={col.style.port_style()}
                        data-test="graph-column-actions"
                    >
                        <div class="matrix-actions">{opener.clone()}</div>
                    </section>
                },
            });

            // One head per run, written over the first channel of it; the rest
            // of the run contributes the empty cell that carries the heads after
            // it into the right columns.
            names.push(match (grouped, col.channel) {
                (true, Some(0)) => html! {
                    <section
                        class="matrix-cell matrix-col matrix-group-head matrix-shade"
                        style={format!(
                            "grid-column: span {}; {}",
                            col.channels,
                            col.style.port_style(),
                        )}
                        data-test="graph-head"
                    >
                        <Channel
                            vertical=true
                            {onclick}
                            style={col.style}
                            title={self.l10n.text("graph-filter-port")}
                        >
                            <span class="name">{col.name.clone()}</span>
                        </Channel>
                    </section>
                },
                (true, _) => html! {},
                (false, _) => html! { <section class="matrix-cell" /> },
            });
        }

        // The place the next input, output or controller goes, at the end of the
        // run of columns. One press and a menu rather than a button per kind:
        // see `add_menu`.
        head.push(self.add_ghost(ctx));

        // Nothing stands over it in the row of channel names, no press opens it
        // out, and no row has a tick against it: the thing it stands for does
        // not exist yet.
        names.push(html! { <section class="matrix-cell" /> });
        col_acts.push(html! { <section class="matrix-cell" /> });

        let filler = html! { <section class="matrix-cell" /> };

        // The name columns as the header rows see them: every one a filler, and
        // as many as the body below writes.
        let name_cols = 3 + by;
        let fillers = vec![filler.clone(); name_cols];

        let heads = fillers.clone();

        // **Which signals the external side is showing, at the head of the rows
        // it narrows.** It was in the corner — the one cell belonging to neither
        // axis, which read as a control about the whole matrix when what it
        // decides is which *rows* there are. It spans the block of names, which
        // is the head of the rows, and is the same `.matrix-filters` run the
        // routing matrix's own axes carry; see `_matrix.scss`.
        //
        // **On whichever side the names are.** The Outputs window reads names
        // after ticks (`row_header_right`), and a run pinned to the first column
        // would there be standing over the grid rather than over what it
        // narrows.
        let signals_col = if row_header_right {
            format!("grid-column: {} / -1;", width - name_cols + 1)
        } else {
            format!("grid-column: 1 / {};", name_cols + 1)
        };

        let signals = html! {
            <section class="matrix-row">
                <section
                    class="matrix-cell matrix-filters matrix-filters-side"
                    style={signals_col}
                    data-test="graph-filter-side"
                >
                    {self.signals(ctx)}
                </section>
            </section>
        };

        // The names stand in a row of their own above the channels, and only
        // where there is a port with more than one channel to stand over.
        let named = cols.iter().any(|col| col.channels > 1).then(|| {
            let fillers = fillers.clone();

            if row_header_right {
                html! {
                    <section class="matrix-row">{for names}{for fillers}</section>
                }
            } else {
                html! {
                    <section class="matrix-row">{for fillers}{for names}</section>
                }
            }
        });

        // The band of presses, directly above the ticks: it is read as being
        // about the run of ticks it stands against, which is the same rule the
        // column of presses down the side is placed by.
        let acts_fillers = fillers.clone();

        let header = if row_header_right {
            html! {
                <>
                    {named}
                    <section class="matrix-row">{for head}{for heads}</section>
                    <section class="matrix-row">{for col_acts}{for acts_fillers}</section>
                </>
            }
        } else {
            html! {
                <>
                    {named}
                    <section class="matrix-row">{for heads}{for head}</section>
                    <section class="matrix-row">{for acts_fillers}{for col_acts}</section>
                </>
            }
        };

        // Rows are sorted by backend and then by node, so each is a contiguous
        // run: a node's ports are one group, and the nodes one backend published
        // are a group over those.
        let mut body = Vec::new();
        let mut b = 0;

        while b < rows.len() {
            let backend = backend_group(rows[b].node);
            let backend_first = b;

            while b < rows.len() && backend_group(rows[b].node) == backend {
                b += 1;
            }

            let backend_rows = &rows[backend_first..b];

            // The runs of rows this backend's nodes make, settled before any of
            // them is drawn: a collapsed node is one row where an opened one is
            // a row per port, so how deep the backend's own head reaches cannot
            // be counted off the endpoints.
            let mut groups = Vec::new();
            let mut i = 0;

            while i < backend_rows.len() {
                let node = backend_rows[i].node;
                let first = i;

                while i < backend_rows.len() && backend_rows[i].node.id == node.id {
                    i += 1;
                }

                groups.push(&backend_rows[first..i]);
            }

            let drawn = groups
                .iter()
                .map(|group| {
                    if self.opened_node(group) {
                        group.len()
                    } else {
                        1
                    }
                })
                .sum::<usize>();

            // The head naming the backend, written into the very first row of its
            // run and spanning the rest — the same rectangle a node's name makes
            // over its ports, one level out. Taken by the first row that draws
            // it, which is what stops it being written once per node.
            let mut backend_head = by_backend.then(|| {
                let color = node_color(backend.1);
                let label = self.backend_label(backend_rows[0].node);

                html! {
                    <section
                        class={classes!(
                            "matrix-cell",
                            "matrix-group-side",
                            "matrix-shade",
                            row_header_right.then_some("matrix-shade-column"),
                        )}
                        style={format!(
                            "grid-column: {backend_col}; grid-row: span {drawn}; {color}"
                        )}
                        title={label.clone()}
                    >
                        <span class="graph-node"><span>{label}</span></span>
                    </section>
                }
            });

            for group in groups {
                let node = group[0].node;

                // What the run of rows naming this node's ports is shaded in. Its
                // name rather than its id, so the same device comes back the same
                // colour; see `node_color`.
                let color = node_color(node.name().unwrap_or_default());

                // A label rather than a control: what a node is wired to is the run
                // of ticks beside it, so there is nothing here to press.
                let name = html! {
                    <span
                        class="graph-node"
                        title={node.name().unwrap_or_default().to_owned()}>
                        <span>{node.label()}</span>
                    </span>
                };

                // **A node is one row until it is opened.** Opened, it is a row
                // per port under a head that names the device once — the same
                // shape a strip's channels make on the other axis, and the same
                // press asking for it. A node publishing one port has nothing to
                // open, and says so on a press that is there and greyed rather
                // than by leaving the column empty; see `open_press`.
                let opened = self.opened_node(group);

                let opener = self.open_press(
                    ctx,
                    Opened::Node { id: node.id },
                    opened,
                    "node",
                    group.len() < 2,
                );

                // What each drawn row covers: one port where the node is opened
                // out, the whole of it where it is not.
                let drawn = if opened {
                    group.iter().map(std::slice::from_ref).collect::<Vec<_>>()
                } else {
                    vec![group]
                };

                let mut group_rows = Vec::with_capacity(drawn.len());

                // **The press stands in a column of its own, between the name
                // and the ticks it opens out.** It used to stand inside the cell
                // carrying the name, which put it wherever that name ended: a
                // run of devices was a run of presses at as many different
                // places across the panel as there were names, and the one thing
                // a column of them is read by is being able to run a finger down
                // it. See `acts_col` for which side that is. Like the head, it is
                // written into the first row of the group and spans the rest, so
                // it is one press for the run rather than one per row of it; a
                // group with nothing to open leaves the cell empty, which is
                // what keeps the column a column.
                let mut acts = Some(html! {
                    <section
                        class={classes!(
                            "matrix-cell",
                            "matrix-acts",
                            "matrix-shade",
                            // The seam between it and the name it belongs to,
                            // painted from whichever of the two trails the
                            // other. Never on the side the ticks are: that gap
                            // is what separates the block of names from the
                            // grid.
                            (!row_header_right).then_some("matrix-shade-column"),
                        )}
                        style={format!(
                            "grid-column: {acts_col}; grid-row: span {}; {color}",
                            drawn.len(),
                        )}
                        data-test="graph-actions"
                    >
                        {self.acts(ctx, node, opener, row_header_right)}
                    </section>
                });

                for (row, endpoints) in drawn.iter().enumerate() {
                    // The head belongs to every row of the group, so it is written
                    // in the first of them and spans the rest. The same rectangle a
                    // run of channels makes in the routing matrix, in the same
                    // classes: a node has no colour of its own, so the block is the
                    // ordinary one every uncoloured band falls back to rather than a
                    // hue invented for it.
                    // Whichever of the two stands to the right of the seam between
                    // them paints it, since a seam is painted from its trailing
                    // side: the head where the names follow the ticks, the name
                    // where they lead. Painting it from the wrong one lays a strip
                    // of the group's colour into the ticks instead.
                    let group_head = (opened && row == 0).then(|| {
                        html! {
                            <section
                                class={classes!(
                                    "matrix-cell",
                                    "matrix-group-side",
                                    "matrix-shade",
                                    head_seam.then_some("matrix-shade-column"),
                                )}
                                style={format!(
                                    "grid-column: {node_col}; grid-row: span {}; {color}",
                                    group.len(),
                                )}
                                data-test="graph-node-head"
                            >
                                {name.clone()}
                            </section>
                        }
                    });

                    // **Collapsed, the node's name takes both columns of names.**
                    // The row is the whole device rather than one port of it, so
                    // there is no port to name beside it — and a cell left empty
                    // in one of two name columns reads as a place the eye has
                    // lost its column, which is the very thing this grid draws
                    // its greyed crosspoints to avoid. The span begins at
                    // whichever of the two is leftmost, which is the node's
                    // column where the names lead the ticks and the port's where
                    // they follow.
                    let side = if opened {
                        let label = endpoints[0].port.label();

                        html! {
                            <section
                                class={classes!(
                                    "matrix-cell",
                                    "matrix-side",
                                    "matrix-shade",
                                    // A port's name is never at either end of
                                    // the run: the node's head is outside it and
                                    // the presses are inside it.
                                    "matrix-shade-column",
                                    (row > 0).then_some("matrix-shade-row"),
                                )}
                                style={format!("grid-column: {port_col}; {color}")}
                                title={label.clone()}
                                data-test="graph-row"
                                // What this row is, for a test that asks whether
                                // a port out in the graph reached the window at
                                // all — which is what a link between two mixers
                                // has to produce before any of it can be wired.
                                // The node and the port separately, because a
                                // row names both and only their pair identifies
                                // one.
                                data-node={node.label().to_string()}
                                data-port={label.clone()}
                            >
                                {label}
                            </section>
                        }
                    } else {
                        html! {
                            <section
                                class={classes!(
                                    "matrix-cell",
                                    "matrix-side",
                                    "matrix-group-side",
                                    "matrix-shade",
                                    head_seam.then_some("matrix-shade-column"),
                                )}
                                style={format!("grid-column: {span_col} / span 2; {color}")}
                                data-test="graph-row"
                                // No port, because collapsed the row *is* the
                                // whole node: there is no one port of it this
                                // names, and an attribute naming one of several
                                // would be worse than none.
                                data-node={node.label().to_string()}
                            >
                                {name.clone()}
                            </section>
                        }
                    };

                    let mut ticks = Vec::with_capacity(cols.len());

                    for col in cols {
                        let (port_id, channel) = (col.port, col.channel);

                        // What the column says over everything it covers: a
                        // collapsed run reads as wired when any of its channels
                        // is, exactly as a collapsed tick in the routing matrix
                        // does.
                        let cell = cell_over(
                            graph_links,
                            foreign,
                            endpoints,
                            port_id,
                            channel,
                            col.channels,
                        );
                        let checked = matches!(cell, Cell::Exact(_) | Cell::ByRule(_));
                        let by_rule = matches!(cell, Cell::ByRule(_));
                        let unadopted = matches!(cell, Cell::Foreign);

                        let row = if opened {
                            Endpoints::Port(endpoints[0].port.id)
                        } else {
                            Endpoints::Node(node.id)
                        };

                        let onclick = self.press(ctx, port_id, channel, row);

                        ticks.push(html! {
                            <section class="matrix-cell route">
                                <Toggle {checked} {by_rule} {unadopted} {onclick} />
                            </section>
                        });
                    }

                    // Taken here rather than outside the loops, so it lands on
                    // whichever row happens to be the first of the backend's run
                    // without either loop having to know which that is.
                    let backend_head = backend_head.take();

                    // The same, for the group's own two: taken by the first row
                    // of it, which is the row they span from.
                    let acts = acts.take();

                    // The names are read after the ticks where the signal leaves
                    // livemix towards what they name, and before them where it
                    // arrives from there — the backend, which is the outermost
                    // of them, furthest from the ticks either way, and the
                    // presses, which are the innermost, against them.
                    // Under the ghost, where there is no crosspoint: the
                    // column it stands for is a thing nobody has made yet, so
                    // there is nothing on this row to press against it.
                    let ghost = html! { <section class="matrix-cell" /> };

                    let cells = if row_header_right {
                        ticks
                            .into_iter()
                            .chain([ghost])
                            .chain(acts)
                            .chain([side])
                            .chain(group_head)
                            .chain(backend_head)
                            .collect::<Vec<_>>()
                    } else {
                        backend_head
                            .into_iter()
                            .chain(group_head)
                            .chain([side])
                            .chain(acts)
                            .chain(ticks)
                            .chain([ghost])
                            .collect::<Vec<_>>()
                    };

                    group_rows.push(html! {
                        <section class="matrix-row">{for cells}</section>
                    });
                }

                body.push(html! { <>{for group_rows}</> });
            }
        }

        let class = classes!("matrix", row_header_right.then_some("matrix-end"));

        // Every column is sized by what is in it, which is what a grid has to be
        // told: those of names by the longest name in them, and each of the rest by
        // the tick under it.
        let style = format!("grid-template-columns: repeat({width}, max-content);");

        html! {
            <>
                // No heading: the window this is in is titled after it, and
                // saying it twice costs a row of the matrix's height to do so.
                <section {class} {style}>
                    {signals}
                    {header}
                    {for body}
                </section>

                // Beside the grid and not in it: a menu placed among the cells
                // would be a grid item, and it is placed at the pointer anyway.
                {self.add_menu(ctx)}
            </>
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{AudioBackendKind, GlobalId, GraphLinkId, GraphNode, PortId, Rule};

    use super::{backend_group, carried};
    use crate::state::GraphLink;

    /// **A channel that picked up five links has to be able to say so**, since
    /// nothing else in the matrix does: five patching attempts that each left one
    /// behind looked exactly like one link that was meant to be there.
    #[test]
    fn a_channel_counts_what_is_written_on_it() {
        let port = PortId::new(1);
        let other = PortId::new(2);

        let link = |at: u64, port, channel| {
            (
                GraphLinkId::new(at),
                GraphLink {
                    port,
                    channel,
                    rule: Rule::equals("node.name", "a-device"),
                    enabled: true,
                },
            )
        };

        let links = BTreeMap::from([
            link(1, port, 0),
            link(2, port, 0),
            link(3, port, 0),
            // The other side of the same stereo port, which is a channel of its
            // own and must not be counted here.
            link(4, port, 1),
            // And another port entirely.
            link(5, other, 0),
        ]);

        assert_eq!(carried(&links, port, 0), 3);
        assert_eq!(carried(&links, port, 1), 1);
        assert_eq!(carried(&links, other, 0), 1);

        // A channel nothing is written on carries nothing, which is what keeps
        // the badge off every column of an empty matrix.
        assert_eq!(carried(&links, other, 1), 0);
    }

    /// A node published by `backend`, or by nothing at all where it is `None`.
    fn node(backend: Option<&str>) -> GraphNode {
        let mut props = api::Props::default();
        props.insert("node.name", "a-device");

        if let Some(backend) = backend {
            props.insert(api::graph::BACKEND, backend);
        }

        GraphNode {
            id: GlobalId::new(1),
            props,
        }
    }

    /// **The rows of one backend have to be one run**, because the matrix draws
    /// the head over them as a span and works the span out by counting
    /// neighbours that agree. Two nodes of the same backend that did not sort
    /// together would be two heads saying the same word with somebody else's
    /// rows in between.
    #[test]
    fn one_backend_is_one_run() {
        for &kind in AudioBackendKind::ALL {
            assert_eq!(
                backend_group(&node(Some(kind.name()))),
                backend_group(&node(Some(kind.name()))),
            );
        }
    }

    /// The backends come out in the order they are preferred in rather than
    /// alphabetically — `pipewire` before `wasapi` before `null`, which
    /// alphabetical would not give.
    #[test]
    fn the_runs_come_out_best_first() {
        // Held for the length of the test: a group borrows its name out of the
        // node it was read from.
        let nodes = AudioBackendKind::ALL
            .iter()
            .map(|kind| (kind, node(Some(kind.name()))))
            .collect::<Vec<_>>();

        let mut last = None;

        for (kind, node) in &nodes {
            let group = backend_group(node);

            if let Some(last) = last {
                assert!(last < group, "{kind} sorts before the backend ahead of it");
            }

            last = Some(group);
        }
    }

    /// A name this build cannot resolve follows every one it can, and a node
    /// with no name at all follows that — but neither is folded into the other,
    /// and two unknown names stay two runs.
    #[test]
    fn what_cannot_be_named_sorts_last_without_being_merged() {
        let (null, jack, asio, none) = (
            node(Some(AudioBackendKind::Null.name())),
            node(Some("jack")),
            node(Some("asio")),
            node(None),
        );

        let known = backend_group(&null);
        let jack = backend_group(&jack);
        let asio = backend_group(&asio);
        let absent = backend_group(&none);

        assert!(known < jack);
        assert!(known < asio);
        assert_ne!(jack, asio, "two unknown backends are two runs");
        assert!(jack < absent);
        assert!(asio < absent);
    }
}
