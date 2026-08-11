use std::collections::BTreeMap;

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
    /// Show the rule holding a cell, which is what a press on one asks for: the
    /// cell knows which link reached it, so what opens is that rule rather than
    /// the port's whole list with it somewhere inside.
    ShowRule(GraphLinkId),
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
            Msg::AddLink {
                port,
                channel,
                rule,
            } => {
                self.global.add_graph_link(port, channel, rule);
                true
            }
            Msg::ShowRule(link) => {
                self.open_windows
                    .show(WindowKind::Rules(RulesFilter::Link(link)));
                false
            }
            Msg::RemoveLink(id) => {
                self.global.remove_graph_link(id);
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
                p.channels()
                    .map(move |channel| (p.id, channel as u32, p.channel_label(channel), p.style))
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

    /// Render one connection matrix: livemix ports are the columns across the
    /// top, external ports the rows, and a tick at each intersection makes or
    /// takes away a link. Every port of one node is a group, tinted as one band
    /// and headed by the node's name standing beside each of its rows.
    ///
    /// The same `.matrix` the routing and sidechain grids are drawn in: this
    /// *is* that grid, with links in the cells. What it adds is the grouping:
    /// one `.matrix-group` per node, tinted, its head spanning the rows under
    /// it.
    // Every argument is one axis of the grid or one thing drawn against it.
    // A struct would be the same list named twice, on a function with one
    // caller.
    #[allow(clippy::too_many_arguments)]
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

        // Two columns of names beside the ticks: which node a row is on, and
        // which of that node's ports it is.
        let width = cols.len() + 2;

        // The column heads: our own ports, one band per channel, each of them
        // the press that narrows this window to the port it names.
        let mut head = Vec::with_capacity(cols.len());

        for (port_id, channel, name, style) in cols {
            let port = *port_id;
            let onclick = ctx.link().callback(move |()| Msg::Filter(port));

            head.push(html! {
                <section class="matrix-cell matrix-col">
                    <Channel
                        vertical=true
                        {onclick}
                        style={*style}
                        source={SampleSource::Port(port)}
                        channel={*channel as usize}
                        title={self.l10n.text("graph-filter-port")}>
                        <span class="name">{name.clone()}</span>
                    </Channel>
                </section>
            });
        }

        // A cell each for the two columns of names, rather than one corner
        // spanning both: an empty cell needs no telling how far to reach, and
        // the corner is the one of the two that stands beside the ticks.
        let corner = html! { <section class="matrix-cell matrix-corner" /> };
        let filler = html! { <section class="matrix-cell" /> };

        let header = if row_header_right {
            html! { <section class="matrix-row">{for head}{corner}{filler}</section> }
        } else {
            html! { <section class="matrix-row">{filler}{corner}{for head}</section> }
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

            let name = html! {
                <span
                    class={classes!("graph-node", expanded.then_some("selected"))}
                    title={node.name().unwrap_or_default().to_owned()}
                    onclick={ctx.link().callback(move |_| Msg::ToggleNode(id))}>
                    <span class={if expanded { "icon chevron-down" } else { "icon chevron-right" }} />
                    <span>{node.label()}</span>
                </span>
            };

            let mut group_rows = Vec::with_capacity(group.len() + 1);

            for (row, endpoint) in group.iter().enumerate() {
                // The head belongs to every row of the group, so it is written
                // in the first of them and spans the rest.
                let group_head = (row == 0).then(|| {
                    html! {
                        <section
                            class="matrix-cell matrix-group-side"
                            style={format!("grid-row: span {};", group.len())}>
                            {name.clone()}
                        </section>
                    }
                });

                let label = endpoint.port.label();

                let side = html! {
                    <section class="matrix-cell matrix-side" title={label.clone()}>{label}</section>
                };

                // What a rule is asked about: this port's properties over its
                // node's, which is the same question the server answers when it
                // decides what to connect.
                let props = endpoint.port.matched(endpoint.node);
                let exact = endpoint.exact();

                let mut ticks = Vec::with_capacity(cols.len());

                for (port_id, channel, _, _) in cols {
                    let port_id = *port_id;
                    let channel = *channel;

                    // The first link on this channel whose rule reaches this
                    // port. Exact when the rule is the one a press here would
                    // have written, which is what decides whether a press can
                    // take it away again.
                    let mut cell = Cell::Open;

                    for (&id, gl) in graph_links.iter() {
                        if gl.port != port_id || gl.channel != channel || !gl.rule.is_match(&props)
                        {
                            continue;
                        }

                        cell = if exact.as_ref() == Some(&gl.rule) {
                            Cell::Exact(id)
                        } else {
                            Cell::ByRule(id)
                        };

                        // An exact match is the most specific thing that can be
                        // said about this cell, so nothing later can improve on
                        // it.
                        if matches!(cell, Cell::Exact(_)) {
                            break;
                        }
                    }

                    let checked = !matches!(cell, Cell::Open);
                    let by_rule = matches!(cell, Cell::ByRule(_));

                    let exact = exact.clone();

                    let onclick = ctx.link().batch_callback(move |()| match cell {
                        Cell::Exact(id) => Some(Msg::RemoveLink(id)),
                        // Not undone here: the rule that made this connection
                        // names other ports too, and unticking one of them would
                        // be deleting or narrowing something somebody wrote. The
                        // rules window is where that is done, so that is where
                        // this goes, opened on the rule that answers for this
                        // cell.
                        Cell::ByRule(link) => Some(Msg::ShowRule(link)),
                        Cell::Open => Some(Msg::AddLink {
                            port: port_id,
                            channel,
                            rule: exact.clone()?,
                        }),
                    });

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

            // Tinted by what the node is named, so the same device is the same
            // colour between runs; its id is this session's.
            let tint = node_tint(node.name().unwrap_or_default());

            body.push(html! {
                <div class="matrix-group" style={format!("--matrix-tint: {tint};")}>
                    {for group_rows}
                </div>
            });
        }

        let class = classes!(
            "matrix",
            "matrix-grouped",
            row_header_right.then_some("matrix-end")
        );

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
