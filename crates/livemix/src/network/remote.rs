//! What a peer offers, as something the patchbay can see.

use api::{Direction, GlobalId, GraphNode, GraphPort, Props};

use super::stream::LinkId;

/// The bit that says a global id is a peer's rather than the daemon's.
pub(crate) const REMOTE_BIT: u32 = 1 << 31;

/// How many bits of an identifier the stream takes, leaving the rest for the
/// link.
const STREAM_BITS: u32 = 16;

/// Whether a global id names something a peer offered.
#[inline]
pub(crate) fn is_remote(id: GlobalId) -> bool {
    id.get() & REMOTE_BIT != 0
}

/// Whether a global id names something livemix synthesised - the virtual
/// instrument being the one such device today.
///
/// **A peer's identifier can carry [`api::SYNTHETIC_BIT`] as well**, because
/// [`Whose`] is fifteen bits shifted up under [`REMOTE_BIT`] and the top of it
/// lands exactly there. So this is a mask and a compare rather than a bit test,
/// and the two spaces are disjoint because a synthetic id has the peer bit
/// clear. `a_synthetic_identifier_is_neither_a_peers_nor_the_daemons` is the
/// guard.
#[inline]
pub(crate) fn is_synthetic(id: GlobalId) -> bool {
    id.get() & (REMOTE_BIT | api::SYNTHETIC_BIT) == api::SYNTHETIC_BIT
}

/// Whose ports these are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Whose(u32);

impl Whose {
    /// Narrowed to what an identifier has room for.
    pub(crate) fn of(machine: Option<api::MachineId>, link: LinkId) -> Whose {
        let raw = match machine {
            Some(machine) => machine.get(),
            None => link.index(),
        };

        Whose((raw as u32) & ((1 << (31 - STREAM_BITS)) - 1))
    }
}

/// The node one machine's offers are published under.
pub(crate) fn node_of(whose: Whose) -> GlobalId {
    GlobalId::new(REMOTE_BIT | (whose.0 << STREAM_BITS))
}

/// The port one offer is published under.
pub(crate) fn port_of(whose: Whose, stream: peer::StreamId) -> Option<GlobalId> {
    if stream.get() >= (1 << STREAM_BITS) {
        return None;
    }

    Some(GlobalId::new(
        REMOTE_BIT | (whose.0 << STREAM_BITS) | stream.get(),
    ))
}

/// Whether a global id belongs to this machine.
#[inline]
pub(crate) fn belongs_to(id: GlobalId, whose: Whose) -> bool {
    is_remote(id) && (id.get() & !REMOTE_BIT) >> STREAM_BITS == whose.0
}

/// One offer, as the end that heard it holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) stream: peer::StreamId,
    pub(crate) name: String,
    pub(crate) midi: bool,
    pub(crate) frames: u32,
    pub(crate) accepts: bool,
}

/// What to publish for one link's offers.
pub(crate) fn publish(
    whose: Whose,
    peer_name: &str,
    offers: &[Shown],
) -> (GraphNode, Vec<GraphPort>) {
    let mut props = Props::default();

    props.insert("node.name".to_owned(), format!("peer.{}", whose.0));
    props.insert("node.description".to_owned(), peer_name.to_owned());

    props.insert("peer".to_owned(), "true".to_owned());

    let node = GraphNode {
        id: node_of(whose),
        props,
    };

    let ports = offers
        .iter()
        .filter_map(|offer| {
            let mut props = Props::default();
            props.insert("port.name".to_owned(), offer.name.clone());

            props.insert(
                "format.dsp".to_owned(),
                match offer.midi {
                    true => "8 bit raw midi".to_owned(),
                    false => "32 bit float mono audio".to_owned(),
                },
            );

            Some(GraphPort {
                id: port_of(whose, offer.stream)?,
                node: node.id,
                direction: match offer.accepts {
                    true => Direction::Input,
                    false => Direction::Output,
                },
                props,
            })
        })
        .collect();

    (node, ports)
}

#[cfg(test)]
mod tests {
    use api::GlobalId;
    use peer::StreamId;

    use super::{Shown, Whose, belongs_to, is_remote, is_synthetic, node_of, port_of, publish};
    use crate::network::stream::LinkId;

    /// **A synthetic device is neither a peer's nor the daemon's**, which is
    /// what lets one pass be told from another by the identifier alone.
    ///
    /// The peer half is the one worth pinning: `Whose` is fifteen bits shifted
    /// up under the peer bit, so its top bit lands on
    /// [`api::SYNTHETIC_BIT`](api::SYNTHETIC_BIT) and a plain bit test would
    /// read half the peers on a machine as livemix's own inventions.
    #[test]
    fn a_synthetic_identifier_is_neither_a_peers_nor_the_daemons() {
        for id in [api::VIRTUAL_INSTRUMENT_NODE, api::VIRTUAL_INSTRUMENT_PORT] {
            assert!(is_synthetic(id));
            assert!(!is_remote(id));
        }

        for id in [0u32, 1, 33, 1_000] {
            assert!(!is_synthetic(GlobalId::new(id)), "{id} read as synthetic");
        }

        let top = Whose::of(Some(api::MachineId::new(0x7fff)), LinkId::next());

        assert!(
            node_of(top).get() & api::SYNTHETIC_BIT != 0,
            "the peer whose identifier overlaps the synthetic bit no longer does, \
             so this test has stopped guarding anything"
        );

        assert!(!is_synthetic(node_of(top)));
        assert!(!is_synthetic(
            port_of(top, StreamId::new(1)).expect("an identifier")
        ));
    }

    /// **A peer's identifiers are not the daemon's**, which is the whole of what
    /// keeps the two apart: a rule may name a peer's port, and the daemon must
    /// never be asked to wire one.
    #[test]
    fn a_peers_identifiers_cannot_be_pipewires() {
        let whose = Whose::of(None, LinkId::next());

        assert!(is_remote(node_of(whose)));
        assert!(is_remote(
            port_of(whose, StreamId::new(1)).expect("an identifier")
        ));

        for id in [0u32, 1, 33, 1_000, 1 << 30] {
            assert!(!is_remote(GlobalId::new(id)), "{id} read as a peer's");
        }
    }

    /// An identifier says whose it is without a lookup, which is what makes
    /// forgetting a peer's ports a filter rather than a table.
    #[test]
    fn an_identifier_says_whose_it_is() {
        let one = Whose::of(None, LinkId::next());
        let two = Whose::of(None, LinkId::next());

        let port = |whose| port_of(whose, StreamId::new(7)).expect("an identifier");

        assert!(belongs_to(node_of(one), one));
        assert!(belongs_to(port(one), one));

        assert!(!belongs_to(node_of(two), one));
        assert!(!belongs_to(port(two), one));

        assert!(!belongs_to(GlobalId::new(33), one));
    }

    /// **A machine keeps its identifiers across a reconnection, and that is the
    /// whole point of naming one by machine rather than by link.**
    #[test]
    fn a_machine_is_the_same_machine_on_a_new_link() {
        let machine = api::MachineId::new(0x1f);

        let before = Whose::of(Some(machine), LinkId::next());
        let after = Whose::of(Some(machine), LinkId::next());

        assert_eq!(before, after, "a reconnection renamed the peer");
        assert_eq!(node_of(before), node_of(after));
        assert_eq!(
            port_of(before, StreamId::new(1)),
            port_of(after, StreamId::new(1))
        );

        let other = Whose::of(Some(api::MachineId::new(0x2c)), LinkId::next());
        assert_ne!(node_of(before), node_of(other));
    }

    /// **A stream past what an identifier can hold has none**, which is what the
    /// comment on `port_of` always claimed and what it did not do: it masked,
    /// so stream one and stream sixty-five thousand and one landed on the same
    /// number — two ports the patchbay cannot tell apart, which is exactly the
    /// failure that sentence was written to prevent.
    #[test]
    fn a_stream_too_big_to_name_is_refused() {
        let whose = Whose::of(None, LinkId::next());

        assert!(port_of(whose, StreamId::new(0xffff)).is_some());
        assert!(port_of(whose, StreamId::new(0x1_0000)).is_none());

        assert_ne!(
            port_of(whose, StreamId::new(1)),
            port_of(whose, StreamId::new(0x1_0001))
        );
    }

    /// **What is offered arrives as something to wire from.** A port published
    /// the wrong way round would be offered as somewhere to send to, which is
    /// the opposite of what was said.
    #[test]
    fn an_offer_is_published_as_an_output_out_there() {
        let whose = Whose::of(None, LinkId::next());

        let (node, ports) = publish(
            whose,
            "stage left",
            &[
                Shown {
                    stream: StreamId::new(1),
                    name: "keys".to_owned(),
                    midi: true,
                    frames: 0,
                    accepts: false,
                },
                Shown {
                    stream: StreamId::new(2),
                    name: "vocal".to_owned(),
                    midi: false,
                    frames: 0,
                    accepts: false,
                },
            ],
        );

        assert_eq!(node.description(), Some("stage left"));
        assert_eq!(ports.len(), 2);

        for port in &ports {
            assert_eq!(port.node, node.id);
            assert_eq!(port.direction, api::Direction::Output);
        }

        assert!(ports[0].is_midi());
        assert!(!ports[1].is_midi());
    }

    /// **What a peer accepts is somewhere to send to.** Drawn from the reader's
    /// side, because that is the side doing the wiring — and a port published
    /// the same way round as the one beside it would offer a destination as a
    /// source, which is a link that could never carry anything.
    #[test]
    fn what_a_peer_accepts_is_drawn_as_somewhere_to_send() {
        let whose = Whose::of(None, LinkId::next());

        let (_, ports) = publish(
            whose,
            "stage left",
            &[
                Shown {
                    stream: StreamId::new(1),
                    name: "out".to_owned(),
                    midi: true,
                    frames: 0,
                    accepts: false,
                },
                Shown {
                    stream: StreamId::new(2),
                    name: "in".to_owned(),
                    midi: true,
                    frames: 0,
                    accepts: true,
                },
            ],
        );

        assert_eq!(ports[0].direction, api::Direction::Output);
        assert_eq!(ports[1].direction, api::Direction::Input);
    }
}
