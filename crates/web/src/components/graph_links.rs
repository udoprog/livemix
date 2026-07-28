use std::collections::{BTreeMap, HashMap};

use api::{Direction, GraphLinkId, PortId, SampleTarget, Style};
use musli_web::web03::prelude::*;
use wasm_bindgen::UnwrapThrowExt;
use yew::prelude::*;

use crate::Global;
use crate::components::{LineMeter, Toggle};
use crate::l10n::L10n;
use crate::state::{Change, Listener};
use crate::ui::{GraphFilter, OpenWindows, WindowId};

/// A row in a matrix: an external port endpoint. `(node.name identity, node
/// display label, port.name, object.path)`.
type ExternalColumn = (String, String, String, Option<String>);

/// A column in a matrix: one channel of one livemix port, with its label and
/// the colours that port is drawn with. A stereo port contributes a column per
/// channel, so each side can be patched independently.
type LivemixColumn = (PortId, u32, String, Style);

/// Lookup from (livemix port, channel, external node, external port) to the
/// link's id.
type LinkLookup = HashMap<(PortId, u32, String, String), GraphLinkId>;

pub(crate) enum Msg {
    SetL10n(L10n),
    SetOpenWindows(OpenWindows),
    /// Something this component reads moved.
    Changed,
    AddLink {
        port: PortId,
        channel: u32,
        node_name: String,
        port_name: String,
        object_path: Option<String>,
    },
    RemoveLink(GraphLinkId),
    /// Toggle the detailed live-link view for an external node group.
    ToggleNode(String),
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
    /// The external node group (by `node.name`) whose live links are expanded.
    selected: Option<String>,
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
            Msg::ToggleNode(node_name) => {
                self.selected = if self.selected.as_deref() == Some(node_name.as_str()) {
                    None
                } else {
                    Some(node_name)
                };

                true
            }
            Msg::AddLink {
                port,
                channel,
                node_name,
                port_name,
                object_path,
            } => {
                self.global
                    .add_graph_link(port, channel, node_name, port_name, object_path);

                true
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

        // (livemix port, external node.name, external port.name) -> link id.
        let mut link_by_key: LinkLookup = HashMap::new();

        for (&id, gl) in graph_links.iter() {
            link_by_key.insert(
                (
                    gl.port,
                    gl.channel,
                    gl.node_name.clone(),
                    gl.port_name.clone(),
                ),
                id,
            );
        }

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
        // direction.
        let wanted = match direction {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        };

        // One row per endpoint a link can *name*, which is a (node.name,
        // port.name) pair rather than a port: two identical devices share a
        // node name, a link naming it fans out to both, and drawing them as two
        // rows would be offering to patch the same link twice.
        //
        // Keyed by that pair, so the rows come out grouped by node and in name
        // order, which is what makes a matrix readable — the model underneath
        // is in the order the daemon built the graph in.
        let mut endpoints: BTreeMap<(String, String), ExternalColumn> = BTreeMap::new();

        for port in graph_ports.values() {
            if port.direction != wanted {
                continue;
            }

            // Every port's node is known: the server sends a node before its
            // ports and removes it after them.
            let Some(node) = graph_nodes.get(&port.node) else {
                continue;
            };

            // The matrix names its endpoints, so one that has no name cannot
            // appear in it. It is still in the model, where a rule can match it
            // on whatever it does carry.
            let (Some(node_name), Some(port_name)) = (node.name(), port.name()) else {
                continue;
            };

            endpoints
                .entry((node_name.to_owned(), port_name.to_owned()))
                .or_insert_with(|| {
                    (
                        node_name.to_owned(),
                        // What the node is called, falling back to what it is
                        // named; identity stays `node.name`.
                        node.label(),
                        port_name.to_owned(),
                        port.object_path()
                            .or_else(|| node.object_path())
                            .map(str::to_owned),
                    )
                });
        }

        let rows = endpoints.into_values().collect::<Vec<_>>();

        // For outputs the signal leaves livemix towards the external node, so
        // put the external labels on the right; for inputs they stay on the
        // left.
        let row_header_right = direction == Direction::Output;

        // The live-link detail for the expanded node group, rendered inline in
        // the grid band rather than below it.
        let detail = self
            .selected
            .as_ref()
            .map(|selected| self.node_detail(selected, direction, &graph_links, &ports));

        self.matrix(
            ctx,
            &rows,
            &cols,
            &link_by_key,
            row_header_right,
            self.selected.as_deref(),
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
    /// link whose graph link targets `selected`, in signal-flow order.
    fn node_detail(
        &self,
        selected: &str,
        direction: Direction,
        graph_links: &BTreeMap<GraphLinkId, crate::state::GraphLink>,
        ports: &crate::state::ById<PortId, crate::state::Port>,
    ) -> Html {
        let runtime = self.global.runtime_links().borrow();

        let entries = runtime
            .iter()
            .filter_map(|rl| {
                let gl = graph_links.get(&rl.graph_link)?;

                if gl.node_name.as_str() != selected {
                    return None;
                }

                // Name the channel too, since each side of a stereo port is
                // linked separately.
                let livemix = ports
                    .get(&gl.port)
                    .map(|p| p.channel_label(gl.channel as usize))
                    .unwrap_or_else(|| "?".to_owned());

                let node = rl
                    .node_label
                    .clone()
                    .unwrap_or_else(|| gl.node_name.clone());
                let external = format!("{node} [{}] : {}", rl.node_id, gl.port_name);
                let status = if rl.active { "active" } else { "pending" };
                let status_class = if rl.active { "btn btn-primary" } else { "btn" };

                // Order the endpoints in signal-flow direction.
                let (from, to) = match direction {
                    Direction::Input => (external, livemix),
                    Direction::Output => (livemix, external),
                };

                Some(html! {
                    <li class="columns columns-center">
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
        rows: &[ExternalColumn],
        cols: &[LivemixColumn],
        link_by_key: &LinkLookup,
        row_header_right: bool,
        selected: Option<&str>,
        detail: Option<&Html>,
    ) -> Html {
        if rows.is_empty() || cols.is_empty() {
            return html! {
                <div class="page">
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
            let node_name = &rows[i].0;
            let first = i;
            let start_row = cursor;

            while i < rows.len() && &rows[i].0 == node_name {
                row_of[i] = cursor;
                cursor += 1;
                i += 1;
            }

            let span = i - first;
            let expanded = selected == Some(node_name.as_str());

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
            let (node_name, node_display, _, _) = &rows[group.first];

            // Colour and grouping key off the stable node.name identity.
            let tint = node_tint(node_name);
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

            let toggle = {
                let node_name = node_name.clone();
                ctx.link()
                    .callback(move |_| Msg::ToggleNode(node_name.clone()))
            };

            items.push(html! {
                <div
                    {class}
                    title={node_name.clone()}
                    onclick={toggle}
                    style={format!("grid-column: {node_col}; grid-row: {} / span {}; justify-self: {justify};", group.start_row, group.span)}>
                    <span class={icon} />
                    <span>{node_display.clone()}</span>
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
        for (i, (node_name, _node_display, port_name, object_path)) in rows.iter().enumerate() {
            let grid_row = row_of[i];
            let align = if row_header_right { "left" } else { "right" };

            items.push(html! {
                <div
                    class="graph-port"
                    title={port_name.clone()}
                    style={format!("grid-column: {port_col}; grid-row: {grid_row}; text-align: {align};")}>
                    {port_name.clone()}
                </div>
            });

            for (c, (port_id, channel, _, _)) in cols.iter().enumerate() {
                let col = check_base + c;

                let key = (*port_id, *channel, node_name.clone(), port_name.clone());
                let existing = link_by_key.get(&key).copied();
                let checked = existing.is_some();

                let port_id = *port_id;
                let channel = *channel;
                let node_name = node_name.clone();
                let port_name = port_name.clone();
                let object_path = object_path.clone();

                // Toggle on click: an existing link is removed, otherwise
                // added.
                let onclick = ctx.link().callback(move |()| {
                    if let Some(id) = existing {
                        Msg::RemoveLink(id)
                    } else {
                        Msg::AddLink {
                            port: port_id,
                            channel,
                            node_name: node_name.clone(),
                            port_name: port_name.clone(),
                            object_path: object_path.clone(),
                        }
                    }
                });

                items.push(html! {
                    <div class="graph-cell" style={format!("grid-column: {col}; grid-row: {grid_row};")}>
                        <Toggle {checked} {onclick} />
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
