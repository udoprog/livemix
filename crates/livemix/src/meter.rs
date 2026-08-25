//! Digital peak metering.
//!
//! A [`PeakMeter`] models the ballistics of a typical mixer channel meter:
//! **instant attack** (it jumps immediately to any louder peak) and **slow,
//! exponential release** (it falls back smoothly). Because the release is
//! advanced by the audio clock, the real wall-clock time of each process
//! cycle, a captured peak is held long enough to be seen across UI frames, so
//! the meter never drifts out of sync with the audio regardless of how often it
//! is read.
//!
//! It is decoupled from the audio backend: each cycle you [`decay`] it by the
//! cycle's nanoseconds, [`attack`] it with the block's peak sample, and read the
//! smoothed [`level`].
//!
//! [`decay`]: PeakMeter::decay
//! [`attack`]: PeakMeter::attack
//! [`level`]: PeakMeter::level

/// The release time constant, in nanoseconds (~300 ms).
///
/// The meter falls by `1 - 1/e` (~63%) of its level over this span, giving a
/// snappy-but-readable decay similar to a digital peak meter.
pub(crate) const RELEASE_NANOS: u64 = 300_000_000;
/// The amplitude a meter has finished falling at: [`dsp::SILENCE_DB`], as a
/// gain.
///
/// **The same floor everything else calls silence**, written here in the unit a
/// meter holds its level in. It was `1.0e-6` with a comment saying it matched
/// -120 dBFS, which is how it went on meaning -120 after the floor moved — a
/// meter that stopped falling twenty-four decibels above the level the fader,
/// the solo dim and every dB conversion had agreed was nothing.
///
/// A literal because this is a `const` and `dsp::from_db` is not; the test below
/// is what holds it to the floor it is a conversion of.
const SILENCE: f32 = 6.309_573e-8;

/// A peak level with fast-attack / slow-release ballistics.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct PeakMeter {
    level: f32,
}

impl PeakMeter {
    /// Release multiplier shared by every meter advanced over the same cycle.
    #[inline]
    pub(crate) fn decay_multiplier(nanos: u64) -> f32 {
        (-(nanos as f32) / RELEASE_NANOS as f32).exp()
    }

    /// Apply a multiplier already computed for this process cycle.
    #[inline]
    pub(crate) fn decay_by(&mut self, multiplier: f32) {
        if self.level == 0.0 {
            return;
        }

        self.level *= multiplier;

        // Nothing below the application's floor can be observed. Exact zero
        // also keeps long silent tails out of the subnormal range.
        if self.level < SILENCE {
            self.level = 0.0;
        }
    }

    /// Release the meter over `nanos` nanoseconds of elapsed time.
    ///
    /// This is the exponential fall-back applied once per process cycle before
    /// the cycle's peak is folded in. It is frame-rate independent: decaying
    /// once by `2 * dt` matches decaying twice by `dt`.
    #[inline]
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn decay(&mut self, nanos: u64) {
        self.decay_by(Self::decay_multiplier(nanos));
    }

    /// Attack the meter with a `peak` (an absolute sample magnitude).
    ///
    /// Attack is instantaneous: the level jumps up to any louder peak and is
    /// otherwise left to keep releasing.
    #[inline]
    pub(crate) fn attack(&mut self, peak: f32) {
        if peak > self.level {
            self.level = peak;
        }
    }

    /// The current meter level.
    #[inline]
    pub(crate) fn level(&self) -> f32 {
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::{PeakMeter, RELEASE_NANOS, SILENCE};

    /// **The floor is one number, and this is it in another unit.**
    ///
    /// `SILENCE` is a gain and `dsp::SILENCE_DB` is decibels, so the two cannot
    /// be tied together by a `const` assert the way the decibel copies are —
    /// `from_db` is not const. This is that assert, run instead of compiled.
    ///
    /// It is worth having because the failure is silent and the drift already
    /// happened once: the constant was written as `1.0e-6` with a comment saying
    /// it matched -120 dBFS, and it went on meaning -120 after the floor moved.
    #[test]
    fn silence_is_the_floor_everything_else_uses() {
        // Not `dsp::from_db`, which answers a flat zero at the floor by
        // definition: what is being checked is that this gain *is* that many
        // decibels, so the conversion has to be the unclamped one.
        let want = 10f32.powf(dsp::SILENCE_DB / 20.0);

        assert!(
            (SILENCE - want).abs() <= want * 1e-3,
            "a meter stops falling at {SILENCE}, where {} dB is {want}",
            dsp::SILENCE_DB
        );
    }

    #[test]
    fn default_is_silent() {
        assert_eq!(PeakMeter::default().level(), 0.0);
    }

    #[test]
    fn attack_is_instant_and_only_rises() {
        let mut m = PeakMeter::default();
        m.attack(0.5);
        assert_eq!(m.level(), 0.5);
        // A quieter peak does not pull the level down.
        m.attack(0.2);
        assert_eq!(m.level(), 0.5);
        // A louder peak jumps immediately.
        m.attack(0.9);
        assert_eq!(m.level(), 0.9);
    }

    #[test]
    fn one_time_constant_releases_about_63_percent() {
        let mut m = PeakMeter::default();
        m.attack(1.0);
        m.decay(RELEASE_NANOS);
        // Falls to 1/e ~= 0.368 of the peak.
        assert!((m.level() - 0.3679).abs() < 1e-3, "level {}", m.level());
    }

    #[test]
    fn release_is_independent_of_step_size() {
        let mut coarse = PeakMeter::default();
        coarse.attack(1.0);
        coarse.decay(2_000_000);

        let mut fine = PeakMeter::default();
        fine.attack(1.0);
        fine.decay(1_000_000);
        fine.decay(1_000_000);

        assert!((coarse.level() - fine.level()).abs() < 1e-6);
    }

    #[test]
    fn decays_toward_zero_over_time() {
        let mut m = PeakMeter::default();
        m.attack(1.0);

        // ~3.3 s at 10 ms/step is > 10 release time constants.
        for _ in 0..330 {
            m.decay(10_000_000);
            assert!(m.level() >= 0.0 && m.level() <= 1.0);
        }

        assert!(m.level() < 1e-3, "should be near silent, got {}", m.level());
    }

    #[test]
    fn silent_decay_is_a_noop() {
        let mut m = PeakMeter::default();
        m.decay(RELEASE_NANOS);
        assert_eq!(m.level(), 0.0);
    }
}
