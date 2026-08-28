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

// Each end touches only its own counter and the range of `data` that counter
// gives it, and the `Acquire`/`Release` pair on the counters is what makes the
// samples one end wrote visible to the other before it can reach them. Nothing
// else may hold either end: that is what `split` enforces by moving.
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

/// A single-producer / single-consumer ring of interleaved samples.
pub(crate) struct Ring;

impl Ring {
    /// A ring holding roughly `seconds` of `channels`-wide audio at `rate`.
    pub(crate) fn with_seconds(rate: u32, channels: usize, seconds: usize) -> (Producer, Consumer) {
        let channels = channels.clamp(1, MAX_CHANNELS);
        let wanted = (rate as usize).max(1) * channels * seconds.max(1);

        // At least one block's worth however small the rate claims to be: a ring
        // that cannot hold a single cycle would overrun on every one of them.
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

        // Interleaved as it goes in, which is the layout the WAV wants, so the writer
        // copies straight through. The cursor is wrapped with a compare rather than
        // masked per sample and the store is unchecked: this is the innermost loop
        // of the feature, and `at < capacity` is maintained two lines below.
        for frame in 0..frames {
            for block in blocks.iter().take(channels) {
                let sample = block.get(frame).copied().unwrap_or(0.0);

                // SAFETY: `at` is below `capacity` — it starts masked and is
                // wrapped after every step — and `free >= wanted` was
                // established above against a tail read with `Acquire`, so this
                // range is past everything the consumer has yet to read. This is
                // the only producer.
                unsafe {
                    *data.get_unchecked(at).get() = sample;
                }

                at += 1;

                if at == capacity {
                    at = 0;
                }
            }
        }

        // Released last, so the samples above are visible to the consumer before
        // the counter that lets it reach them.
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

        // See `Producer::write` for why the cursor is wrapped rather than masked
        // and the load is unchecked.
        for d in out.iter_mut() {
            // SAFETY: `at` is below `capacity`, and the fill was checked above
            // against a head read with `Acquire`, so every sample in this range
            // has been written and released. This is the only consumer.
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
            // SAFETY: as `read`, bounded by the fill established above, and by
            // `at` being wrapped after every step.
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

        // Fill it exactly.
        assert!(tx.write(&[&block], crate::MAX_BLOCK_FRAMES));

        // One more sample has nowhere to go. Answered rather than counted here:
        // who counts is the caller's business, and it is the cycle's health
        // window; see `mixer::Captures::feed`.
        assert!(!tx.write(&[&[9.0][..]], 1));

        // And what was already in is untouched by the attempt.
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

        // The two are still there to be read by a smaller request.
        let mut out = [0.0; 2];
        assert!(rx.read(&mut out));
        assert_eq!(out, [1.0, 2.0]);
    }

    /// The counters are what make the ring reusable: writing and reading past
    /// the end of the storage has to wrap without losing a sample.
    #[test]
    fn it_wraps() {
        let (mut tx, mut rx) = ring(1024);

        // An empty ring is all free, which is the only place the capacity is
        // observable from outside.
        let capacity = tx.free();

        let mut expected = 0.0f32;
        let mut next = 0.0f32;

        // Three times round, a block at a time, checking every sample.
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

        // Three cycles arrive with nowhere to go. Each is refused, and none of
        // them disturbs what is already waiting.
        for _ in 0..3 {
            assert!(!tx.write(&[&[9.0][..]], 1));
        }

        let mut out = vec![0.0; crate::MAX_BLOCK_FRAMES];
        assert!(rx.read(&mut out));
        assert!(out.iter().all(|&s| s == 1.0), "nothing was overwritten");

        // And the next block goes in exactly where the last one left off.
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
}
