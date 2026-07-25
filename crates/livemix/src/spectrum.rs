//! Frequency-domain (spectrum) analysis for mixer channels.
//!
//! A [`SpectrumRing`] accumulates the most recent [`FFT_SIZE`] samples of a
//! single signal in a circular buffer, cheaply, inside the realtime audio
//! process cycle. Periodically — every [`HOP`] samples — the shared
//! [`SpectrumEngine`] runs a windowed FFT over that buffer and produces per-bin
//! magnitudes, which are published to the UI just like the peak meters.
//!
//! The design mirrors the metering pipeline: cheap accumulation happens inline
//! per target, while the comparatively expensive transform runs at most once per
//! cycle in a dedicated pass. The FFT plan, window and scratch buffers all live
//! on the [`SpectrumEngine`] and are reused across every analyzed target, so no
//! allocation happens on the audio thread and only opted-in targets pay the
//! transform cost.

use std::sync::Arc;

use api::MAX_CHANNELS;
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// The number of time-domain samples per analysis window.
///
/// At a 48 kHz graph rate this is a frequency resolution of ~11.7 Hz per bin,
/// which gives the low end enough detail for the analyzer to be useful while
/// configuring equalizers.
pub(crate) const FFT_SIZE: usize = 4096;

/// The number of magnitude bins published per frame: DC up to (but excluding)
/// the Nyquist frequency.
pub(crate) const BINS: usize = FFT_SIZE / 2;

/// How many new samples must arrive before a fresh window is analyzed. At
/// 48 kHz this is about 21 ms, fast enough to keep the 30 fps display supplied
/// with fresh data without transforming every process cycle.
const HOP: usize = 1024;

/// Shared FFT machinery, reused across every analyzed target on the audio
/// thread. Holds the plan, the analysis window and all scratch buffers so that
/// [`analyze`] never allocates.
///
/// [`analyze`]: SpectrumEngine::analyze
pub(crate) struct SpectrumEngine {
    fft: Arc<dyn Fft<f32>>,
    /// Periodic Hann window applied before the transform.
    window: Box<[f32; FFT_SIZE]>,
    /// Coherent-gain normalization so a full-scale sinusoid reads about 1.0.
    scale: f32,
    /// Reused complex work buffer the transform runs in-place over.
    buf: Box<[Complex<f32>; FFT_SIZE]>,
    /// Reused FFT scratch buffer.
    scratch: Box<[Complex<f32>]>,
    /// Reused magnitude output, one channel's [`BINS`] after another.
    ///
    /// A multi-channel target is analyzed a channel at a time into this one
    /// buffer, so its whole frame is assembled here and published in a single
    /// store, and no per-target scratch is needed.
    mags: Box<[f32; MAX_CHANNELS * BINS]>,
}

impl SpectrumEngine {
    /// Plan the FFT and precompute the window. Allocates once, off the audio
    /// thread's hot path.
    pub(crate) fn new() -> Self {
        let fft = FftPlanner::new().plan_fft_forward(FFT_SIZE);
        let scratch =
            vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()].into_boxed_slice();

        let mut window = Box::new([0.0f32; FFT_SIZE]);
        let mut sum = 0.0f32;

        for (i, w) in window.iter_mut().enumerate() {
            let v = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_SIZE as f32).cos();
            *w = v;
            sum += v;
        }

        // A single-bin sinusoid spreads across the positive and negative
        // frequencies, so the amplitude is `2 / sum(window)` per magnitude.
        let scale = if sum > 0.0 { 2.0 / sum } else { 0.0 };

        Self {
            fft,
            window,
            scale,
            buf: Box::new([Complex::new(0.0, 0.0); FFT_SIZE]),
            scratch,
            mags: Box::new([0.0; MAX_CHANNELS * BINS]),
        }
    }

    /// Window and transform the samples currently held in `ring`, writing the
    /// resulting magnitudes into `channel`'s slot of the shared output.
    ///
    /// Read the result back with [`SpectrumEngine::mags`]; it stays valid until
    /// the next call for that channel.
    pub(crate) fn analyze(&mut self, ring: &SpectrumRing, channel: usize) {
        let Some(out) = self
            .mags
            .get_mut(channel * BINS..channel.saturating_add(1) * BINS)
        else {
            return;
        };

        // `pos` is the next write slot, i.e. the oldest sample once the ring is
        // full, so reading forward from it yields oldest-to-newest order.
        let pos = ring.pos;

        for (i, slot) in self.buf.iter_mut().enumerate() {
            let s = ring.data[(pos + i) % FFT_SIZE];
            *slot = Complex::new(s * self.window[i], 0.0);
        }

        self.fft
            .process_with_scratch(&mut self.buf[..], &mut self.scratch);

        for (k, m) in out.iter_mut().enumerate() {
            *m = self.buf[k].norm() * self.scale;
        }
    }

    /// The magnitudes produced for the first `channels` channels, as one
    /// contiguous run of `channels * BINS` values.
    #[inline]
    pub(crate) fn mags(&self, channels: usize) -> &[f32] {
        let len = channels.min(MAX_CHANNELS) * BINS;
        &self.mags[..len]
    }
}

/// Per-target circular accumulator of the most recent [`FFT_SIZE`] samples.
///
/// Pushing samples is cheap and happens inline while processing; the transform
/// is deferred to [`SpectrumEngine::analyze`] once [`take_ready`] reports a full
/// hop has elapsed.
///
/// [`take_ready`]: SpectrumRing::take_ready
#[derive(Clone)]
pub(crate) struct SpectrumRing {
    data: Box<[f32; FFT_SIZE]>,
    /// Next write position; also the oldest sample once the buffer is full.
    pos: usize,
    /// Number of samples written so far, capped at [`FFT_SIZE`].
    filled: usize,
    /// Samples accumulated since the last analyzed window.
    since_hop: usize,
}

impl Default for SpectrumRing {
    #[inline]
    fn default() -> Self {
        Self {
            data: Box::new([0.0; FFT_SIZE]),
            pos: 0,
            filled: 0,
            since_hop: 0,
        }
    }
}

impl SpectrumRing {
    /// Append a block of samples to the ring, overwriting the oldest.
    #[inline]
    pub(crate) fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            self.data[self.pos] = s;
            self.pos = (self.pos + 1) % FFT_SIZE;
            self.filled = (self.filled + 1).min(FFT_SIZE);
            self.since_hop += 1;
        }
    }

    /// Append a block of samples scaled by `gain`, overwriting the oldest.
    ///
    /// This is what lets a tap analyze a gain-adjusted view of a signal — a
    /// post-fader meter on a pre-fader block, say — without materializing a
    /// scaled copy of the block on the audio thread.
    #[inline]
    pub(crate) fn push_scaled(&mut self, samples: &[f32], gain: f32) {
        for &s in samples {
            self.data[self.pos] = s * gain;
            self.pos = (self.pos + 1) % FFT_SIZE;
            self.filled = (self.filled + 1).min(FFT_SIZE);
            self.since_hop += 1;
        }
    }

    /// Whether a fresh window is ready to analyze. Resets the hop counter so the
    /// next window is analyzed once another [`HOP`] samples have arrived.
    #[inline]
    pub(crate) fn take_ready(&mut self) -> bool {
        if self.filled >= FFT_SIZE && self.since_hop >= HOP {
            self.since_hop = 0;
            true
        } else {
            false
        }
    }

    /// Reset the ring to silence, e.g. when a port is cleared.
    #[inline]
    pub(crate) fn reset(&mut self) {
        self.data.fill(0.0);
        self.pos = 0;
        self.filled = 0;
        self.since_hop = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{BINS, FFT_SIZE, HOP, SpectrumEngine, SpectrumRing};

    #[test]
    fn ring_not_ready_until_full() {
        let mut ring = SpectrumRing::default();
        ring.push(&vec![0.0; FFT_SIZE - 1]);
        assert!(!ring.take_ready());
        ring.push(&[0.0]);
        assert!(ring.take_ready());
    }

    #[test]
    fn ring_ready_every_hop() {
        let mut ring = SpectrumRing::default();
        ring.push(&vec![0.0; FFT_SIZE]);
        assert!(ring.take_ready());
        // Not ready again until another hop has been pushed.
        ring.push(&vec![0.0; HOP - 1]);
        assert!(!ring.take_ready());
        ring.push(&[0.0]);
        assert!(ring.take_ready());
    }

    #[test]
    fn detects_a_pure_tone() {
        let mut engine = SpectrumEngine::new();
        let mut ring = SpectrumRing::default();

        // A sinusoid at exactly bin 64 so it lands cleanly in one bin.
        let bin = 64usize;
        let samples: Vec<f32> = (0..FFT_SIZE)
            .map(|n| (std::f32::consts::TAU * bin as f32 * n as f32 / FFT_SIZE as f32).sin())
            .collect();

        ring.push(&samples);
        assert!(ring.take_ready());

        engine.analyze(&ring, 0);
        let mags = engine.mags(1);
        assert_eq!(mags.len(), BINS);

        let peak = mags
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .map(|(i, _)| i)
            .unwrap();

        assert_eq!(peak, bin, "peak bin {peak} should be {bin}");
        // A full-scale tone should read close to unit amplitude.
        assert!(mags[bin] > 0.8, "amplitude {} too low", mags[bin]);
    }

    #[test]
    fn channels_land_in_their_own_slots() {
        let mut engine = SpectrumEngine::new();

        let tone = |bin: usize| -> Vec<f32> {
            (0..FFT_SIZE)
                .map(|n| (std::f32::consts::TAU * bin as f32 * n as f32 / FFT_SIZE as f32).sin())
                .collect()
        };

        let peak_of = |mags: &[f32]| -> usize {
            mags.iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .map(|(i, _)| i)
                .unwrap()
        };

        for (channel, bin) in [(0usize, 64usize), (1, 128)] {
            let mut ring = SpectrumRing::default();
            ring.push(&tone(bin));
            assert!(ring.take_ready());
            engine.analyze(&ring, channel);
        }

        // Both channels are still there afterwards, each with its own tone.
        let mags = engine.mags(2);
        assert_eq!(mags.len(), 2 * BINS);
        assert_eq!(peak_of(&mags[..BINS]), 64);
        assert_eq!(peak_of(&mags[BINS..]), 128);
    }

    #[test]
    fn push_scaled_scales_the_spectrum() {
        let mut engine = SpectrumEngine::new();

        let samples: Vec<f32> = (0..FFT_SIZE)
            .map(|n| (std::f32::consts::TAU * 64.0 * n as f32 / FFT_SIZE as f32).sin())
            .collect();

        let mut plain = SpectrumRing::default();
        plain.push(&samples);
        assert!(plain.take_ready());
        engine.analyze(&plain, 0);
        let plain = engine.mags(1).to_vec();

        let mut scaled = SpectrumRing::default();
        scaled.push_scaled(&samples, 0.25);
        assert!(scaled.take_ready());
        engine.analyze(&scaled, 0);
        let scaled = engine.mags(1).to_vec();

        // Scaling the samples must scale every magnitude by the same factor,
        // which is what lets a post-fader tap reuse a pre-fader block.
        for (i, (p, s)) in plain.iter().zip(&scaled).enumerate() {
            assert!(
                (p * 0.25 - s).abs() < 1e-5,
                "bin {i}: {} scaled should be {s}",
                p * 0.25
            );
        }
    }
}
