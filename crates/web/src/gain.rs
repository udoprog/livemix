use core::f32::consts;
use core::fmt;
use core::ops::Range;

const SEG1_TAPER: f32 = 1.0;

pub(crate) static SLIDER_STEPS: &[Step] = &[
    Step::new(0..70, f32::NEG_INFINITY..-60.0),
    Step::new(70..290, -60.0..-30.0),
    Step::new(290..530, -30.0..-10.0),
    Step::new(530..760, -10.0..0.0),
    Step::new(760..1000, 0.0..10.0),
];

pub(crate) static UNARY: u32 = 760;

pub(crate) struct Step {
    knob: Range<u32>,
    db: Range<f32>,
}

impl Step {
    #[inline]
    pub(crate) const fn new(knob: Range<u32>, db: Range<f32>) -> Self {
        Self { knob, db }
    }
}

/// Map integer knob positions to gain.
pub(crate) fn to_gain(knob: u32, steps: &[Step]) -> f32 {
    let knob = knob.clamp(0, 1000);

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

    let value = if db.is_infinite() {
        0.0
    } else {
        10.0_f32.powf(db / 20.0)
    };

    value
}

struct Db(f32);

impl fmt::Display for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_infinite() {
            write!(f, "-∞")
        } else {
            write!(f, "{:.1}", self.0)
        }
    }
}

/// Coerce a value to db.
pub(crate) fn to_db(gain: f32) -> impl fmt::Display {
    Db(gain.log10() * 20.0)
}

/// Map integer knob positions to gain.
pub(crate) fn from_gain(gain: f32, steps: &[Step]) -> u32 {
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

#[test]
fn test_gain() {
    for n in 0..=1000 {
        let gain = crate::gain::to_gain(n, &crate::gain::SLIDER_STEPS);
        let knob = crate::gain::from_gain(gain, &crate::gain::SLIDER_STEPS);
        assert_eq!(n, knob);
    }
}
