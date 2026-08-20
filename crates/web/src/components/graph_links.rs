use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use api::{Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, PortId, Rule, Style};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{Channel, SampleSource, Toggle};
use crate::l10n::L10n;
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

    cell
}

/// The colour one external node's run of rows is drawn in, as the property every
/// name cell in a matrix is shaded from.
///
/// A node out in the graph has no colour anybody chose, so it is given one from
/// its name: the same device is the same colour between runs, where its id is
/// this session's. It is what tells one run of ports from the next in a window
/// where the names alone are `playback_FL`, `playback_FR`, `capture_FL`.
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
    /// Toggle the detailed live-link view for an external node group.
    ToggleNode(GlobalId),
    /// Narrow this window to one of livemix's own ports.
    Filter(PortId),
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
    /// The node group to open onto, and which the window remembers.
    ///
    /// A starting point rather than a controlled value: which group is
    /// expanded is this matrix's own business while it is up, but every change
    /// is reported back through `onexpand`, so what the window holds is what the
    /// matrix decided. It is the *window's* because there is a links window per
    /// part of the graph, and the layout holding it is the session's: a group
    /// opened on one screen is opened on the screen beside it.
    ///
    /// A graph id belongs to one run of the daemon, so what a restart puts back
    /// may name whatever object inherited the number, and one naming nothing at
    /// all expands nothing, which is how this comes up anyway.
    #[prop_or_default]
    pub(crate) expanded: Option<GlobalId>,
    /// Reports the group now expanded, so the window can remember it.
    #[prop_or_default]
    pub(crate) onexpand: Callback<Option<GlobalId>>,
    pub(crate) onwebsocketerror: Callback<ws::Error>,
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
    /// The node group whose live links are expanded, by graph id: two nodes can
    /// share a name and are two groups.
    selected: Option<GlobalId>,
    /// The press each cell of the matrix carries, made once per cell.
    ///
    /// The patchbay is the widest grid in the application, and every tick in it
    /// used to build a callback, and clone a `Rule` into it, on every render.
    /// A press names its two ends and nothing else now (see [`Msg::Cell`]), so
    /// it is the same press for as long as that cell is there. The same memo the
    /// routing matrix keeps, for the same reason.
    presses: RefCell<HashMap<(PortId, u32, GlobalId), Callback<()>>>,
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
            _global_handle,
            _ports,
            _graph,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            selected: ctx.props().expanded,
            presses: RefCell::new(HashMap::new()),
        }
    }

    #[inline]
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        // The layout is the session's, so this moves when another screen looking
        // through it opens a group, and when this window is rebuilt from a
        // stored arrangement. Adopted rather than reported back: it is already
        // what is recorded.
        if ctx.props().expanded != old.expanded {
            self.selected = ctx.props().expanded;
        }

        ctx.props().ready != old.ready
            || ctx.props().direction != old.direction
            || ctx.props().filter_port != old.filter_port
            || ctx.props().expanded != old.expanded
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
            // Reported so the window holds it: reopening this matrix with
            // nothing expanded loses the choice the press that got here just
            // made, and the screen beside this one never hears about it.
            Msg::ToggleNode(node) => {
                self.selected = (self.selected != Some(node)).then_some(node);
                ctx.props().onexpand.emit(self.selected);
                true
            }
            Msg::Cell {
                port,
                channel,
                endpoint,
            } => {
                let graph_ports = self.global.graph_ports().borrow();
                let graph_nodes = self.global.graph_nodes().borrow();
                let graph_links = self.global.graph_links().borrow();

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

                let acted = match cell_at(&graph_links, &endpoint, port, channel) {
                    Cell::Exact(id) => Some(Action::Remove(id)),
                    // Not undone here: the rule that made this connection names
                    // other ports too, and unticking one of them would be
                    // deleting or narrowing something somebody wrote. The rules
                    // window is where that is done, so that is where this goes,
                    // opened on the rule that answers for this cell.
                    Cell::ByRule(link) => Some(Action::Show(link)),
                    Cell::Open => endpoint.exact().map(Action::Add),
                };

                drop(graph_ports);
                drop(graph_nodes);
                drop(graph_links);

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
        }
    }

    #[inline]
    fn view(&self, ctx: &Context<Self>) -> Html {
        let direction = ctx.props().direction;

        let ports = self.global.ports().borrow();
        let graph_links = self.global.graph_links().borrow();
        let graph_nodes = self.global.graph_nodes().borrow();
        let graph_ports = self.global.graph_ports().borrow();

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
        // to. Sorted by what the node is *called* so the rows group the way a
        // reader expects; the model underneath is in the order the daemon built
        // the graph in, which is nobody's idea of alphabetical.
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

        rows.sort_by_key(|e| (e.node.label(), e.node.id.get(), e.port.label()));

        // For outputs the signal leaves livemix towards the external node, so
        // put the external labels on the right; for inputs they stay on the
        // left.
        let row_header_right = direction == Direction::Output;

        // The live-link detail for the expanded node group, rendered inline in
        // the grid band rather than below it.
        let detail = self
            .selected
            .map(|selected| self.node_detail(selected, direction, &graph_links, &ports));

        self.matrix(
            ctx,
            &rows,
            &cols,
            &graph_links,
            row_header_right,
            self.selected,
            detail.as_ref(),
        )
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

    /// Build the live-link detail for one external node group: every runtime
    /// link that landed on `selected`, in signal-flow order.
    ///
    /// Matched on the node's id rather than on anything a link says, because a
    /// link says a rule now: which node it reached is a fact about the
    /// connection that was made, and the connection is what reports it.
    fn node_detail(
        &self,
        selected: GlobalId,
        direction: Direction,
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        ports: &crate::state::ById<PortId, crate::state::Port>,
    ) -> Html {
        let runtime = self.global.runtime_links().borrow();

        let entries = runtime
            .iter()
            .filter_map(|rl| {
                if rl.node != selected {
                    return None;
                }

                let gl = graph_links.get(&rl.graph_link)?;

                // Name the channel too, since each side of a stereo port is
                // linked separately.
                let livemix = ports
                    .get(&gl.port)
                    .map(|p| p.channel_label(gl.channel as usize))
                    .unwrap_or_else(|| "?".to_owned());

                let node = rl.node_label.clone().unwrap_or_else(|| rl.node.to_string());

                let port_name = rl.port_name.clone().unwrap_or_else(|| rl.port.to_string());
                let external = format!("{node} [{}] : {port_name}", rl.node);
                let status = if rl.active { "active" } else { "pending" };
                let status_class = if rl.active { "btn btn-primary" } else { "btn" };

                // Order the endpoints in signal-flow direction.
                let (from, to) = match direction {
                    Direction::Input => (external, livemix),
                    Direction::Output => (livemix, external),
                };

                Some(html! {
                    <li class="columns">
                        <span>{from}</span>
                        <span class="icon arrow-right" />
                        <span>{to}</span>
                        <span class={status_class}>{status}</span>
                    </li>
                })
            })
            .collect::<Vec<_>>();

        if entries.is_empty() {
            html! { <span class="btn btn-warning">{self.l10n.text("graph-no-links")}</span> }
        } else {
            html! { <ul class="rows">{for entries}</ul> }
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
    // Every argument is one axis of the grid or one thing drawn against it.
    // A struct would be the same list named twice, on a function with one
    // caller.
    #[allow(clippy::too_many_arguments)]
    fn matrix(
        &self,
        ctx: &Context<Self>,
        rows: &[Endpoint<'_>],
        cols: &[Column],
        graph_links: &BTreeMap<GraphLinkId, GraphLink>,
        row_header_right: bool,
        selected: Option<GlobalId>,
        detail: Option<&Html>,
    ) -> Html {
        if rows.is_empty() || cols.is_empty() {
            return html! {
                <div class="rows">
                    <span class="btn btn-warning">{self.l10n.text("graph-no-ports")}</span>
                </div>
            };
        }

        // Two columns of names beside the ticks: which node a row is on, and
        // which of that node's ports it is.
        let width = cols.len() + 2;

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

        // A cell each for the two columns of names, rather than one corner
        // spanning both: an empty cell needs no telling how far to reach, and
        // the corner is the one of the two that stands beside the ticks.
        let corner = html! { <section class="matrix-cell matrix-corner" /> };
        let filler = html! { <section class="matrix-cell" /> };

        // The names stand in a row of their own above the channels, and only
        // where there is a port with more than one channel to stand over.
        let named = cols.iter().any(|col| col.channels > 1).then(|| {
            if row_header_right {
                html! {
                    <section class="matrix-row">
                        {for names}{filler.clone()}{filler.clone()}
                    </section>
                }
            } else {
                html! {
                    <section class="matrix-row">
                        {filler.clone()}{filler.clone()}{for names}
                    </section>
                }
            }
        });

        let header = if row_header_right {
            html! {
                <>
                    {named}
                    <section class="matrix-row">{for head}{corner}{filler}</section>
                </>
            }
        } else {
            html! {
                <>
                    {named}
                    <section class="matrix-row">{filler}{corner}{for head}</section>
                </>
            }
        };

        // Rows are sorted by node, so each node is a contiguous run and a run is
        // one group.
        let mut body = Vec::new();
        let mut i = 0;

        while i < rows.len() {
            let node = rows[i].node;
            let first = i;

            while i < rows.len() && rows[i].node.id == node.id {
                i += 1;
            }

            let group = &rows[first..i];
            let expanded = selected == Some(node.id);
            let id = node.id;

            // What the run of rows naming this node's ports is shaded in. Its
            // name rather than its id, so the same device comes back the same
            // colour; see `node_color`.
            let color = node_color(node.name().unwrap_or_default());

            let name = html! {
                <button
                    type="button"
                    class={classes!("graph-node", expanded.then_some("selected"))}
                    title={node.name().unwrap_or_default().to_owned()}
                    aria-expanded={expanded.to_string()}
                    onclick={ctx.link().callback(move |_| Msg::ToggleNode(id))}>
                    <span class={if expanded { "icon chevron-down" } else { "icon chevron-right" }} />
                    <span>{node.label()}</span>
                </button>
            };

            let mut group_rows = Vec::with_capacity(group.len() + 1);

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

                    let cell = cell_at(graph_links, endpoint, port_id, channel);
                    let checked = !matches!(cell, Cell::Open);
                    let by_rule = matches!(cell, Cell::ByRule(_));

                    let onclick = self.press(ctx, port_id, channel, endpoint.port.id);

                    ticks.push(html! {
                        <section class="matrix-cell route">
                            <Toggle {checked} {by_rule} {onclick} />
                        </section>
                    });
                }

                // The names are read after the ticks where the signal leaves
                // livemix towards what they name, and before them where it
                // arrives from there.
                let cells = if row_header_right {
                    ticks
                        .into_iter()
                        .chain([side])
                        .chain(group_head)
                        .collect::<Vec<_>>()
                } else {
                    group_head
                        .into_iter()
                        .chain([side])
                        .chain(ticks)
                        .collect::<Vec<_>>()
                };

                group_rows.push(html! {
                    <section class="matrix-row">{for cells}</section>
                });
            }

            if let (true, Some(detail)) = (expanded, detail) {
                group_rows.push(html! {
                    <section class="matrix-row">
                        <section class="matrix-cell matrix-group-detail graph-detail">
                            {detail.clone()}
                        </section>
                    </section>
                });
            }

            body.push(html! { <>{for group_rows}</> });
        }

        let class = classes!("matrix", row_header_right.then_some("matrix-end"));

        // Every column is sized by what is in it, which is what a grid has to be
        // told: the two of names by the longest name, and each of the rest by
        // the tick under it.
        let style = format!("grid-template-columns: repeat({width}, max-content);");

        html! {
            // No heading: the window this is in is titled after it, and saying
            // it twice costs a row of the matrix's height to do so.
            <section {class} {style}>
                {header}
                {for body}
            </section>
        }
    }
}
