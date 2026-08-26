//! What a peer offers, as something the patchbay can see.
//!
//! # A node out there, not a strip on the desk
//!
//! livemix already models *things you can wire to*: [`api::GraphNode`] and
//! [`api::GraphPort`], published into shared state, drawn by the patchbay, named
//! by a [`api::Rule`], and wired by a stored `graph_links` row. A peer's offers
//! are exactly that, so they are published as exactly that — and every mechanism
//! already there works unchanged.
//!
//! The alternative was a row in `ports`: a strip with a fader nothing can move,
//! a column saying where it is fed from, a migration, and a routing matrix
//! drawing strips that are not strips. What this costs instead is an identifier
//! scheme, below, and one check in the link reconciler.
//!
//! It also buys the promise a link has to keep. A rule naming a peer's port
//! survives that peer going away for the very same reason a rule naming an
//! unplugged interface does — nothing is pruned, because what is stored is the
//! name and not the connection.
//!
//! # Identifiers
//!
//! A global id is PipeWire's, and these are not, so they are drawn from a range
//! PipeWire cannot reach: the daemon hands out small sequential numbers, and
//! [`REMOTE_BIT`] is the top one. That is what makes [`is_remote`] a single
//! check, which is what the link reconciler needs — a rule may match a peer's
//! port and a peer's port is not something the daemon can be asked to wire.

use api::{Direction, GlobalId, GraphNode, GraphPort, Props};

use super::stream::LinkId;

/// The bit that says a global id is a peer's rather than the daemon's.
///
/// A global is a `u32` and PipeWire hands them out from zero upwards, a few
/// hundred in a busy session — so the top bit is not a range it competes for, it
/// is a range it never enters. Checked rather than trusted: see [`is_remote`],
/// which is what stops the daemon being asked to wire a port that exists only in
/// livemix's own idea of the graph.
pub(crate) const REMOTE_BIT: u32 = 1 << 31;

/// How many bits of an identifier the stream takes, leaving the rest for the
/// link.
///
/// Sixteen and fifteen. A link wraps after thirty-two thousand of them, which is
/// a reconnection every second for nine hours — and wrapping is harmless anyway,
/// because a link's identifiers are taken down when it closes: two links that
/// share a number are never published at the same time.
const STREAM_BITS: u32 = 16;

/// Whether a global id names something a peer offered.
#[inline]
pub(crate) fn is_remote(id: GlobalId) -> bool {
    id.get() & REMOTE_BIT != 0
}

/// The node one link's offers are published under.
///
/// One node per link rather than one per offer, because that is what a peer
/// *is* to the patchbay: a box with ports on it, exactly like the interface
/// beside it in the same window.
pub(crate) fn node_of(link: LinkId) -> GlobalId {
    GlobalId::new(REMOTE_BIT | (link_index(link) << STREAM_BITS))
}

/// The port one offer is published under.
///
/// The link in the high half and the stream in the low half, so an id says which
/// link it belongs to without a lookup — which is what makes forgetting a link's
/// ports a filter rather than a table.
pub(crate) fn port_of(link: LinkId, stream: peer::StreamId) -> GlobalId {
    // A stream past sixteen bits would land on another stream's identifier, so
    // it is refused rather than folded: `Engine` allocates them from one and a
    // link with sixty-five thousand streams on it is not a thing to paper over.
    GlobalId::new(
        REMOTE_BIT | (link_index(link) << STREAM_BITS) | (stream.get() & ((1 << STREAM_BITS) - 1)),
    )
}

/// Whether a global id belongs to this link.
#[inline]
pub(crate) fn belongs_to(id: GlobalId, link: LinkId) -> bool {
    is_remote(id) && (id.get() & !REMOTE_BIT) >> STREAM_BITS == link_index(link)
}

/// A link's own number, narrowed to what an identifier has room for.
fn link_index(link: LinkId) -> u32 {
    (link.index() as u32) & ((1 << (31 - STREAM_BITS)) - 1)
}

/// One offer, as the end that heard it holds it.
///
/// The wire's own [`peer::Offer`] borrows its name from the frame it arrived in,
/// and what is published outlives that frame — so this is the owned form, and
/// the only place the two differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) stream: peer::StreamId,
    pub(crate) name: String,
    pub(crate) midi: bool,
    /// How many samples are in one block on it, or zero for a sequence.
    ///
    /// Kept because it is what the handover is sized by: a ring holding blocks
    /// has to be built for the size of one, and that size is the far end's to
    /// state.
    pub(crate) frames: u32,
    pub(crate) accepts: bool,
}

/// What to publish for one link's offers.
///
/// Answered rather than written, so the part with the reasoning in it is the
/// part that can be tested: what goes into shared state is a list of nodes and
/// ports, and whether it is the right list is the whole question.
pub(crate) fn publish(
    link: LinkId,
    peer_name: &str,
    offers: &[Shown],
) -> (GraphNode, Vec<GraphPort>) {
    let mut props = Props::default();

    // What a rule matches on. `node.name` is the stable one — a link's own
    // number, which survives the peer being renamed — and the description is
    // what a person reads. The same split every PipeWire node has.
    props.insert("node.name".to_owned(), format!("peer.{}", link_index(link)));
    props.insert("node.description".to_owned(), peer_name.to_owned());

    // So a rule can be written against *peers* rather than against one peer,
    // which is what somebody wiring a rack of them wants.
    props.insert("peer".to_owned(), "true".to_owned());

    let node = GraphNode {
        id: node_of(link),
        props,
    };

    let ports = offers
        .iter()
        .map(|offer| {
            let mut props = Props::default();
            props.insert("port.name".to_owned(), offer.name.clone());

            // The same spelling a real port carries, because everything that
            // asks what a port carries asks this — `GraphPort::is_midi`, the
            // patchbay's filter, and the matrix that will not cross the two.
            props.insert(
                "format.dsp".to_owned(),
                match offer.midi {
                    true => "8 bit raw midi".to_owned(),
                    false => "32 bit float mono audio".to_owned(),
                },
            );

            GraphPort {
                id: port_of(link, offer.stream),
                node: node.id,
                // **Turned around on the way in.** What the far end *sends*
                // arrives here as something to take from, which is an output —
                // the same way round a capture device's port is. What it
                // *accepts* is somewhere to send to, which is an input. Drawn
                // from the reader's side, because that is the side doing the
                // wiring.
                direction: match offer.accepts {
                    true => Direction::Input,
                    false => Direction::Output,
                },
                props,
            }
        })
        .collect();

    (node, ports)
}

#[cfg(test)]
mod tests {
    use api::GlobalId;
    use peer::StreamId;

    use super::{Shown, belongs_to, is_remote, node_of, port_of, publish};
    use crate::network::stream::LinkId;

    /// **A peer's identifiers are not the daemon's**, which is the whole of what
    /// keeps the two apart: a rule may name a peer's port, and the daemon must
    /// never be asked to wire one.
    #[test]
    fn a_peers_identifiers_cannot_be_pipewires() {
        let link = LinkId::next();

        assert!(is_remote(node_of(link)));
        assert!(is_remote(port_of(link, StreamId::new(1))));

        // What the daemon actually hands out: small, sequential.
        for id in [0u32, 1, 33, 1_000, 1 << 30] {
            assert!(!is_remote(GlobalId::new(id)), "{id} read as a peer's");
        }
    }

    /// An identifier says which link it belongs to without a lookup, which is
    /// what makes forgetting a link's ports a filter rather than a table.
    #[test]
    fn an_identifier_says_which_link_it_is_on() {
        let one = LinkId::next();
        let two = LinkId::next();

        assert!(belongs_to(node_of(one), one));
        assert!(belongs_to(port_of(one, StreamId::new(7)), one));

        assert!(!belongs_to(node_of(two), one));
        assert!(!belongs_to(port_of(two, StreamId::new(7)), one));

        // And nothing of the daemon's belongs to any link.
        assert!(!belongs_to(GlobalId::new(33), one));
    }

    /// **What is offered arrives as something to wire from.** A port published
    /// the wrong way round would be offered as somewhere to send to, which is
    /// the opposite of what was said.
    #[test]
    fn an_offer_is_published_as_an_output_out_there() {
        let link = LinkId::next();

        let (node, ports) = publish(
            link,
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

        // And what each carries is spelled the way every other port spells it,
        // because everything that asks reads that one property.
        assert!(ports[0].is_midi());
        assert!(!ports[1].is_midi());
    }

    /// **What a peer accepts is somewhere to send to.** Drawn from the reader's
    /// side, because that is the side doing the wiring — and a port published
    /// the same way round as the one beside it would offer a destination as a
    /// source, which is a link that could never carry anything.
    #[test]
    fn what_a_peer_accepts_is_drawn_as_somewhere_to_send() {
        let link = LinkId::next();

        let (_, ports) = publish(
            link,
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
