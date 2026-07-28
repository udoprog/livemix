use std::collections::BTreeMap;

use api::{
    Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, PortId, Rule, SampleTarget, Style,
};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{LineMeter, Toggle};
use crate::l10n::L10n;
use crate::state::{Change, GraphLink, Listener};
use crate::ui::{GraphFilter, OpenWindows, RulesFilter, WindowId};

/// A row in the matrix: one port out in the graph, and the node that owns it.
///
/// One row per *port*, not per name. Two identical devices publish the same
/// `node.name` and the same `port.name`, and used to collapse into one row
/// because a link named exactly that pair and reached both. A link is a rule
/// now, and a rule can tell them apart — by `object.path`, by which card they
/// are on — so a row that stood for both would be a row whose tick was true of
/// one of them and a guess about the other.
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

/// A column in a matrix: one channel of one livemix port, with its label and
/// the colours that port is drawn with. A stereo port contributes a column per
/// channel, so each side can be patched independently.
type LivemixColumn = (PortId, u32, String, Style);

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
    /// Link one channel to exactly one port out in the graph.
    AddLink {
        port: PortId,
        channel: u32,
        rule: Rule,
    },
    RemoveLink(GraphLinkId),
    /// Show the rules for one of livemix's ports, which is what a press on a
    /// cell held by a rule asks for.
    ShowRules(PortId),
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
            selected: None,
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
            Msg::ToggleNode(node) => {
                self.selected = (self.selected != Some(node)).then_some(node);
                true
            }
            Msg::AddLink {
                port,
                channel,
                rule,
            } => {
                self.global.add_graph_link(port, channel, rule);
                true
            }
            Msg::ShowRules(port) => {
                self.open_windows
                    .show(WindowId::Rules(RulesFilter::port(port)));
                false
            }
            Msg::RemoveLink(id) => {
                self.global.remove_graph_link(id);
                true
            }
            Msg::Filter(port) => {
                // Replaced rather than opened: what a filter names is the
                // window's identity, and this is the same panel showing less of
                // the graph, not a second one beside it.
                let direction = ctx.props().direction;

                self.open_windows.retarget(
                    WindowId::Graph(GraphFilter::port(direction, ctx.props().filter_port)),
                    WindowId::Graph(GraphFilter::port(direction, port)),
                );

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
                p.channels()
                    .map(move |channel| (p.id, channel as u32, p.channel_label(channel), p.style))
            })
            .collect::<Vec<_>>();

        // A livemix input captures from external outputs; a livemix output
        // feeds external inputs. So the external rows are of the opposite
        // direction — the same rule the server applies when it decides what a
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

/// A subtle, stable background tint derived from a node name, so external ports
/// belonging to the same node read as one visual group.
fn node_tint(node_name: &str) -> String {
    // FNV-1a hash of the name folded into a hue.
    let mut h: u32 = 2166136261;

    for b in node_name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }

    let hue = h % 360;
    format!("hsla({hue}, 60%, 50%, 0.18)")
}

impl GraphLinks {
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

    /// Render one connection matrix as a CSS grid: livemix ports are the
    /// columns across the top (diagonal headers), external ports the rows, and
    /// a checkbox at each intersection creates or removes a link. Each external
    /// node occupies its own column whose label spans, and is vertically
    /// centered across, all of that node's ports, using `grid-row: N / span`.
    fn matrix(
        &self,
        ctx: &Context<Self>,
        rows: &[Endpoint<'_>],
        cols: &[LivemixColumn],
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

        let n = cols.len();

        // Grid columns: for inputs the node/port labels are on the left, for
        // outputs on the right (signal leaves livemix towards the node).
        let (node_col, port_col, check_base) = if row_header_right {
            (n + 2, n + 1, 1)
        } else {
            (1, 2, 3)
        };

        let checks = format!("repeat({n}, 3em)");
        let template_columns = if row_header_right {
            format!("{checks} max-content max-content")
        } else {
            format!("max-content max-content {checks}")
        };

        // Rows are sorted by node, so each node is a contiguous run. Walk them
        // assigning grid rows, inserting an extra row after an expanded group
        // for its inline live-link detail. `row_of[i]` is the grid row of port
        // `i`.
        struct GroupPlacement {
            first: usize,
            start_row: usize,
            span: usize,
            expanded: bool,
            detail_row: Option<usize>,
        }

        let mut row_of = vec![0usize; rows.len()];
        let mut groups: Vec<GroupPlacement> = Vec::new();
        let mut cursor = 2usize;
        let mut i = 0;

        while i < rows.len() {
            let node = rows[i].node.id;
            let first = i;
            let start_row = cursor;

            while i < rows.len() && rows[i].node.id == node {
                row_of[i] = cursor;
                cursor += 1;
                i += 1;
            }

            let span = i - first;
            let expanded = selected == Some(node);

            let detail_row = if expanded {
                let row = cursor;
                cursor += 1;
                Some(row)
            } else {
                None
            };

            groups.push(GroupPlacement {
                first,
                start_row,
                span,
                expanded,
                detail_row,
            });
        }

        let mut items: Vec<Html> = Vec::new();

        // Per-node background bands, the spanning node label with an expand
        // toggle, and the inline detail row when expanded. Emitted first so the
        // interactive cells paint on top.
        for group in &groups {
            let node = rows[group.first].node;

            // Tinted by what the node is named, so the same device is the same
            // colour between runs — its id is this session's.
            let tint = node_tint(node.name().unwrap_or_default());
            let justify = if row_header_right { "start" } else { "end" };
            let band_span = group.span + usize::from(group.detail_row.is_some());

            items.push(html! {
                <div
                    class="graph-band"
                    style={format!("grid-column: 1 / -1; grid-row: {} / span {band_span}; background-color: {tint};", group.start_row)}>
                </div>
            });

            let class = if group.expanded {
                "graph-node selected"
            } else {
                "graph-node"
            };

            let icon = if group.expanded {
                "icon chevron-down"
            } else {
                "icon chevron-right"
            };

            let id = node.id;
            let toggle = ctx.link().callback(move |_| Msg::ToggleNode(id));

            items.push(html! {
                <div
                    {class}
                    title={node.name().unwrap_or_default().to_owned()}
                    onclick={toggle}
                    style={format!("grid-column: {node_col}; grid-row: {} / span {}; justify-self: {justify};", group.start_row, group.span)}>
                    <span class={icon} />
                    <span>{node.label()}</span>
                </div>
            });

            if let (Some(detail_row), Some(detail)) = (group.detail_row, detail) {
                items.push(html! {
                    <div
                        class="graph-detail"
                        style={format!("grid-column: 1 / -1; grid-row: {detail_row};")}>
                        {detail.clone()}
                    </div>
                });
            }
        }

        // Diagonal column headers: our own ports, with a live meter.
        for (c, (port_id, channel, name, style)) in cols.iter().enumerate() {
            let col = check_base + c;

            // Spanning every row rather than sitting in the first one, so that
            // it has the whole column to be sticky *in*: a grid item can only
            // travel inside its own grid area, and one confined to row 1 would
            // scroll away with everything else.
            // Narrows the matrix to this port, in this window. The header spans
            // every row so that it can be sticky, and so takes no pointer events
            // itself — the label inside it takes them back, which is also the
            // only part of the column that looks like a thing to press.
            let port = *port_id;
            let onfilter = ctx.link().callback(move |_: MouseEvent| Msg::Filter(port));

            items.push(html! {
                <div class="graph-col-header" style={format!("grid-column: {col}; grid-row: 1 / -1;")}>
                    <port
                        class="graph-col-filter"
                        style={style.port_style()}
                        title={self.l10n.text("graph-filter-port")}
                        onclick={onfilter}
                    >
                        {name.clone()}

                        <LineMeter
                            target={SampleTarget::Port { id: *port_id }}
                            channel={*channel as usize} />
                    </port>
                </div>
            });
        }

        // Port labels and the checkbox grid.
        for (i, endpoint) in rows.iter().enumerate() {
            let grid_row = row_of[i];
            let align = if row_header_right { "left" } else { "right" };
            let label = endpoint.port.label();

            items.push(html! {
                <div
                    class="graph-port"
                    title={label.clone()}
                    style={format!("grid-column: {port_col}; grid-row: {grid_row}; text-align: {align};")}>
                    {label}
                </div>
            });

            // What a rule is asked about: this port's properties over its
            // node's, which is the same question the server answers when it
            // decides what to connect.
            let props = endpoint.port.matched(endpoint.node);
            let exact = endpoint.exact();

            for (c, (port_id, channel, _, _)) in cols.iter().enumerate() {
                let col = check_base + c;
                let port_id = *port_id;
                let channel = *channel;

                // The first link on this channel whose rule reaches this port.
                // Exact when the rule is the one a press here would have
                // written, which is what decides whether a press can take it
                // away again.
                let mut cell = Cell::Open;

                for (&id, gl) in graph_links.iter() {
                    if gl.port != port_id || gl.channel != channel || !gl.rule.is_match(&props) {
                        continue;
                    }

                    cell = if exact.as_ref() == Some(&gl.rule) {
                        Cell::Exact(id)
                    } else {
                        Cell::ByRule(id)
                    };

                    // An exact match is the most specific thing that can be
                    // said about this cell, so nothing later can improve on it.
                    if matches!(cell, Cell::Exact(_)) {
                        break;
                    }
                }

                let checked = !matches!(cell, Cell::Open);
                let by_rule = matches!(cell, Cell::ByRule(_));

                let exact = exact.clone();

                let onclick = ctx.link().batch_callback(move |()| match cell {
                    Cell::Exact(id) => Some(Msg::RemoveLink(id)),
                    // Not undone here: the rule that made this connection names
                    // other ports too, and unticking one of them would be
                    // deleting or narrowing something somebody wrote. The rules
                    // window is where that is done, so that is where this goes.
                    Cell::ByRule(_) => Some(Msg::ShowRules(port_id)),
                    Cell::Open => Some(Msg::AddLink {
                        port: port_id,
                        channel,
                        rule: exact.clone()?,
                    }),
                });

                items.push(html! {
                    <div class="graph-cell" style={format!("grid-column: {col}; grid-row: {grid_row};")}>
                        <Toggle {checked} {by_rule} {onclick} />
                    </div>
                });
            }
        }

        // A backdrop behind the pinned header, so the external ports scrolling
        // under it do not read through the gaps between the diagonal labels.
        // First in the grid, so everything interactive is emitted over it.
        let backdrop = html! {
            <div class="graph-head-backdrop" style="grid-column: 1 / -1; grid-row: 1 / -1;" />
        };

        html! {
            // No heading: the window this is in is titled after it, and saying
            // it twice costs a row of the matrix's height to do so.
            <div class="graph-page">
                // Only this scrolls. Our own ports are the header, and a header
                // that scrolls away is a matrix of ticks with nothing saying
                // what they connect.
                <div class="graph-matrix" style={format!("grid-template-columns: {template_columns};")}>
                    {backdrop}
                    {for items.into_iter()}
                </div>
            </div>
        }
    }
}
