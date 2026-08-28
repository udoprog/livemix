//! A stream arriving from a link, as the cycle sees it.
//!
//! This is the seam: everything above it knows about links, streams and sequence
//! numbers, and everything below sees a port with messages on it. If a bus or a
//! plugin ever has to be told where a message came from, the seam has moved.
//!
//! Nothing is done about drift, and that is stated rather than hidden: two
//! machines' clocks are two crystals nobody is disciplining, so one block gives.
//! Sender ahead, the handover fills and the ring drops what it cannot hold, with
//! a backlog caught up rather than carried (see [`CUSHION`]). Receiver ahead, a
//! cycle finds nothing waiting — [`crate::mixer::Delivery::Missed`], counted as
//! the xrun it is.
//!
//! A missing block is not duplicated to fill the gap: a repeated block is audio
//! the far end did not send and sounds like the material, where a gap is audible
//! as the fault it is. Correction by resampling needs a measurement of how far
//! apart two clocks on a real network get, and is not here.

use crate::mixer::{Event, EventSource, MIDI_1_0};

use super::messages::{Receiver, Sender};

/// How many blocks may be waiting before a feed catches up.
const CUSHION: usize = 2;

/// One link's stream, read as a source of events.
pub(crate) struct Feed {
    at: super::Stream,
    rx: Receiver,
    block: Vec<f32>,
    started: bool,
    late: u32,
}

impl Feed {
    /// One carrying a sequence of events.
    pub(crate) fn new(at: super::Stream, rx: Receiver) -> Self {
        Self {
            at,
            rx,
            block: Vec::new(),
            started: false,
            late: 0,
        }
    }

    /// One carrying blocks of `frames` samples.
    pub(crate) fn blocks(at: super::Stream, rx: Receiver, frames: u32) -> Self {
        Self {
            at,
            rx,
            block: vec![0.0; frames as usize],
            started: false,
            late: 0,
        }
    }

    /// How many blocks were skipped to catch up, since this was last asked.
    pub(crate) fn take_late(&mut self) -> u32 {
        core::mem::take(&mut self.late)
    }

    /// Whether a block has ever arrived; see [`Feed::started`].
    #[inline]
    pub(crate) fn started(&self) -> bool {
        self.started
    }

    /// Whether this carries samples rather than events.
    #[inline]
    pub(crate) fn is_audio(&self) -> bool {
        !self.block.is_empty()
    }

    /// Take the next block, or `None` where none has arrived.
    pub(crate) fn block(&mut self) -> Option<&[f32]> {
        // **A backlog is caught up, not carried.** A cycle plays one block, so
        // handing them over one per cycle would leave the reader exactly as far
        // behind as the burst was deep — for as long as the stream lasts, with
        // nothing to hear but delay that was never asked for and no way to tell
        // where it came from.
        //
        // What a cycle wants is the audio due *now*. The ones before it are
        // already late, so they go: one discontinuity against permanent delay is
        // the trade a path meant for monitoring exists to make. This is the same
        // choice the drift policy makes at the other end, arriving from the
        // other side — see this module's own docs.
        let each = size_of_val(&self.block[..]);

        while self.rx.waiting(each) > CUSHION {
            self.rx.drain_one(&mut |_| {});
            self.late = self.late.saturating_add(1);
        }

        let block = &mut self.block;
        let mut took = 0;

        self.rx.drain_one(&mut |bytes| {
            let (samples, _) = bytes.as_chunks::<4>();

            for (sample, &chunk) in block.iter_mut().zip(samples) {
                *sample = f32::from_le_bytes(chunk);
                took += 1;
            }
        });

        if took == 0 {
            return None;
        }

        self.started = true;
        Some(&self.block[..took])
    }

    /// Which stream it is.
    #[inline]
    pub(crate) fn at(&self) -> super::Stream {
        self.at
    }

    /// Take the reading end back out, for a port that is no longer wired to it.
    pub(crate) fn into_receiver(self) -> Receiver {
        self.rx
    }

    /// Whether anything is waiting, without taking it.
    pub(crate) fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }
}

/// One link's stream, written to as a port publishes.
pub(crate) struct Tap {
    at: super::Stream,
    tx: Sender,
    wrote: bool,
    block: Vec<u8>,
}

impl Tap {
    /// One carrying a sequence of events.
    pub(crate) fn new(at: super::Stream, tx: Sender) -> Self {
        Self {
            at,
            tx,
            wrote: false,
            block: Vec::new(),
        }
    }

    /// One carrying blocks of `frames` samples.
    pub(crate) fn blocks(at: super::Stream, tx: Sender, frames: u32) -> Self {
        Self {
            at,
            tx,
            wrote: false,
            block: vec![0; frames as usize * size_of::<f32>()],
        }
    }

    /// Whether anything went in since this was last asked.
    #[inline]
    pub(crate) fn take_wrote(&mut self) -> bool {
        core::mem::take(&mut self.wrote)
    }

    /// Whether this carries samples rather than events.
    #[inline]
    pub(crate) fn is_audio(&self) -> bool {
        !self.block.is_empty()
    }

    /// Put one block on the wire.
    #[inline]
    pub(crate) fn send_block(&mut self, samples: &[f32]) -> bool {
        let wanted = size_of_val(samples);

        if wanted > self.block.len() {
            return false;
        }

        let (chunks, _) = self.block.as_chunks_mut::<4>();

        for (chunk, &sample) in chunks.iter_mut().zip(samples) {
            *chunk = sample.to_le_bytes();
        }

        let went = self.tx.send(&self.block[..wanted]);
        self.wrote |= went;
        went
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
    #[inline]
    pub(crate) fn send(&mut self, message: &[u8]) -> bool {
        let went = self.tx.send(message);
        self.wrote |= went;
        went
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
    use crate::network::Messages;

    use super::{Feed, Tap};

    /// **A block crosses whole, and comes back as the samples that went in.**
    /// The audio seam in one assertion: what a cycle publishes on one machine is
    /// what a cycle is handed on the other, and nothing between them knows there
    /// was a network.
    #[test]
    fn a_block_crosses_whole() {
        let stream = crate::network::Stream {
            link: crate::network::LinkId::next(),
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(1),
        };

        let (tx, rx) = Messages::with_message(4 * 8 * 4, 4 * 4);

        let mut tap = Tap::blocks(stream, tx, 4);
        let mut feed = Feed::blocks(stream, rx, 4);

        assert!(tap.is_audio());
        assert!(feed.is_audio());

        assert!(tap.send_block(&[0.0, 0.25, -0.5, 1.0]));
        assert_eq!(feed.block(), Some(&[0.0, 0.25, -0.5, 1.0][..]));

        // And nothing is handed over twice: a cycle plays one block, and one
        // played again would be audio repeating for no reason anybody could see.
        assert_eq!(feed.block(), None);
    }

    /// **One block per cycle, whatever is waiting.** A cycle plays one, so
    /// handing over two would be playing the first nowhere — what a reader that
    /// has fallen behind builds up is delay, and what bounds that is the ring.
    #[test]
    fn one_block_is_handed_over_per_cycle() {
        let stream = crate::network::Stream {
            link: crate::network::LinkId::next(),
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(1),
        };

        let (tx, rx) = Messages::with_message(4 * 8 * 4, 4 * 4);

        let mut tap = Tap::blocks(stream, tx, 4);
        let mut feed = Feed::blocks(stream, rx, 4);

        assert!(tap.send_block(&[1.0, 1.0, 1.0, 1.0]));
        assert!(tap.send_block(&[2.0, 2.0, 2.0, 2.0]));

        assert_eq!(feed.block(), Some(&[1.0, 1.0, 1.0, 1.0][..]));
        assert_eq!(feed.block(), Some(&[2.0, 2.0, 2.0, 2.0][..]));
        assert_eq!(feed.block(), None);
    }

    /// **A stream that is starting and one that is failing are told apart.** A
    /// feed with nothing waiting is silence either way, and the two are not the
    /// same fault: a link that has not delivered its first block has dropped
    /// nothing, and counting that as an xrun paints a fault across the whole
    /// desk's health window every time a peer is wired.
    #[test]
    fn a_stream_that_has_not_started_is_not_a_stream_that_failed() {
        let stream = crate::network::Stream {
            link: crate::network::LinkId::next(),
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(1),
        };

        let (tx, rx) = Messages::with_message(4 * 8 * 4, 4 * 4);
        let mut feed = Feed::blocks(stream, rx, 4);
        let mut tap = Tap::blocks(stream, tx, 4);

        // Nothing has arrived and nothing has been lost.
        assert!(!feed.started());
        assert_eq!(feed.block(), None);
        assert!(!feed.started());

        assert!(tap.send_block(&[1.0; 4]));
        assert!(feed.block().is_some());

        // And from here a cycle with nothing waiting is an underrun, which is
        // what drift looks like from this end.
        assert!(feed.started());
        assert_eq!(feed.block(), None);
        assert!(feed.started());
    }

    /// **What a backlog costs, characterised.**
    #[test]
    fn a_backlog_is_caught_up_rather_than_carried() {
        let stream = crate::network::Stream {
            link: crate::network::LinkId::next(),
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(1),
        };

        let (tx, rx) = Messages::with_message(4 * 16 * 4, 4 * 4);

        let mut tap = Tap::blocks(stream, tx, 4);
        let mut feed = Feed::blocks(stream, rx, 4);

        // A burst: six cycles' worth arriving at once, which is what a link
        // that was held up and then caught up looks like from here.
        for at in 1..=6u8 {
            assert!(tap.send_block(&[at as f32; 4]));
        }

        // **Caught up to the cushion, not carried.** What is left is what a
        // transient would have left, and everything older than that is already
        // late: playing it in turn would be a stream that stays four cycles
        // behind for as long as it lasts. One discontinuity against permanent
        // delay is the trade a monitoring path is for.
        assert_eq!(feed.block(), Some(&[5.0, 5.0, 5.0, 5.0][..]));
        assert_eq!(feed.block(), Some(&[6.0, 6.0, 6.0, 6.0][..]));
        assert_eq!(feed.block(), None);

        // And it says how many it skipped, rather than losing them quietly.
        assert_eq!(feed.take_late(), 4);
        assert_eq!(feed.take_late(), 0);
    }

    /// **A block longer than the stream was opened for is refused, not cut.** A
    /// short block is not quieter audio, it is a click — and what changes a
    /// quantum is the graph, which answers by restating the offer.
    #[test]
    fn a_block_that_does_not_fit_is_refused() {
        let stream = crate::network::Stream {
            link: crate::network::LinkId::next(),
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(1),
        };

        let (tx, rx) = Messages::with_message(4 * 8 * 4, 4 * 4);

        let mut tap = Tap::blocks(stream, tx, 4);
        let mut feed = Feed::blocks(stream, rx, 4);

        assert!(!tap.send_block(&[0.0; 8]));
        assert_eq!(feed.block(), None, "half a block was played");
    }
}

#[cfg(test)]
mod event_tests {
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
