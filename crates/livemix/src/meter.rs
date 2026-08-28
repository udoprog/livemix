//! Digital peak metering.

/// The release time constant, in nanoseconds (~300 ms).
pub(crate) const RELEASE_NANOS: u64 = 300_000_000;
/// The amplitude a meter has finished falling at: [`dsp::SILENCE_DB`], as a
/// gain.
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
    #[inline]
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn decay(&mut self, nanos: u64) {
        self.decay_by(Self::decay_multiplier(nanos));
    }

    /// Attack the meter with a `peak` (an absolute sample magnitude).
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
