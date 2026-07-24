//! A pre-allocated ring buffer that carries input samples across process
//! cycles.
//!
//! A PipeWire source may hand over a buffer larger than the driver's per-cycle
//! `node.duration()`. Rather than dropping the surplus tail every cycle (which
//! distorts and loses audio), an [`InputRing`] absorbs whatever a port delivers
//! and the processor drains exactly one cycle's worth per tick. Surplus is
//! retained and played out over subsequent cycles; a starved ring reports an
//! underrun so the caller can fill the shortfall with silence.
//!
//! The backing storage is allocated once and never grows, so pushing and
//! draining are allocation-free on the process path.

/// Fixed capacity of an [`InputRing`], in `f32` samples.
///
/// Sized to comfortably exceed the negotiated preferred buffer (8192 bytes =
/// 2048 `f32`) and many multiples of a typical cycle quantum, so an oversized
/// block is absorbed and drained over later cycles without ever allocating on
/// the process path.
pub(crate) const INPUT_RING_SAMPLES: usize = 16384;

/// A fixed-capacity circular buffer of `f32` samples.
///
/// The ring doubles as a small jitter buffer. With a non-zero latency
/// [`target`](Self::set_latency) it withholds output (reports silence) until it
/// has accumulated that many samples, establishing a reserve that lets a cycle
/// where the source delivered nothing still drain real buffered audio instead of
/// a gap. If the reserve is fully exhausted it re-arms, rebuilding the cushion.
/// With a zero target it is a plain pass-through ring (the reserve logic is a
/// no-op), which is how the unit tests exercise it.
#[derive(Clone)]
pub(crate) struct InputRing {
    data: Box<[f32]>,
    /// Index of the oldest buffered sample.
    read: usize,
    /// Number of samples currently buffered.
    len: usize,
    /// Desired reserve, in samples, before draining is allowed to begin.
    target: usize,
    /// Whether the reserve has been reached and draining is currently allowed.
    primed: bool,
}

impl InputRing {
    /// Create a new, empty ring with [`INPUT_RING_SAMPLES`] capacity.
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            data: vec![0.0; INPUT_RING_SAMPLES].into_boxed_slice(),
            read: 0,
            len: 0,
            target: 0,
            primed: false,
        }
    }

    #[inline]
    fn capacity(&self) -> usize {
        self.data.len()
    }

    /// Set the latency reserve (in samples) the ring builds before it begins
    /// draining. Clamped so the reserve can never exceed half the capacity,
    /// leaving room to still absorb an incoming block. A value of `0` disables
    /// the reserve entirely (plain pass-through).
    #[inline]
    pub(crate) fn set_latency(&mut self, target: usize) {
        self.target = target.min(self.capacity() / 2);
    }

    /// Append `samples`, overwriting the oldest data when the ring is full.
    ///
    /// Returns the number of samples that were dropped to make room; a non-zero
    /// return is an overrun (the source is delivering faster than it is being
    /// drained).
    pub(crate) fn push(&mut self, samples: &[f32]) -> usize {
        let cap = self.capacity();

        // A block larger than the whole ring can at most keep its most recent
        // `cap` samples; drop the leading remainder up front.
        let (samples, mut dropped) = if samples.len() > cap {
            let skip = samples.len() - cap;
            (&samples[skip..], skip)
        } else {
            (samples, 0)
        };

        // Evict the oldest samples if the incoming block does not fit in the
        // free space. After eviction the block fits exactly.
        let free = cap - self.len;

        if samples.len() > free {
            let evict = samples.len() - free;
            self.read = (self.read + evict) % cap;
            self.len -= evict;
            dropped += evict;
        }

        let mut write = (self.read + self.len) % cap;

        for &s in samples {
            self.data[write] = s;
            write = if write + 1 == cap { 0 } else { write + 1 };
        }

        self.len += samples.len();
        dropped
    }

    /// Pop up to `out.len()` samples into `out`, oldest first.
    ///
    /// Returns the number of samples actually written. A return less than
    /// `out.len()` means the ring underran; the caller must treat the remainder
    /// of `out` as silence.
    ///
    /// While a latency reserve is configured and has not yet been reached the
    /// ring stays *un-primed* and returns `0` (all silence), holding samples back
    /// to build the cushion. Priming happens once (at startup or after
    /// [`reset`](Self::reset)); once primed the ring drains whatever it has, so a
    /// momentarily empty ring simply reports an underrun for that cycle and
    /// resumes as soon as data returns — it does **not** re-arm, which would
    /// insert a whole extra cushion's worth of silence every time the reserve ran
    /// dry (audible as a second gap right after each starved cycle).
    pub(crate) fn drain(&mut self, out: &mut [f32]) -> usize {
        // Building the reserve: withhold output until it fills.
        if !self.primed {
            if self.len < self.target {
                return 0;
            }

            self.primed = true;
        }

        let cap = self.capacity();
        let n = out.len().min(self.len);

        for slot in out.iter_mut().take(n) {
            *slot = self.data[self.read];
            self.read = if self.read + 1 == cap {
                0
            } else {
                self.read + 1
            };
        }

        self.len -= n;
        n
    }

    /// Number of samples currently buffered.
    ///
    /// A steadily climbing backlog means the source is over-delivering relative
    /// to the drain rate; a value pinned at zero with underruns means it is
    /// starving. Surfaced by the audio backend's per-second diagnostics.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Reset the ring to empty, e.g. when a port is cleared. The reserve is
    /// re-armed so the cushion is rebuilt when the port is fed again.
    #[inline]
    pub(crate) fn reset(&mut self) {
        self.read = 0;
        self.len = 0;
        self.primed = false;
    }
}

impl Default for InputRing {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{INPUT_RING_SAMPLES, InputRing};

    #[test]
    fn steady_push_drain_is_lossless() {
        let mut ring = InputRing::new();
        let mut out = [0.0f32; 4];

        for cycle in 0..1000 {
            let block = [cycle as f32; 4];
            assert_eq!(ring.push(&block), 0, "no overrun in steady state");
            assert_eq!(ring.drain(&mut out), 4);
            assert_eq!(out, block);
            assert_eq!(ring.len(), 0);
        }
    }

    #[test]
    fn latency_reserve_primes_then_covers_a_skip() {
        let mut ring = InputRing::new();
        // Reserve one extra cycle (4 samples) on top of the cycle being drained.
        ring.set_latency(8);
        let mut out = [-1.0f32; 4];

        // Cycle 1: push 4, but the reserve (8) is not yet met — all silence.
        assert_eq!(ring.push(&[1.0, 1.0, 1.0, 1.0]), 0);
        assert_eq!(ring.drain(&mut out), 0, "held back to build the reserve");
        assert_eq!(ring.len(), 4);

        // Cycle 2: push 4 more (backlog 8) — now primed, drains a cycle and
        // keeps a 4-sample reserve.
        assert_eq!(ring.push(&[2.0, 2.0, 2.0, 2.0]), 0);
        assert_eq!(ring.drain(&mut out), 4);
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(ring.len(), 4, "one cycle held in reserve");

        // Cycle 3: the source delivers nothing, but the reserve covers it with
        // real buffered audio instead of a gap.
        assert_eq!(ring.push(&[]), 0);
        assert_eq!(ring.drain(&mut out), 4, "skip covered by the reserve");
        assert_eq!(out, [2.0, 2.0, 2.0, 2.0]);
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn oversized_block_carries_over() {
        let mut ring = InputRing::new();

        // Push twice a cycle's worth in one go.
        let block: Vec<f32> = (0..8).map(|i| i as f32).collect();
        assert_eq!(ring.push(&block), 0);

        // Drain a cycle at a time; every sample is recovered in order.
        let mut out = [0.0f32; 4];
        assert_eq!(ring.drain(&mut out), 4);
        assert_eq!(out, [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(ring.drain(&mut out), 4);
        assert_eq!(out, [4.0, 5.0, 6.0, 7.0]);
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn underrun_zero_fills_remainder() {
        let mut ring = InputRing::new();
        ring.push(&[1.0, 2.0]);

        let mut out = [-1.0f32; 4];
        let got = ring.drain(&mut out);
        assert_eq!(got, 2, "only two samples were available");
        assert_eq!(&out[..2], &[1.0, 2.0]);
        // Caller zero-fills out[got..]; the ring itself leaves it untouched.
    }

    #[test]
    fn overflow_drops_oldest_and_reports() {
        let mut ring = InputRing::new();

        // Fill to capacity.
        let full: Vec<f32> = vec![1.0; INPUT_RING_SAMPLES];
        assert_eq!(ring.push(&full), 0);
        assert_eq!(ring.len(), INPUT_RING_SAMPLES);

        // Pushing more evicts exactly that many oldest samples.
        assert_eq!(ring.push(&[2.0, 2.0, 2.0]), 3);
        assert_eq!(ring.len(), INPUT_RING_SAMPLES);

        // The three newest samples are the twos we just pushed.
        let mut out = vec![0.0f32; INPUT_RING_SAMPLES];
        assert_eq!(ring.drain(&mut out), INPUT_RING_SAMPLES);
        assert_eq!(&out[INPUT_RING_SAMPLES - 3..], &[2.0, 2.0, 2.0]);
    }

    #[test]
    fn block_larger_than_capacity_keeps_newest() {
        let mut ring = InputRing::new();

        let block: Vec<f32> = (0..(INPUT_RING_SAMPLES + 5) as i32)
            .map(|i| i as f32)
            .collect();
        // The five oldest samples cannot fit and are dropped up front.
        assert_eq!(ring.push(&block), 5);
        assert_eq!(ring.len(), INPUT_RING_SAMPLES);

        let mut out = vec![0.0f32; INPUT_RING_SAMPLES];
        ring.drain(&mut out);
        assert_eq!(out[0], 5.0, "oldest surviving sample");
        assert_eq!(out[INPUT_RING_SAMPLES - 1], (INPUT_RING_SAMPLES + 4) as f32);
    }
}
