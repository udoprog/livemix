//! The buffer between the audio thread and the disk.

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api::MAX_CHANNELS;

/// How much audio a ring holds, in seconds.
pub(crate) const RING_SECONDS: usize = 2;

/// One end of a ring, and everything both ends share.
struct Inner {
    data: Box<[UnsafeCell<f32>]>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

/// A single-producer / single-consumer ring of interleaved samples.
pub(crate) struct Ring;

impl Ring {
    /// A ring holding roughly `seconds` of `channels`-wide audio at `rate`.
    pub(crate) fn with_seconds(rate: u32, channels: usize, seconds: usize) -> (Producer, Consumer) {
        let channels = channels.clamp(1, MAX_CHANNELS);
        let wanted = (rate as usize).max(1) * channels * seconds.max(1);

        let floor = crate::MAX_BLOCK_FRAMES * channels;
        let capacity = wanted.max(floor).next_power_of_two();

        let inner = Arc::new(Inner {
            data: (0..capacity).map(|_| UnsafeCell::new(0.0)).collect(),
            mask: capacity - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        });

        (
            Producer {
                inner: inner.clone(),
            },
            Consumer { inner },
        )
    }
}

/// The writing end.
pub struct Producer {
    inner: Arc<Inner>,
}

impl Producer {
    /// Copy worker-prepared interleaved samples without changing their layout.
    pub(crate) fn write_interleaved(&mut self, samples: &[f32]) -> bool {
        if self.free() < samples.len() {
            return false;
        }
        let head = self.inner.head.load(Ordering::Relaxed);
        for (i, &sample) in samples.iter().enumerate() {
            // The producer owns every slot between head and the acquired tail.
            unsafe {
                *self.inner.data[(head.wrapping_add(i)) & self.inner.mask].get() = sample;
            }
        }
        self.inner
            .head
            .store(head.wrapping_add(samples.len()), Ordering::Release);
        true
    }

    /// Write one block, interleaved, or nothing at all.
    #[inline]
    pub(crate) fn free(&self) -> usize {
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        self.inner.data.len() - head.wrapping_sub(tail)
    }

    /// Answers whether it fitted. **`false` is a block dropped**: the disk side
    /// has not run in the couple of seconds this holds, and waiting for room is
    /// not something the audio thread may do. The caller counts it as an xrun;
    /// see `mixer::Captures::feed`.
    pub(crate) fn write(&mut self, blocks: &[&[f32]], frames: usize) -> bool {
        let channels = blocks.len().clamp(1, MAX_CHANNELS);
        let wanted = frames * channels;

        if wanted == 0 {
            return true;
        }

        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        let free = self.inner.data.len() - head.wrapping_sub(tail);

        if free < wanted {
            return false;
        }

        let data = &self.inner.data;
        let capacity = data.len();
        let mut at = head & self.inner.mask;

        for frame in 0..frames {
            for block in blocks.iter().take(channels) {
                let sample = block.get(frame).copied().unwrap_or(0.0);

                unsafe {
                    *data.get_unchecked(at).get() = sample;
                }

                at += 1;

                if at == capacity {
                    at = 0;
                }
            }
        }

        self.inner
            .head
            .store(head.wrapping_add(wanted), Ordering::Release);

        true
    }
}

/// The reading end.
pub struct Consumer {
    inner: Arc<Inner>,
}

impl Consumer {
    /// Read one block of `frames` × `channels` interleaved samples into `out`,
    /// or nothing at all.
    pub(crate) fn read(&mut self, out: &mut [f32]) -> bool {
        let wanted = out.len();

        if wanted == 0 {
            return true;
        }

        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);

        if head.wrapping_sub(tail) < wanted {
            return false;
        }

        let data = &self.inner.data;
        let capacity = data.len();
        let mut at = tail & self.inner.mask;

        for d in out.iter_mut() {
            *d = unsafe { *data.get_unchecked(at).get() };

            at += 1;

            if at == capacity {
                at = 0;
            }
        }

        self.inner
            .tail
            .store(tail.wrapping_add(wanted), Ordering::Release);

        true
    }

    /// Take everything available, up to `out.len()`, and say how much that was.
    pub(crate) fn drain(&mut self, out: &mut [f32]) -> usize {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        let available = head.wrapping_sub(tail).min(out.len());

        let data = &self.inner.data;
        let capacity = data.len();
        let mut at = tail & self.inner.mask;

        for d in out.iter_mut().take(available) {
            *d = unsafe { *data.get_unchecked(at).get() };

            at += 1;

            if at == capacity {
                at = 0;
            }
        }

        if available > 0 {
            self.inner
                .tail
                .store(tail.wrapping_add(available), Ordering::Release);
        }

        available
    }

    /// Throw away everything waiting.
    #[inline]
    pub(crate) fn clear(&mut self) {
        let head = self.inner.head.load(Ordering::Acquire);
        self.inner.tail.store(head, Ordering::Release);
    }

    /// How many samples are waiting.
    #[inline]
    pub(crate) fn available(&self) -> usize {
        self.inner
            .head
            .load(Ordering::Acquire)
            .wrapping_sub(self.inner.tail.load(Ordering::Relaxed))
    }
}

/// How many bytes of messages an event ring holds. A person cannot play two
/// seconds of MIDI that comes anywhere near this; what it is really sized for is
/// how far behind the disk side may be, and a controller dumping sysex while it
/// is.
pub(crate) const EVENT_RING_BYTES: usize = 1 << 18;

/// Everything both ends of an event ring share.
struct EventInner {
    data: Box<[UnsafeCell<u8>]>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

unsafe impl Send for EventInner {}
unsafe impl Sync for EventInner {}

/// **A single-producer / single-consumer ring of MIDI messages**, which is what
/// a lane on a MIDI point captures into and plays out of.
///
/// The records are laid out exactly as they are in a take on the disk
/// (`super::midi::write_record`), so the disk side reads what came off the ring
/// with the same walk it reads a file with. A record goes in whole or not at
/// all, and the head only moves once it is all there, so a reader never sees
/// half a message.
pub(crate) struct EventRing;

impl EventRing {
    /// A ring holding `bytes` of messages, rounded up to a power of two.
    pub(crate) fn with_bytes(bytes: usize) -> (EventProducer, EventConsumer) {
        let capacity = bytes
            .max(super::super::mixer::EVENT_BYTES)
            .next_power_of_two();

        let inner = Arc::new(EventInner {
            data: (0..capacity).map(|_| UnsafeCell::new(0)).collect(),
            mask: capacity - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        });

        (
            EventProducer {
                inner: inner.clone(),
            },
            EventConsumer { inner },
        )
    }
}

/// The fixed part of one record: the frame, the kind, and the length.
const RECORD: usize = 8 + 4 + 4;

/// The writing end of an event ring.
pub struct EventProducer {
    inner: Arc<EventInner>,
}

impl EventProducer {
    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        self.inner.data.len()
    }

    /// How many bytes of messages the ring will take right now, records and
    /// all.
    #[inline]
    pub(crate) fn free(&self) -> usize {
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        self.inner.data.len() - head.wrapping_sub(tail)
    }

    /// **What one message of `len` bytes costs the ring.** A caller with a run
    /// of messages that has to arrive whole or not at all counts their cost
    /// against [`EventProducer::free`] before writing any of them, because a
    /// write that fails half way through a run cannot be taken back.
    #[inline]
    pub(crate) fn cost(len: usize) -> usize {
        RECORD.saturating_add(len)
    }

    /// Write one message, stamped at `frame`, or nothing at all. **`false` is a
    /// message dropped**, which the caller counts the way a dropped block is
    /// counted.
    pub(crate) fn write(&mut self, frame: u64, kind: u32, data: &[u8]) -> bool {
        let Ok(len) = u32::try_from(data.len()) else {
            return false;
        };

        let wanted = RECORD.saturating_add(data.len());

        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);

        if self.inner.data.len() - head.wrapping_sub(tail) < wanted {
            return false;
        }

        let mut record = [0u8; RECORD];

        if let Some(out) = record.get_mut(..8) {
            out.copy_from_slice(&frame.to_le_bytes());
        }

        if let Some(out) = record.get_mut(8..12) {
            out.copy_from_slice(&kind.to_le_bytes());
        }

        if let Some(out) = record.get_mut(12..16) {
            out.copy_from_slice(&len.to_le_bytes());
        }

        let mut at = head & self.inner.mask;

        for &byte in record.iter().chain(data) {
            unsafe {
                *self.inner.data.get_unchecked(at).get() = byte;
            }

            at += 1;

            if at == self.inner.data.len() {
                at = 0;
            }
        }

        self.inner
            .head
            .store(head.wrapping_add(wanted), Ordering::Release);

        true
    }
}

/// The reading end of an event ring.
pub struct EventConsumer {
    inner: Arc<EventInner>,
}

impl EventConsumer {
    /// **Take every message waiting**, appending the records to `out` and
    /// answering how many bytes that was. What comes out is always a whole
    /// number of whole records.
    pub(crate) fn drain(&mut self, out: &mut Vec<u8>) -> usize {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        let available = head.wrapping_sub(tail);

        if available == 0 {
            return 0;
        }

        let mut at = tail & self.inner.mask;

        for _ in 0..available {
            out.push(unsafe { *self.inner.data.get_unchecked(at).get() });

            at += 1;

            if at == self.inner.data.len() {
                at = 0;
            }
        }

        self.inner
            .tail
            .store(tail.wrapping_add(available), Ordering::Release);

        available
    }

    /// **Take what fits in `limit` bytes**, whole records only, appending them to
    /// `out`. This is the audio thread's end of a playback ring, so it may not
    /// grow the buffer it is filling: a message that does not fit in what is
    /// left stays in the ring and leads the next pass.
    pub(crate) fn drain_bounded(&mut self, out: &mut Vec<u8>, limit: usize) -> usize {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        let available = head.wrapping_sub(tail).min(limit);

        if available == 0 {
            return 0;
        }

        let from = out.len();
        let mut at = tail & self.inner.mask;

        for _ in 0..available {
            out.push(unsafe { *self.inner.data.get_unchecked(at).get() });

            at += 1;

            if at == self.inner.data.len() {
                at = 0;
            }
        }

        let whole = super::midi::whole_records(out.get(from..).unwrap_or_default());

        out.truncate(from.saturating_add(whole));

        self.inner
            .tail
            .store(tail.wrapping_add(whole), Ordering::Release);

        whole
    }

    /// Throw away everything waiting.
    #[inline]
    pub(crate) fn clear(&mut self) {
        let head = self.inner.head.load(Ordering::Acquire);
        self.inner.tail.store(head, Ordering::Release);
    }

    /// How many bytes of messages are waiting.
    #[allow(
        dead_code,
        reason = "both readers drain unconditionally; only a test asks how much is there"
    )]
    #[inline]
    pub(crate) fn available(&self) -> usize {
        self.inner
            .head
            .load(Ordering::Acquire)
            .wrapping_sub(self.inner.tail.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::Ring;

    /// Small enough to fill, which is what the interesting cases need.
    fn ring(samples: usize) -> (super::Producer, super::Consumer) {
        Ring::with_seconds(samples as u32, 1, 1)
    }

    #[test]
    fn a_block_survives_the_round_trip_interleaved() {
        let (mut tx, mut rx) = Ring::with_seconds(48_000, 2, 1);

        let left = [1.0, 2.0, 3.0];
        let right = [-1.0, -2.0, -3.0];
        assert!(tx.write(&[&left, &right], 3));

        let mut out = [0.0; 6];
        assert!(rx.read(&mut out));
        assert_eq!(out, [1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
    }

    /// A block goes in whole or not at all: half a block would put every frame
    /// after it on the wrong channel.
    #[test]
    fn a_block_that_does_not_fit_is_refused_whole() {
        let (mut tx, mut rx) = ring(crate::MAX_BLOCK_FRAMES);
        let block = vec![1.0; crate::MAX_BLOCK_FRAMES];

        assert!(tx.write(&[&block], crate::MAX_BLOCK_FRAMES));

        assert!(!tx.write(&[&[9.0][..]], 1));

        let mut out = vec![0.0; crate::MAX_BLOCK_FRAMES];
        assert!(rx.read(&mut out));
        assert!(out.iter().all(|&s| s == 1.0));
    }

    #[test]
    fn a_read_that_cannot_be_filled_leaves_the_buffer_alone() {
        let (mut tx, mut rx) = ring(1024);
        assert!(tx.write(&[&[1.0, 2.0][..]], 2));

        let mut out = [7.0; 4];
        assert!(!rx.read(&mut out), "only two samples are there");
        assert_eq!(out, [7.0; 4], "an underrun writes nothing");

        let mut out = [0.0; 2];
        assert!(rx.read(&mut out));
        assert_eq!(out, [1.0, 2.0]);
    }

    /// The counters are what make the ring reusable: writing and reading past
    /// the end of the storage has to wrap without losing a sample.
    #[test]
    fn it_wraps() {
        let (mut tx, mut rx) = ring(1024);

        let capacity = tx.free();

        let mut expected = 0.0f32;
        let mut next = 0.0f32;

        for _ in 0..(capacity / 64) * 3 {
            let block: Vec<f32> = (0..64)
                .map(|_| {
                    next += 1.0;
                    next
                })
                .collect();

            assert!(tx.write(&[&block], 64));

            let mut out = [0.0; 64];
            assert!(rx.read(&mut out));

            for &s in &out {
                expected += 1.0;
                assert_eq!(s, expected);
            }
        }

        assert_eq!(rx.available(), 0, "everything written was read");
    }

    /// A ring that has filled up goes on being usable. What a dropped block
    /// costs is that block, not the recording: the moment the disk side reads
    /// again there is room, and what is written next is contiguous with what was
    /// already there.
    #[test]
    fn a_full_ring_recovers_without_losing_what_is_in_it() {
        let (mut tx, mut rx) = ring(crate::MAX_BLOCK_FRAMES);
        let block = vec![1.0; crate::MAX_BLOCK_FRAMES];

        assert!(tx.write(&[&block], crate::MAX_BLOCK_FRAMES));

        for _ in 0..3 {
            assert!(!tx.write(&[&[9.0][..]], 1));
        }

        let mut out = vec![0.0; crate::MAX_BLOCK_FRAMES];
        assert!(rx.read(&mut out));
        assert!(out.iter().all(|&s| s == 1.0), "nothing was overwritten");

        assert!(tx.write(&[&[2.0, 3.0][..]], 2));

        let mut out = [0.0; 2];
        assert!(rx.read(&mut out));
        assert_eq!(out, [2.0, 3.0]);
    }

    /// What the writer task does: take whatever has accumulated rather than a
    /// particular block, since a WAV does not care where the cycles were.
    #[test]
    fn draining_takes_what_is_there() {
        let (mut tx, mut rx) = ring(1024);

        assert_eq!(rx.drain(&mut [0.0; 8]), 0, "nothing yet");

        assert!(tx.write(&[&[1.0, 2.0, 3.0][..]], 3));

        let mut out = [0.0; 8];
        assert_eq!(rx.drain(&mut out), 3);
        assert_eq!(&out[..3], &[1.0, 2.0, 3.0]);
        assert_eq!(rx.available(), 0);
    }

    /// A channel that fell out of the cycle contributes silence rather than
    /// shortening the block, so a half-dead stereo port still records as stereo
    /// and stays in phase.
    #[test]
    fn a_short_channel_contributes_silence() {
        let (mut tx, mut rx) = Ring::with_seconds(48_000, 2, 1);

        let left = [1.0, 2.0, 3.0];
        assert!(tx.write(&[&left, &[]], 3));

        let mut out = [0.0; 6];
        assert!(rx.read(&mut out));
        assert_eq!(out, [1.0, 0.0, 2.0, 0.0, 3.0, 0.0]);
    }

    /// What the audio thread wrote is what the disk side walks, through the
    /// same reader a file is read with.
    #[test]
    fn messages_survive_the_round_trip_as_records() {
        const MIDI: u32 = 2;

        let (mut tx, mut rx) = super::EventRing::with_bytes(1 << 16);

        assert!(tx.write(0, MIDI, &[0x90, 60, 100]));
        assert!(tx.write(240, MIDI, &[0xb0, 7, 90]));
        assert!(tx.write(480, MIDI, &[0x80, 60, 0]));

        let mut out = Vec::new();
        assert_eq!(rx.drain(&mut out), (16 + 3) * 3);
        assert_eq!(rx.available(), 0);

        let read = crate::tracks::midi::records(&out)
            .map(|m| (m.frame, m.kind, m.data.to_vec()))
            .collect::<Vec<_>>();

        assert_eq!(
            read,
            [
                (0, MIDI, vec![0x90, 60, 100]),
                (240, MIDI, vec![0xb0, 7, 90]),
                (480, MIDI, vec![0x80, 60, 0]),
            ]
        );
    }

    /// The counters wrap, and a message straddling the end of the storage comes
    /// back whole.
    #[test]
    fn a_message_that_straddles_the_end_comes_back_whole() {
        const MIDI: u32 = 2;

        let (mut tx, mut rx) = super::EventRing::with_bytes(1);

        let mut expected = 0u64;
        let mut sent = 0u64;

        for _ in 0..512 {
            assert!(tx.write(sent, MIDI, &[0x90, (sent % 128) as u8, 100]));
            sent += 1;

            let mut out = Vec::new();
            rx.drain(&mut out);

            for message in crate::tracks::midi::records(&out) {
                assert_eq!(message.frame, expected);
                assert_eq!(message.data, [0x90, (expected % 128) as u8, 100]);
                expected += 1;
            }
        }

        assert_eq!(expected, sent, "every message came back, in order");
    }

    /// **A message that does not fit is refused whole**, which is the same
    /// answer a block gets: half a record would make every message after it
    /// nonsense.
    #[test]
    fn a_message_that_does_not_fit_is_refused_whole() {
        const MIDI: u32 = 2;

        let (mut tx, mut rx) = super::EventRing::with_bytes(1);

        let capacity = crate::mixer::EVENT_BYTES;
        let dump = vec![0xf7u8; capacity - 16];

        assert!(tx.write(0, MIDI, &dump));
        assert!(!tx.write(1, MIDI, &[0x90, 60, 100]), "there is no room");

        let mut out = Vec::new();
        rx.drain(&mut out);

        let read = crate::tracks::midi::records(&out).collect::<Vec<_>>();
        assert_eq!(read.len(), 1);
        assert_eq!(read.first().map(|m| m.data.len()), Some(capacity - 16));

        assert!(tx.write(1, MIDI, &[0x90, 60, 100]), "and now there is");
    }

    /// Clearing throws away what is waiting, which is what a seek does to a
    /// lane that has read ahead.
    #[test]
    fn clearing_throws_away_what_is_waiting() {
        const MIDI: u32 = 2;

        let (mut tx, mut rx) = super::EventRing::with_bytes(1 << 16);

        assert!(tx.write(0, MIDI, &[0x90, 60, 100]));
        assert!(rx.available() > 0);

        rx.clear();

        assert_eq!(rx.available(), 0);

        let mut out = Vec::new();
        assert_eq!(rx.drain(&mut out), 0);
        assert!(out.is_empty());
    }
}
