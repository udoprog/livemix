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
    /// What it carries: a sequence of events, or samples at a rate.
    pub(super) midi: bool,
    /// The rate and the block size, or zero and zero for a sequence.
    ///
    /// **Read off the graph rather than off the port**, because it is the graph
    /// that decides both: a port carries what its node is clocked at, and a
    /// stream offered at a rate this machine is not running would be an offer
    /// that was wrong the moment it was made.
    pub(super) rate: u32,
    pub(super) frames: u32,
    /// Which stream carries it, in this end's numbering; see [`Offered`].
    pub(super) stream: StreamId,
    /// What the far end will call it, which is what this end calls the port.
    pub(super) name: String,
    /// Whether the far end may send here rather than take from here.
    pub(super) accepts: bool,
}

/// One of this desk's ports, on the way to being an offer.
///
/// A struct rather than a tuple because there are now six things about a port
/// that decide what it is offered as, and a six-tuple is a shape nobody can read
/// at the call site.
struct Wanted {
    order: u32,
    port: PortId,
    direction: Direction,
    name: String,
    midi: bool,
    rate: u32,
    frames: u32,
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
    ///
    /// `None` is *nothing said yet*, which is a different thing from having said
    /// "nothing": a desk with no ports on it has to send an empty list once, or
    /// the far end never learns that it asked and was answered. The same
    /// distinction `Sharing` makes, and for the same reason — it was missing
    /// here, so a machine offering nothing never said so.
    last: Option<Vec<Made>>,
}

impl Offering {
    pub(super) fn new(link: LinkId) -> Self {
        Self {
            link,
            streams: HashMap::new(),
            next: 1,
            last: None,
        }
    }

    /// What to offer now, or `None` where it is what was offered last.
    ///
    /// Answers rather than sends, because which of a socket's two shapes it
    /// leaves in is the socket's business; see `peer::Offering`.
    pub(super) fn restate(&mut self, shared: &SharedState<'_>, engine: &Engine) -> Option<&[Made]> {
        let made = self.made(shared);

        if self.last.as_deref() == Some(&made[..]) {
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

            engine.open_own(key, offer.port, offer.accepts, offer.frames);
            keys.push(key);
        }

        engine.withdraw_own(self.link, &keys);

        Some(self.last.insert(made))
    }

    /// This desk's ports, as offers.
    fn made(&mut self, shared: &SharedState<'_>) -> Vec<Made> {
        let ports = shared.ports().lock();

        // In the desk's own order, so the far end draws them in the order they
        // stand in on the machine they came from — and so that two restatements
        // of an unmoved desk are the same list rather than two shuffles of one.
        // What the desk is clocked at, which is what every audio offer is at:
        // one graph, one rate, and a port that claimed another would be claiming
        // something this machine cannot produce.
        let (rate, frames) = shared.graph_clock_rate();

        let mut wanted = ports
            .values()
            .map(|port| {
                let midi = matches!(port.signal, Signal::Midi);

                Wanted {
                    order: port.order,
                    port: port.id,
                    direction: port.direction,
                    name: port.name.clone(),
                    midi,
                    // Zero for a sequence, which has no rate and no block: said
                    // as zero rather than left out, because a MIDI offer says
                    // nothing about rates for the reason that there is nothing
                    // to say.
                    rate: if midi { 0 } else { rate },
                    frames: if midi { 0 } else { frames },
                }
            })
            // **An audio port with no rate yet is not offered.** A graph that has
            // not started has nothing to say about what it is clocked at, and an
            // offer made then would be one the far end refuses and then has to
            // be told about again.
            .filter(|wanted| wanted.midi || (wanted.rate > 0 && wanted.frames > 0))
            .collect::<Vec<_>>();

        wanted.sort_by_key(|wanted| (wanted.order, wanted.port));
        self.assign(wanted)
    }

    /// The numbering, over a list of ports that is already in the desk's order.
    ///
    /// Split from reading them so that the part with a rule in it is the part
    /// that can be tested: which port gets which number is the whole of what
    /// this decides, and standing a desk up to ask it would be asking a
    /// different question.
    fn assign(&mut self, wanted: Vec<Wanted>) -> Vec<Made> {
        // **A number is not reused while the link is up.** One withdrawn and
        // given to the next port added would be the far end wiring one thing and
        // getting another, for as long as it took a restatement to reach it —
        // and a link is exactly where that gap is measured in network hops.
        self.streams
            .retain(|port, _| wanted.iter().any(|wanted| wanted.port == *port));

        wanted
            .into_iter()
            .map(|wanted| {
                let next = &mut self.next;

                let stream = *self.streams.entry(wanted.port).or_insert_with(|| {
                    let stream = StreamId::new(*next);
                    *next += 1;
                    stream
                });

                Made {
                    port: wanted.port,
                    stream,
                    name: wanted.name,
                    midi: wanted.midi,
                    rate: wanted.rate,
                    frames: wanted.frames,
                    // Turned around on the way out, exactly as it is turned
                    // around on the way in: what *this* end takes in is
                    // somewhere the far end can send to.
                    accepts: matches!(wanted.direction, Direction::Input),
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
                midi: made.midi,
                rate: made.rate,
                frames: made.frames,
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

    use super::{Made, Offering, Wanted};

    fn port(order: u32, id: u64, direction: Direction, name: &str) -> Wanted {
        Wanted {
            order,
            port: PortId::new(id),
            direction,
            name: name.to_owned(),
            midi: true,
            rate: 0,
            frames: 0,
        }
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

    /// **A pass that changes nothing says nothing.**
    ///
    /// What keeps a link from chattering: the offers are restated whole on a
    /// clock, and a link that said them again every two milliseconds would spend
    /// the wire on a desk nobody is touching. The comparison is the only thing
    /// stopping that, and it is one line — which is exactly the sort of line that
    /// gets lost in an edit.
    ///
    /// The first pass is *not* nothing, even on a desk with no ports: a machine
    /// offering nothing has to say so once, or the far end never learns that it
    /// asked and was answered.
    #[test]
    fn a_pass_that_changes_nothing_says_nothing() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();
        let engine = crate::network::Engine::default();

        let mut offering = Offering::new(LinkId::next());

        // Said once, even though it is empty.
        assert_eq!(
            offering.restate(&state, &engine).map(<[Made]>::to_vec),
            Some(Vec::new()),
            "a desk offering nothing never said so"
        );

        // And then not again.
        assert!(offering.restate(&state, &engine).is_none());
        assert!(offering.restate(&state, &engine).is_none());

        // Until something moves.
        state.add_port(Direction::Input, api::Kind::Mono, api::Signal::Midi);

        let made = offering
            .restate(&state, &engine)
            .expect("a port appeared and nothing was said")
            .to_vec();

        assert_eq!(made.len(), 1);

        // And then quiet again, with the port still there: what is compared is
        // what would be said, not whether anything happened.
        assert!(offering.restate(&state, &engine).is_none());

        // A second port is a second thing to say.
        state.add_port(Direction::Input, api::Kind::Mono, api::Signal::Midi);
        assert_eq!(
            offering
                .restate(&state, &engine)
                .expect("a second port")
                .len(),
            2
        );

        assert!(offering.restate(&state, &engine).is_none());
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
