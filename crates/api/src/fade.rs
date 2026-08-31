//! What a level does across a fade, and the one place that says so.

use musli::{Decode, Encode};

/// How a level travels from silence to unity across a fade.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum FadeShape {
    Linear,
    #[default]
    EqualPower,
    Exponential,
    SCurve,
}

impl FadeShape {
    /// Every shape, in the order a menu offers them: the two a desk reaches for
    /// first, then the two that shape a particular problem.
    pub const ALL: [FadeShape; 4] = [
        FadeShape::EqualPower,
        FadeShape::Linear,
        FadeShape::Exponential,
        FadeShape::SCurve,
    ];

    /// A short, stable word for it: what a browser test reads and what a
    /// stylesheet could pick one out by. Not what a person reads, which is
    /// localised.
    pub const fn key(self) -> &'static str {
        match self {
            FadeShape::Linear => "linear",
            FadeShape::EqualPower => "equal-power",
            FadeShape::Exponential => "exponential",
            FadeShape::SCurve => "s-curve",
        }
    }

    /// Read one back from [`FadeShape::key`], or nothing where the word is not
    /// one this build knows.
    pub fn of_key(key: &str) -> Option<Self> {
        FadeShape::ALL.into_iter().find(|shape| shape.key() == key)
    }

    /// **The level this shape rises to, `at` a fraction of the way through the
    /// fade.** Zero at the start, one at the end, and never outside that.
    pub fn level(self, at: f32) -> f32 {
        let at = at.clamp(0.0, 1.0);

        match self {
            FadeShape::Linear => at,
            FadeShape::EqualPower => (at * core::f32::consts::FRAC_PI_2).sin(),
            FadeShape::Exponential => at * at,
            FadeShape::SCurve => at * at * (3.0 - 2.0 * at),
        }
    }

    /// The level the *other* side of a crossing is at, `at` the same fraction.
    /// The mirror of [`FadeShape::level`], which is what makes one stored shape
    /// answer for both sides.
    #[inline]
    pub fn opposite(self, at: f32) -> f32 {
        self.level(1.0 - at.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::FadeShape;

    /// **Every shape starts at silence and arrives at unity**, which is what
    /// lets them be swapped for one another without the fade changing what it
    /// joins.
    #[test]
    fn every_shape_runs_from_silence_to_unity() {
        for shape in FadeShape::ALL {
            assert_eq!(shape.level(0.0), 0.0, "{shape:?} does not start silent");
            assert!(
                (shape.level(1.0) - 1.0).abs() < 1e-6,
                "{shape:?} does not arrive at unity"
            );

            assert_eq!(shape.level(-1.0), 0.0);
            assert!((shape.level(2.0) - 1.0).abs() < 1e-6);
        }
    }

    /// **Equal power holds the sum steady, and linear does not.** That is the
    /// whole reason there are two of them, so it is the thing worth pinning: the
    /// two sides of an equal-power crossing square-sum to one all the way
    /// across, where linear dips to about -3 dB in the middle.
    #[test]
    fn equal_power_holds_its_power_across_the_crossing() {
        for step in 0..=10 {
            let at = step as f32 / 10.0;

            let power = FadeShape::EqualPower.level(at).powi(2)
                + FadeShape::EqualPower.opposite(at).powi(2);

            assert!(
                (power - 1.0).abs() < 1e-5,
                "equal power summed to {power} at {at}"
            );
        }

        let dip = FadeShape::Linear.level(0.5).powi(2) + FadeShape::Linear.opposite(0.5).powi(2);

        assert!(
            dip < 0.75,
            "linear is supposed to dip in the middle, and summed to {dip}"
        );
    }

    /// The word each is stored and tested by survives the trip back.
    #[test]
    fn a_shape_reads_back_from_its_own_word() {
        for shape in FadeShape::ALL {
            assert_eq!(FadeShape::of_key(shape.key()), Some(shape));
        }

        assert_eq!(FadeShape::of_key("wobble"), None);
    }
}
