//! Time-based gain smoothing.
//!
//! Applying a gain change instantly produces an audible click (a discontinuity
//! in the signal, a.k.a. "zipper noise"). Instead a [`GainSmoother`] holds a
//! *current* gain that exponentially approaches a configured *target* as time
//! is advanced.
//!
//! The module is deliberately decoupled from the audio backend: you configure
//! it (set the target and, optionally, the smoothing time constant) and then
//! advance it by a number of nanoseconds. The audio backend derives that number
//! of nanoseconds from the driver clock (cycle `duration` and `rate`), so a
//! single [`GainSmoother::advance`] per process cycle moves the gain by exactly
//! the wall-clock time that cycle represents, independent of sample rate or
//! buffer size.

/// The default smoothing time constant, in nanoseconds (15 ms).
///
/// This is the time in which the gain closes roughly 63% (`1 - 1/e`) of the
/// remaining distance to its target. It is short enough to feel responsive but
/// long enough to avoid clicks.
pub(crate) const DEFAULT_SMOOTHING_NANOS: u64 = 15_000_000;

/// Distance from the target within which the gain is considered settled. At
/// -100 dB this is well below the noise floor, and comfortably above the f32
/// precision floor so the smoother reliably snaps home.
const EPSILON: f32 = 1e-5;

/// A gain value that smoothly approaches a target over time.
///
/// Advance it with [`GainSmoother::advance`], passing the elapsed time in
/// nanoseconds, and read the smoothed value with [`GainSmoother::current`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GainSmoother {
    /// The gain at the start of the current step, i.e. its value before the
    /// most recent [`advance`](Self::advance). Used to ramp the gain per sample
    /// across a block instead of stepping it at block boundaries.
    prev: f32,
    /// The current, smoothed gain.
    current: f32,
    /// The gain we are approaching.
    target: f32,
    /// Time constant (tau) in nanoseconds. A value of zero means "snap".
    tau_nanos: f32,
}

impl GainSmoother {
    /// Create a new smoother settled at `gain` using the default smoothing
    /// time.
    #[inline]
    pub(crate) fn new(gain: f32) -> Self {
        Self {
            prev: gain,
            current: gain,
            target: gain,
            tau_nanos: DEFAULT_SMOOTHING_NANOS as f32,
        }
    }

    /// Set the smoothing time constant in nanoseconds.
    ///
    /// A value of zero disables smoothing, so subsequent advances snap directly
    /// to the target.
    #[inline]
    #[allow(unused)]
    pub(crate) fn set_smoothing_nanos(&mut self, tau_nanos: u64) {
        self.tau_nanos = tau_nanos as f32;
    }

    /// Configure the target gain that the smoother approaches when advanced.
    #[inline]
    pub(crate) fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Snap immediately to `gain`, discarding any in-flight smoothing.
    ///
    /// Used when a value should change without a ramp, e.g. when a port is
    /// first configured.
    #[inline]
    pub(crate) fn reset(&mut self, gain: f32) {
        self.prev = gain;
        self.current = gain;
        self.target = gain;
    }

    /// The current, smoothed gain (the value at the *end* of the most recent
    /// [`advance`](Self::advance) — i.e. the end of the current block).
    #[inline]
    pub(crate) fn current(&self) -> f32 {
        self.current
    }

    /// The gain at the *start* of the current block (its value before the most
    /// recent [`advance`](Self::advance)). Interpolating from here to
    /// [`current`](Self::current) across the block's samples gives a per-sample
    /// ramp that is continuous across block boundaries.
    #[inline]
    pub(crate) fn previous(&self) -> f32 {
        self.prev
    }

    /// Whether the current gain has reached its target.
    #[inline]
    pub(crate) fn is_settled(&self) -> bool {
        (self.target - self.current).abs() <= EPSILON
    }

    /// Smoothing fraction shared by every default-configured smoother advanced
    /// over the same process cycle.
    #[inline]
    pub(crate) fn default_alpha(nanos: u64) -> f32 {
        1.0 - (-(nanos as f32) / DEFAULT_SMOOTHING_NANOS as f32).exp()
    }

    /// Advance the smoother by `nanos` nanoseconds, moving the current gain
    /// towards the target, and return the resulting current gain.
    ///
    /// The step uses an exponential curve: over a time constant `tau` the gain
    /// closes `1 - 1/e` of the remaining distance. This is frame-rate
    /// independent — advancing once by `2 * dt` yields the same result as
    /// advancing twice by `dt`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn advance(&mut self, nanos: u64) -> f32 {
        self.advance_inner(nanos, None)
    }

    /// Advance using the already-computed coefficient for the default time
    /// constant. A custom smoother still derives its own coefficient.
    #[inline]
    pub(crate) fn advance_with_default_alpha(&mut self, nanos: u64, default_alpha: f32) -> f32 {
        self.advance_inner(nanos, Some(default_alpha))
    }

    fn advance_inner(&mut self, nanos: u64, default_alpha: Option<f32>) -> f32 {
        // Remember where this block starts so the caller can ramp from `prev`
        // to `current` across the block's samples.
        self.prev = self.current;

        if self.is_settled() {
            // Already there; also collapse tiny residuals so it stays exact.
            self.current = self.target;
            return self.current;
        }

        if self.tau_nanos <= 0.0 || nanos == 0 {
            if self.tau_nanos <= 0.0 {
                self.current = self.target;
            }

            return self.current;
        }

        // Fraction of the remaining distance to close over this step: alpha = 1
        //   - exp(-dt / tau)
        let alpha = if self.tau_nanos == DEFAULT_SMOOTHING_NANOS as f32 {
            default_alpha.unwrap_or_else(|| Self::default_alpha(nanos))
        } else {
            1.0 - (-(nanos as f32) / self.tau_nanos).exp()
        };
        self.current += (self.target - self.current) * alpha;

        if (self.target - self.current).abs() <= EPSILON {
            self.current = self.target;
        }

        self.current
    }
}

impl Default for GainSmoother {
    #[inline]
    fn default() -> Self {
        // Unity gain is the neutral default used throughout the audio backend.
        Self::new(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_SMOOTHING_NANOS, GainSmoother};

    #[test]
    fn new_is_settled_at_gain() {
        let s = GainSmoother::new(0.5);
        assert_eq!(s.current(), 0.5);
        assert!(s.is_settled());
    }

    #[test]
    fn advancing_without_change_is_a_noop() {
        let mut s = GainSmoother::new(0.5);
        assert_eq!(s.advance(DEFAULT_SMOOTHING_NANOS), 0.5);
        assert_eq!(s.current(), 0.5);
    }

    #[test]
    fn previous_tracks_block_start_for_continuous_ramp() {
        let mut s = GainSmoother::new(0.0);
        s.set_target(1.0);

        // Before any advance, previous == current (settled, no ramp).
        assert_eq!(s.previous(), s.current());

        // Each block's `previous` must equal the prior block's `current`, so a
        // per-sample ramp from previous->current is continuous across blocks.
        let mut last_end = s.current();

        for _ in 0..20 {
            s.advance(1_000_000);
            assert_eq!(
                s.previous(),
                last_end,
                "block start must equal previous block end"
            );
            assert!(s.current() >= s.previous());
            last_end = s.current();
        }
    }

    #[test]
    fn reset_aligns_previous_and_current() {
        let mut s = GainSmoother::new(0.0);
        s.set_target(1.0);
        s.advance(1_000_000);
        s.reset(0.25);
        assert_eq!(s.previous(), 0.25);
        assert_eq!(s.current(), 0.25);
    }

    #[test]
    fn approaches_target_monotonically() {
        let mut s = GainSmoother::new(0.0);
        s.set_target(1.0);

        let mut prev = s.current();

        // Advance in 1 ms steps and confirm the gain rises towards, but never
        // overshoots, the target.
        for _ in 0..200 {
            let now = s.advance(1_000_000);
            assert!(now >= prev, "gain must not go backwards: {now} < {prev}");
            assert!(now <= 1.0, "gain must not overshoot: {now}");
            prev = now;
        }

        assert!(s.is_settled(), "should have settled, at {}", s.current());
        assert!((s.current() - 1.0).abs() <= 1e-4);
    }

    #[test]
    fn one_time_constant_closes_a_bit_under_63_percent() {
        let mut s = GainSmoother::new(0.0);
        s.set_target(1.0);
        // Advancing by exactly one tau closes 1 - 1/e ~= 0.632 of the distance.
        let v = s.advance(DEFAULT_SMOOTHING_NANOS);
        assert!((v - 0.6321).abs() < 1e-3, "unexpected value {v}");
    }

    #[test]
    fn advance_is_independent_of_step_size() {
        // One big step of 2 ms must match two 1 ms steps.
        let mut coarse = GainSmoother::new(0.0);
        coarse.set_target(1.0);
        let coarse_v = coarse.advance(2_000_000);

        let mut fine = GainSmoother::new(0.0);
        fine.set_target(1.0);
        fine.advance(1_000_000);
        let fine_v = fine.advance(1_000_000);

        assert!(
            (coarse_v - fine_v).abs() < 1e-6,
            "coarse {coarse_v} vs fine {fine_v}"
        );
    }

    #[test]
    fn zero_time_constant_snaps() {
        let mut s = GainSmoother::new(0.0);
        s.set_smoothing_nanos(0);
        s.set_target(0.75);
        assert_eq!(s.advance(1), 0.75);
        assert!(s.is_settled());
    }

    #[test]
    fn zero_nanos_does_not_advance() {
        let mut s = GainSmoother::new(0.0);
        s.set_target(1.0);
        assert_eq!(s.advance(0), 0.0);
        assert!(!s.is_settled());
    }

    #[test]
    fn reset_snaps_and_clears_target() {
        let mut s = GainSmoother::new(0.0);
        s.set_target(1.0);
        s.advance(1_000_000);
        assert!(!s.is_settled());

        s.reset(0.25);
        assert_eq!(s.current(), 0.25);
        assert!(s.is_settled());
    }

    #[test]
    fn retargeting_to_silence_lands_exactly_on_zero() {
        // Muting is nothing but a retarget to silence, so it has to arrive at
        // *exactly* zero rather than a residual the mix would keep multiplying
        // through: that is what lets a settled mute be recognized and skipped.
        let mut s = GainSmoother::new(1.0);
        s.set_target(0.0);

        for _ in 0..500 {
            s.advance(1_000_000);
        }

        assert_eq!(s.current(), 0.0);
        assert_eq!(s.previous(), 0.0);
    }

    #[test]
    fn can_retarget_downwards() {
        let mut s = GainSmoother::new(1.0);
        s.set_target(0.0);

        for _ in 0..500 {
            let v = s.advance(1_000_000);
            assert!((0.0..=1.0).contains(&v));
        }

        assert!(s.is_settled());
        assert!(s.current().abs() <= 1e-4);
    }
}
