//! **What a crossing between this desk and the machine holds, and what pressing
//! it means.**

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use core::cmp::Ordering;

use std::collections::{BTreeMap, HashSet};

use crate::{
    Direction, GlobalId, GraphLinkId, GraphNode, GraphPort, Kind, LinkTarget, PortId, Rule,
};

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

    /// The device rule a press on a whole device writes: this node, and
    /// nothing else.
    pub fn node_exact(&self) -> Option<Rule> {
        node_exact(self.node)
    }
}

/// The rule naming one node and nothing else.
pub fn node_exact(node: &GraphNode) -> Option<Rule> {
    Some(Rule::equals("node.name", node.name()?))
}

/// One graph link, as much of it as this arithmetic reads.
#[derive(Clone, Copy)]
pub struct Link<'a> {
    pub id: GraphLinkId,
    pub port: PortId,
    pub target: LinkTarget,
    pub direction: Direction,
    pub rule: &'a Rule,
    pub enabled: bool,
}

/// One wire the links ask for: strip channel to device port, and the link
/// that owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wire {
    pub link: GraphLinkId,
    pub port: PortId,
    pub channel: u32,
    pub node: GlobalId,
    pub ext: GlobalId,
}

/// **Every wire the links ask for.** `links` must be in identifier order, the
/// order a duplicate wire is owned by; `width` gives the audio channels of a
/// strip. Port rules wire every port they name; device rules spread each
/// device they name over the strip by their layout, except a device an
/// enabled port rule on one of that strip's audio channels already reaches.
pub fn wires(
    links: &[Link<'_>],
    width: &dyn Fn(PortId) -> usize,
    nodes: &BTreeMap<GlobalId, GraphNode>,
    ports: &BTreeMap<GlobalId, GraphPort>,
) -> Vec<Wire> {
    let by_node = ports_by_node(ports);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for link in links {
        if !link.enabled {
            continue;
        }

        match link.target {
            LinkTarget::Port { channel } => {
                let wanted = link.direction.opposite();

                for port in ports.values() {
                    if port.direction != wanted {
                        continue;
                    }

                    let Some(node) = nodes.get(&port.node) else {
                        continue;
                    };

                    if !link.rule.is_match(&port.matched(node)) {
                        continue;
                    }

                    if seen.insert((link.port, channel, port.id)) {
                        out.push(Wire {
                            link: link.id,
                            port: link.port,
                            channel,
                            node: node.id,
                            ext: port.id,
                        });
                    }
                }
            }
            LinkTarget::Node { .. } => {
                let width = width(link.port);

                if width == 0 {
                    continue;
                }

                for node in nodes.values() {
                    if !link.rule.is_match(&node.props) {
                        continue;
                    }

                    let node_ports = by_node.get(&node.id).map_or(&[][..], Vec::as_slice);

                    if taken_over(links, link.port, width, node, node_ports) {
                        continue;
                    }

                    for wire in spread(link, width, node, node_ports) {
                        if seen.insert((wire.port, wire.channel, wire.ext)) {
                            out.push(wire);
                        }
                    }
                }
            }
        }
    }

    out
}

/// **The wires device rules make between one strip and one device**, in the
/// same terms as [`wires`]: the first device rule in `links` to wire a
/// crossing owns it, and none wires a device a port rule has taken over.
/// `node_ports` are the device's ports, in any order and either direction.
pub fn device_wires(
    links: &[Link<'_>],
    strip: PortId,
    width: usize,
    node: &GraphNode,
    node_ports: &[&GraphPort],
) -> Vec<Wire> {
    let mut out = Vec::<Wire>::new();

    if width == 0 || taken_over(links, strip, width, node, node_ports) {
        return out;
    }

    for link in links {
        if link.port != strip
            || !link.enabled
            || !link.target.is_node()
            || !link.rule.is_match(&node.props)
        {
            continue;
        }

        for wire in spread(link, width, node, node_ports) {
            if !out
                .iter()
                .any(|w| w.channel == wire.channel && w.ext == wire.ext)
            {
                out.push(wire);
            }
        }
    }

    out
}

/// Every graph port, grouped under the node that owns it.
pub fn ports_by_node(ports: &BTreeMap<GlobalId, GraphPort>) -> BTreeMap<GlobalId, Vec<&GraphPort>> {
    let mut out = BTreeMap::<GlobalId, Vec<&GraphPort>>::new();

    for port in ports.values() {
        out.entry(port.node).or_default().push(port);
    }

    out
}

/// Whether an enabled port rule on one of a strip's audio channels reaches
/// this device, which takes it away from that strip's device rules.
pub fn taken_over(
    links: &[Link<'_>],
    strip: PortId,
    width: usize,
    node: &GraphNode,
    node_ports: &[&GraphPort],
) -> bool {
    links.iter().any(|link| {
        let LinkTarget::Port { channel } = link.target else {
            return false;
        };

        if link.port != strip || !link.enabled || channel as usize >= width {
            return false;
        }

        let wanted = link.direction.opposite();

        node_ports
            .iter()
            .any(|port| port.direction == wanted && link.rule.is_match(&port.matched(node)))
    })
}

/// What one device rule wires between its strip and one device it names.
fn spread(link: &Link<'_>, width: usize, node: &GraphNode, node_ports: &[&GraphPort]) -> Vec<Wire> {
    let Some(layout) = link.target.layout() else {
        return Vec::new();
    };

    let channels = device_channels(node_ports, link.direction);

    layout
        .pairs(channels.len(), width)
        .into_iter()
        .filter_map(|(from, to)| {
            let ext = channels.get(from)?;

            Some(Wire {
                link: link.id,
                port: link.port,
                channel: to as u32,
                node: node.id,
                ext: ext.id,
            })
        })
        .collect()
}

/// **A device's audio channels facing a strip of this direction**, in device
/// order: see [`device_order`].
pub fn device_channels<'a>(
    node_ports: &[&'a GraphPort],
    direction: Direction,
) -> Vec<&'a GraphPort> {
    let wanted = direction.opposite();

    let mut out = node_ports
        .iter()
        .copied()
        .filter(|port| port.direction == wanted && !port.is_midi())
        .collect::<Vec<_>>();

    out.sort_by(|a, b| device_order(a, b));
    out
}

/// **The order a device's channels are counted in**: by speaker position
/// (`MONO`, `FL`, `FR`, `FC`, `LFE`, `SL`, `SR`, ... then `AUX0` up), then by
/// port name with numbers compared as numbers, so `capture_2` comes before
/// `capture_10`, then by id.
pub fn device_order(a: &GraphPort, b: &GraphPort) -> Ordering {
    position(a)
        .cmp(&position(b))
        .then_with(|| natural(a.name().unwrap_or(""), b.name().unwrap_or("")))
        .then_with(|| a.id.cmp(&b.id))
}

/// Where a port's `audio.channel` stands among the speaker positions.
fn position(port: &GraphPort) -> (u8, u32) {
    const POSITIONS: [&str; 34] = [
        "MONO", "FL", "FR", "FC", "LFE", "SL", "SR", "FLC", "FRC", "RC", "RL", "RR", "TC", "TFL",
        "TFC", "TFR", "TRL", "TRC", "TRR", "RLC", "RRC", "FLW", "FRW", "LFE2", "FLH", "FCH", "FRH",
        "TFLC", "TFRC", "TSL", "TSR", "LLFE", "RLFE", "BC",
    ];

    let Some(channel) = port.audio_channel() else {
        return (3, 0);
    };

    if let Some(at) = POSITIONS.iter().position(|p| *p == channel) {
        return (0, at as u32);
    }

    if let Some(n) = channel.strip_prefix("AUX").and_then(|n| n.parse().ok()) {
        return (1, n);
    }

    (2, 0)
}

/// Compare two names with runs of digits read as numbers.
fn natural(a: &str, b: &str) -> Ordering {
    let mut a = a.as_bytes();
    let mut b = b.as_bytes();

    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let da = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let db = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let (na, ra) = a.split_at(da);
                let (nb, rb) = b.split_at(db);
                let na = trim_zeros(na);
                let nb = trim_zeros(nb);

                let order = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));

                if order != Ordering::Equal {
                    return order;
                }

                a = ra;
                b = rb;
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(y);
                }

                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

fn trim_zeros(digits: &[u8]) -> &[u8] {
    let zeros = digits.iter().take_while(|&&c| c == b'0').count();
    &digits[zeros.min(digits.len().saturating_sub(1))..]
}

/// What one crossing currently holds. `Exact` is a port rule naming this
/// endpoint and nothing else, which is what a press on an empty crossing
/// writes; `ByRule` is a wider port rule that happens to reach it, and cannot
/// be taken back by pressing the crossing it reached; `Device` is a device
/// rule wiring it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linked {
    Open,
    Foreign,
    Exact(GraphLinkId),
    ByRule(GraphLinkId),
    Device(GraphLinkId),
}

impl Linked {
    /// Whether the crossing is carrying anything, however it came to be.
    #[inline]
    pub fn is_on(self) -> bool {
        matches!(
            self,
            Linked::Exact(_) | Linked::ByRule(_) | Linked::Device(_)
        )
    }
}

/// What a press on a cell turns out to mean, once the model has been asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Remove(Vec<GraphLinkId>),
    Show(GraphLinkId),
    /// Port rules, each on one strip channel.
    Add(Vec<(Rule, u32)>),
    /// One device rule over the whole strip.
    AddNode(Rule),
    /// Turn a device rule's wires for one device into port rules, toggling
    /// the `(strip channel, device port)` wires named.
    Remap {
        link: GraphLinkId,
        node: GlobalId,
        toggle: Vec<(u32, GlobalId)>,
    },
}

/// **What a press on one crossing between livemix and the machine means**, read
/// off the model at the moment of the press rather than off what was drawn: a
/// node that has published another port since the grid was laid out is a wider
/// row, and the press is on the row. `folded` says the row is a whole device
/// rather than one of its ports; `channels` is the strip's audio width.
#[allow(clippy::too_many_arguments)]
pub fn action(
    endpoints: &[Endpoint<'_>],
    links: &[Link<'_>],
    foreign: &dyn Fn(PortId, u32, GlobalId) -> bool,
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    port: PortId,
    channel: Option<u32>,
    channels: usize,
    folded: bool,
) -> Option<Action> {
    let first = endpoints.first()?;
    let node = first.node;
    let audio = !first.port.is_midi();

    let node_ports = node_ports(graph_ports, node.id);
    let single = device_channels(&node_ports, first.port.direction.opposite()).len() == 1;
    let whole = (folded || single) && channel.is_none();
    let devices = || {
        if audio {
            device_wires(links, port, channels, node, &node_ports)
        } else {
            Vec::new()
        }
    };

    match cell_over(
        links,
        foreign,
        graph_ports,
        endpoints,
        port,
        channel,
        channels,
    ) {
        Linked::Exact(_) => {
            let mut ids = Vec::new();

            for endpoint in endpoints {
                for channel in span(channel, channels) {
                    if let Linked::Exact(id) = cell_at(
                        links,
                        foreign,
                        graph_ports,
                        endpoint,
                        port,
                        channel,
                        channels,
                    ) {
                        ids.push(id);
                    }
                }
            }

            Some(Action::Remove(ids))
        }
        Linked::ByRule(link) => Some(Action::Show(link)),
        Linked::Device(link) if whole => {
            let held = links.iter().find(|l| l.id == link)?;

            if node_exact(node).as_ref() == Some(held.rule) {
                Some(Action::Remove(vec![link]))
            } else {
                Some(Action::Show(link))
            }
        }
        Linked::Device(link) => {
            let toggle = devices()
                .into_iter()
                .filter(|wire| {
                    wire.link == link
                        && span(channel, channels).contains(&wire.channel)
                        && endpoints.iter().any(|e| e.port.id == wire.ext)
                })
                .map(|wire| (wire.channel, wire.ext))
                .collect();

            Some(Action::Remap {
                link,
                node: node.id,
                toggle,
            })
        }
        Linked::Open | Linked::Foreign => {
            let width = span(channel, channels).len();
            let mut writes = Vec::new();
            let mut toggle = Vec::new();

            for (from, endpoint) in endpoints.iter().enumerate() {
                let Some(rule) = endpoint.exact() else {
                    continue;
                };

                for (to, channel) in span(channel, channels).enumerate() {
                    if folds(from, endpoints.len(), to, width) {
                        writes.push((rule.clone(), channel));
                        toggle.push((channel, endpoint.port.id));
                    }
                }
            }

            if audio
                && !whole
                && let Some(cover) = devices().first()
            {
                return (!toggle.is_empty()).then_some(Action::Remap {
                    link: cover.link,
                    node: node.id,
                    toggle,
                });
            }

            if audio && whole && channels > 0 {
                return node_exact(node).map(Action::AddNode);
            }

            (!writes.is_empty()).then_some(Action::Add(writes))
        }
    }
}

/// How a rule that lands on a crossing stands there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Standing {
    /// It makes the connection.
    Makes,
    /// A device rule a port rule on the same strip has taken the device over
    /// from, so it steps aside.
    TakenOver,
    /// It is switched off.
    Disabled,
}

/// **Every rule that makes or could make one crossing**: each port rule on the
/// strip's channels the cell covers that names one of its endpoints, and each
/// device rule whose layout lays one of its endpoints on one of those
/// channels, whether it is switched on or has stepped aside or not. Read over
/// everything the cell covers, so a folded cell names exactly the rules its
/// opened cells name between them. `channels` is the strip's audio width.
pub fn rules_at(
    links: &[Link<'_>],
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    endpoints: &[Endpoint<'_>],
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Vec<(GraphLinkId, Standing)> {
    let mut out = BTreeMap::<GraphLinkId, Standing>::new();

    let mut note = |id, standing| {
        out.entry(id)
            .and_modify(|at: &mut Standing| *at = (*at).min(standing))
            .or_insert(standing);
    };

    for endpoint in endpoints {
        let props = endpoint.port.matched(endpoint.node);
        let node_ports = node_ports(graph_ports, endpoint.node.id);
        let audio = !endpoint.port.is_midi();
        let taken = audio && taken_over(links, port, channels, endpoint.node, &node_ports);

        for at in span(channel, channels) {
            for link in links {
                if link.port != port {
                    continue;
                }

                match link.target {
                    LinkTarget::Port { channel } => {
                        if channel != at || !link.rule.is_match(&props) {
                            continue;
                        }

                        note(
                            link.id,
                            match link.enabled {
                                true => Standing::Makes,
                                false => Standing::Disabled,
                            },
                        );
                    }
                    LinkTarget::Node { .. } => {
                        if !audio
                            || at as usize >= channels
                            || !link.rule.is_match(&endpoint.node.props)
                        {
                            continue;
                        }

                        let lands = spread(link, channels, endpoint.node, &node_ports)
                            .iter()
                            .any(|wire| wire.channel == at && wire.ext == endpoint.port.id);

                        if !lands {
                            continue;
                        }

                        note(
                            link.id,
                            if !link.enabled {
                                Standing::Disabled
                            } else if taken {
                                Standing::TakenOver
                            } else {
                                Standing::Makes
                            },
                        );
                    }
                }
            }
        }
    }

    out.into_iter().collect()
}

/// One node's ports, in any order and either direction.
pub fn node_ports(graph_ports: &BTreeMap<GlobalId, GraphPort>, node: GlobalId) -> Vec<&GraphPort> {
    graph_ports
        .values()
        .filter(|port| port.node == node)
        .collect()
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

            ports.sort_by(|a, b| device_order(a.port, b.port));
            ports
        }
    }
}

/// What one cell of the matrix currently says: the first port rule on this
/// channel whose rule reaches this endpoint, or else the device rule wiring
/// it. `width` is the strip's audio width.
pub fn cell_at(
    links: &[Link<'_>],
    foreign: &dyn Fn(PortId, u32, GlobalId) -> bool,
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    endpoint: &Endpoint<'_>,
    port: PortId,
    channel: u32,
    width: usize,
) -> Linked {
    let props = endpoint.port.matched(endpoint.node);
    let exact = endpoint.exact();

    let mut cell = Linked::Open;

    for link in links {
        if link.port != port
            || link.target.channel() != Some(channel)
            || !link.rule.is_match(&props)
        {
            continue;
        }

        if exact.as_ref() == Some(link.rule) {
            return Linked::Exact(link.id);
        }

        cell = Linked::ByRule(link.id);
    }

    if let Linked::Open = cell
        && !endpoint.port.is_midi()
        && (channel as usize) < width
        && links
            .iter()
            .any(|link| link.port == port && link.target.is_node())
    {
        let node_ports = node_ports(graph_ports, endpoint.node.id);

        if let Some(wire) = device_wires(links, port, width, endpoint.node, &node_ports)
            .into_iter()
            .find(|wire| wire.channel == channel && wire.ext == endpoint.port.id)
        {
            return Linked::Device(wire.link);
        }
    }

    if let (Linked::Open, true) = (cell, foreign(port, channel, endpoint.port.id)) {
        return Linked::Foreign;
    }

    cell
}

/// What one cell says over everything it covers: every port of the row against
/// every channel of the column, either of which may be a whole thing that has
/// not been opened out. `channels` is the strip's audio width.
pub fn cell_over(
    links: &[Link<'_>],
    foreign: &dyn Fn(PortId, u32, GlobalId) -> bool,
    graph_ports: &BTreeMap<GlobalId, GraphPort>,
    endpoints: &[Endpoint<'_>],
    port: PortId,
    channel: Option<u32>,
    channels: usize,
) -> Linked {
    let mut out = Linked::Open;

    for endpoint in endpoints {
        for channel in span(channel, channels) {
            let at = cell_at(
                links,
                foreign,
                graph_ports,
                endpoint,
                port,
                channel,
                channels,
            );

            out = match (out, at) {
                (Linked::ByRule(id), _) | (_, Linked::ByRule(id)) => Linked::ByRule(id),
                (Linked::Exact(id), _) | (_, Linked::Exact(id)) => Linked::Exact(id),
                (Linked::Device(id), _) | (_, Linked::Device(id)) => Linked::Device(id),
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

    use crate::{Layout, LinkTarget};

    /// A small graph: devices by name, each with audio output ports named by
    /// `(port.name, audio.channel)`, and MIDI where the name says so.
    struct Graph {
        nodes: BTreeMap<GlobalId, GraphNode>,
        ports: BTreeMap<GlobalId, GraphPort>,
    }

    impl Graph {
        fn new(devices: &[(&str, &[(&str, &str)])]) -> Self {
            let mut nodes = BTreeMap::new();
            let mut ports = BTreeMap::new();
            let mut next = 1;

            for (name, channels) in devices {
                let node = GlobalId::new(next);
                next += 1;
                nodes.insert(
                    node,
                    GraphNode {
                        id: node,
                        props: [("node.name", *name)].into_iter().collect(),
                    },
                );

                for (port, position) in *channels {
                    let id = GlobalId::new(next);
                    next += 1;
                    let format = if port.contains("midi") {
                        "8 bit raw midi"
                    } else {
                        "32 bit float mono audio"
                    };
                    let mut props = vec![("port.name", *port), ("format.dsp", format)];

                    if !position.is_empty() {
                        props.push(("audio.channel", *position));
                    }

                    ports.insert(
                        id,
                        GraphPort {
                            id,
                            node,
                            direction: Direction::Output,
                            props: props.into_iter().collect(),
                        },
                    );
                }
            }

            Self { nodes, ports }
        }

        fn port(&self, name: &str) -> GlobalId {
            self.ports
                .values()
                .find(|p| p.name() == Some(name))
                .map(|p| p.id)
                .unwrap()
        }

        fn node(&self, name: &str) -> GlobalId {
            self.nodes
                .values()
                .find(|n| n.name() == Some(name))
                .map(|n| n.id)
                .unwrap()
        }

        /// `(strip channel, port name)` of every wire, in order.
        fn wired(&self, links: &[Link<'_>], width: usize) -> Vec<(u32, String)> {
            wires(links, &|_| width, &self.nodes, &self.ports)
                .into_iter()
                .map(|w| (w.channel, self.ports[&w.ext].label()))
                .collect()
        }
    }

    const STRIP: PortId = PortId::new(1);

    fn device(id: u64, rule: &Rule, layout: Layout) -> Link<'_> {
        Link {
            id: GraphLinkId::new(id),
            port: STRIP,
            target: LinkTarget::Node { layout },
            direction: Direction::Input,
            rule,
            enabled: true,
        }
    }

    fn port_rule(id: u64, rule: &Rule, channel: u32) -> Link<'_> {
        Link {
            id: GraphLinkId::new(id),
            port: STRIP,
            target: LinkTarget::Port { channel },
            direction: Direction::Input,
            rule,
            enabled: true,
        }
    }

    fn stereo() -> Graph {
        Graph::new(&[
            ("interface", &[("capture_FR", "FR"), ("capture_FL", "FL")]),
            ("mic", &[("capture_MONO", "MONO")]),
        ])
    }

    fn cell(
        graph: &Graph,
        links: &[Link<'_>],
        row: Endpoints,
        channel: Option<u32>,
        width: usize,
    ) -> (Linked, Option<Action>) {
        let mut endpoints = endpoints(&graph.ports, &graph.nodes, row, Direction::Input);
        let kind = if width == 2 { Kind::Stereo } else { Kind::Mono };
        let (channel, channels) = scope(&mut endpoints, kind, false, channel).unwrap();
        let folded = matches!(row, Endpoints::Node { .. });
        let none = |_, _, _| false;

        (
            cell_over(
                links,
                &none,
                &graph.ports,
                &endpoints,
                STRIP,
                channel,
                channels,
            ),
            action(
                &endpoints,
                links,
                &none,
                &graph.ports,
                STRIP,
                channel,
                channels,
                folded,
            ),
        )
    }

    #[test]
    fn a_device_rule_wires_its_layout_in_device_order() {
        let graph = stereo();
        let rule = Rule::equals("node.name", "interface");
        let links = [device(1, &rule, Layout::Auto)];

        assert_eq!(
            graph.wired(&links, 2),
            vec![(0, "capture_FL".into()), (1, "capture_FR".into())]
        );
        assert_eq!(
            graph.wired(&links, 1),
            vec![(0, "capture_FL".into()), (0, "capture_FR".into())]
        );
        assert!(graph.wired(&links, 0).is_empty());

        let rule = Rule::equals("node.name", "mic");
        let links = [device(1, &rule, Layout::Auto)];
        assert_eq!(
            graph.wired(&links, 2),
            vec![(0, "capture_MONO".into()), (1, "capture_MONO".into())]
        );
    }

    #[test]
    fn device_channels_order_by_position_then_number() {
        let graph = Graph::new(&[(
            "wide",
            &[
                ("capture_10", ""),
                ("aux_1", "AUX1"),
                ("capture_2", ""),
                ("right", "FR"),
                ("aux_0", "AUX0"),
                ("left", "FL"),
            ],
        )]);
        let ports = graph.ports.values().collect::<Vec<_>>();
        let names = device_channels(&ports, Direction::Input)
            .into_iter()
            .map(|p| p.label())
            .collect::<Vec<_>>();

        assert_eq!(
            names,
            ["left", "right", "aux_0", "aux_1", "capture_2", "capture_10"]
        );

        let rows = endpoints(
            &graph.ports,
            &graph.nodes,
            Endpoints::Node {
                id: graph.node("wide"),
            },
            Direction::Input,
        );
        assert_eq!(rows[0].port.label(), "left");
        assert_eq!(rows[5].port.label(), "capture_10");
    }

    #[test]
    fn a_device_rule_never_wires_midi() {
        let graph = Graph::new(&[("keys", &[("midi_out", ""), ("audio_out", "MONO")])]);
        let rule = Rule::equals("node.name", "keys");
        let links = [device(1, &rule, Layout::Auto)];

        assert_eq!(
            graph.wired(&links, 2),
            vec![(0, "audio_out".into()), (1, "audio_out".into())]
        );

        let graph = Graph::new(&[("keys", &[("midi_out", "")])]);
        assert!(graph.wired(&links, 2).is_empty());
    }

    #[test]
    fn a_port_rule_takes_its_device_over_on_its_own_strip() {
        let graph = stereo();
        let device_rule = Rule::equals("node.name", "interface");
        let swap = Rule::equals("port.name", "capture_FL");
        let links = [
            device(1, &device_rule, Layout::Auto),
            port_rule(2, &swap, 1),
        ];

        assert_eq!(graph.wired(&links, 2), vec![(1, "capture_FL".into())]);
    }

    #[test]
    fn a_port_rule_on_another_strip_leaves_the_device_rule_alone() {
        let graph = stereo();
        let device_rule = Rule::equals("node.name", "interface");
        let swap = Rule::equals("port.name", "capture_FL");
        let mut other = port_rule(2, &swap, 1);
        other.port = PortId::new(2);
        let links = [device(1, &device_rule, Layout::Auto), other];

        let wired = wires(&links, &|_| 2, &graph.nodes, &graph.ports);
        assert_eq!(wired.iter().filter(|w| w.port == STRIP).count(), 2);
        assert_eq!(wired.len(), 3);
    }

    #[test]
    fn a_disabled_port_rule_takes_nothing_over() {
        let graph = stereo();
        let device_rule = Rule::equals("node.name", "interface");
        let swap = Rule::equals("port.name", "capture_FL");
        let mut off = port_rule(2, &swap, 1);
        off.enabled = false;
        let links = [device(1, &device_rule, Layout::Auto), off];

        assert_eq!(graph.wired(&links, 2).len(), 2);
    }

    #[test]
    fn two_rules_naming_one_wire_make_it_once() {
        let graph = stereo();
        let one = Rule::equals("node.name", "interface");
        let two = Rule::matches("node.name", "inter.*").unwrap();
        let links = [device(1, &one, Layout::Auto), device(2, &two, Layout::Auto)];

        let wired = wires(&links, &|_| 2, &graph.nodes, &graph.ports);
        assert_eq!(wired.len(), 2);
        assert!(wired.iter().all(|w| w.link == GraphLinkId::new(1)));
    }

    #[test]
    fn a_folded_device_press_writes_one_device_rule() {
        let graph = stereo();
        let row = Endpoints::Node {
            id: graph.node("interface"),
        };

        let (held, action) = cell(&graph, &[], row, None, 2);
        assert_eq!(held, Linked::Open);
        assert_eq!(
            action,
            Some(Action::AddNode(Rule::equals("node.name", "interface")))
        );

        let (_, action) = cell(&graph, &[], row, Some(0), 2);
        assert!(matches!(action, Some(Action::Add(writes)) if writes.len() == 2));

        let mic = Endpoints::Port {
            id: graph.port("capture_MONO"),
        };
        let (_, action) = cell(&graph, &[], mic, None, 2);
        assert_eq!(
            action,
            Some(Action::AddNode(Rule::equals("node.name", "mic"))),
            "a device of one channel is whole on its one line"
        );

        let (_, action) = cell(
            &graph,
            &[],
            Endpoints::Port {
                id: graph.port("capture_FL"),
            },
            None,
            2,
        );
        assert!(
            matches!(action, Some(Action::Add(_))),
            "one port of a wider device"
        );
    }

    #[test]
    fn pressing_a_device_rules_own_crossing_removes_it() {
        let graph = stereo();
        let row = Endpoints::Node {
            id: graph.node("interface"),
        };
        let exact = Rule::equals("node.name", "interface");
        let links = [device(1, &exact, Layout::Auto)];

        let (held, action) = cell(&graph, &links, row, None, 2);
        assert_eq!(held, Linked::Device(GraphLinkId::new(1)));
        assert_eq!(action, Some(Action::Remove(vec![GraphLinkId::new(1)])));

        let broad = Rule::always();
        let links = [device(1, &broad, Layout::Auto)];
        let (_, action) = cell(&graph, &links, row, None, 2);
        assert_eq!(action, Some(Action::Show(GraphLinkId::new(1))));
    }

    #[test]
    fn pressing_one_channel_of_a_device_rule_remaps_it() {
        let graph = stereo();
        let node = graph.node("interface");
        let exact = Rule::equals("node.name", "interface");
        let links = [device(1, &exact, Layout::Auto)];

        let row = Endpoints::Port {
            id: graph.port("capture_FR"),
        };
        let (held, action) = cell(&graph, &links, row, Some(1), 2);
        assert_eq!(held, Linked::Device(GraphLinkId::new(1)));
        assert_eq!(
            action,
            Some(Action::Remap {
                link: GraphLinkId::new(1),
                node,
                toggle: vec![(1, graph.port("capture_FR"))],
            })
        );

        let (held, action) = cell(&graph, &links, row, Some(0), 2);
        assert_eq!(held, Linked::Open);
        assert_eq!(
            action,
            Some(Action::Remap {
                link: GraphLinkId::new(1),
                node,
                toggle: vec![(0, graph.port("capture_FR"))],
            })
        );
    }

    /// The rules one cell names, as `(link, standing)`.
    fn named(
        graph: &Graph,
        links: &[Link<'_>],
        row: Endpoints,
        channel: Option<u32>,
    ) -> Vec<(u64, Standing)> {
        let mut endpoints = endpoints(&graph.ports, &graph.nodes, row, Direction::Input);
        let (channel, channels) = scope(&mut endpoints, Kind::Stereo, false, channel).unwrap();

        rules_at(links, &graph.ports, &endpoints, STRIP, channel, channels)
            .into_iter()
            .map(|(id, standing)| (id.get(), standing))
            .collect()
    }

    #[test]
    fn a_crossing_names_the_rules_landing_on_it_and_none_from_another_strip() {
        let graph = stereo();
        let interface = Rule::equals("node.name", "interface");
        let mic = Rule::all([
            Rule::equals("node.name", "mic"),
            Rule::equals("port.name", "capture_MONO"),
        ]);
        let left = Rule::equals("port.name", "capture_FL");
        let everything = Rule::always();

        let mut off = port_rule(3, &left, 1);
        off.enabled = false;
        let mut elsewhere = device(4, &everything, Layout::Auto);
        elsewhere.port = PortId::new(2);
        let mut elsewhere_port = port_rule(5, &everything, 0);
        elsewhere_port.port = PortId::new(2);

        let links = [
            device(1, &interface, Layout::Auto),
            port_rule(2, &mic, 0),
            off,
            elsewhere,
            elsewhere_port,
        ];

        let node = Endpoints::Node {
            id: graph.node("interface"),
        };
        let fl = Endpoints::Port {
            id: graph.port("capture_FL"),
        };
        let fr = Endpoints::Port {
            id: graph.port("capture_FR"),
        };

        assert_eq!(
            named(&graph, &links, node, None),
            vec![(1, Standing::Makes), (3, Standing::Disabled)]
        );
        assert_eq!(
            named(&graph, &links, fl, Some(0)),
            vec![(1, Standing::Makes)]
        );
        assert_eq!(
            named(&graph, &links, fl, Some(1)),
            vec![(3, Standing::Disabled)]
        );
        assert_eq!(
            named(&graph, &links, fr, Some(1)),
            vec![(1, Standing::Makes)]
        );
        assert_eq!(named(&graph, &links, fr, Some(0)), vec![]);

        let mut opened = [fl, fr]
            .into_iter()
            .flat_map(|row| [Some(0), Some(1)].map(|channel| (row, channel)))
            .flat_map(|(row, channel)| named(&graph, &links, row, channel))
            .collect::<Vec<_>>();
        opened.sort();
        opened.dedup();
        assert_eq!(
            opened,
            named(&graph, &links, node, None),
            "a folded cell names what its opened cells name"
        );

        let mic_row = Endpoints::Port {
            id: graph.port("capture_MONO"),
        };
        assert_eq!(
            named(&graph, &links, mic_row, None),
            vec![(2, Standing::Makes)]
        );
        assert_eq!(named(&graph, &links, mic_row, Some(1)), vec![]);
    }

    #[test]
    fn a_crossing_marks_a_device_rule_a_port_rule_took_over() {
        let graph = stereo();
        let interface = Rule::equals("node.name", "interface");
        let left = Rule::equals("port.name", "capture_FL");
        let node = Endpoints::Node {
            id: graph.node("interface"),
        };

        let links = [device(1, &interface, Layout::Auto), port_rule(2, &left, 1)];
        assert_eq!(
            named(&graph, &links, node, None),
            vec![(1, Standing::TakenOver), (2, Standing::Makes)]
        );

        let mut off = device(1, &interface, Layout::Auto);
        off.enabled = false;
        let links = [off, port_rule(2, &left, 1)];
        assert_eq!(
            named(&graph, &links, node, None),
            vec![(1, Standing::Disabled), (2, Standing::Makes)]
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
