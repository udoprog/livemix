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

/// Whose ports these are.
///
/// **The machine, not the link, and that distinction is the whole of what this
/// type is for.** A link is one socket: it ends when the network hiccups and the
/// next one is a different conversation with different numbers. What is drawn in
/// a patchbay and named by a stored rule has to outlive that, or a rule naming a
/// peer's port stops matching the first time the far end restarts — which is the
/// one promise this design rests on ("what is stored is the name, not the
/// connection").
///
/// A machine with no name of its own falls back to the link, which is honest
/// rather than good: such a peer's rules do not survive a reconnection, and it
/// is already the build that cannot be subscribed to either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Whose(u32);

impl Whose {
    /// Narrowed to what an identifier has room for.
    ///
    /// Fifteen bits, so two machines collide once in thirty-two thousand — the
    /// same odds two links already had, and the same consequence: two peers
    /// drawn as one box. Worth knowing about; not worth a lookup table on a path
    /// that has to answer without one.
    pub(crate) fn of(machine: Option<api::MachineId>, link: LinkId) -> Whose {
        let raw = match machine {
            Some(machine) => machine.get(),
            None => link.index(),
        };

        Whose((raw as u32) & ((1 << (31 - STREAM_BITS)) - 1))
    }
}

/// The node one machine's offers are published under.
///
/// One node per machine rather than one per offer, because that is what a peer
/// *is* to the patchbay: a box with ports on it, exactly like the interface
/// beside it in the same window. And one per *machine* rather than per link, so
/// that the box is the same box when the far end comes back.
pub(crate) fn node_of(whose: Whose) -> GlobalId {
    GlobalId::new(REMOTE_BIT | (whose.0 << STREAM_BITS))
}

/// The port one offer is published under.
///
/// The machine in the high half and the stream in the low half, so an id says
/// whose it is without a lookup — which is what makes forgetting a peer's ports
/// a filter rather than a table.
pub(crate) fn port_of(whose: Whose, stream: peer::StreamId) -> Option<GlobalId> {
    // **A stream past sixteen bits is refused rather than folded**, which is
    // what this used to claim while masking: two streams landing on one
    // identifier are two ports the patchbay cannot tell apart, and a peer with
    // sixty-five thousand streams on it is not a thing to paper over. `Engine`
    // allocates them from one, so this is unreachable by construction and
    // answered anyway, because "unreachable by construction" is a claim about
    // code that changes.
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
    whose: Whose,
    peer_name: &str,
    offers: &[Shown],
) -> (GraphNode, Vec<GraphPort>) {
    let mut props = Props::default();

    // What a rule matches on. `node.name` is the stable one — a link's own
    // number, which survives the peer being renamed — and the description is
    // what a person reads. The same split every PipeWire node has.
    // **Stable across reconnections**, because a rule names this: it is what
    // the far machine *is* rather than which socket it happens to be on. The
    // description is what a person reads and may be renamed under them.
    props.insert("node.name".to_owned(), format!("peer.{}", whose.0));
    props.insert("node.description".to_owned(), peer_name.to_owned());

    // So a rule can be written against *peers* rather than against one peer,
    // which is what somebody wiring a rack of them wants.
    props.insert("peer".to_owned(), "true".to_owned());

    let node = GraphNode {
        id: node_of(whose),
        props,
    };

    // **A stream with no identifier is left out rather than drawn.** There is
    // one only if the numbering ran past what an identifier can hold, which
    // cannot happen from here — and a port drawn under somebody else's number
    // would be two ports the patchbay cannot tell apart, which is worse than a
    // port that is missing.
    let ports = offers
        .iter()
        .filter_map(|offer| {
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

            Some(GraphPort {
                id: port_of(whose, offer.stream)?,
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
            })
        })
        .collect();

    (node, ports)
}

#[cfg(test)]
mod tests {
    use api::GlobalId;
    use peer::StreamId;

    use super::{Shown, Whose, belongs_to, is_remote, node_of, port_of, publish};
    use crate::network::stream::LinkId;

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

        // What the daemon actually hands out: small, sequential.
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

        // And nothing of the daemon's belongs to anybody.
        assert!(!belongs_to(GlobalId::new(33), one));
    }

    /// **A machine keeps its identifiers across a reconnection, and that is the
    /// whole point of naming one by machine rather than by link.**
    ///
    /// A link is one socket: it ends when the network hiccups and the next one
    /// is a different conversation. What a patchbay draws and a stored rule
    /// names has to outlive that, or a rule naming a peer's port stops matching
    /// the first time the far end restarts — which is the promise this design
    /// rests on and which it did not keep until this was keyed on the machine.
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

        // And two machines are two boxes, whichever links they arrived on.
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

        // The one that used to collide.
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
