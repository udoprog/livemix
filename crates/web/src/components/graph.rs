//! **What both matrices read the graph through.**
//!
//! The arithmetic itself is `api::crossing`, which is where it had to go once
//! the server needed it too: a MIDI mapping can name a crossing with the
//! machine, and the server has to be able to work one out with no browser
//! connected. What stays here is the browser's own way in - it holds a link as
//! `state::GraphLink` and the foreign pairings as an index rather than a list,
//! so this is the adapter and the one function that is genuinely about drawing.

use std::collections::{BTreeMap, HashMap};

use api::{
    AudioBackendKind, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, PortId, crossing,
};

pub(crate) use api::crossing::{Action, Endpoint, Endpoints, Linked, folds, span};

use crate::state::GraphLink;

/// The links, in the order `api::crossing` requires: by identifier, so that this
/// desk and the server resolve a crossing to the same link.
fn links(graph_links: &BTreeMap<GraphLinkId, GraphLink>) -> Vec<crossing::Link<'_>> {
    graph_links
        .iter()
        .map(|(&id, gl)| crossing::Link {
            id,
            port: gl.port,
            channel: gl.channel,
            rule: &gl.rule,
        })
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
    channels: usize,
) -> Option<Action> {
    let endpoints = endpoints(graph_ports, graph_nodes, row, direction);

    crossing::action(
        &endpoints,
        &links(graph_links),
        &|port, channel, id| foreign.contains_key(&(port, channel, id)),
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

/// What one cell of the matrix currently says: the first link on this channel
/// whose rule reaches this endpoint.
pub(crate) fn cell_at(
    graph_links: &BTreeMap<GraphLinkId, GraphLink>,
    foreign: &HashMap<(PortId, u32, GlobalId), GlobalId>,
    endpoint: &Endpoint<'_>,
    port: PortId,
    channel: u32,
) -> Linked {
    crossing::cell_at(
        &links(graph_links),
        &|port, channel, id| foreign.contains_key(&(port, channel, id)),
        endpoint,
        port,
        channel,
    )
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
    crossing::cell_over(
        &links(graph_links),
        &|port, channel, id| foreign.contains_key(&(port, channel, id)),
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
