use core::f32::consts;
use core::fmt;
use core::ops::Range;

const SEG1_TAPER: f32 = 1.0;

/// How a strip's fader maps its travel onto decibels: fine where a fader is
/// ridden and coarse down towards silence.
pub(crate) static FADER_STEPS: &[Step] = &[
    Step::new(0..70, f32::NEG_INFINITY..-60.0),
    Step::new(70..290, -60.0..-30.0),
    Step::new(290..530, -30.0..-10.0),
    Step::new(530..760, -10.0..0.0),
    Step::new(760..1000, 0.0..10.0),
];

pub(crate) static UNARY: u32 = 760;

/// The top of a fader's travel: where [`FADER_STEPS`] ends.
///
/// Stated once because more than one thing needs it — the range element the
/// strip drives, and anything reading a fader position back as a fraction of its
/// throw. Two numbers saying how long the travel is would be one of them left
/// behind the first time the table is relaid.
pub(crate) const FADER_MAX: u32 = 1000;

/// Knob positions per decibel of trim, so a trim knob steps in tenths of a dB.
pub(crate) const TRIM_PER_DB: f32 = 10.0;

/// The trim knob's travel, in tenths of a decibel. Spans [`api::MIN_TRIM_DB`]
/// to [`api::MAX_TRIM_DB`], with unity at the centre detent of zero.
pub(crate) const TRIM_MIN: i32 = -240;

/// The top of the trim knob's travel. See [`TRIM_MIN`].
pub(crate) const TRIM_MAX: i32 = 240;

/// Map a trim knob position to a linear gain.
///
/// Unlike a fader, a trim is linear in decibels across its whole travel: it is a
/// correction of a fixed number of dB, and never reaches for silence.
pub(crate) fn trim_to_gain(knob: i32) -> f32 {
    let db = (knob.clamp(TRIM_MIN, TRIM_MAX) as f32 / TRIM_PER_DB)
        .clamp(api::MIN_TRIM_DB, api::MAX_TRIM_DB);
    10.0f32.powf(db / 20.0)
}

/// Map a linear trim gain back to its knob position.
pub(crate) fn trim_from_gain(trim: f32) -> i32 {
    let db = trim.log10() * 20.0;

    if db.is_nan() {
        return 0;
    }

    (db * TRIM_PER_DB)
        .round()
        .clamp(TRIM_MIN as f32, TRIM_MAX as f32) as i32
}

/// Knob positions per unit of balance, so a balance knob has a hundred steps
/// from centre to either side.
pub(crate) const BALANCE_PER_UNIT: f32 = 100.0;

/// The left end of a balance knob's travel, matching [`api::MIN_BALANCE`].
pub(crate) const BALANCE_MIN: i32 = -100;

/// The right end of a balance knob's travel, matching [`api::MAX_BALANCE`].
pub(crate) const BALANCE_MAX: i32 = 100;

/// Map a balance knob position to a balance.
pub(crate) fn balance_to_value(knob: i32) -> f32 {
    knob.clamp(BALANCE_MIN, BALANCE_MAX) as f32 / BALANCE_PER_UNIT
}

/// Map a balance back to its knob position.
pub(crate) fn balance_from_value(balance: f32) -> i32 {
    if balance.is_nan() {
        return 0;
    }

    (balance * BALANCE_PER_UNIT)
        .round()
        .clamp(BALANCE_MIN as f32, BALANCE_MAX as f32) as i32
}

/// Render a balance knob position the way a mixer labels one: `C` at the
/// centre, and the distance travelled towards a side otherwise.
pub(crate) fn to_balance_label(knob: i32) -> impl fmt::Display {
    BalanceLabel(knob)
}

struct BalanceLabel(i32);

impl fmt::Display for BalanceLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => write!(f, "C"),
            knob if knob < 0 => write!(f, "L{}", -knob),
            knob => write!(f, "R{knob}"),
        }
    }
}

/// Coerce a trim knob position to db, signed so a boost reads as one.
pub(crate) fn to_trim_db(knob: i32) -> impl fmt::Display {
    TrimDb(knob)
}

struct TrimDb(i32);

impl fmt::Display for TrimDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let db = self.0 as f32 / TRIM_PER_DB;
        write!(f, "{db:+.1}")
    }
}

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

    if db.is_infinite() {
        0.0
    } else {
        10.0_f32.powf(db / 20.0)
    }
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
fn test_trim_knob_spans_the_api_range() {
    assert_eq!(TRIM_MIN, (api::MIN_TRIM_DB * TRIM_PER_DB) as i32);
    assert_eq!(TRIM_MAX, (api::MAX_TRIM_DB * TRIM_PER_DB) as i32);

    // The ends of the travel are the gains the server clamps to, so a knob at
    // either extreme survives the round trip untouched.
    //
    // Compared relatively rather than to a fixed epsilon: the constants in `api`
    // are the conversion written out, because a `powf` cannot be a `const fn`,
    // and at a gain of ~16 one f32 step is already larger than an absolute 1e-6.
    // A fixed epsilon there would be asserting that two spellings of the same
    // number round to the same bits, which is not what this is about.
    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() <= b.abs() * 4.0 * f32::EPSILON
    }

    assert!(close(trim_to_gain(TRIM_MIN), api::MIN_TRIM));
    assert!(close(trim_to_gain(TRIM_MAX), api::MAX_TRIM));
    assert_eq!(trim_to_gain(0), 1.0);
}

#[test]
fn test_trim() {
    for n in TRIM_MIN..=TRIM_MAX {
        assert_eq!(n, trim_from_gain(trim_to_gain(n)));
    }
}

#[test]
fn test_gain() {
    for n in 0..=1000 {
        let gain = crate::gain::to_gain(n, crate::gain::FADER_STEPS);
        let knob = crate::gain::from_gain(gain, crate::gain::FADER_STEPS);
        assert_eq!(n, knob);
    }
}
