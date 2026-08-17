//! How a strip's fader maps its travel onto a linear gain.
//!
//! **Here rather than in the frontend, because more than one thing rides a
//! fader now.** The mixing surface has always had this curve; a desktop volume
//! widget has one too, and a panel slider that ran linearly in gain while the
//! surface ran on the taper below would put the same channel in two places at
//! once — the strip at unity and the slider three quarters of the way up, each
//! insisting it was right. So the curve is one piece of code, in the crate both
//! ends already share, exactly as [`crate::peak_level`] is.
//!
//! The taper is fine where a fader is ridden and coarse down towards silence,
//! which is what a real fader's travel does: the top third of it is the ten
//! decibels either side of unity, and the bottom tenth is everything below -60
//! dB down to silence.

use core::f32::consts;
use core::ops::Range;

/// How steeply the bottom segment approaches silence.
const SEG1_TAPER: f32 = 1.0;

/// One stretch of a fader's travel, and the decibels it spans.
pub struct Step {
    knob: Range<u32>,
    db: Range<f32>,
}

impl Step {
    #[inline]
    pub const fn new(knob: Range<u32>, db: Range<f32>) -> Self {
        Self { knob, db }
    }
}

/// The travel of a strip's fader, in decibels.
///
/// The last segment reaches past unity: a fader is ridden up as well as down,
/// and a channel that has to be boosted has nowhere else to be boosted from.
pub static FADER_STEPS: &[Step] = &[
    Step::new(0..70, f32::NEG_INFINITY..-60.0),
    Step::new(70..290, -60.0..-30.0),
    Step::new(290..530, -30.0..-10.0),
    Step::new(530..760, -10.0..0.0),
    Step::new(760..1000, 0.0..10.0),
];

/// Where unity sits on that travel. What a fader snaps back to, and what a
/// desktop slider showing "100%" has to mean if the two are to agree.
pub const FADER_UNITY: u32 = 760;

/// The top of a fader's travel: where [`FADER_STEPS`] ends.
///
/// Stated once because more than one thing needs it — the range element the
/// strip drives, anything reading a fader position back as a fraction of its
/// throw, and the desktop slider, which is that fraction. Two numbers saying how
/// long the travel is would be one of them left behind the first time the table
/// is relaid.
pub const FADER_MAX: u32 = 1000;

/// Map an integer knob position to a linear gain.
pub fn to_gain(knob: u32, steps: &[Step]) -> f32 {
    let knob = knob.clamp(0, FADER_MAX);

    let [first, steps @ .., last] = steps else {
        return 0.0;
    };

    let db = 'db: {
        if knob <= first.knob.start {
            return 0.0;
        };

        if knob <= first.knob.end {
            let t = (knob - first.knob.start) as f32 / (first.knob.end - first.knob.start) as f32;
            break 'db first.db.end + SEG1_TAPER * t.ln();
        }

        for step in steps {
            if knob <= step.knob.end {
                let t = (knob - step.knob.start) as f32 / (step.knob.end - step.knob.start) as f32;
                break 'db step.db.start + (step.db.end - step.db.start) * t;
            }
        }

        let t = (knob - last.knob.start) as f32 / (last.knob.end - last.knob.start) as f32;
        last.db.start + (last.db.end - last.db.start) * t
    };

    if db.is_infinite() {
        0.0
    } else {
        10.0_f32.powf(db / 20.0)
    }
}

/// Map a linear gain back to the knob position that produces it.
pub fn from_gain(gain: f32, steps: &[Step]) -> u32 {
    let [first, steps @ .., last] = steps else {
        return 0;
    };

    let db = gain.log10() * 20.0;

    if db.is_nan() {
        return 0;
    }

    if db <= first.db.end {
        let t = consts::E.powf(db - first.db.end) / SEG1_TAPER;
        let knob = t * (first.knob.end - first.knob.start) as f32;
        return knob.round() as u32;
    }

    for step in steps {
        if db <= step.db.end {
            let t = (db - step.db.start) / (step.db.end - step.db.start);
            return step.knob.start + ((step.knob.end - step.knob.start) as f32 * t).round() as u32;
        }
    }

    let t = (db - last.db.start) / (last.db.end - last.db.start);
    last.knob.start + ((last.knob.end - last.knob.start) as f32 * t).round() as u32
}

/// A fader position as the fraction of its travel a desktop slider is, in
/// `0.0..=1.0`.
///
/// The one place a gain becomes a slider position, so a panel and the surface
/// cannot come to disagree about where a channel's fader is.
pub fn gain_to_slider(gain: f32) -> f64 {
    f64::from(from_gain(gain, FADER_STEPS).min(FADER_MAX)) / f64::from(FADER_MAX)
}

/// And back: what a slider dragged to `position` asks the fader to be.
///
/// A position outside the slider's own travel is clamped rather than refused: a
/// panel is somebody else's code, and the honest reading of "past the end" is
/// the end.
pub fn slider_to_gain(position: f64) -> f32 {
    let knob = (position.clamp(0.0, 1.0) * f64::from(FADER_MAX)).round() as u32;
    to_gain(knob, FADER_STEPS)
}

#[cfg(test)]
mod tests {
    use super::{FADER_MAX, FADER_STEPS, FADER_UNITY, gain_to_slider, slider_to_gain, to_gain};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    /// The two ends and the detent, which are the three positions anything
    /// reading this has an opinion about.
    #[test]
    fn a_slider_agrees_with_the_fader_at_the_places_that_are_named() {
        assert_eq!(slider_to_gain(0.0), 0.0);
        assert!(close(
            slider_to_gain(f64::from(FADER_UNITY) / f64::from(FADER_MAX)),
            1.0
        ));
        assert!(close(slider_to_gain(1.0), to_gain(FADER_MAX, FADER_STEPS)));
    }

    /// **A round trip lands where it started.** This is the whole reason the
    /// curve is shared: a panel that reads a position, hands it back and moves
    /// the channel is a volume slider that drifts every time it is looked at.
    #[test]
    fn a_slider_position_survives_the_round_trip() {
        for step in 0..=20 {
            let position = f64::from(step) / 20.0;
            let gain = slider_to_gain(position);

            assert!(
                (gain_to_slider(gain) - position).abs() < 0.002,
                "{position} came back as {}",
                gain_to_slider(gain)
            );
        }
    }

    /// Silence and the top of the travel are the two a caller can reach by
    /// dragging past the end, and neither may be an error.
    #[test]
    fn a_position_past_either_end_is_the_end() {
        assert_eq!(slider_to_gain(-1.0), slider_to_gain(0.0));
        assert_eq!(slider_to_gain(2.0), slider_to_gain(1.0));
        assert_eq!(gain_to_slider(0.0), 0.0);
    }
}
