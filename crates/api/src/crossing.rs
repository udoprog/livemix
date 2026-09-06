//! **What a crossing between this desk and the machine holds, and what pressing
//! it means.**

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use std::collections::BTreeMap;

use crate::{Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, Kind, PortId, Rule};

/// **What one end out in the graph stands for**, which is one of two things
/// because a node is drawn as a single line until it is opened: the whole
/// device, or one of the ports it publishes.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Endpoints {
    Port { id: GlobalId },
    Node { id: GlobalId },
}

impl fmt::Display for Endpoints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Endpoints::Port { id } => write!(f, "gp:{id}"),
            Endpoints::Node { id } => write!(f, "gn:{id}"),
        }
    }
}

impl FromStr for Endpoints {
    type Err = crate::ParseControlError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (kind, id) = input.split_once(':').ok_or(crate::ParseControlError)?;
        let id = id.parse().map_err(|_| crate::ParseControlError)?;

        Ok(match kind {
            "gp" => Endpoints::Port { id },
            "gn" => Endpoints::Node { id },
            _ => return Err(crate::ParseControlError),
        })
    }
}

/// A row in the matrix: one port out in the graph, and the node that owns it.
pub struct Endpoint<'a> {
    pub port: &'a GraphPort,
    pub node: &'a GraphNode,
}

impl Endpoint<'_> {
    /// The rule a press on an empty cell writes: this port, of this node, and
    /// nothing else.
    pub fn exact(&self) -> Option<Rule> {
        Some(Rule::all([
            Rule::equals("node.name", self.node.name()?),
            Rule::equals("port.name", self.port.name()?),
        ]))
    }
}

/// One graph link, as much of it as this arithmetic reads.
#[derive(Clone, Copy)]
pub struct Link<'a> {
    pub id: GraphLinkId,
    pub port: PortId,
    pub channel: u32,
    pub rule: &'a Rule,
}

/// What one crossing currently holds. `Exact` is a rule naming this endpoint
/// and nothing else, which is what a press on an empty crossing writes;
/// `ByRule` is a wider rule that happens to reach it, and cannot be taken back
/// by pressing the crossing it reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linked {
    Open,
    Foreign,
    Exact(GraphLinkId),
    ByRule(GraphLinkId),
}

impl Linked {
    /// Whether the crossing is carrying anything, however it came to be.
    #[inline]
    pub fn is_on(self) -> bool {
        matches!(self, Linked::Exact(_) | Linked::ByRule(_))
    }
}

/// What a press on a cell turns out to mean, once the model has been asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Remove(Vec<GraphLinkId>),
    Show(GraphLinkId),
    Add(Vec<(Rule, u32)>),
}

/// **What a press on one crossing between livemix and the machine means**, read
/// off the model at the moment of the press rather than off what was drawn: a
/// node that has published another port since the grid was laid out is a wider
/// row, and the press is on the row.
#[allow(clippy::too_many_arguments)]
pub fn action(
    endpoints: &[Endpoint<'_>],
    links: &[Link<'_>],
    foreign: &dyn Fn(PortId, u32, GlobalId) -> bool,
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Option<Action> {
    if endpoints.is_empty() {
        return None;
    }

    match cell_over(links, foreign, endpoints, port, channel, channels) {
        Linked::Exact(_) => {
            let mut ids = Vec::new();

            for endpoint in endpoints {
                for channel in span(channel, channels) {
                    if let Linked::Exact(id) = cell_at(links, foreign, endpoint, port, channel) {
                        ids.push(id);
                    }
                }
            }

            Some(Action::Remove(ids))
        }
        Linked::ByRule(link) => Some(Action::Show(link)),
        Linked::Open | Linked::Foreign => {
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
pub fn span(channel: Option<u32>, channels: usize) -> core::ops::Range<u32> {
    match channel {
        Some(channel) => channel..channel + 1,
        None => 0..channels as u32,
    }
}

/// MIDI occupies the channel after the audio channels. A grouped MIDI device
/// must reach that slot, while a grouped audio device folds over audio alone.
pub fn scope(
    endpoints: &mut Vec<Endpoint<'_>>,
    kind: Kind,
    midi_enabled: bool,
    channel: Option<u32>,
) -> Option<(Option<u32>, usize)> {
    let width = kind.channels();
    let midi = match channel {
        Some(channel) if (channel as usize) < width => false,
        Some(channel) if channel as usize == width && midi_enabled => true,
        Some(_) => return None,
        None => endpoints.iter().all(|endpoint| endpoint.port.is_midi()),
    };

    if (midi && !midi_enabled) || (!midi && width == 0) {
        return None;
    }

    endpoints.retain(|endpoint| endpoint.port.is_midi() == midi);

    if endpoints.is_empty() {
        return None;
    }

    Some((if midi { Some(width as u32) } else { channel }, width))
}

/// Whether the natural fold joins the `from`th of `n` ports to the `to`th of
/// `m` channels.
pub fn folds(from: usize, n: usize, to: usize, m: usize) -> bool {
    n == 1 || m == 1 || from == to
}

/// The graph ports one row covers, in the order the matrix draws them.
pub fn endpoints<'a>(
    graph_ports: &'a BTreeMap<GlobalId, GraphPort>,
    graph_nodes: &'a BTreeMap<GlobalId, GraphNode>,
    row: Endpoints,
    direction: Direction,
) -> Vec<Endpoint<'a>> {
    match row {
        Endpoints::Port { id } => {
            let Some(port) = graph_ports.get(&id) else {
                return Vec::new();
            };

            if port.direction != direction.opposite() {
                return Vec::new();
            }

            let Some(node) = graph_nodes.get(&port.node) else {
                return Vec::new();
            };

            vec![Endpoint { port, node }]
        }
        Endpoints::Node { id } => {
            let Some(node) = graph_nodes.get(&id) else {
                return Vec::new();
            };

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
pub fn cell_at(
    links: &[Link<'_>],
    foreign: &dyn Fn(PortId, u32, GlobalId) -> bool,
    endpoint: &Endpoint<'_>,
    port: PortId,
    channel: u32,
) -> Linked {
    let props = endpoint.port.matched(endpoint.node);
    let exact = endpoint.exact();

    let mut cell = Linked::Open;

    for link in links {
        if link.port != port || link.channel != channel || !link.rule.is_match(&props) {
            continue;
        }

        if exact.as_ref() == Some(link.rule) {
            return Linked::Exact(link.id);
        }

        cell = Linked::ByRule(link.id);
    }

    if let (Linked::Open, true) = (cell, foreign(port, channel, endpoint.port.id)) {
        return Linked::Foreign;
    }

    cell
}

/// What one cell says over everything it covers: every port of the row against
/// every channel of the column, either of which may be a whole thing that has
/// not been opened out.
pub fn cell_over(
    links: &[Link<'_>],
    foreign: &dyn Fn(PortId, u32, GlobalId) -> bool,
    endpoints: &[Endpoint<'_>],
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Linked {
    let mut out = Linked::Open;

    for endpoint in endpoints {
        for channel in span(channel, channels) {
            out = match (out, cell_at(links, foreign, endpoint, port, channel)) {
                (Linked::ByRule(id), _) | (_, Linked::ByRule(id)) => Linked::ByRule(id),
                (Linked::Exact(id), _) | (_, Linked::Exact(id)) => Linked::Exact(id),
                (Linked::Foreign, _) | (_, Linked::Foreign) => Linked::Foreign,
                (Linked::Open, Linked::Open) => Linked::Open,
            };
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crossing_selects_compatible_audio_or_midi_channels() {
        let node = GraphNode {
            id: GlobalId::new(1),
            props: [("node.name", "device")].into_iter().collect(),
        };
        let audio = GraphPort {
            id: GlobalId::new(2),
            node: node.id,
            direction: Direction::Output,
            props: [
                ("port.name", "audio"),
                ("format.dsp", "32 bit float mono audio"),
            ]
            .into_iter()
            .collect(),
        };
        let midi = GraphPort {
            id: GlobalId::new(3),
            node: node.id,
            direction: Direction::Output,
            props: [("port.name", "notes"), ("format.dsp", "8 bit raw midi")]
                .into_iter()
                .collect(),
        };

        for kind in [Kind::None, Kind::Mono, Kind::Stereo] {
            let mut endpoints = vec![Endpoint {
                port: &midi,
                node: &node,
            }];
            assert_eq!(
                scope(&mut endpoints, kind, true, None),
                Some((Some(kind.channels() as u32), kind.channels()))
            );
            assert_eq!(endpoints.len(), 1);
            assert!(scope(&mut endpoints, kind, false, None).is_none());

            let mut endpoints = vec![
                Endpoint {
                    port: &audio,
                    node: &node,
                },
                Endpoint {
                    port: &midi,
                    node: &node,
                },
            ];
            assert_eq!(
                scope(&mut endpoints, kind, true, Some(kind.channels() as u32)),
                Some((Some(kind.channels() as u32), kind.channels()))
            );
            assert_eq!(endpoints.len(), 1);
            assert!(endpoints[0].port.is_midi());
            assert!(scope(&mut endpoints, kind, true, Some(kind.channels() as u32 + 1)).is_none());
        }

        let mut endpoints = vec![
            Endpoint {
                port: &audio,
                node: &node,
            },
            Endpoint {
                port: &midi,
                node: &node,
            },
        ];
        assert_eq!(
            scope(&mut endpoints, Kind::Stereo, true, None),
            Some((None, 2))
        );
        assert_eq!(endpoints.len(), 1);
        assert!(!endpoints[0].port.is_midi());

        let mut endpoints = vec![Endpoint {
            port: &midi,
            node: &node,
        }];
        assert!(scope(&mut endpoints, Kind::Stereo, true, Some(0)).is_none());

        let nodes = BTreeMap::from([(node.id, node)]);
        let ports = BTreeMap::from([(audio.id, audio), (midi.id, midi)]);
        assert_eq!(
            super::endpoints(
                &ports,
                &nodes,
                Endpoints::Port {
                    id: GlobalId::new(3)
                },
                Direction::Input
            )
            .len(),
            1
        );
        assert!(
            super::endpoints(
                &ports,
                &nodes,
                Endpoints::Port {
                    id: GlobalId::new(3)
                },
                Direction::Output
            )
            .is_empty()
        );
    }

    /// **An end round-trips through its text**, which is what a stored mapping
    /// naming a crossing with the machine holds.
    #[test]
    fn an_end_round_trips_through_its_text() {
        for end in [
            Endpoints::Port {
                id: GlobalId::new(42),
            },
            Endpoints::Node {
                id: GlobalId::new(7),
            },
        ] {
            assert_eq!(end.to_string().parse(), Ok(end));
        }

        for text in ["", "gp", "gx:1", "gp:notanumber"] {
            assert!(
                text.parse::<Endpoints>().is_err(),
                "{text} was read as an end"
            );
        }
    }
}
