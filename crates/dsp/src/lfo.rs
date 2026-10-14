//! A slow oscillator, for the plugins that sweep something back and forth.

use core::f32::consts::TAU;

/// A sine `phase` cycles in, which is the shape every sweep follows.
#[inline]
pub fn sine_at(phase: f32) -> f32 {
    (TAU * phase).sin()
}

/// A phase running round a cycle at a rate set per block, read as a sine at
/// any offset from where it stands.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lfo {
    phase: f32,
    step: f32,
}

impl Lfo {
    /// Run at `hz` at a sample rate of `rate`. The phase carries on from where
    /// it stands, so a change of rate never jumps the sweep.
    #[inline]
    pub fn set_rate(&mut self, hz: f32, rate: f32) {
        let step = hz / rate;
        self.step = if step.is_finite() {
            step.clamp(0.0, 0.5)
        } else {
            0.0
        };
    }

    /// Move one sample on.
    #[inline]
    pub fn advance(&mut self) {
        self.phase += self.step;

        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
    }

    /// Where the cycle stands, from zero up to one.
    #[inline]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// The sine `offset` cycles ahead of where the cycle stands.
    #[inline]
    pub fn sine(&self, offset: f32) -> f32 {
        sine_at(self.phase + offset)
    }

    /// Start the cycle again from its beginning.
    #[inline]
    pub fn reset(&mut self) {
        self.phase = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::Lfo;

    #[test]
    fn a_cycle_takes_as_many_samples_as_the_rate_says() {
        let mut lfo = Lfo::default();
        lfo.set_rate(1.0, 100.0);

        for _ in 0..25 {
            lfo.advance();
        }

        assert!((lfo.sine(0.0) - 1.0).abs() < 1e-4, "{}", lfo.sine(0.0));
        assert!((lfo.sine(0.5) + 1.0).abs() < 1e-4);

        for _ in 0..75 {
            lfo.advance();
        }

        assert!(lfo.phase() < 1e-4 || lfo.phase() > 1.0 - 1e-4);
    }

    #[test]
    fn a_rate_that_is_not_a_rate_stands_still() {
        let mut lfo = Lfo::default();
        lfo.set_rate(f32::NAN, 48_000.0);
        lfo.advance();
        assert_eq!(lfo.phase(), 0.0);

        lfo.set_rate(1.0, 0.0);
        lfo.advance();
        assert_eq!(lfo.phase(), 0.0);
    }
}
