use core::fmt;

use dsp::Unit;

/// **The fader's own travel is `api::fader`'s**, not this file's.
pub(crate) use api::fader::{FADER_MAX, FADER_STEPS, from_gain, to_gain};

/// Unity, where a fader snaps back to.
pub(crate) use api::fader::FADER_UNITY as UNARY;

/// Knob positions per decibel of trim, so a trim knob steps in tenths of a dB.
pub(crate) const TRIM_PER_DB: f32 = 10.0;

/// The trim knob's travel, in tenths of a decibel. Spans [`api::MIN_TRIM_DB`]
/// to [`api::MAX_TRIM_DB`], with unity at the centre detent of zero.
pub(crate) const TRIM_MIN: i32 = -240;

/// The top of the trim knob's travel. See [`TRIM_MIN`].
pub(crate) const TRIM_MAX: i32 = 240;

/// Map a trim knob position to a linear gain.
pub(crate) fn trim_to_gain(knob: i32) -> f32 {
    from_db(
        (knob.clamp(TRIM_MIN, TRIM_MAX) as f32 / TRIM_PER_DB)
            .clamp(api::MIN_TRIM_DB, api::MAX_TRIM_DB),
    )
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

struct Db(f32);

impl fmt::Display for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Both infinities, spelled the way `parse_position` reads them back. A
        // bare `is_infinite()` used to print `-∞` for either, which threw the
        // sign away on a value the travel now carries on purpose.
        match self.0 {
            db if db == f32::NEG_INFINITY => write!(f, "-∞"),
            db if db == f32::INFINITY => write!(f, "∞"),
            db => write!(f, "{db:.1}"),
        }
    }
}

/// A linear gain in decibels, as a number rather than as a label.
pub(crate) fn db(gain: f32) -> f32 {
    gain.log10() * 20.0
}

/// The way back: a level in decibels as the linear gain it is.
pub(crate) fn from_db(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// Coerce a value to db.
pub(crate) fn to_db(gain: f32) -> impl fmt::Display {
    Db(db(gain))
}

/// A fader reading typed back into the knob position that prints it: the
/// inverse of [`to_db`], through the travel [`to_gain`] describes.
///
/// **A reading is read the way it was printed.** The readout leaves the unit to
/// the column it stands in and prints a bare `-3.5`, and `-∞` at the bottom;
/// both read back, and so does the `-3.5 dB` a hand types out of habit, because
/// what strips the unit is the same [`param::parse_unit`] a plugin's field uses.
///
/// **Past an end is the end**, as a drag past the travel is and as a plugin's
/// field is. The clamp is in decibels rather than in positions so that a number
/// far past the top cannot reach the arithmetic in [`from_gain`] as an infinity.
///
/// [`param::parse_unit`]: crate::param::parse_unit
pub(crate) fn parse_position(typed: &str) -> Option<u32> {
    let top = db(to_gain(FADER_MAX, FADER_STEPS));

    let db = crate::param::parse_unit(Unit::Db, typed)?
        .clamp(api::fader::FADER_SILENCE_DB.min(top), top);

    Some(from_gain(from_db(db), FADER_STEPS).min(FADER_MAX))
}

#[test]
fn test_trim_knob_spans_the_api_range() {
    assert_eq!(TRIM_MIN, (api::MIN_TRIM_DB * TRIM_PER_DB) as i32);
    assert_eq!(TRIM_MAX, (api::MAX_TRIM_DB * TRIM_PER_DB) as i32);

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

/// What the readout prints is what the field takes back, at every position the
/// travel has. The two are the halves of one conversation: a reading that does
/// not read back as itself is a fader that walks whenever it is looked at.
#[test]
fn a_printed_reading_is_read_back_as_the_position_that_printed_it() {
    for knob in 0..=FADER_MAX {
        let printed = to_db(to_gain(knob, FADER_STEPS)).to_string();

        let back = parse_position(&printed);

        assert_eq!(
            back.map(|at| to_db(to_gain(at, FADER_STEPS)).to_string())
                .as_deref(),
            Some(printed.as_str()),
            "{knob} printed {printed:?} and read back as {back:?}"
        );
    }
}

/// **An infinite reading keeps its sign.** A single `is_infinite()` printed
/// `-∞` for both ends, so a positive infinity read back as silence — the one
/// direction a fader must never invent. No fader position reaches it, which is
/// why nothing caught it; `to_db` is reached by other things and the parse side
/// has named `∞` all along.
#[test]
fn an_infinite_reading_keeps_its_sign() {
    assert_eq!(to_db(0.0).to_string(), "-∞");
    assert_eq!(to_db(f32::INFINITY).to_string(), "∞");

    assert_eq!(parse_position(&to_db(0.0).to_string()), Some(0));
    assert_eq!(
        parse_position(&to_db(f32::INFINITY).to_string()),
        Some(FADER_MAX)
    );
}

/// **The unit is optional and either end is reachable by name.** A hand types
/// what it read, and what it read has no unit on it; a hand that writes the unit
/// anyway means the same thing.
#[test]
fn a_reading_takes_its_unit_and_both_infinities() {
    assert_eq!(parse_position("0.0"), Some(UNARY));
    assert_eq!(parse_position("0 dB"), Some(UNARY));
    assert_eq!(parse_position(" 0dB "), Some(UNARY));

    assert_eq!(parse_position("-∞"), Some(0));
    assert_eq!(parse_position("-∞ dB"), Some(0));
    assert_eq!(parse_position("∞"), Some(FADER_MAX));

    assert_eq!(parse_position("-3.5"), parse_position("-3.5 dB"));
    assert!(parse_position("-3.5").is_some_and(|at| at < UNARY));
}

/// **Past an end is the end**, and nothing on the way there reaches the travel's
/// arithmetic as an infinity.
#[test]
fn a_reading_past_an_end_lands_on_it() {
    assert_eq!(parse_position("1000 dB"), Some(FADER_MAX));
    assert_eq!(parse_position("-1000 dB"), Some(0));
    assert_eq!(parse_position("12"), Some(FADER_MAX));
    assert_eq!(parse_position("13"), Some(FADER_MAX));
}

/// Text a fader does not read as at all is refused, which is what the field
/// marks rather than takes.
#[test]
fn what_is_not_a_reading_at_all_is_refused() {
    assert_eq!(parse_position(""), None);
    assert_eq!(parse_position("   "), None);
    assert_eq!(parse_position("loud"), None);
    assert_eq!(parse_position("NaN"), None);
    assert_eq!(parse_position("5 ms"), None);
    assert_eq!(parse_position("-3.5 dB please"), None);
}
