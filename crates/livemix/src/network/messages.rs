//! The buffer between the network and the audio thread.

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// The largest message a ring carrying *MIDI* holds, in bytes.
pub(crate) const MAX_MESSAGE: usize = 256;

/// One end of a ring, and everything both ends share.
struct Inner {
    data: Box<[UnsafeCell<u8>]>,
    mask: usize,
    max: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
    dropped: AtomicU32,
}

unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

/// How a message is framed in the ring: two bytes of length, then the bytes.
const HEADER: usize = 2;

/// A single-producer / single-consumer ring of whole messages.
pub(crate) struct Messages;

impl Messages {
    /// A ring holding at least `bytes` of messages.
    pub(crate) fn with_bytes(bytes: usize) -> (Sender, Receiver) {
        Self::with_message(bytes, MAX_MESSAGE)
    }

    /// A ring whose messages are up to `max` bytes each.
    pub(crate) fn with_message(bytes: usize, max: usize) -> (Sender, Receiver) {
        let max = max.clamp(1, u16::MAX as usize);

        let capacity = bytes.max(max + HEADER).next_power_of_two();

        let inner = Arc::new(Inner {
            data: (0..capacity).map(|_| UnsafeCell::new(0)).collect(),
            mask: capacity - 1,
            max,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            dropped: AtomicU32::new(0),
        });

        (
            Sender {
                inner: inner.clone(),
            },
            Receiver {
                scratch: vec![0; max].into(),
                inner,
            },
        )
    }
}

/// Copy out of a ring at an absolute position, wrapping.
fn take(inner: &Inner, at: usize, out: &mut [u8]) {
    for (offset, byte) in out.iter_mut().enumerate() {
        let index = (at + offset) & inner.mask;

        unsafe {
            *byte = *inner.data[index].get();
        }
    }
}

/// Walk a run of length-prefixed messages, as one crosses a link.
pub(crate) fn messages(run: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;

    core::iter::from_fn(move || {
        let header = run.get(at..at + HEADER)?;
        let len = u16::from_le_bytes([header[0], header[1]]) as usize;

        let message = run.get(at + HEADER..at + HEADER + len)?;
        at += HEADER + len;
        Some(message)
    })
}

/// The writing end.
pub(crate) struct Sender {
    inner: Arc<Inner>,
}

impl Sender {
    /// Write one message, or nothing at all.
    pub(crate) fn send(&mut self, message: &[u8]) -> bool {
        if message.is_empty() || message.len() > self.inner.max {
            self.inner.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }

        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);

        let wanted = HEADER + message.len();
        let free = self.inner.data.len() - (head - tail);

        if free < wanted {
            self.inner.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }

        let len = message.len() as u16;
        self.put(head, &len.to_le_bytes());
        self.put(head + HEADER, message);

        self.inner.head.store(head + wanted, Ordering::Release);

        true
    }

    /// Copy into the ring at an absolute position, wrapping.
    fn put(&self, at: usize, bytes: &[u8]) {
        for (offset, &byte) in bytes.iter().enumerate() {
            let index = (at + offset) & self.inner.mask;

            unsafe {
                *self.inner.data[index].get() = byte;
            }
        }
    }

    /// Take a whole run of messages, as one arrived off a link; see [`messages`].
    pub(crate) fn send_run(&mut self, run: &[u8]) -> u32 {
        let mut dropped = 0;
        let mut read = 0;

        for message in messages(run) {
            read += HEADER + message.len();

            if !self.send(message) {
                dropped += 1;
            }
        }

        if read < run.len() {
            dropped += 1;
        }

        dropped
    }

    /// Messages this ring could not hold, and has not reported yet.
    pub(crate) fn take_dropped(&self) -> u32 {
        self.inner.dropped.swap(0, Ordering::Relaxed)
    }

    /// Whether anything still holds the reading end. A ring has exactly two
    /// ends and neither is cloneable, so what a writer needs to know before
    /// writing into a ring nobody drains is whether the other one is still
    /// there.
    pub(crate) fn has_reader(&self) -> bool {
        Arc::strong_count(&self.inner) > 1
    }
}

/// The reading end.
pub(crate) struct Receiver {
    inner: Arc<Inner>,
    scratch: Box<[u8]>,
}

impl Receiver {
    /// Whether the producer still owns this source, independent of queued bytes.
    pub(crate) fn has_writer(&self) -> bool {
        Arc::strong_count(&self.inner) > 1
    }

    /// Hand every message waiting to `sink`, oldest first.
    pub(crate) fn drain(&mut self, sink: &mut dyn FnMut(&[u8])) {
        loop {
            let tail = self.inner.tail.load(Ordering::Relaxed);
            let head = self.inner.head.load(Ordering::Acquire);

            if head - tail < HEADER {
                return;
            }

            let mut header = [0u8; HEADER];
            self.take(tail, &mut header);
            let len = u16::from_le_bytes(header) as usize;

            if len == 0 || len > self.inner.max || head - tail < HEADER + len {
                self.inner.tail.store(head, Ordering::Release);
                return;
            }

            take(&self.inner, tail + HEADER, &mut self.scratch[..len]);

            self.inner
                .tail
                .store(tail + HEADER + len, Ordering::Release);

            sink(&self.scratch[..len]);
        }
    }

    /// How many whole messages are waiting, where every message is `each` bytes.
    pub(crate) fn waiting(&self, each: usize) -> usize {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);

        (head - tail) / (HEADER + each).max(1)
    }

    /// Hand over at most one message, and answer whether there was one.
    pub(crate) fn drain_one(&mut self, sink: &mut dyn FnMut(&[u8])) -> bool {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);

        if head - tail < HEADER {
            return false;
        }

        let mut header = [0u8; HEADER];
        self.take(tail, &mut header);
        let len = u16::from_le_bytes(header) as usize;

        if len == 0 || len > self.inner.max || head - tail < HEADER + len {
            self.inner.tail.store(head, Ordering::Release);
            return false;
        }

        take(&self.inner, tail + HEADER, &mut self.scratch[..len]);

        self.inner
            .tail
            .store(tail + HEADER + len, Ordering::Release);

        sink(&self.scratch[..len]);
        true
    }

    /// Copy out of the ring at an absolute position, wrapping.
    fn take(&self, at: usize, out: &mut [u8]) {
        take(&self.inner, at, out);
    }

    /// Append everything waiting to `out`, framed as it is framed here.
    pub(crate) fn take_run(&mut self, out: &mut Vec<u8>) -> usize {
        let mut taken = 0;

        self.drain(&mut |message| {
            let len = message.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(message);
            taken += 1;
        });

        taken
    }

    /// Whether anything is waiting.
    pub(crate) fn is_empty(&self) -> bool {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        head == tail
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_MESSAGE, Messages};

    fn drained(rx: &mut super::Receiver) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        rx.drain(&mut |message| out.push(message.to_vec()));
        out
    }

    /// **A writer can tell whether anything is still reading.** A sender whose
    /// receiver has been dropped goes on accepting messages perfectly happily,
    /// so nothing about writing says the ring has stopped being drained; the
    /// count of the two ends is the only thing that does.
    #[test]
    fn a_sender_says_when_its_reader_has_gone() {
        let (mut tx, rx) = Messages::with_bytes(1024);

        assert!(tx.has_reader());
        assert!(tx.send(&[0x90, 60, 100]));

        drop(rx);

        assert!(!tx.has_reader());
        assert!(
            tx.send(&[0x90, 62, 100]),
            "a ring nobody reads still takes what is written into it"
        );
    }

    /// Messages come out whole, in order, once.
    #[test]
    fn what_goes_in_comes_out_in_order() {
        let (mut tx, mut rx) = Messages::with_bytes(1024);

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0xb0, 7, 64]));

        assert_eq!(
            drained(&mut rx),
            [vec![0x90, 60, 100], vec![0xb0, 7, 64]],
            "the ring reordered or lost something"
        );

        assert!(drained(&mut rx).is_empty(), "it handed one over twice");
    }

    /// **The wrap is not a special case.** A ring written past its own end and
    /// read back is the whole reason the counters are counters, and a message
    /// straddling the wrap is what a naive index would tear in half.
    #[test]
    fn a_message_that_straddles_the_wrap_survives_it() {
        let (mut tx, mut rx) = Messages::with_bytes(0);

        for n in 0..500u32 {
            let value = (n % 128) as u8;
            assert!(tx.send(&[0xb0, 7, value]), "the ring filled at {n}");
            assert_eq!(drained(&mut rx), [vec![0xb0, 7, value]]);
        }
    }

    /// **A full ring drops the newest and counts it**, rather than stalling the
    /// thread that is writing or reordering what is already waiting.
    #[test]
    fn a_full_ring_drops_the_newest() {
        let (mut tx, mut rx) = Messages::with_bytes(0);

        let mut sent = 0;

        while tx.send(&[0xb0, 7, 1]) {
            sent += 1;

            assert!(sent < 10_000, "the ring never filled");
        }

        assert_eq!(tx.take_dropped(), 1);
        assert_eq!(tx.take_dropped(), 0, "it counted the same drop twice");

        assert_eq!(drained(&mut rx).len(), sent);
    }

    /// A message bigger than the ring carries is refused rather than cut down.
    /// Half a message is not a shorter one.
    #[test]
    fn an_oversized_message_is_refused() {
        let (mut tx, mut rx) = Messages::with_bytes(1024);

        assert!(!tx.send(&[0u8; MAX_MESSAGE + 1]));
        assert!(!tx.send(&[]));
        assert_eq!(tx.take_dropped(), 2);

        assert!(drained(&mut rx).is_empty());

        assert!(tx.send(&[0x90, 60, 100]));
        assert_eq!(drained(&mut rx), [vec![0x90, 60, 100]]);
    }

    /// The largest message it does carry goes through whole.
    #[test]
    fn the_largest_message_fits() {
        let (mut tx, mut rx) = Messages::with_bytes(0);

        let message = (0..MAX_MESSAGE).map(|n| n as u8).collect::<Vec<_>>();
        assert!(tx.send(&message));
        assert_eq!(drained(&mut rx), [message]);
    }

    /// **A run crosses a link and arrives as the same messages.** The wire form
    /// and the ring's own framing are one shape on purpose, so neither end
    /// re-encodes what it is only carrying — and this is what says the two
    /// really are the same shape rather than two that happen to agree today.
    #[test]
    fn a_run_survives_the_round_trip() {
        let (mut tx, mut rx) = Messages::with_bytes(1024);
        let (mut far_tx, mut far_rx) = Messages::with_bytes(1024);

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0xb0, 7, 64]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut run = Vec::new();
        assert_eq!(rx.take_run(&mut run), 3);

        assert_eq!(far_tx.send_run(&run), 0);

        assert_eq!(
            drained(&mut far_rx),
            [vec![0x90, 60, 100], vec![0xb0, 7, 64], vec![0x80, 60, 0]],
            "the far end did not get what was sent"
        );
    }

    /// A wakeup with nothing to send says so, rather than sending an empty run:
    /// a quiet link should cost nothing at all.
    #[test]
    fn an_empty_ring_is_an_empty_run() {
        let (_tx, mut rx) = Messages::with_bytes(1024);

        let mut run = Vec::new();
        assert_eq!(rx.take_run(&mut run), 0);
        assert!(run.is_empty());
    }

    /// **A run cut short is not read past.** The framing is what says where the
    /// next message starts, so a truncated one is counted and the rest of the
    /// buffer is left alone — reading on would be taking the following messages
    /// out of somebody else's bytes.
    #[test]
    fn a_truncated_run_is_not_guessed_at() {
        let (mut tx, mut rx) = Messages::with_bytes(1024);

        assert!(tx.send(&[0x90, 60, 100]));
        assert!(tx.send(&[0xb0, 7, 64]));

        let mut run = Vec::new();
        rx.take_run(&mut run);
        run.truncate(run.len() - 1);

        let (mut far_tx, mut far_rx) = Messages::with_bytes(1024);
        assert_eq!(far_tx.send_run(&run), 1);

        assert_eq!(
            drained(&mut far_rx),
            [vec![0x90, 60, 100]],
            "the whole message before the cut should still arrive"
        );
    }

    /// Two threads, which is what it is for: everything sent arrives, in order,
    /// and nothing is torn.
    #[test]
    fn it_carries_across_a_thread() {
        const COUNT: usize = 10_000;

        let (mut tx, mut rx) = Messages::with_bytes(1024);

        let writer = std::thread::spawn(move || {
            let mut sent = 0usize;

            while sent < COUNT {
                if tx.send(&[0xb0, 7, (sent % 128) as u8]) {
                    sent += 1;
                } else {
                    std::thread::yield_now();
                }
            }
        });

        let mut got = Vec::new();

        while got.len() < COUNT {
            rx.drain(&mut |message| got.push(message.to_vec()));
            std::thread::yield_now();
        }

        writer.join().unwrap();

        for (n, message) in got.iter().enumerate() {
            assert_eq!(
                message,
                &vec![0xb0, 7, (n % 128) as u8],
                "message {n} arrived wrong"
            );
        }
    }

    /// **A run of rubbish is framed or refused, never acted on.**
    #[test]
    fn a_run_of_rubbish_is_framed_or_refused() {
        let mut seeded = crate::network::seeded::Seeded::new(3);

        for len in 0..256 {
            let run = seeded.bytes(len);

            let (mut tx, mut rx) = Messages::with_bytes(4096);
            tx.send_run(&run);

            rx.drain(&mut |message| {
                assert!(!message.is_empty());
                assert!(message.len() <= MAX_MESSAGE);
                assert!(message.len() <= run.len());
            });
        }
    }

    /// **A header that lies about its length stops the walk.** The one shape
    /// that could read past the end, written by hand because a random run
    /// reaches it only by accident.
    #[test]
    fn a_header_that_lies_stops_the_walk() {
        let run = [0xff, 0xff, 0x90, 60, 100];

        let (mut tx, mut rx) = Messages::with_bytes(4096);
        assert_eq!(tx.send_run(&run), 1, "a run cut short was not counted");

        let mut got = Vec::new();
        rx.drain(&mut |message| got.push(message.to_vec()));
        assert!(got.is_empty(), "a message nobody sent was handed over");

        let run = [3, 0, 0x90, 60, 100];
        let (mut tx, mut rx) = Messages::with_bytes(4096);
        assert_eq!(tx.send_run(&run), 0);

        let mut got = Vec::new();
        rx.drain(&mut |message| got.push(message.to_vec()));
        assert_eq!(got, [vec![0x90, 60, 100]]);
    }

    /// **Messages of every size, round and round the ring.**
    #[test]
    fn what_goes_in_comes_out_around_the_wrap() {
        let mut seeded = crate::network::seeded::Seeded::new(4);

        let (mut tx, mut rx) = Messages::with_bytes(512);

        let mut sent = std::collections::VecDeque::new();
        let mut wrapped = 0usize;

        for _ in 0..2000 {
            if seeded.below(3) > 0 {
                let len = 1 + seeded.below(MAX_MESSAGE);
                let message = seeded.bytes(len);

                if tx.send(&message) {
                    sent.push_back(message);
                    wrapped += len;
                }
            } else {
                rx.drain(&mut |message| {
                    let expected = sent.pop_front().expect("a message nobody sent");
                    assert_eq!(message, &expected[..], "the ring reordered or corrupted");
                });
            }
        }

        rx.drain(&mut |message| {
            let expected = sent.pop_front().expect("a message nobody sent");
            assert_eq!(message, &expected[..]);
        });

        assert!(sent.is_empty(), "the ring lost a message it had taken");
        assert!(wrapped > 512 * 4, "the ring never actually wrapped");
    }
}
