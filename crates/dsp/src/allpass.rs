//! First-order allpass sections: unity gain at every frequency, a quarter
//! turn of phase at the frequency they are tuned to.

use core::f32::consts::PI;

/// The coefficient that tunes a section to `hz` at a sample rate of `rate`.
/// Bounded short of the Nyquist frequency, where the tuning stops meaning
/// anything, and above nothing at all.
#[inline]
pub fn coefficient(hz: f32, rate: f32) -> f32 {
    if rate.is_nan() || rate <= 0.0 {
        return 0.0;
    }

    let hz = if hz.is_finite() {
        hz.clamp(1.0, rate * 0.49)
    } else {
        1.0
    };

    let t = (PI * hz / rate).tan();
    (t - 1.0) / (t + 1.0)
}

/// One section's memory.
#[derive(Debug, Clone, Copy, Default)]
pub struct FirstOrder {
    x1: f32,
    y1: f32,
}

impl FirstOrder {
    /// One sample through the section tuned by `a`.
    #[inline]
    pub fn process(&mut self, a: f32, x: f32) -> f32 {
        let y = a * x + self.x1 - a * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }

    #[inline]
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::{FirstOrder, coefficient};

    const RATE: f32 = 48_000.0;

    /// The level a steady tone of unit level settles to through one section,
    /// measured from its power so that where the samples fall on the wave does
    /// not matter, and how much of it lags the input by a quarter turn: one
    /// where it all does.
    fn settled(hz: f32, tuned: f32) -> (f32, f32) {
        let a = coefficient(tuned, RATE);
        let mut section = FirstOrder::default();
        let (mut power, mut lag, mut counted) = (0.0f32, 0.0f32, 0);
        let len = 48_000;

        for i in 0..len {
            let cycles = (hz * i as f32 / RATE).fract();
            let phase = core::f32::consts::TAU * cycles;
            let out = section.process(a, phase.sin());

            if i > len / 2 {
                power += out * out;
                lag += out * -phase.cos();
                counted += 1;
            }
        }

        let counted = counted as f32;
        ((2.0 * power / counted).sqrt(), 2.0 * lag / counted)
    }

    #[test]
    fn a_section_passes_every_level_and_lags_a_quarter_turn_where_tuned() {
        for hz in [50.0, 1000.0, 8000.0] {
            let (peak, _) = settled(hz, 1000.0);
            assert!((peak - 1.0).abs() < 0.01, "{hz} Hz came out at {peak}");
        }

        let (_, lag) = settled(1000.0, 1000.0);
        assert!((lag - 1.0).abs() < 0.02, "the lag at the tuning was {lag}");
    }

    #[test]
    fn a_tuning_that_is_not_one_stays_stable() {
        for hz in [f32::NAN, -5.0, 0.0, 1e9] {
            assert!(coefficient(hz, RATE).abs() < 1.0, "{hz}");
        }

        assert_eq!(coefficient(1000.0, 0.0), 0.0);
    }
}
