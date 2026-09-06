//! Where a value stands on a control's travel, and the band drawn to say so.
//!
//! **The band is anchored at the detent, not at the minimum.** A gain's detent
//! is its minimum, so a gain still fills from the bottom and nothing about it
//! changes; a parameter whose zero is the middle of its range draws nothing at
//! its zero and draws to the left or to the right of it either side. Anchoring
//! at the minimum instead is what made a pitch shifter at 0 Hz show a 40% fill.
//!
//! One rule, two drawings: the slider fills its travel and the knob sweeps its
//! ring, and both take their band from here so the two cannot drift apart.

/// A value's place on a control's travel, and the band from the detent to it.
///
/// `from` and `to` are ordered, so the band is drawn the same way either side
/// of the detent and closes to nothing when the value is on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Travel {
    /// How far along the travel the value stands, as a fraction.
    pub(crate) at: f64,
    /// Where the band is anchored, which is where the detent stands.
    pub(crate) detent: f64,
    /// The near end of the band.
    pub(crate) from: f64,
    /// The far end of the band.
    pub(crate) to: f64,
}

impl Travel {
    /// Read a value against the range it is taken from.
    pub(crate) fn new(value: i32, min: i32, max: i32, detent: i32) -> Self {
        let at = share(value, min, max);
        let detent = share(detent, min, max);

        Self {
            at,
            detent,
            from: at.min(detent),
            to: at.max(detent),
        }
    }
}

/// How far along `min`..`max` a value stands, as a fraction.
///
/// A range with no travel reads as its middle rather than as either end, so a
/// control that has nothing to say sits square and draws no band at all.
fn share(value: i32, min: i32, max: i32) -> f64 {
    let span = f64::from(max - min);

    if span <= 0.0 {
        return 0.5;
    }

    (f64::from(value.clamp(min, max) - min) / span).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::Travel;

    #[test]
    fn a_gain_still_fills_from_the_bottom() {
        let travel = Travel::new(25, 0, 100, 0);
        assert_eq!((travel.from, travel.to), (0.0, 0.25));

        let bottom = Travel::new(0, 0, 100, 0);
        assert_eq!(bottom.from, bottom.to);
    }

    #[test]
    fn a_bipolar_parameter_draws_nothing_on_its_detent() {
        let travel = Travel::new(0, -100, 100, 0);
        assert_eq!(travel.at, 0.5);
        assert_eq!((travel.from, travel.to), (0.5, 0.5));
    }

    #[test]
    fn either_side_of_the_detent_draws_the_opposite_way() {
        let below = Travel::new(-50, -100, 100, 0);
        let above = Travel::new(50, -100, 100, 0);

        assert_eq!((below.from, below.to), (0.25, 0.5));
        assert_eq!((above.from, above.to), (0.5, 0.75));
    }

    #[test]
    fn a_range_with_no_travel_sits_in_the_middle() {
        let travel = Travel::new(5, 5, 5, 5);
        assert_eq!((travel.at, travel.detent), (0.5, 0.5));
        assert_eq!(travel.from, travel.to);
    }

    #[test]
    fn a_value_off_the_end_is_held_to_it() {
        assert_eq!(Travel::new(400, 0, 100, 0).at, 1.0);
        assert_eq!(Travel::new(-400, 0, 100, 0).at, 0.0);
    }
}
