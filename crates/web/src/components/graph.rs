//! **What both matrices read the graph through.**

use std::collections::{BTreeMap, HashMap};

use api::{
    AudioBackendKind, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, Kind, PortId,
    crossing,
};

pub(crate) use api::crossing::{Action, Endpoint, Endpoints, Linked};

use crate::state::GraphLink;

/// The links, in the order `api::crossing` requires: by identifier, so that this
/// desk and the server resolve a crossing to the same link.
fn links(graph_links: &BTreeMap<GraphLinkId, GraphLink>) -> Vec<crossing::Link<'_>> {
    graph_links
        .iter()
        .map(|(&id, gl)| gl.crossing(id))
        .collect()
}

/// **What a press on one crossing between livemix and the machine means**, read
/// off the model at the moment of the press rather than off what was drawn: a
/// node that has published another port since the grid was laid out is a wider
/// row, and the press is on the row.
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
    kind: Kind,
    midi_enabled: bool,
) -> Option<Action> {
    let mut endpoints = endpoints(graph_ports, graph_nodes, row, direction);
    let (channel, channels) = crossing::scope(&mut endpoints, kind, midi_enabled, channel)?;

    crossing::action(
        &endpoints,
        &links(graph_links),
        &|port, channel, id| foreign.contains_key(&(port, channel, id)),
        graph_ports,
        port,
        channel,
        channels,
        matches!(row, Endpoints::Node { .. }),
    )
}

/// **Every rule that makes or could make one crossing**, and how each stands
/// there; see [`crossing::rules_at`]. A crossing that no longer meets, or
/// whose ends are gone, names none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rules_at(
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    graph_nodes: &BTreeMap<GlobalId, GraphNode>,
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    row: Endpoints,
    direction: Direction,
    port: PortId,
    channel: Option<u32>,
    kind: Kind,
    midi_enabled: bool,
) -> Vec<(GraphLinkId, crossing::Standing)> {
    let mut endpoints = endpoints(graph_ports, graph_nodes, row, direction);

    let Some((channel, channels)) = crossing::scope(&mut endpoints, kind, midi_enabled, channel)
    else {
        return Vec::new();
    };

    crossing::rules_at(
        &links(graph_links),
        graph_ports,
        &endpoints,
        port,
        channel,
        channels,
    )
}

/// The graph ports one row covers, in the order the matrix draws them.
pub(crate) fn endpoints<'a>(
    graph_ports: &'a BTreeMap<GlobalId, GraphPort>,
    graph_nodes: &'a BTreeMap<GlobalId, GraphNode>,
    row: Endpoints,
    direction: Direction,
) -> Vec<Endpoint<'a>> {
    crossing::endpoints(graph_ports, graph_nodes, row, direction)
}

/// What one cell says over everything it covers: every port of the row against
/// every channel of the column, either of which may be a whole thing that has
/// not been opened out. `channels` is the strip's audio width.
pub(crate) fn cell_over(
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    endpoints: &[Endpoint<'_>],
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Linked {
    crossing::cell_over(
        &links(graph_links),
        &|port, channel, id| foreign.contains_key(&(port, channel, id)),
        graph_ports,
        endpoints,
        port,
        channel,
        channels,
    )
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
    use api::{AudioBackendKind, GlobalId, GraphNode};

    use super::backend_group;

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
