//! **Twice the sample rate, for a moment.** A nonlinearity run at the rate it
//! is handed folds the harmonics it makes above half that rate back down as
//! tones that were never there; run at twice it, and filtered back down, they
//! are taken away first.
//!
//! The filter is a linear-phase halfband, so every frequency it passes is
//! delayed by the same [`LATENCY`] and a dry signal held back by that much
//! lines up with it exactly.

use core::f32::consts::PI;

/// How many taps the halfband has. Odd, with its centre on an odd index, so
/// every tap an even distance from the centre is zero.
const TAPS: usize = 47;

/// The centre tap.
const CENTRE: usize = TAPS / 2;

/// How many of the taps are not zero, besides the centre.
const EVEN: usize = CENTRE + 1;

/// How many samples at the odd places of the doubled rate the way down
/// reaches back over: only the one the centre tap lands on is read.
const ODD: usize = CENTRE / 2 + 2;

/// How far an up-and-back-down pass delays the signal, in samples at the
/// rate it arrived at.
pub const LATENCY: usize = CENTRE;

/// The taps an even number of places from the start, which are every tap but
/// the centre that is not zero.
fn even_taps() -> [f32; EVEN] {
    let mut taps = [0.0f32; EVEN];
    let span = (TAPS - 1) as f32;

    for (k, tap) in taps.iter_mut().enumerate() {
        let i = 2 * k;
        let x = (i as f32 - CENTRE as f32) / 2.0;
        let sinc = (PI * x).sin() / (PI * x);
        let n = i as f32 / span;
        let window = 0.42 - 0.5 * (2.0 * PI * n).cos() + 0.08 * (4.0 * PI * n).cos();
        *tap = 0.5 * sinc * window;
    }

    // The centre is a half on its own, so the rest are scaled to the other
    // half: a steady level passes at exactly the level it arrived at.
    let sum: f32 = taps.iter().sum();

    for tap in &mut taps {
        *tap *= 0.5 / sum;
    }

    taps
}

/// One channel's way up to twice the rate and back down.
#[derive(Debug, Clone)]
pub struct Halfband {
    taps: [f32; EVEN],
    /// What arrived, newest first.
    input: [f32; EVEN],
    /// What came back at the even places of the doubled rate, newest first.
    even: [f32; EVEN],
    /// The same at the odd places.
    odd: [f32; ODD],
}

impl Default for Halfband {
    fn default() -> Self {
        Self {
            taps: even_taps(),
            input: [0.0; EVEN],
            even: [0.0; EVEN],
            odd: [0.0; ODD],
        }
    }
}

impl Halfband {
    /// One sample at the rate it arrived at, as the two it is at twice that.
    #[inline]
    pub fn up(&mut self, x: f32) -> [f32; 2] {
        self.input.copy_within(..EVEN - 1, 1);
        self.input[0] = x;

        let first = 2.0 * dot(&self.taps, &self.input);
        let second = self.input[CENTRE / 2];

        [first, second]
    }

    /// Two samples at twice the rate, as the one they are at the rate they
    /// came from.
    #[inline]
    pub fn down(&mut self, pair: [f32; 2]) -> f32 {
        self.even.copy_within(..EVEN - 1, 1);
        self.even[0] = pair[0];

        self.odd.copy_within(..ODD - 1, 1);
        self.odd[0] = pair[1];

        dot(&self.taps, &self.even) + 0.5 * self.odd[ODD - 1]
    }

    /// Forget everything it was holding.
    pub fn reset(&mut self) {
        self.input = [0.0; EVEN];
        self.even = [0.0; EVEN];
        self.odd = [0.0; ODD];
    }
}

#[inline]
fn dot(a: &[f32; EVEN], b: &[f32; EVEN]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

#[cfg(test)]
mod tests {
    use super::{Halfband, LATENCY};

    fn through(input: &[f32]) -> Vec<f32> {
        let mut band = Halfband::default();
        input
            .iter()
            .map(|&x| {
                let pair = band.up(x);
                band.down(pair)
            })
            .collect()
    }

    /// **The latency is what it says.** An impulse comes out [`LATENCY`]
    /// samples late and nowhere near as tall anywhere else.
    #[test]
    fn an_impulse_comes_out_latency_samples_late() {
        let mut input = vec![0.0f32; 128];
        input[0] = 1.0;

        let out = through(&input);

        let (at, peak) = out
            .iter()
            .enumerate()
            .fold((0, 0.0f32), |(at, peak), (i, s)| {
                if s.abs() > peak {
                    (i, s.abs())
                } else {
                    (at, peak)
                }
            });

        assert_eq!(at, LATENCY, "{out:?}");
        assert!(peak > 0.5, "{peak}");
    }

    /// A steady level and a tone well inside the band come back as they went
    /// in, a latency later.
    #[test]
    fn the_band_passes_at_the_level_it_arrived_at() {
        let dc = through(&[0.5f32; 256]);
        assert!((dc[200] - 0.5).abs() < 1e-4, "{}", dc[200]);

        let tone: Vec<f32> = (0..4800)
            .map(|i| (core::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin())
            .collect();

        let out = through(&tone);

        for i in 1000..1100 {
            assert!((out[i] - tone[i - LATENCY]).abs() < 1e-3, "{i}");
        }
    }

    #[test]
    fn silence_in_is_silence_out() {
        assert!(through(&[0.0; 256]).iter().all(|s| *s == 0.0));
    }
}
