//! **Where a sound starts and how it carries on, apart from how loud it is.**
//! A quick peak follower is the sound's level; a follower of that which is
//! slow to rise falls behind it for as long as a sound is starting, and one
//! which is slow to fall stays above it for as long as one is dying away.
//! Each gap is read in decibels, so a quiet hit and a loud one start alike.
//! Both trail the peak follower rather than the signal, so a steady sound
//! leaves no gap at all.

use crate::dynamics::time_coeff;

/// How fast the quick followers rise, in milliseconds.
const FAST_MS: f32 = 0.5;

/// How much longer the slow fall is than the speed it is set by.
const SUSTAIN_SPAN: f32 = 8.0;

/// The quietest level read. Low enough that the first sample of a quiet start
/// reads as a loud one does, and above the silence floor, so the fall of a
/// sound into nothing is a tail of bounded depth.
const FLOOR_DB: f32 = -140.0;

/// The coefficients the followers run on, from a speed in milliseconds.
#[derive(Debug, Clone, Copy, Default)]
pub struct Times {
    fast: f32,
    speed: f32,
    span: f32,
}

impl Times {
    /// Followers judging a sound over `speed` milliseconds at `rate`.
    pub fn new(speed: f32, rate: f32) -> Self {
        Self {
            fast: time_coeff(FAST_MS, rate),
            speed: time_coeff(speed, rate),
            span: time_coeff(speed * SUSTAIN_SPAN, rate),
        }
    }
}

/// One detector's followers.
#[derive(Debug, Clone, Copy, Default)]
pub struct Transients {
    peak: f32,
    rising: f32,
    falling: f32,
}

#[inline]
fn follow(state: &mut f32, level: f32, rise: f32, fall: f32) -> f32 {
    let coeff = if level > *state { rise } else { fall };
    *state = level + coeff * (*state - level);
    *state
}

#[inline]
fn db(level: f32) -> f32 {
    crate::to_db(level).max(FLOOR_DB)
}

impl Transients {
    /// Fold one level in, answering by how many decibels the sound is
    /// starting and by how many it is dying away. Neither is ever below
    /// zero.
    #[inline]
    pub fn process(&mut self, level: f32, times: &Times) -> (f32, f32) {
        let level = if level.is_finite() { level.abs() } else { 0.0 };

        let peak = follow(&mut self.peak, level, times.fast, times.speed);
        let rising = follow(&mut self.rising, peak, times.speed, times.fast);
        let falling = follow(&mut self.falling, peak, times.fast, times.span);

        let attack = (db(peak) - db(rising)).max(0.0);
        let sustain = (db(falling) - db(peak)).max(0.0);

        (attack, sustain)
    }

    /// Forget everything, so the next sound starts from silence.
    #[inline]
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{Times, Transients};

    const RATE: f32 = 48_000.0;

    /// A burst at `level`: 100 ms on, then silence.
    fn burst(level: f32) -> Vec<(f32, f32)> {
        let times = Times::new(20.0, RATE);
        let mut transients = Transients::default();

        (0..9600)
            .map(|i| {
                let on = if i < 4800 { level } else { 0.0 };
                transients.process(on, &times)
            })
            .collect()
    }

    #[test]
    fn a_start_reads_as_attack_and_an_end_as_sustain() {
        let read = burst(0.5);

        assert!(read[48].0 > 6.0, "the start read {:?}", read[48]);
        assert!(read[4700].0 < 0.5, "a steady sound still read as starting");
        assert!(read[4700].1 < 0.5, "a steady sound read as dying away");
        assert!(read[7200].1 > 6.0, "the end read {:?}", read[7200]);
    }

    /// **A quiet hit and a loud one read alike.**
    #[test]
    fn what_is_read_does_not_follow_the_level() {
        let loud = burst(0.5);
        let quiet = burst(0.05);

        for (i, (loud, quiet)) in loud.iter().zip(&quiet).enumerate().take(4800) {
            assert!((loud.0 - quiet.0).abs() < 0.01, "{i}: {loud:?} {quiet:?}");
            assert!((loud.1 - quiet.1).abs() < 0.01, "{i}: {loud:?} {quiet:?}");
        }
    }

    #[test]
    fn silence_reads_as_nothing() {
        let times = Times::new(20.0, RATE);
        let mut transients = Transients::default();

        for _ in 0..1000 {
            assert_eq!(transients.process(0.0, &times), (0.0, 0.0));
        }

        assert_eq!(transients.process(f32::NAN, &times), (0.0, 0.0));
    }
}
