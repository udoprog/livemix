use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use api::{
    AudioBackendKind, ConfigKey, DevicePeriods, Direction, GlobalId, GraphLinkId, GraphNode,
    GraphPort, PortId, QuantumControl, Rule, Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::clock::BufferSizes;
use crate::components::{Channel, SampleSource, Toggle};
use crate::l10n::{L10n, args};
use crate::state::{Change, GraphLink, Listener};
use crate::ui::{GraphFilter, OpenWindows, RulesFilter, WindowKind};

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

/// What one device's buffer size is set to, and whether that device is also the
/// one the desk's cycle is taken from.
struct Period {
    /// The size it has been asked for, or `None` for nobody having said — which
    /// leaves it at whatever the desk asks of a device with no answer of its
    /// own.
    wanted: Option<u32>,
    /// Whether the desk's cycle is this device's period. Not a reason to withold
    /// the control — see [`GraphLinks::period_of`] — but it is what makes this
    /// row's answer reach further than itself, which is worth saying.
    is_clock: bool,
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
    port: PortId,
    channel: u32,
    /// Which channel of the port this is, on its own.
    side: String,
    /// What the port is called, which the head over the run says.
    name: String,
    /// How many channels the port has, and so how far that head reaches.
    channels: usize,
    style: Style,
}

/// What a press on a cell turns out to mean, once the model has been asked.
///
/// Named so that the borrows the question needed are let go of before the answer
/// is acted on: every one of these writes to the model.
enum Action {
    Remove(GraphLinkId),
    Show(GraphLinkId),
    Add(Rule),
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
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Something this component reads moved.
    Changed,
    /// And something it does not read moved, which is worth saying only because
    /// a listener has to answer with something. Nothing is redrawn.
    Idle,
    /// A press on one cell of the matrix, which names the two ends it joins and
    /// nothing about what it would do.
    ///
    /// What it does is worked out here (see [`cell_at`]): an empty cell writes
    /// the exact rule, a cell held by that rule takes it away again, and a cell
    /// held by a wider one opens the rules window rather than quietly deleting
    /// or narrowing what somebody wrote.
    Cell {
        /// The livemix port and channel the column stands for.
        port: PortId,
        channel: u32,
        /// The graph port the row stands for, by the id the daemon gave it.
        endpoint: GlobalId,
    },
    /// Narrow this window to one of livemix's own ports.
    Filter(PortId),
    /// Open the period menu on one device, or close whichever is open.
    ///
    /// The device is named by the string it is published under, which is what
    /// [`DevicePeriods`] is keyed by and what survives this session.
    Sizes(Option<String>),
    /// Ask the open device to run at this period, or `None` to take the ask back
    /// and leave it at whatever the desk is asking for.
    Pick(Option<u32>),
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
    pub(crate) onwebsocketerror: Callback<ws::Error>,
}

pub(crate) struct GraphLinks {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a
    /// listener is how you stop watching.
    _ports: Listener<Change<PortId>>,
    _graph: Listener<()>,
    /// The stored periods are read at render, so a write from another screen has
    /// to bring this back round.
    _configs: Listener<Change<ConfigKey>>,
    /// And which endpoint the clock was taken off, which decides which row is
    /// offered a period of its own — it moves as patching moves.
    _clock: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    open_windows: OpenWindows,
    _open_windows_handle: ContextHandle<OpenWindows>,
    /// The press each cell of the matrix carries, made once per cell.
    ///
    /// The patchbay is the widest grid in the application, and every tick in it
    /// used to build a callback, and clone a `Rule` into it, on every render.
    /// A press names its two ends and nothing else now (see [`Msg::Cell`]), so
    /// it is the same press for as long as that cell is there. The same memo the
    /// routing matrix keeps, for the same reason.
    presses: RefCell<HashMap<(PortId, u32, GlobalId), Callback<()>>>,
    /// The device whose period menu is open, by the name it is published under,
    /// and the head it hangs off.
    ///
    /// One at a time, which is what a menu is: the anchor is a single `NodeRef`
    /// handed to whichever head is drawing the open one, exactly as the settings
    /// page and the toolbar each keep one for theirs.
    sizes: Option<String>,
    sizes_anchor: NodeRef,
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

        // Only this component's own setting, and the restatement a reconnect
        // makes. Every other application setting is somebody else's, and
        // redrawing the widest grid in the application for one of them is work
        // nothing asked for.
        let _configs = global.on_config(ctx.link().callback(|change| match change {
            Change::One(key) if key != DevicePeriods::KEY => Msg::Idle,
            _ => Msg::Changed,
        }));

        let _clock = global.on_clock(ctx.link().callback(|()| Msg::Changed));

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
            _graph,
            _configs,
            _clock,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            presses: RefCell::new(HashMap::new()),
            sizes: None,
            sizes_anchor: NodeRef::default(),
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props().ready != old.ready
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
            Msg::Cell {
                port,
                channel,
                endpoint,
            } => {
                let graph_ports = self.global.graph_ports().borrow();
                let graph_nodes = self.global.graph_nodes().borrow();
                let graph_links = self.global.graph_links().borrow();
                let foreign = self.global.foreign_links().borrow();

                // The row is named by the id the daemon gave the port, so a row
                // whose port has gone since the grid was drawn is a press with
                // nothing left to act on.
                let Some(graph_port) = graph_ports.get(&endpoint) else {
                    return false;
                };

                let Some(node) = graph_nodes.get(&graph_port.node) else {
                    return false;
                };

                let endpoint = Endpoint {
                    port: graph_port,
                    node,
                };

                let acted = match cell_at(&graph_links, &foreign, &endpoint, port, channel) {
                    Cell::Exact(id) => Some(Action::Remove(id)),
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
                    Cell::Open | Cell::Foreign => endpoint.exact().map(Action::Add),
                };

                drop(graph_ports);
                drop(graph_nodes);
                drop(graph_links);
                drop(foreign);

                match acted {
                    Some(Action::Remove(id)) => self.global.remove_graph_link(id),
                    Some(Action::Show(link)) => {
                        self.open_windows
                            .show(WindowKind::Rules(RulesFilter::Link(link)));

                        return false;
                    }
                    Some(Action::Add(rule)) => self.global.add_graph_link(port, channel, rule),
                    None => return false,
                }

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
            Msg::Idle => false,
            Msg::Sizes(device) => {
                self.sizes = device;
                true
            }
            Msg::Pick(period) => {
                let Some(device) = self.sizes.take() else {
                    return false;
                };

                // Read, changed and written whole, which is what one row
                // holding a map means: the entry for every other device has to
                // survive a write about this one.
                let mut periods = self.periods();
                periods.set(&device, period);

                let Some(payload) = periods.encode() else {
                    return true;
                };

                self.global
                    .set_config(DevicePeriods::KEY, payload, DevicePeriods::SCOPE);

                true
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

        // Livemix ports in this view's direction become the columns, one per
        // channel, since each channel of a stereo port is a PipeWire port of
        // its own and is patched separately.
        // Narrowed to one port when the window is showing one; see
        // `Props::filter_port`. Still every channel of it, because a stereo
        // port's two sides are patched separately and showing one of them
        // would be showing half the wiring.
        let filter_port = ctx.props().filter_port;

        let cols = ports
            .values()
            .filter(|p| p.direction == direction)
            .filter(|p| filter_port.is_empty() || p.id == filter_port)
            .flat_map(|p| {
                p.channels().map(move |channel| Column {
                    port: p.id,
                    channel: channel as u32,
                    side: p.channel_side(channel),
                    name: p.name.clone(),
                    channels: p.kind.channels(),
                    style: p.style,
                })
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
    /// The press one cell carries, made the first time that cell is drawn and
    /// handed out unchanged after that. See [`GraphLinks::presses`].
    fn press(
        &self,
        ctx: &Context<Self>,
        port: PortId,
        channel: u32,
        endpoint: GlobalId,
    ) -> Callback<()> {
        self.presses
            .borrow_mut()
            .entry((port, channel, endpoint))
            .or_insert_with(|| {
                ctx.link().callback(move |()| Msg::Cell {
                    port,
                    channel,
                    endpoint,
                })
            })
            .clone()
    }

    /// What each device has been asked to run at, as stored.
    ///
    /// Read out of the shared configuration rather than handed down as a prop:
    /// it is one row read in one place, and threading it through every window
    /// between here and the application root would be a lot of plumbing for a
    /// setting the patchbay is the only reader of.
    fn periods(&self) -> DevicePeriods {
        self.global
            .configs()
            .borrow()
            .get(&DevicePeriods::KEY)
            .and_then(DevicePeriods::decode)
            .unwrap_or_default()
    }

    /// Whether a node is one whose period is livemix's to choose, and if so what
    /// it has been asked for.
    ///
    /// **Two things have to be true**, and each of them is a different way of
    /// there being no question to ask:
    ///
    /// - The running backend opens its own devices
    ///   ([`QuantumControl::PerStream`]). Under a negotiated quantum there is
    ///   one graph size and every device on the machine runs to it, so a second
    ///   answer would describe nothing.
    /// - The node came out of *that* backend. The patchbay draws every node
    ///   livemix can see, and a run published by something else is not livemix's
    ///   to open.
    ///
    /// **The clock endpoint is not a third.** It was, for one commit, on the
    /// argument that its period *is* the desk's cycle and so has a setting
    /// already — but that made the one device whose buffer size matters most the
    /// one device whose buffer size could not be set, and it made a size set on
    /// a device vanish the moment something was patched out to it. On this
    /// backend every stream is opened with a period of its own; the clock's
    /// being the cycle as well is a consequence of it being the clock, not a
    /// reason to take the choice away.
    fn period_of(&self, node: &GraphNode, periods: &DevicePeriods) -> Option<Period> {
        let clock = self.global.clock().borrow();

        let control = clock.backend.map_or(QuantumControl::Negotiated, |kind| {
            kind.capabilities().quantum
        });

        if control != QuantumControl::PerStream || node.backend_kind() != clock.backend {
            return None;
        }

        let name = node.name()?;

        Some(Period {
            wanted: periods.get(name),
            is_clock: clock.device.as_ref().is_some_and(|d| d.id == name),
        })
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
                </div>
            };
        }

        // Read once for the whole grid rather than per node head: it is one
        // configuration row decoded, and decoding it as many times as the
        // machine has devices would be the widest grid in the application doing
        // it on every render.
        let periods = self.periods();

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
        // told apart as well.
        let width = cols.len() + 2 + usize::from(by_backend);

        // The column heads: our own ports, one band per channel. A stereo port
        // is named once over its pair (see `Column`), so a head down here says
        // only which side it is, and the press that narrows this window to a
        // port is on the name that stands over them.
        let mut head = Vec::with_capacity(cols.len());
        let mut names = Vec::with_capacity(cols.len());

        for col in cols {
            let port = col.port;
            let grouped = col.channels > 1;
            let onclick = ctx.link().callback(move |()| Msg::Filter(port));

            // **What a channel already carries, said on the channel itself.**
            // Nothing else in the matrix says it: a strip that picked up five
            // links because five patching attempts each left one behind looked
            // exactly like one that was meant to. Only past one, since one link
            // on a channel is the ordinary case and a badge on every column would
            // say nothing.
            let carried = carried(graph_links, col.port, col.channel);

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
                        (col.channel > 0).then_some("matrix-shade-column"),
                    )}
                    style={col.style.port_style()}
                >
                    <Channel
                        vertical=true
                        onclick={(!grouped).then(|| onclick.clone())}
                        style={col.style}
                        source={SampleSource::Port(port)}
                        channel={col.channel as usize}
                        title={self.l10n.text("graph-filter-port")}>
                        <span class="name">{col.side.clone()}</span>
                        {carried}
                    </Channel>
                </section>
            });

            // One head per run, written over the first channel of it; the rest
            // of the run contributes the empty cell that carries the heads after
            // it into the right columns.
            names.push(match (grouped, col.channel) {
                (true, 0) => html! {
                    <section
                        class="matrix-cell matrix-col matrix-group-head matrix-shade"
                        style={format!(
                            "grid-column: span {}; {}",
                            col.channels,
                            col.style.port_style(),
                        )}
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

        // A cell each for the columns of names, rather than one corner spanning
        // them: an empty cell needs no telling how far to reach, and the corner
        // is the one of them that stands beside the ticks.
        let corner = html! { <section class="matrix-cell matrix-corner" /> };
        let filler = html! { <section class="matrix-cell" /> };

        // The name columns as the header rows see them: every one a filler, and
        // as many as the body below writes.
        let name_cols = 2 + usize::from(by_backend);
        let fillers = vec![filler.clone(); name_cols];

        // The same, with the one that stands beside the ticks made the corner.
        // Outermost first, which is the order the body writes them in where the
        // names lead; where they follow, both are reversed together.
        let mut heads = fillers.clone();
        heads.pop();
        heads.push(corner);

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

        let header = if row_header_right {
            let heads = heads.into_iter().rev().collect::<Vec<_>>();

            html! {
                <>
                    {named}
                    <section class="matrix-row">{for head}{for heads}</section>
                </>
            }
        } else {
            html! {
                <>
                    {named}
                    <section class="matrix-row">{for heads}{for head}</section>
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
                            "matrix-run",
                            "matrix-group-side",
                            "matrix-shade",
                            row_header_right.then_some("matrix-shade-column"),
                        )}
                        style={format!("grid-row: span {}; {color}", backend_rows.len())}
                        title={label.clone()}
                    >
                        <span class="graph-node"><span>{label}</span></span>
                    </section>
                }
            });

            let mut i = 0;

            while i < backend_rows.len() {
                let node = backend_rows[i].node;
                let first = i;

                while i < backend_rows.len() && backend_rows[i].node.id == node.id {
                    i += 1;
                }

                let group = &backend_rows[first..i];

                // What the run of rows naming this node's ports is shaded in. Its
                // name rather than its id, so the same device comes back the same
                // colour; see `node_color`.
                let color = node_color(node.name().unwrap_or_default());

                // **A label unless this device's own period is livemix's to
                // choose.** What a node is wired to is the run of ticks beside
                // it, so there was nothing here to press — but on a backend that
                // opens its own devices the node *is* a device livemix opens,
                // and the size it is opened at is a setting about that device
                // and nothing else. It belongs on the thing it is about, which
                // is this row; see `GraphLinks::period_of` for the ways there is
                // no question to ask.
                let title = node.name().unwrap_or_default().to_owned();

                let name = match self.period_of(node, &periods) {
                    None => html! {
                        <span class="graph-node" {title}>
                            <span>{node.label()}</span>
                        </span>
                    },
                    Some(period) => {
                        let device = title.clone();
                        let open = self.sizes.as_deref() == Some(device.as_str());

                        let onclick = ctx.link().callback(move |_: MouseEvent| match open {
                            true => Msg::Sizes(None),
                            false => Msg::Sizes(Some(device.clone())),
                        });

                        // The size it has been asked for, on the row it is about
                        // — and nothing where nobody has asked, which is the
                        // ordinary state and means the desk's own size. The same
                        // chip a channel carrying more than one link wears, for
                        // the same reason: a small number said on the thing it
                        // is true of.
                        let asked = period.wanted.map(|period| {
                            html! {
                                <span
                                    class="matrix-carried"
                                    title={self.l10n.msg(
                                        "graph-period",
                                        &args([("frames", period.to_string())]),
                                    )}
                                >
                                    {period.to_string()}
                                </span>
                            }
                        });

                        // The clock device's answer reaches further than itself
                        // — the desk's cycle is its period — so its press says
                        // so rather than reading like every other row's.
                        let hint = match period.is_clock {
                            true => "graph-period-pick-clock",
                            false => "graph-period-pick",
                        };

                        html! {
                            <button
                                type="button"
                                class={classes!("graph-node", "graph-node-press",
                                    open.then_some("active"))}
                                ref={open.then(|| self.sizes_anchor.clone()).unwrap_or_default()}
                                aria-expanded={open.to_string()}
                                title={self.l10n.msg(hint, &args([("device", title)]))}
                                {onclick}
                            >
                                <span>{node.label()}</span>
                                {asked}
                            </button>
                        }
                    }
                };

                let mut group_rows = Vec::with_capacity(group.len());

                for (row, endpoint) in group.iter().enumerate() {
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
                    let group_head = (row == 0).then(|| {
                        html! {
                            <section
                                class={classes!(
                                    "matrix-cell",
                                    "matrix-run",
                                    "matrix-group-side",
                                    "matrix-shade",
                                    row_header_right.then_some("matrix-shade-column"),
                                )}
                                style={format!("grid-row: span {}; {color}", group.len())}
                            >
                                {name.clone()}
                            </section>
                        }
                    });

                    let label = endpoint.port.label();

                    let side = html! {
                        <section
                            class={classes!(
                                "matrix-cell",
                                "matrix-side",
                                "matrix-name",
                                "matrix-shade",
                                (!row_header_right).then_some("matrix-shade-column"),
                                (row > 0).then_some("matrix-shade-row"),
                            )}
                            style={color.clone()}
                            title={label.clone()}
                        >
                            {label}
                        </section>
                    };

                    let mut ticks = Vec::with_capacity(cols.len());

                    for col in cols {
                        let (port_id, channel) = (col.port, col.channel);

                        let cell = cell_at(graph_links, foreign, endpoint, port_id, channel);
                        let checked = matches!(cell, Cell::Exact(_) | Cell::ByRule(_));
                        let by_rule = matches!(cell, Cell::ByRule(_));
                        let unadopted = matches!(cell, Cell::Foreign);

                        let onclick = self.press(ctx, port_id, channel, endpoint.port.id);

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

                    // The names are read after the ticks where the signal leaves
                    // livemix towards what they name, and before them where it
                    // arrives from there — and the backend, which is the outermost
                    // of them, is furthest from the ticks either way.
                    let cells = if row_header_right {
                        ticks
                            .into_iter()
                            .chain([side])
                            .chain(group_head)
                            .chain(backend_head)
                            .collect::<Vec<_>>()
                    } else {
                        backend_head
                            .into_iter()
                            .chain(group_head)
                            .chain([side])
                            .chain(ticks)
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

        // The same menu the toolbar and the clock page open, asked about one
        // device instead of about the desk: the sizes, and what each is worth in
        // latency, are described in exactly one place. Rendered beside the grid
        // rather than inside a cell of it — it hangs off its head by the anchor,
        // and a menu inside a `grid` cell would be laid out as one.
        let sizes = self.sizes.as_deref().map(|device| {
            let link = ctx.link();

            // The rate the *desk* is running at, which is what turns a size into
            // a latency. One rate for every endpoint by construction: livemix
            // asks the engine to convert into the clock's, so a device's own
            // period is that many frames of the same seconds.
            let rate = self.global.clock().borrow().rate;

            // What this device has been asked for, and `None` where nobody has
            // asked — which the menu marks as `Auto` and is the honest reading:
            // there is no number set, and it is running at whatever the desk is
            // asking for.
            let quantum = periods.get(device);

            // **And what this device will actually take**, which is the whole
            // point of the menu hanging off a device's own row: a list of powers
            // of two is a list about nothing in particular, and this one is
            // about the endpoint whose name is on the button.
            let reports = rows
                .iter()
                .map(|row| row.node)
                .find(|node| node.name() == Some(device))
                .and_then(api::GraphNode::periods);

            html! {
                <BufferSizes
                    anchor={self.sizes_anchor.clone()}
                    {quantum}
                    {rate}
                    periods={reports}
                    on_pick={link.callback(Msg::Pick)}
                    on_close={link.callback(|()| Msg::Sizes(None))}
                />
            }
        });

        html! {
            // No heading: the window this is in is titled after it, and saying
            // it twice costs a row of the matrix's height to do so.
            <>
                <section {class} {style}>
                    {header}
                    {for body}
                </section>
                {sizes}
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
