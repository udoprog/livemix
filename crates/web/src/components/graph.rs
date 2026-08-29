//! **What both matrices read the graph through.** A link between livemix and
//! the machine is a `Rule` over what a port and its node publish, and answering
//! *is this crossing wired* means asking that rule about this endpoint — which
//! the patchbay did for its own grid and the routing matrix now does for the
//! same crossings inside its own.
//!
//! It lives apart from either drawing because it is not about a drawing: nothing
//! here knows which axis an end stands on, how wide a run is, or which window is
//! asking. See `TODO.md` item 30 for why there is one matrix to read it.

use std::collections::{BTreeMap, HashMap};

use api::{
    AudioBackendKind, Color, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, PortId, Rule,
    Style,
};

use crate::state::GraphLink;

/// **What one end out in the graph stands for**, which is one of two things
/// because a node is drawn as a single line until it is opened: the whole
/// device, or one of the ports it publishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Endpoints {
    Port(GlobalId),
    Node(GlobalId),
}

/// A row in the matrix: one port out in the graph, and the node that owns it.
pub(crate) struct Endpoint<'a> {
    pub(crate) port: &'a GraphPort,
    pub(crate) node: &'a GraphNode,
}

impl Endpoint<'_> {
    /// The rule a press on an empty cell writes: this port, of this node, and
    /// nothing else.
    pub(crate) fn exact(&self) -> Option<Rule> {
        Some(Rule::all([
            Rule::equals("node.name", self.node.name()?),
            Rule::equals("port.name", self.port.name()?),
        ]))
    }
}

/// What one crossing currently holds. `Exact` is a rule naming this endpoint
/// and nothing else, which is what a press on an empty crossing writes;
/// `ByRule` is a wider rule that happens to reach it, and cannot be taken back
/// by pressing the crossing it reached.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Linked {
    Open,
    Foreign,
    Exact(GraphLinkId),
    ByRule(GraphLinkId),
}

/// What a press on a cell turns out to mean, once the model has been asked.
pub(crate) enum Action {
    Remove(Vec<GraphLinkId>),
    Show(GraphLinkId),
    Add(Vec<(Rule, u32)>),
}

/// **What a press on one crossing between livemix and the machine means**, read
/// off the model at the moment of the press rather than off what was drawn: a
/// node that has published another port since the grid was laid out is a wider
/// row, and the press is on the row.
///
/// Answering `None` is a press with nothing left to act on -- a row whose ports
/// have gone, or a rectangle that folds to no writes at all.
#[allow(clippy::too_many_arguments)]
pub(crate) fn action(
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    graph_nodes: &BTreeMap<GlobalId, GraphNode>,
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    row: Endpoints,
    direction: Direction,
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Option<Action> {
    let endpoints = endpoints(graph_ports, graph_nodes, row, direction);

    if endpoints.is_empty() {
        return None;
    }

    match cell_over(graph_links, foreign, &endpoints, port, channel, channels) {
        // Every exact link the cell covers, since what is being unwired is the
        // cell: a rectangle that came on with one press goes off with one.
        Linked::Exact(_) => {
            let mut ids = Vec::new();

            for endpoint in &endpoints {
                for channel in span(channel, channels) {
                    if let Linked::Exact(id) =
                        cell_at(graph_links, foreign, endpoint, port, channel)
                    {
                        ids.push(id);
                    }
                }
            }

            Some(Action::Remove(ids))
        }
        // Not undone here: the rule that made this connection names other ports
        // too, and unticking one of them would be deleting or narrowing
        // something somebody wrote. The rules window is where that is done, so
        // that is where this goes, opened on the rule that answers for this
        // cell.
        Linked::ByRule(link) => Some(Action::Show(link)),
        // Adopting is the same press as making one: the rule goes in and the
        // server takes the hand-made link down. Nothing asks for the removal
        // from this end, which would undo somebody's wiring on a rule the server
        // has not accepted. The natural fold over the rectangle; see [`folds`].
        Linked::Open | Linked::Foreign => {
            // The rectangle is what the two ends *cover*, not how wide they are:
            // an opened column is one channel of a stereo strip, and pairing
            // against it is the one-to-one case rather than the stereo one.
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

            (!writes.is_empty()).then_some(Action::Add(writes))
        }
    }
}

/// The channels one column covers: the one it names, or the whole of the port
/// where it has not been opened out.
pub(crate) fn span(channel: Option<u32>, channels: usize) -> std::ops::Range<u32> {
    match channel {
        Some(channel) => channel..channel + 1,
        None => 0..channels as u32,
    }
}

/// Whether the natural fold joins the `from`th of `n` ports to the `to`th of
/// `m` channels.
pub(crate) fn folds(from: usize, n: usize, to: usize, m: usize) -> bool {
    n == 1 || m == 1 || from == to
}

/// The graph ports one row covers, in the order the matrix draws them.
pub(crate) fn endpoints<'a>(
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

/// What one cell of the matrix currently says: the first link on this channel
/// whose rule reaches this endpoint.
pub(crate) fn cell_at(
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    endpoint: &Endpoint<'_>,
    port: PortId,
    channel: u32,
) -> Linked {
    // What a rule is asked about: this port's properties over its node's, which
    // is the same question the server answers when it decides what to connect.
    let props = endpoint.port.matched(endpoint.node);
    let exact = endpoint.exact();

    let mut cell = Linked::Open;

    for (&id, gl) in graph_links.iter() {
        if gl.port != port || gl.channel != channel || !gl.rule.is_match(&props) {
            continue;
        }

        // An exact match is the most specific thing that can be said about this
        // cell, so nothing later can improve on it.
        if exact.as_ref() == Some(&gl.rule) {
            return Linked::Exact(id);
        }

        cell = Linked::ByRule(id);
    }

    // Only where no rule answered for the cell. A rule and a hand-made link on
    // one pairing is a state the reconciler is already in the middle of ending
    // — it takes the hand-made one down as it makes the rule's own — so drawing
    // the question mark there would be offering to adopt something that is
    // going anyway.
    if let (Linked::Open, true) = (
        cell,
        foreign.contains_key(&(port, channel, endpoint.port.id)),
    ) {
        return Linked::Foreign;
    }

    cell
}

/// What one cell says over everything it covers: every port of the row against
/// every channel of the column, either of which may be a whole thing that has
/// not been opened out.
pub(crate) fn cell_over(
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    endpoints: &[Endpoint<'_>],
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Linked {
    let mut out = Linked::Open;

    for endpoint in endpoints {
        for channel in span(channel, channels) {
            out = match (out, cell_at(graph_links, foreign, endpoint, port, channel)) {
                (Linked::ByRule(id), _) | (_, Linked::ByRule(id)) => Linked::ByRule(id),
                (Linked::Exact(id), _) | (_, Linked::Exact(id)) => Linked::Exact(id),
                (Linked::Foreign, _) | (_, Linked::Foreign) => Linked::Foreign,
                (Linked::Open, Linked::Open) => Linked::Open,
            };
        }
    }

    out
}

/// How many links are written on one channel of one livemix port.
pub(crate) fn carried(
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    port: PortId,
    channel: u32,
) -> usize {
    graph_links
        .values()
        .filter(|gl| gl.port == port && gl.channel == channel)
        .count()
}

/// The colour one run of rows is drawn in — a node's ports, or a backend's
/// nodes — as the [`Style`] every name cell in a matrix is shaded from.
///
/// **A `Style` rather than the CSS it renders as**, because a device's run is
/// drawn by the same cells a strip's is and one of them takes a strip's own
/// colours: a matrix that had to know which of its runs was a device in order to
/// shade it would be two drawings again.
///
/// Nothing chose these, so they are derived from the name and derived the same
/// way every time — the same device comes back the same colour across a restart,
/// and two devices are told apart without anybody naming a hue.
pub(crate) fn node_style(node_name: &str) -> Style {
    // FNV-1a hash of the name folded into a hue.
    let mut h: u32 = 2166136261;

    for b in node_name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }

    // The band a name cell is shaded in, which is deliberately dark and
    // desaturated: it stands *behind* writing, and a run of saturated hues down
    // a matrix reads as a chart rather than as a set of labels.
    let (r, g, b) = hsl(f64::from(h % 360), 0.38, 0.24);

    Style::new(Color::new(r, g, b, 255), Color::EMPTY)
}

/// One colour, said the way a hue is chosen and read the way a screen wants it.
fn hsl(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;

    let (r, g, b) = match h as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };

    let byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;

    (byte(r), byte(g), byte(b))
}

/// Which backend's run a row belongs to: where that run stands, and the name it
/// stands under.
pub(crate) fn backend_group(node: &GraphNode) -> (usize, &str) {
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
