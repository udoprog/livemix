//! A stream arriving from a link, as the cycle sees it.
//!
//! **This is the seam.** Everything above it in the network knows about links,
//! streams and sequence numbers; everything below it sees a port with messages
//! on it. Nothing in the mixer learns the word "peer", which is the test the
//! whole engine was written against — if a bus or a plugin ever has to be told
//! where a message came from, the seam has moved and this is the file that moved
//! it.
//!
//! # Why every message is at offset zero
//!
//! A message is placed *within a cycle* by the port that produced it, on a
//! machine whose cycle is not this one. Carrying that offset across would be
//! carrying a position in somebody else's block — and the two clocks do not
//! agree about where a block starts, let alone about how far into one a note
//! was struck. So a run that arrives is placed at the top of the cycle that
//! collects it: the messages keep their order, which is what a sequence is, and
//! lose a precision that was never true on this side.

use crate::mixer::{Event, EventSource, MIDI_1_0};

use super::messages::{Receiver, Sender};

/// One link's stream, read as a source of events.
pub(crate) struct Feed {
    /// Which stream it is.
    ///
    /// Carried so that the pass which wires these can be run again without
    /// tearing down what it already did: a feed that is still wanted is one
    /// already standing, and a receiver taken and dropped is a stream nothing
    /// can read again. Nothing in a cycle looks at it.
    at: super::Stream,
    rx: Receiver,
}

impl Feed {
    pub(crate) fn new(at: super::Stream, rx: Receiver) -> Self {
        Self { at, rx }
    }

    /// Which stream it is.
    #[inline]
    pub(crate) fn at(&self) -> super::Stream {
        self.at
    }

    /// Take the reading end back out, for a port that is no longer wired to it.
    ///
    /// What it goes back to is [`super::Engine::release`], and the argument for
    /// giving one back rather than dropping it is there.
    pub(crate) fn into_receiver(self) -> Receiver {
        self.rx
    }

    /// Whether anything is waiting, without taking it.
    ///
    /// What the transport asks before it bothers a port with a delivery: a link
    /// that is up and quiet is the ordinary state of every MIDI port ever made,
    /// and it should cost nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }
}

/// One link's stream, written to as a port publishes.
///
/// The mirror of [`Feed`], and the same seam from the other side: what a cycle
/// hands it is what it published, and nothing about a link crosses back.
///
/// **What was published, not what was produced.** A message the port could not
/// fit into this cycle's buffer is carried to the next one and published then —
/// so a tap that took everything the mixer offered would send it now and again
/// next cycle, which is a note struck twice on a machine that has no way to know
/// it was struck once.
pub(crate) struct Tap {
    at: super::Stream,
    tx: Sender,
}

impl Tap {
    pub(crate) fn new(at: super::Stream, tx: Sender) -> Self {
        Self { at, tx }
    }

    /// Which stream it is; see [`Feed::at`].
    #[inline]
    pub(crate) fn at(&self) -> super::Stream {
        self.at
    }

    /// Take the writing end back out; see [`Feed::into_receiver`].
    pub(crate) fn into_sender(self) -> Sender {
        self.tx
    }

    /// Put one message on the wire.
    ///
    /// A full handover drops it and counts it rather than blocking, which is the
    /// only thing a cycle is allowed to do about a reader that missed its turn.
    #[inline]
    pub(crate) fn send(&mut self, message: &[u8]) -> bool {
        self.tx.send(message)
    }
}

impl EventSource for Feed {
    fn drain(&mut self, sink: &mut dyn FnMut(Event<'_>)) {
        self.rx.drain(&mut |data| {
            sink(Event {
                offset: 0,
                // Raw MIDI 1.0, which is what a link carries: what a *port*
                // carries is decided where it is offered, and a build that
                // learns to carry UMP will say so in the offer rather than
                // leaving this to be guessed at.
                kind: MIDI_1_0,
                data,
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::mixer::EventSource;
    use crate::network::messages::Messages;

    use super::Feed;

    /// **A stream reads as a source of events**, which is the whole of the seam:
    /// what the cycle is handed is what a port would have handed it, and nothing
    /// about a link survives the crossing.
    #[test]
    fn a_stream_reads_as_a_source_of_events() {
        let (mut tx, rx) = Messages::with_bytes(1024);

        let mut feed = Feed::new(
            crate::network::Stream {
                link: crate::network::LinkId::next(),
                offered: crate::network::Offered::There,
                stream: peer::StreamId::new(1),
            },
            rx,
        );

        assert!(feed.is_empty());

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0x80, 60, 0]));

        assert!(!feed.is_empty());

        let mut got = Vec::new();

        feed.drain(&mut |event| {
            // Placed at the top of the cycle that collects it: an offset from
            // the far end is a position in somebody else's block.
            assert_eq!(event.offset, 0);
            assert_eq!(event.kind, crate::mixer::MIDI_1_0);
            got.push(event.data.to_vec());
        });

        assert_eq!(got, [vec![0x90, 60, 100], vec![0x80, 60, 0]]);
        assert!(feed.is_empty(), "it handed the same run over twice");
    }
}
