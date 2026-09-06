//! Level detection and the static curves the dynamics plugins follow.

use crate::biquad::{Biquad, Coeffs};
use crate::descriptor::{MAX_HZ, MIN_HZ};

/// How a detector measures the signal it is watching.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Detector {
    #[default]
    Peak,
    Rms,
}

impl Detector {
    /// The detector a stored discriminant names, defaulting to peak for anything
    /// unrecognized.
    #[inline]
    pub fn from_index(index: u32) -> Self {
        match index {
            1 => Detector::Rms,
            _ => Detector::Peak,
        }
    }
}

/// A one-pole level follower with separate attack and release times.
#[derive(Debug, Default, Clone, Copy)]
pub struct EnvelopeFollower {
    level: f32,
}

impl EnvelopeFollower {
    /// Fold one sample in, returning the level as a linear amplitude.
    #[inline]
    pub fn process(&mut self, sample: f32, detector: Detector, attack: f32, release: f32) -> f32 {
        let target = match detector {
            Detector::Peak => sample.abs(),
            Detector::Rms => sample * sample,
        };

        let coeff = if target > self.level { attack } else { release };
        self.level = target + coeff * (self.level - target);

        match detector {
            Detector::Peak => self.level,
            // The follower tracks the mean square, so the amplitude it stands
            // for is its root.
            Detector::Rms => self.level.max(0.0).sqrt(),
        }
    }

    /// Forget the level, so the follower starts from silence.
    #[inline]
    pub fn reset(&mut self) {
        self.level = 0.0;
    }
}

/// The one-pole coefficient for a time constant of `ms` at `rate`.
#[inline]
pub fn time_coeff(ms: f32, rate: f32) -> f32 {
    if ms <= 0.0 || rate <= 0.0 {
        return 0.0;
    }

    let samples = ms * 0.001 * rate;

    if samples < 1.0 {
        return 0.0;
    }

    (-1.0 / samples).exp().clamp(0.0, 1.0)
}

/// The alignment both key filters are designed at: as flat a passband as one
/// section has, so moving a cut changes *what* the detector hears rather than
/// how much of it.
const KEY_Q: f32 = core::f32::consts::FRAC_1_SQRT_2;

/// The band a detector listens through.
///
/// Each end is designed only where its control has been moved off the end of
/// its travel, so a key nobody has filtered is [`KeyBand::is_flat`] and costs
/// the detector nothing — not even the identity section a always-on filter
/// would run.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyBand {
    low_cut: Option<Coeffs>,
    high_cut: Option<Coeffs>,
}

impl KeyBand {
    /// The band two cut frequencies name at `rate`.
    pub fn new(rate: f32, low_cut: f32, high_cut: f32) -> Self {
        if rate <= 0.0 {
            return Self::default();
        }

        // A cut past the other is a band with nothing in it, which would leave a
        // detector that never opens for a reason no control on screen states.
        // Crossed controls are read as neither.
        if low_cut >= high_cut {
            return Self::default();
        }

        Self {
            low_cut: (low_cut > MIN_HZ).then(|| Coeffs::high_pass(rate, low_cut, KEY_Q)),
            high_cut: (high_cut < MAX_HZ).then(|| Coeffs::low_pass(rate, high_cut, KEY_Q)),
        }
    }

    /// Whether this band passes everything, and so can be skipped entirely.
    #[inline]
    pub fn is_flat(&self) -> bool {
        self.low_cut.is_none() && self.high_cut.is_none()
    }

    /// Filter one sample of one channel's key signal.
    ///
    /// The state is passed in rather than held here so that one band, decided
    /// once per block, drives every channel's own delay memory.
    #[inline]
    pub fn process(&self, state: &mut KeyState, sample: f32) -> f32 {
        let mut sample = sample;

        if let Some(coeffs) = &self.low_cut {
            sample = state.low.process(coeffs, sample);
        }

        if let Some(coeffs) = &self.high_cut {
            sample = state.high.process(coeffs, sample);
        }

        sample
    }
}

/// One channel's delay memory for a [`KeyBand`].
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyState {
    low: Biquad,
    high: Biquad,
}

impl KeyState {
    /// Forget the history, so the filters start from silence.
    #[inline]
    pub fn reset(&mut self) {
        self.low.reset();
        self.high.reset();
    }
}

/// The level a compressor turns `input_db` into, in decibels.
pub fn compressor_out_db(input_db: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let ratio = ratio.max(1.0);
    let knee = knee.max(0.0);
    let over = input_db - threshold;

    if knee > 0.0 && 2.0 * over > -knee && 2.0 * over < knee {
        let x = over + knee * 0.5;
        return input_db + (1.0 / ratio - 1.0) * x * x / (2.0 * knee);
    }

    if 2.0 * over <= -knee {
        return input_db;
    }

    threshold + over / ratio
}

/// **At an infinite ratio the knee is zero.** A gate steps, and there is no arc
/// across it for a knee to round off; all a knee could do is move the step half
/// its width, which is the threshold's own job and reads as the threshold
/// lying. The curve and its optimized identity boundary share this rule.
pub fn expander_knee(ratio: f32, knee: f32) -> f32 {
    if ratio >= crate::INFINITE_RATIO {
        0.0
    } else {
        knee.max(0.0)
    }
}

/// The level a downward expander turns `input_db` into, in decibels.
pub fn expander_out_db(input_db: f32, threshold: f32, ratio: f32, knee: f32, range: f32) -> f32 {
    let ratio = ratio.max(1.0);
    let gate = ratio >= crate::INFINITE_RATIO;
    let knee = expander_knee(ratio, knee);
    let range = range.max(0.0);
    let under = input_db - threshold;

    if gate {
        return if under >= 0.0 {
            input_db
        } else {
            input_db - range
        };
    }

    let out = if knee > 0.0 && 2.0 * under > -knee && 2.0 * under < knee {
        let x = under - knee * 0.5;
        input_db + (1.0 - ratio) * x * x / (2.0 * knee)
    } else if 2.0 * under >= knee {
        input_db
    } else {
        threshold + under * ratio
    };

    // Attenuation is capped rather than the curve being redrawn, so the knee
    // stays where the controls say it is and the curve simply flattens out.
    (out - input_db).max(-range) + input_db
}

#[cfg(test)]
mod tests {
    use super::{Detector, EnvelopeFollower, compressor_out_db, expander_out_db, time_coeff};

    #[test]
    fn a_compressor_leaves_quiet_signals_alone_and_divides_loud_ones() {
        // Well below the knee: untouched.
        assert!((compressor_out_db(-40.0, -20.0, 4.0, 6.0) + 40.0).abs() < 1e-4);
        // Well above it: 20 dB over becomes 5 dB over at 4:1.
        assert!((compressor_out_db(0.0, -20.0, 4.0, 6.0) + 15.0).abs() < 1e-4);
        // At the threshold with a knee, exactly half the knee's effect applies.
        assert!(compressor_out_db(-20.0, -20.0, 4.0, 6.0) < -20.0);
    }

    #[test]
    fn a_hard_knee_compressor_is_exact_at_the_threshold() {
        assert!((compressor_out_db(-20.0, -20.0, 4.0, 0.0) + 20.0).abs() < 1e-4);
    }

    #[test]
    fn compressor_curve_is_continuous_across_the_knee() {
        let (threshold, ratio, knee) = (-20.0, 4.0, 12.0);
        let mut previous = compressor_out_db(-80.0, threshold, ratio, knee);

        let mut x = -80.0;

        while x <= 0.0 {
            let out = compressor_out_db(x, threshold, ratio, knee);
            // Monotonic, and never jumping: a step here would be a click.
            assert!(out >= previous - 1e-4, "fell at {x}: {previous} -> {out}");
            assert!(out - previous < 0.2, "jumped at {x}: {previous} -> {out}");
            // A compressor only ever turns things down.
            assert!(out <= x + 1e-4, "boosted at {x}: {out}");
            previous = out;
            x += 0.1;
        }
    }

    #[test]
    fn an_expander_leaves_loud_signals_alone_and_pushes_quiet_ones_down() {
        assert!((expander_out_db(0.0, -40.0, 2.0, 6.0, 60.0)).abs() < 1e-4);
        // 20 dB under at 2:1 becomes 40 dB under.
        assert!((expander_out_db(-60.0, -40.0, 2.0, 0.0, 60.0) + 80.0).abs() < 1e-4);
    }

    /// **An infinite ratio is a gate**: unity at the threshold, the whole range
    /// under it, and nothing in between for a signal to sit on.
    #[test]
    fn an_expander_at_an_infinite_ratio_is_a_step() {
        let gate = |x| expander_out_db(x, -40.0, crate::INFINITE_RATIO, 6.0, 60.0);

        // The threshold is where a signal stops being touched, and it is where
        // the control says it is: a knee does not move it.
        assert!((gate(-40.0) + 40.0).abs() < 1e-4);
        assert!((gate(0.0)).abs() < 1e-4);

        // And a hair under it is already all the way down, where at 20:1 it
        // would have been a decibel or two.
        assert!((gate(-40.1) - (-40.1 - 60.0)).abs() < 1e-4);
        assert!((gate(-90.0) - (-90.0 - 60.0)).abs() < 1e-4);
    }

    /// **A knee at an infinite ratio is nothing at all.** There is no arc for it
    /// to round off, so the only thing it could do is slide the step, and a
    /// threshold that moves when a knee is turned is a threshold that lies.
    #[test]
    fn an_expanders_knee_does_nothing_at_an_infinite_ratio() {
        for knee in [0.0, 0.5, 6.0, 24.0] {
            let mut x = -100.0;

            while x <= 0.0 {
                let out = expander_out_db(x, -40.0, crate::INFINITE_RATIO, knee, 60.0);
                let flat = expander_out_db(x, -40.0, crate::INFINITE_RATIO, 0.0, 60.0);
                assert_eq!(out, flat, "knee {knee} changed the gate at {x}");
                x += 0.1;
            }
        }
    }

    /// **A range as deep as the silence floor is infinite, and not nearly so.**
    /// It is what says the gate shuts rather than leaving a trickle: the whole
    /// point of the control's top end, and the one thing a number a decibel
    /// short of it cannot do.
    #[test]
    fn an_expanders_deepest_range_reaches_exact_silence() {
        let range = -crate::SILENCE_DB;
        let out = expander_out_db(-90.0, -40.0, crate::INFINITE_RATIO, 0.0, range);

        assert_eq!(crate::from_db(out - (-90.0)), 0.0);
    }

    #[test]
    fn an_expander_never_attenuates_past_its_range() {
        let out = expander_out_db(-90.0, -40.0, 8.0, 6.0, 20.0);
        assert!((out - (-90.0 - 20.0)).abs() < 1e-4, "{out}");
    }

    #[test]
    fn expander_curve_is_continuous_across_the_knee() {
        let (threshold, ratio, knee, range) = (-40.0, 3.0, 12.0, 80.0);
        let mut previous = expander_out_db(-100.0, threshold, ratio, knee, range);

        let mut x = -100.0;

        while x <= 0.0 {
            let out = expander_out_db(x, threshold, ratio, knee, range);
            assert!(out >= previous - 1e-4, "fell at {x}: {previous} -> {out}");
            assert!(out - previous < 0.5, "jumped at {x}: {previous} -> {out}");
            assert!(out <= x + 1e-4, "boosted at {x}: {out}");
            previous = out;
            x += 0.1;
        }
    }

    #[test]
    fn a_follower_rises_at_the_attack_and_falls_at_the_release() {
        let rate = 48_000.0;
        let attack = time_coeff(10.0, rate);
        let release = time_coeff(100.0, rate);

        let mut follower = EnvelopeFollower::default();

        // One attack time constant of full scale reaches ~63% of it.
        for _ in 0..480 {
            follower.process(1.0, Detector::Peak, attack, release);
        }

        let risen = follower.process(1.0, Detector::Peak, attack, release);
        assert!(risen > 0.6 && risen < 0.7, "{risen}");

        // ...and it falls more slowly than it rose.
        for _ in 0..480 {
            follower.process(0.0, Detector::Peak, attack, release);
        }

        let fallen = follower.process(0.0, Detector::Peak, attack, release);
        assert!(fallen > risen * 0.85, "{fallen} fell too fast from {risen}");
    }

    /// **A key nobody has filtered is not a filter set flat.** Parked at the ends
    /// of their travel the controls design no section at all, which is what lets
    /// the detector cost exactly what it cost before this control existed.
    #[test]
    fn a_key_band_at_the_ends_of_its_travel_is_flat() {
        use super::KeyBand;
        use crate::descriptor::{MAX_HZ, MIN_HZ};

        assert!(KeyBand::new(48_000.0, MIN_HZ, MAX_HZ).is_flat());
        assert!(!KeyBand::new(48_000.0, 200.0, MAX_HZ).is_flat());
        assert!(!KeyBand::new(48_000.0, MIN_HZ, 4_000.0).is_flat());
        // A rate nothing has reported yet cannot have a section designed for it.
        assert!(KeyBand::new(0.0, 200.0, 4_000.0).is_flat());
        // Crossed controls name a band with nothing in it, which would be a
        // detector that never opens for a reason no control states. Read as
        // neither rather than as silence.
        assert!(KeyBand::new(48_000.0, 8_000.0, 200.0).is_flat());
    }

    /// The point of the control: a detector behind a low cut stops hearing the
    /// thing under the cut, so what opens a gate is the signal it is on and not
    /// the kick in the room with it.
    #[test]
    fn a_key_low_cut_takes_the_low_tone_out_of_what_the_detector_hears() {
        use super::{KeyBand, KeyState};
        use crate::descriptor::MAX_HZ;
        use core::f32::consts::TAU;

        let rate = 48_000.0;
        let band = KeyBand::new(rate, 1_000.0, MAX_HZ);

        // Half the run settles the filter; the peak is taken over the other
        // half, which is the steady state the control describes.
        let settle = 9_600;
        let level = |freq: f32| {
            let mut state = KeyState::default();
            let mut peak = 0.0f32;

            for index in 0..settle * 2 {
                let sample = (TAU * freq * index as f32 / rate).sin();
                let out = band.process(&mut state, sample);

                if index >= settle {
                    peak = peak.max(out.abs());
                }
            }

            peak
        };

        let low = level(60.0);
        let high = level(6_000.0);

        assert!(low < 0.05, "60 Hz survived a 1 kHz low cut at {low}");
        assert!(high > 0.9, "6 kHz was taken by a 1 kHz low cut at {high}");
    }

    #[test]
    fn an_instant_time_constant_keeps_nothing() {
        assert_eq!(time_coeff(0.0, 48_000.0), 0.0);
        assert_eq!(time_coeff(-1.0, 48_000.0), 0.0);
    }
}
