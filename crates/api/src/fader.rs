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
//! decibels either side of unity, and the bottom tenth runs from -60 dB down to
//! the point where a signal has stopped being one.

use core::ops::Range;

/// Where a fader gives up and calls it silence.
///
/// **Every segment is linear in decibels, this one included**, which it was not:
/// the bottom stretch used to approach `-inf` logarithmically, so the first step
/// off silence was already -64 dB and the whole of the bottom seven per cent of
/// the travel was four decibels and then a cliff. What a hand found there was a
/// fader that did nothing until it hit the end and went quiet.
///
/// **Twenty-four bits down, because that is where the numbers run out rather
/// than where a converter does.** It was -120, on the argument that no
/// analogue-to-digital hardware reaches further, so nothing could have
/// *produced* a quieter signal. That is true of a recording and beside the point
/// in a mixer: what a fader pulls down is not a converter's output but a mix,
/// and everything past the first gain stage lives in `f32` with far more range
/// than the thing that fed it. A digital path is not bounded by the noise floor
/// of the hardware at its edge.
///
/// So it is the format's own floor — 6.02 dB a bit — which is also the one
/// number here that explains itself: -144 is recognisably twenty-four bits,
/// where -120 was a figure that had to be looked up to be understood, and duly
/// was.
///
/// It costs a little resolution and nothing else. The taper spends knob `0..70`
/// on this segment either way, so a step down here is 1.2 dB rather than 0.86 —
/// in the stretch nobody rides a fader in. Nothing stored moves: a gain is
/// written down as a linear gain and not as a position, so the same fader
/// carries the same level across the change and only sits a hair differently on
/// its own scale.
pub const FADER_SILENCE_DB: f32 = -144.0;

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
    Step::new(0..70, FADER_SILENCE_DB..-60.0),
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
///
/// **The bottom of the travel is silence and the rest is one rule.** Every
/// segment interpolates linearly in decibels, so what is left of the special
/// cases is the one position that is not a level at all; see
/// [`FADER_SILENCE_DB`].
pub fn to_gain(knob: u32, steps: &[Step]) -> f32 {
    let knob = knob.clamp(0, FADER_MAX);

    let [first, .., last] = steps else {
        return 0.0;
    };

    if knob <= first.knob.start {
        return 0.0;
    }

    let db = 'db: {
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
    let [first, .., last] = steps else {
        return 0;
    };

    let db = gain.log10() * 20.0;

    if db.is_nan() {
        return 0;
    }

    // Anything at or under the bottom of the travel is the bottom of the travel.
    // Silence arrives here as `-inf`, which no arithmetic below would survive.
    if db <= first.db.start {
        return first.knob.start;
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
    use super::{
        FADER_MAX, FADER_SILENCE_DB, FADER_STEPS, FADER_UNITY, gain_to_slider, slider_to_gain,
        to_gain,
    };

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    /// **The bottom of the travel is a fade, not a cliff.**
    ///
    /// It approached silence logarithmically, so one step off the bottom was
    /// already -64 dB and the remaining sixty-nine steps of the segment covered
    /// the four decibels up to -60: what a hand found down there was a fader
    /// that did nothing at all until it hit the end and went quiet. Every
    /// segment is linear in decibels now, and this is the one that was not.
    #[test]
    fn the_bottom_of_the_travel_fades_rather_than_falling_off() {
        let db = |knob| to_gain(knob, FADER_STEPS).log10() * 20.0;

        // The end of the travel is silence itself rather than a very small
        // number, because a muted channel has to be muted.
        assert_eq!(to_gain(0, FADER_STEPS), 0.0);

        assert!(
            db(1) < FADER_SILENCE_DB + 2.0,
            "a step off silence is {} dB, and used to be -64",
            db(1)
        );

        // Half the segment is half its decibels, which is the whole of what
        // "linear" buys and the whole of what was missing.
        let half = (FADER_SILENCE_DB + -60.0) / 2.0;
        assert!(close(db(35).round(), half), "half way is {} dB", db(35));

        assert!(close(db(70).round(), -60.0), "the top is {} dB", db(70));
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
