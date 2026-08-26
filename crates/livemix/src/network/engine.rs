//! What livemix reads from the network and writes to it.
//!
//! **The mixer reads from this; it does not run inside it.** What a cycle sees
//! is a port with something to deliver, and nothing in the mixer learns the word
//! "peer" — see this module's parent for why that is the seam and what happens
//! if it moves.
//!
//! # What is here so far
//!
//! The stream table: which runs of signal a link is carrying, which way, and the
//! handover each one is read through. What *decides* that a stream exists is
//! offering, which is a later item; what is here is what an offer would fill in,
//! and what a frame arriving on a stream nobody has claimed is answered with —
//! which is nothing, deliberately. A link is between two builds that may not
//! agree about what is offered yet, so a frame for a stream this end has not
//! opened is ordinary rather than an error.

use std::collections::HashMap;

use parking_lot::Mutex;
use peer::StreamId;

use super::messages::{Messages, Receiver, Sender};
use super::stream::{Arriving, LinkId, Sending, Stream};

/// How much one stream's handover holds.
///
/// A MIDI message is three bytes and a run is a chord, so this is thousands of
/// them: what it is sized against is not throughput but *a reader that missed
/// its turn* — a cycle that overran, a task that was descheduled — and the cost
/// of being generous is a few kilobytes per stream on a desk with a handful.
const STREAM_BYTES: usize = 16 * 1024;

/// One stream arriving from a link.
struct Inbound {
    /// What has arrived and what has not; see [`Arriving`].
    arriving: Arriving,
    /// The writing end of the handover. The reading end is the audio thread's.
    tx: Sender,
}

/// One stream leaving for a link.
struct Outbound {
    /// What has been sent; see [`Sending`].
    sending: Sending,
    /// The reading end of the handover. The writing end is whoever is producing
    /// the signal — the audio thread for a port, the control plane for a device.
    rx: Receiver,
}

/// The streams a machine is carrying, both ways.
#[derive(Default)]
pub(crate) struct Engine {
    /// Behind one lock rather than one per stream, and taken on the *network's*
    /// side only: the audio thread holds its own end of a handover and never
    /// looks in here. What this protects is the table, which moves when a link
    /// offers or withdraws something — rarely, and never in a cycle.
    inbound: Mutex<HashMap<Stream, Inbound>>,
    outbound: Mutex<HashMap<Stream, Outbound>>,
}

impl Engine {
    /// Claim a stream arriving from `peer`, answering the end to read it from.
    ///
    /// Claiming again replaces what was there, which is what an offer withdrawn
    /// and made again is: the messages in the old handover belong to a stream
    /// that no longer exists.
    pub(crate) fn open_inbound(&self, link: LinkId, stream: StreamId) -> Receiver {
        let (tx, rx) = Messages::with_bytes(STREAM_BYTES);

        self.inbound.lock().insert(
            Stream { link, stream },
            Inbound {
                arriving: Arriving::default(),
                tx,
            },
        );

        rx
    }

    /// Claim a stream leaving for `peer`, answering the end to write it to.
    pub(crate) fn open_outbound(&self, link: LinkId, stream: StreamId) -> Sender {
        let (tx, rx) = Messages::with_bytes(STREAM_BYTES);

        self.outbound.lock().insert(
            Stream { link, stream },
            Outbound {
                sending: Sending::default(),
                rx,
            },
        );

        tx
    }

    /// Forget every stream on one link.
    ///
    /// Called when a link goes, because a stream is only meaningful on the
    /// socket it was offered on: what is waiting in a handover belongs to a
    /// conversation that has ended, and delivering it when the link comes back
    /// would be playing a chord from before the outage.
    pub(crate) fn close(&self, link: LinkId) {
        self.inbound.lock().retain(|stream, _| stream.link != link);
        self.outbound.lock().retain(|stream, _| stream.link != link);
    }

    /// Take one run that arrived from `peer`.
    ///
    /// A frame for a stream this end has not claimed is dropped and is not an
    /// error: two builds either side of a link do not agree about what is
    /// offered at the same instant, and a withdrawal in flight past a run is
    /// ordinary weather.
    pub(crate) fn carried(&self, link: LinkId, frame: &peer::Frame<'_>) {
        let mut inbound = self.inbound.lock();

        let Some(entry) = inbound.get_mut(&Stream {
            link,
            stream: frame.stream,
        }) else {
            return;
        };

        if !entry.arriving.take(frame.seq) {
            return;
        }

        entry.tx.send_run(frame.messages);
    }

    /// Build the next run for every stream leaving for `peer`.
    ///
    /// `out` is reused across wakeups, which is why it is handed in: this is the
    /// network's side and allocating is allowed, but doing it seven hundred and
    /// fifty times a second for a link that is usually quiet is not.
    ///
    /// A stream with nothing waiting produces no frame at all, so a quiet link
    /// costs one lock and a walk of a very short map.
    pub(crate) fn outgoing(&self, link: LinkId, out: &mut Vec<(StreamId, u64, Vec<u8>)>) {
        out.clear();

        let mut outbound = self.outbound.lock();

        for (stream, entry) in outbound.iter_mut() {
            if stream.link != link {
                continue;
            }

            let mut messages = Vec::new();

            if entry.rx.take_run(&mut messages) == 0 {
                continue;
            }

            out.push((stream.stream, entry.sending.next(), messages));
        }
    }
}

#[cfg(test)]
mod tests {
    use peer::StreamId;

    use super::Engine;
    use crate::network::stream::LinkId;

    fn drained(rx: &mut super::Receiver) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        rx.drain(&mut |message| out.push(message.to_vec()));
        out
    }

    /// **A run put in one end comes out the other**, which is the whole of what
    /// the engine is: two handovers and a table saying which stream is which.
    /// The wire between them is `peer::Frame`, and it is left out here on
    /// purpose — what this asserts is that the two ends agree about the shape,
    /// which is the half a socket cannot fix.
    #[test]
    fn a_run_crosses_from_one_side_to_the_other() {
        let sender = Engine::default();
        let receiver = Engine::default();

        let far = LinkId::next();
        let stream = StreamId::new(7);

        let mut tx = sender.open_outbound(far, stream);
        let mut rx = receiver.open_inbound(far, stream);

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut runs = Vec::new();
        sender.outgoing(far, &mut runs);

        assert_eq!(runs.len(), 1, "one stream had something to say");

        for (stream, seq, messages) in &runs {
            receiver.carried(
                far,
                &peer::Frame {
                    stream: *stream,
                    seq: *seq,
                    messages,
                },
            );
        }

        assert_eq!(drained(&mut rx), [vec![0x90, 60, 100], vec![0x80, 60, 0]]);

        // And a quiet wakeup says nothing at all.
        sender.outgoing(far, &mut runs);
        assert!(runs.is_empty());
    }

    /// A frame for a stream this end has not claimed is dropped rather than
    /// refused: the two ends of a link do not agree about what is offered at
    /// the same instant.
    #[test]
    fn a_frame_for_an_unknown_stream_is_ordinary() {
        let engine = Engine::default();

        engine.carried(
            LinkId::next(),
            &peer::Frame {
                stream: StreamId::new(7),
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );
    }

    /// **A link going takes its streams with it.** What is waiting in a handover
    /// belongs to a conversation that has ended, and delivering it when the link
    /// comes back would be playing a chord from before the outage.
    #[test]
    fn closing_a_link_forgets_what_it_was_carrying() {
        let engine = Engine::default();

        let far = LinkId::next();
        let stream = StreamId::new(7);

        let mut rx = engine.open_inbound(far, stream);
        let mut tx = engine.open_outbound(far, stream);

        assert!(tx.send(&[0xb0, 7, 64]));

        engine.close(far);

        // Nothing is offered for sending any more...
        let mut runs = Vec::new();
        engine.outgoing(far, &mut runs);
        assert!(runs.is_empty());

        // ...and nothing arriving reaches a handover that is no longer claimed.
        engine.carried(
            far,
            &peer::Frame {
                stream,
                seq: 1,
                messages: &[3, 0, 0x90, 60, 100],
            },
        );

        assert!(drained(&mut rx).is_empty());
    }
}
