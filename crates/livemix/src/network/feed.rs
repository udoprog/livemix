//! A stream arriving from a link, as the cycle sees it.

use crate::mixer::{Accumulator, Event, EventSource, MIDI_1_0, Notes};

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
    sounding: Notes,
    dropped: u32,
}

/// A tap's queue, as the thing that owes it releases writes to it. A refusal
/// here is the queue being full rather than a buffer being short, and it means
/// what a refusal means anywhere else: a release stays owed and is offered
/// again, and a strike that never went is never a held note.
struct Wire<'a> {
    tx: &'a mut Sender,
    wrote: &'a mut bool,
    dropped: &'a mut u32,
}

impl Accumulator for Wire<'_> {
    /// **A stream carries one encoding, and the far end reads back what this
    /// end wrote.** [`Feed`] hands every message over as [`MIDI_1_0`] because
    /// the wire has nowhere to say otherwise, so anything else is refused here
    /// rather than sent as bytes the other desk would read as a status byte
    /// and two data bytes. A refusal for this reason is never retried: the
    /// encoding will not change, and [`crate::mixer::Notes`] counts it lost.
    fn try_push(&mut self, event: Event<'_>) -> bool {
        if event.kind != MIDI_1_0 {
            return false;
        }

        let went = self.tx.send(event.data);
        *self.wrote |= went;
        went
    }

    fn discard(&mut self, count: u32) {
        *self.dropped = self.dropped.saturating_add(count);
    }
}

impl Tap {
    /// One carrying a sequence of events.
    pub(crate) fn new(at: super::Stream, tx: Sender) -> Self {
        Self {
            at,
            tx,
            wrote: false,
            block: Vec::new(),
            sounding: Notes::default(),
            dropped: 0,
        }
    }

    /// One carrying blocks of `frames` samples.
    pub(crate) fn blocks(at: super::Stream, tx: Sender, frames: u32) -> Self {
        Self {
            at,
            tx,
            wrote: false,
            block: vec![0; frames as usize * size_of::<f32>()],
            sounding: Notes::default(),
            dropped: 0,
        }
    }

    /// How many messages this tap gave up on, since it was last asked. A
    /// release the queue refused is not one of them: it is owed and offered
    /// again, and only a message nothing will retry is counted here.
    pub(crate) fn take_dropped(&mut self) -> u32 {
        core::mem::take(&mut self.dropped)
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

    /// Put one message on the wire, tracking what it leaves sounding at the
    /// far end. What this tap owes is its own and goes with it: the queue is a
    /// destination like any other, and a tap made for a replacement endpoint
    /// starts owing nothing.
    pub(crate) fn forward(&mut self, event: Event<'_>) -> bool {
        let Tap {
            tx,
            wrote,
            dropped,
            sounding,
            ..
        } = self;

        sounding.forward(event, &mut Wire { tx, wrote, dropped })
    }

    /// Offer what this tap still owes the far end. A cycle that publishes
    /// nothing never reaches [`Tap::forward`], so a release the queue was too
    /// full to take would otherwise wait on traffic that may never come.
    pub(crate) fn flush(&mut self) {
        let Tap {
            tx,
            wrote,
            dropped,
            sounding,
            ..
        } = self;

        sounding.flush(&mut Wire { tx, wrote, dropped });
    }
}

impl EventSource for Feed {
    fn drain(&mut self, sink: &mut dyn FnMut(Event<'_>)) {
        self.rx.drain(&mut |data| {
            sink(Event {
                offset: 0,
                kind: MIDI_1_0,
                data,
            });
        });
    }
}

/// The same, for the virtual instrument's strike queue, which a cycle reads
/// where a link's stream would be read.
impl EventSource for Receiver {
    fn drain(&mut self, sink: &mut dyn FnMut(Event<'_>)) {
        Receiver::drain(self, &mut |data| {
            sink(Event {
                offset: 0,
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

        assert!(!feed.started());
        assert_eq!(feed.block(), None);
        assert!(!feed.started());

        assert!(tap.send_block(&[1.0; 4]));
        assert!(feed.block().is_some());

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

        for at in 1..=6u8 {
            assert!(tap.send_block(&[at as f32; 4]));
        }

        assert_eq!(feed.block(), Some(&[5.0, 5.0, 5.0, 5.0][..]));
        assert_eq!(feed.block(), Some(&[6.0, 6.0, 6.0, 6.0][..]));
        assert_eq!(feed.block(), None);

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
    use crate::mixer::{Event, EventSource, MIDI_1_0};
    use crate::network::messages::Messages;

    use super::{Feed, Tap};

    fn stream() -> crate::network::Stream {
        crate::network::Stream {
            link: crate::network::LinkId::next(),
            offered: crate::network::Offered::There,
            stream: peer::StreamId::new(1),
        }
    }

    fn midi(data: &[u8]) -> Event<'_> {
        Event {
            offset: 0,
            kind: MIDI_1_0,
            data,
        }
    }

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
            assert_eq!(event.offset, 0);
            assert_eq!(event.kind, crate::mixer::MIDI_1_0);
            got.push(event.data.to_vec());
        });

        assert_eq!(got, [vec![0x90, 60, 100], vec![0x80, 60, 0]]);
        assert!(feed.is_empty(), "it handed the same run over twice");
    }

    /// **A release the queue would not take is owed, not lost.** The whole of
    /// what a tap adds: the far end is a receiver like any other, and a note-off
    /// that fell off the end of a full queue is a note nothing will ever stop.
    #[test]
    fn a_release_the_queue_refused_is_owed_until_it_goes() {
        let (tx, mut rx) = Messages::with_message(16, 3);
        let mut tap = Tap::new(stream(), tx);

        assert!(tap.forward(midi(&[0x90, 60, 100])));
        assert!(tap.forward(midi(&[0xf8, 0, 0])));
        assert!(tap.forward(midi(&[0xf8, 0, 0])));

        assert!(!tap.forward(midi(&[0x80, 60, 0])), "the queue was full");
        assert_eq!(tap.take_dropped(), 0, "an owed release was counted lost");

        let mut got = Vec::new();
        rx.drain(&mut |data| got.push(data.to_vec()));

        tap.flush();
        rx.drain(&mut |data| got.push(data.to_vec()));

        assert_eq!(got.last().expect("a message"), &vec![0x80, 60, 0]);
        assert_eq!(tap.take_dropped(), 0);
    }

    /// **A strike the queue would not take never becomes a held note**, so
    /// nothing is owed for it afterwards, and it is counted as lost because
    /// nothing will offer it again.
    #[test]
    fn a_strike_the_queue_refused_is_dropped_and_counted() {
        let (tx, mut rx) = Messages::with_message(16, 3);
        let mut tap = Tap::new(stream(), tx);

        for _ in 0..3 {
            assert!(tap.forward(midi(&[0xf8, 0, 0])));
        }

        assert!(!tap.forward(midi(&[0x90, 60, 100])));
        assert_eq!(tap.take_dropped(), 1);
        assert_eq!(tap.take_dropped(), 0, "the same drop was counted twice");

        rx.drain(&mut |_| {});
        tap.flush();

        let mut got = Vec::new();
        rx.drain(&mut |data| got.push(data.to_vec()));
        assert!(got.is_empty(), "a strike that never went was released");
    }

    /// **An encoding the wire cannot name never goes over it.** A stream is
    /// read back as MIDI 1.0 whatever went into it, so a UMP packet crossing as
    /// bare bytes would arrive at the far desk as a status byte and two data
    /// bytes nobody played. Refusing it costs one message; sending it puts a
    /// note on somebody else's desk.
    #[test]
    fn an_encoding_the_wire_cannot_name_is_refused_and_counted() {
        const UMP: u32 = 4;

        let (tx, rx) = Messages::with_bytes(1024);
        let at = stream();
        let mut tap = Tap::new(at, tx);
        let mut feed = Feed::new(at, rx);

        assert!(tap.forward(midi(&[0x90, 60, 100])));

        assert!(!tap.forward(Event {
            offset: 0,
            kind: UMP,
            data: &[0x20, 0x90, 0x3c, 0x64],
        }));

        assert_eq!(tap.take_dropped(), 1);

        assert!(
            tap.forward(midi(&[0x80, 60, 0])),
            "the refusal left the tap owing something"
        );

        let mut got = Vec::new();

        feed.drain(&mut |event| {
            assert_eq!(event.kind, MIDI_1_0);
            got.push(event.data.to_vec());
        });

        assert_eq!(got, [vec![0x90, 60, 100], vec![0x80, 60, 0]]);

        tap.flush();
        assert!(feed.is_empty(), "the refused packet was owed after all");
        assert_eq!(tap.take_dropped(), 0);
    }

    /// **What one tap owes goes with it.** A rule that moves to another
    /// endpoint makes a new tap, and a replacement that opened owing the old
    /// one's releases would cut notes it never struck.
    #[test]
    fn a_replacement_tap_owes_nothing() {
        let (tx, mut rx) = Messages::with_message(16, 3);
        let at = stream();
        let mut tap = Tap::new(at, tx);

        assert!(tap.forward(midi(&[0x90, 60, 100])));
        assert!(tap.forward(midi(&[0xf8, 0, 0])));
        assert!(tap.forward(midi(&[0xf8, 0, 0])));
        assert!(!tap.forward(midi(&[0x80, 60, 0])));

        let tx = tap.into_sender();
        rx.drain(&mut |_| {});

        let mut tap = Tap::new(at, tx);
        tap.flush();

        let mut got = Vec::new();
        rx.drain(&mut |data| got.push(data.to_vec()));
        assert!(got.is_empty(), "a new tap paid the old one's debt");
    }
}
