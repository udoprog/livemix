//! The buffer between the audio thread and the disk.
//!
//! Recording and playback are the only things livemix does that carry *sample
//! data* across the thread boundary. Everything else it shares is a value the
//! latest of which is the whole answer — a fader, a meter, a spectrum — and is
//! published through a packed atomic that a reader one cycle behind loses
//! nothing by. Audio is not like that: every block matters, in order, and a
//! block dropped is a hole in the recording.
//!
//! So this is a single-producer / single-consumer ring, and the one place in the
//! mixer where the memory ordering is load-bearing rather than a formality.
//!
//! ## What the audio thread is allowed to do
//!
//! Not allocate, not block, and not fail to make progress. That decides
//! everything about the shape here:
//!
//! - A ring that is **full** when the audio thread writes, or **empty** when it
//!   reads, is *counted* and moved past. Both are a fault worth reporting and
//!   neither is a reason to stall a cycle, so there is no waiting and no
//!   growing.
//! - A block goes in or comes out **whole or not at all**. A partial write puts
//!   an interleaved stream out of channel phase, and every frame after it would
//!   be a channel swap that no later read could recover from.
//! - Storage is provisioned once, on the control plane, at
//!   [`Ring::with_seconds`].
//!
//! ## Why it is written here
//!
//! There is no SPSC ring anywhere in this workspace and no dependency that
//! carries one. The nearest thing, `shared::spectra::SpectraExchange`, takes a
//! `parking_lot::Mutex` for the length of a pointer swap — which is fine there,
//! because it is written by a *task* and never by the audio thread. It is not
//! fine here.
//!
//! This module is also the only `unsafe` the recording feature needs, which is
//! the argument for keeping it small and testing it on its own rather than
//! spreading the aliasing reasoning through the mixer.

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api::MAX_CHANNELS;

/// How much audio a ring holds, in seconds.
///
/// This is the whole budget the disk side has to be scheduled within: a writer
/// that does not run for longer than this loses audio, and a reader that does
/// not run for longer than this plays silence. Two seconds is generous against
/// any scheduling delay a desktop produces while still costing about a megabyte
/// a stereo track, which is the trade — a ring big enough that an overrun means
/// something is actually wrong, rather than that the machine was briefly busy.
pub(crate) const RING_SECONDS: usize = 2;

/// One end of a ring, and everything both ends share.
///
/// Split into a [`Producer`] and a [`Consumer`] so that ownership says which end
/// is which: the type system is what keeps two writers from ever existing, which
/// is the assumption the whole thing rests on.
struct Inner {
    /// Interleaved samples. A power of two, so the wrap is an `and`.
    ///
    /// `UnsafeCell` because both ends hold this and each writes a disjoint part
    /// of it; see the `Send`/`Sync` impls below for the argument.
    data: Box<[UnsafeCell<f32>]>,
    mask: usize,
    /// How many samples have been written, ever. Producer writes, consumer
    /// reads.
    head: AtomicUsize,
    /// How many have been read, ever. Consumer writes, producer reads.
    ///
    /// Counters rather than indices, so `head - tail` is the fill without an
    /// empty-or-full ambiguity to resolve and without a wasted slot.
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
    ///
    /// Rounded up to a power of two, which is what makes the wrap an `and`
    /// rather than a division on the audio path. Control plane only: this is the
    /// one allocation the whole mechanism makes.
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
pub(crate) struct Producer {
    inner: Arc<Inner>,
}

impl Producer {
    /// Write one block, interleaved, or nothing at all.
    ///
    /// `blocks` is one slice per channel, each `frames` long or longer; only the
    /// first `frames` of each are taken, and a channel short of that contributes
    /// silence rather than shortening the block, so a partially active stereo
    /// port still records as stereo.
    ///
    /// How much more would fit.
    ///
    /// On the writing end as well as the reading one, because both sides ask it:
    /// the audio thread to know whether its block will go in, and the disk side
    /// to know how much to read ahead.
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

        // Interleaved as it goes in, which is the layout the WAV wants: the
        // writer then copies straight through rather than transposing a block it
        // would have to hold twice.
        //
        // The cursor is wrapped with a compare rather than masked per sample,
        // and the store is unchecked. Both are worth it here and nowhere else in
        // this feature: this is the innermost loop of the whole thing, run once
        // per sample per armed track per cycle, and `at < capacity` is
        // maintained two lines below where it is used.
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
pub(crate) struct Consumer {
    inner: Arc<Inner>,
}

impl Consumer {
    /// Read one block of `frames` × `channels` interleaved samples into `out`,
    /// or nothing at all.
    ///
    /// Answers whether a whole block was there. **`false` is an underrun**, and
    /// leaves `out` untouched: the caller decides what silence means, and counts
    /// it as an xrun; see `mixer::Playbacks::poll`.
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
    ///
    /// The writer's read: it wants whatever has accumulated rather than a
    /// specific block, because what it does with it — a `write_sample` loop into
    /// a WAV — does not care where the cycle boundaries were.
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
    ///
    /// **The consumer's to do and nobody else's**, which is why it is here
    /// rather than on the side that fills the ring: `tail` is this end's, and a
    /// producer that moved it would be two writers on one index.
    ///
    /// What it is for is a seek. Everything already read ahead is audio for
    /// where the playhead *was*, and the disk side answers a seek by refilling
    /// from the new position — so without this the new audio queues up behind
    /// the old and every take plays back late by however much had been read
    /// ahead. Refusing to read for one cycle, which is what the generation
    /// handshake does on its own, is not the same as emptying it: the stale
    /// audio is still the next thing in the ring.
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
    ///
    /// This is the whole contract between the two ends — the audio thread never
    /// waits, so the only thing a slow disk can do is lose audio — and it is
    /// what the `track_overruns` counter in the health window reports.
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
