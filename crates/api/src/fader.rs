//! How a strip's fader maps its travel onto a linear gain.

use core::ops::Range;

/// Where a fader gives up and calls it silence.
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
pub static FADER_STEPS: &[Step] = &[
    Step::new(0..200, FADER_SILENCE_DB..-72.0),
    Step::new(200..400, -72.0..-48.0),
    Step::new(400..800, -48.0..-12.0),
    Step::new(800..1000, -12.0..0.0),
    Step::new(1000..1200, 0.0..12.0),
];

/// Where unity sits on that travel. What a fader snaps back to, and what a
/// desktop slider showing "100%" has to mean if the two are to agree.
pub const FADER_UNITY: u32 = 1000;

/// The top of a fader's travel: where [`FADER_STEPS`] ends.
pub const FADER_MAX: u32 = 1200;

/// Map an integer knob position to a linear gain.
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

/// The top of a desktop slider. `1.0` is unity, the way a desktop reads "100%",
/// and the slider goes past it as far as the fader's travel goes past unity.
pub const SLIDER_MAX: f64 = FADER_MAX as f64 / FADER_UNITY as f64;

/// A fader position as a desktop slider holds it, in `0.0..=SLIDER_MAX`.
pub fn gain_to_slider(gain: f32) -> f64 {
    f64::from(from_gain(gain, FADER_STEPS).min(FADER_MAX)) / f64::from(FADER_UNITY)
}

/// And back: what a slider dragged to `position` asks the fader to be.
pub fn slider_to_gain(position: f64) -> f32 {
    let knob = (position.clamp(0.0, SLIDER_MAX) * f64::from(FADER_UNITY)).round() as u32;
    to_gain(knob, FADER_STEPS)
}

#[cfg(test)]
mod tests {
    use super::{
        FADER_MAX, FADER_SILENCE_DB, FADER_STEPS, SLIDER_MAX, gain_to_slider, slider_to_gain,
        to_gain,
    };

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    /// **The bottom of the travel is a fade, not a cliff.**
    #[test]
    fn the_bottom_of_the_travel_fades_rather_than_falling_off() {
        let db = |knob| to_gain(knob, FADER_STEPS).log10() * 20.0;

        assert_eq!(to_gain(0, FADER_STEPS), 0.0);

        assert!(
            db(1) < FADER_SILENCE_DB + 2.0,
            "a step off silence is {} dB",
            db(1)
        );

        let half = (FADER_SILENCE_DB + -72.0) / 2.0;
        assert!(close(db(100).round(), half), "half way is {} dB", db(100));

        assert!(close(db(200).round(), -72.0), "the top is {} dB", db(200));
    }

    /// The two ends and the detent, which are the three positions anything
    /// reading this has an opinion about.
    #[test]
    fn a_slider_agrees_with_the_fader_at_the_places_that_are_named() {
        assert_eq!(slider_to_gain(0.0), 0.0);
        assert!(close(slider_to_gain(1.0), 1.0));
        assert_eq!(gain_to_slider(1.0), 1.0);
        assert!(close(
            slider_to_gain(SLIDER_MAX),
            to_gain(FADER_MAX, FADER_STEPS)
        ));
        assert_eq!(gain_to_slider(to_gain(FADER_MAX, FADER_STEPS)), SLIDER_MAX);
    }

    /// **A round trip lands where it started.** This is the whole reason the
    /// curve is shared: a panel that reads a position, hands it back and moves
    /// the channel is a volume slider that drifts every time it is looked at.
    #[test]
    fn a_slider_position_survives_the_round_trip() {
        for step in 0..=24 {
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
        assert_eq!(slider_to_gain(2.0), slider_to_gain(SLIDER_MAX));
        assert_eq!(gain_to_slider(0.0), 0.0);
    }
}
