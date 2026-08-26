//! What this machine offers a peer.
//!
//! # An offer is one of this desk's own ports
//!
//! **That is the whole rule**, and everything else here follows from it. A peer
//! is a box in the far end's patchbay (see `network::remote`), and a box in a
//! patchbay has ports on it — so what livemix puts on one is what it has: the
//! MIDI ports of the desk, each offered under its own name.
//!
//! An **output** port is offered as something this end *sends*; the far end
//! draws it as a source and may wire it to a strip. An **input** port is offered
//! as something this end *accepts*; the far end draws it as a destination and
//! may send into it. Both directions, because that is what lets a link be wired
//! from either end — which is the one thing that makes it a link rather than a
//! feed with a sender and a receiver.
//!
//! # Nothing is wired at this end
//!
//! An offer names one of *our* ports, so what a stream carries is settled by the
//! offer itself and there is nothing here for a rule to say. That asymmetry is
//! deliberate and it is the same one a hardware device has: a keyboard does not
//! ask to be patched, it publishes its ports and waits to see what somebody
//! wires to them.
//!
//! # Audio is not offered
//!
//! Only what a link can actually carry, which is MIDI. An audio port offered
//! here would be a port drawn in the far end's patchbay that goes silent the
//! moment anybody wires it — worse than not being there. Phase 6 is where that
//! changes, and it changes here.

use std::collections::HashMap;

use api::{Direction, PortId, Signal};
use peer::StreamId;

use crate::network::{Engine, LinkId, Offered, Stream};
use crate::shared::SharedState;

/// One offer, as this end holds it.
///
/// Owned, because `peer::Offer` borrows its name from the message it is written
/// into and this outlives every one of those: what is here is what has to be
/// restated when a port moves, and comparing it against the last restatement is
/// how "nothing moved" is known without asking the far end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Made {
    /// Which of this desk's ports it is.
    pub(super) port: PortId,
    /// Which stream carries it, in this end's numbering; see [`Offered`].
    pub(super) stream: StreamId,
    /// What the far end will call it, which is what this end calls the port.
    pub(super) name: String,
    /// Whether the far end may send here rather than take from here.
    pub(super) accepts: bool,
}

/// What one link is being offered, and the numbering it was offered under.
pub(super) struct Offering {
    link: LinkId,
    /// Which stream each port is offered on.
    ///
    /// **Kept, so that a restatement does not renumber what has not moved.** A
    /// port added in the middle would otherwise shift every stream after it, and
    /// every shift is a pipe that silently starts carrying somebody else's
    /// signal for as long as it takes the far end to redraw.
    streams: HashMap<PortId, StreamId>,
    /// The next number to hand out, which only ever goes up.
    ///
    /// **A high-water mark and not "the lowest free one"**, because a number is
    /// not reused while the link is up: one withdrawn and given to the next port
    /// added would be the far end sending into what it thought was one port and
    /// is now another, for as long as it took a restatement to reach it. Sixteen
    /// bits of them (see `network::remote`), which is a port added every second
    /// for eighteen hours on one connection.
    next: u32,
    /// What was last said, so that a pass which changes nothing sends nothing.
    last: Vec<Made>,
}

impl Offering {
    pub(super) fn new(link: LinkId) -> Self {
        Self {
            link,
            streams: HashMap::new(),
            next: 1,
            last: Vec::new(),
        }
    }

    /// What to offer now, or `None` where it is what was offered last.
    ///
    /// Answers rather than sends, because which of a socket's two shapes it
    /// leaves in is the socket's business; see `peer::Offering`.
    pub(super) fn restate(&mut self, shared: &SharedState<'_>, engine: &Engine) -> Option<&[Made]> {
        let made = self.made(shared);

        if made == self.last {
            return None;
        }

        // The handovers for what is now offered, before anything is said: an
        // offer the far end acts on immediately would otherwise arrive at a
        // stream this end has not opened, and the first run down it would be
        // dropped as one nobody claimed.
        let mut keys = Vec::with_capacity(made.len());

        for offer in &made {
            let key = Stream {
                link: self.link,
                offered: Offered::Here,
                stream: offer.stream,
            };

            engine.open_own(key, offer.port, offer.accepts);
            keys.push(key);
        }

        engine.withdraw_own(self.link, &keys);

        self.last = made;
        Some(&self.last)
    }

    /// This desk's ports, as offers.
    fn made(&mut self, shared: &SharedState<'_>) -> Vec<Made> {
        let ports = shared.ports().lock();

        // In the desk's own order, so the far end draws them in the order they
        // stand in on the machine they came from — and so that two restatements
        // of an unmoved desk are the same list rather than two shuffles of one.
        let mut wanted = ports
            .values()
            .filter(|port| matches!(port.signal, Signal::Midi))
            .map(|port| (port.order, port.id, port.direction, port.name.clone()))
            .collect::<Vec<_>>();

        wanted.sort_by_key(|&(order, id, ..)| (order, id));
        self.assign(wanted)
    }

    /// The numbering, over a list of ports that is already in the desk's order.
    ///
    /// Split from reading them so that the part with a rule in it is the part
    /// that can be tested: which port gets which number is the whole of what
    /// this decides, and standing a desk up to ask it would be asking a
    /// different question.
    fn assign(&mut self, wanted: Vec<(u32, PortId, Direction, String)>) -> Vec<Made> {
        // **A number is not reused while the link is up.** One withdrawn and
        // given to the next port added would be the far end wiring one thing and
        // getting another, for as long as it took a restatement to reach it —
        // and a link is exactly where that gap is measured in network hops.
        self.streams
            .retain(|port, _| wanted.iter().any(|&(_, id, ..)| id == *port));

        wanted
            .into_iter()
            .map(|(_, id, direction, name)| {
                let next = &mut self.next;

                let stream = *self.streams.entry(id).or_insert_with(|| {
                    let stream = StreamId::new(*next);
                    *next += 1;
                    stream
                });

                Made {
                    port: id,
                    stream,
                    name,
                    // Turned around on the way out, exactly as it is turned
                    // around on the way in: what *this* end takes in is
                    // somewhere the far end can send to.
                    accepts: matches!(direction, Direction::Input),
                }
            })
            .collect()
    }
}

/// One restatement, as it goes on the wire.
///
/// Borrows the names from what is held, which is why the two are different
/// types at all: a `peer::Offer` lives exactly as long as the message it is
/// written into, and what has to be restated outlives every one of those.
pub(super) fn wire(made: &[Made]) -> peer::Offers<'_> {
    peer::Offers {
        offers: made
            .iter()
            .map(|made| peer::Offer {
                stream: made.stream,
                name: &made.name,
                // Everything offered is, because nothing else is offered: an
                // audio port put on a link that cannot carry audio would be a
                // port in the far end's patchbay that goes silent the moment
                // anybody wires it. See this module's own docs.
                midi: true,
                accepts: made.accepts,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use api::{Direction, PortId};
    use peer::StreamId;

    use crate::network::LinkId;

    use super::Offering;

    fn port(
        order: u32,
        id: u64,
        direction: Direction,
        name: &str,
    ) -> (u32, PortId, Direction, String) {
        (order, PortId::new(id), direction, name.to_owned())
    }

    /// **A port that has not moved keeps its number.** The far end wires by what
    /// it was told, so a restatement that renumbered around an insertion would
    /// silently re-point every wire after it — a keyboard arriving down the pipe
    /// the pedal was on, for as long as it took the redraw to reach the desk it
    /// was drawn on.
    #[test]
    fn a_port_that_has_not_moved_keeps_its_number() {
        let mut offering = Offering::new(LinkId::next());

        let first = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 2, Direction::Output, "synth"),
        ]);

        // Inserted between them, which is what the desk's own order does when
        // somebody drags a strip.
        let second = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 3, Direction::Input, "pedal"),
            port(2, 2, Direction::Output, "synth"),
        ]);

        assert_eq!(second[0].stream, first[0].stream);
        assert_eq!(second[2].stream, first[1].stream);

        // And the new one is a number neither of them had.
        assert!(!first.iter().any(|made| made.stream == second[1].stream));
    }

    /// **A number a port gave up is not handed to the next one.** A far end that
    /// heard the withdrawal a moment late would be sending into what it thought
    /// was one port and is now another, which is the one failure a restatement
    /// cannot be noticed to have caused.
    #[test]
    fn a_number_is_not_reused() {
        let mut offering = Offering::new(LinkId::next());

        let first = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 2, Direction::Input, "pedal"),
        ]);

        // The second port is deleted and another is added in its place.
        let second = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 3, Direction::Input, "pads"),
        ]);

        assert_eq!(second[0].stream, first[0].stream);
        assert_ne!(second[1].stream, first[1].stream);
    }

    /// **What this desk takes in is somewhere the far end can send to.** Turned
    /// around on the way out exactly as it is turned around on the way in, and
    /// the one thing that decides which way a pipe carries: read the wrong way,
    /// every wire on the link is a destination offered as a source.
    #[test]
    fn an_input_is_offered_as_somewhere_to_send() {
        let mut offering = Offering::new(LinkId::next());

        let made = offering.assign(vec![
            port(0, 1, Direction::Input, "keys"),
            port(1, 2, Direction::Output, "synth"),
        ]);

        assert!(made[0].accepts);
        assert!(!made[1].accepts);
    }

    /// A desk with no MIDI on it offers nothing, and numbering starts from one
    /// when the first port arrives.
    #[test]
    fn a_desk_with_nothing_on_it_offers_nothing() {
        let mut offering = Offering::new(LinkId::next());

        assert!(offering.assign(Vec::new()).is_empty());

        let made = offering.assign(vec![port(0, 1, Direction::Input, "keys")]);
        assert_eq!(made[0].stream, StreamId::new(1));
    }
}
