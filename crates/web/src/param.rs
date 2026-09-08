//! What a plugin parameter is worth, as a position, and as it reads on screen.

use dsp::{ParamDesc, Setting, Unit};

/// How many steps a continuous parameter's slider has. Fine enough that a drag
/// feels smooth on a frequency control spanning three decades.
pub(crate) const STEPS: f64 = 1200.0;

/// The share of a deep gain slider's travel spent below [`dsp::DEEP_CUT_DB`].
pub(crate) const DEEP_SHARE: f64 = 0.25;

/// Whether this parameter reaches so far below zero that a slider linear in
/// decibels would spend most of its travel on cuts nobody dials in by ear.
pub(crate) fn is_deep_db(param: &ParamDesc) -> bool {
    matches!(param.unit, Unit::Db) && param.max_f32() > 0.0 && param.min_f32() < dsp::DEEP_CUT_DB
}

/// A parameter's value as a slider position.
pub(crate) fn to_slider(param: &ParamDesc, value: f32) -> f64 {
    let (min, max, value) = (param.min_f32() as f64, param.max_f32() as f64, value as f64);

    let fraction = if matches!(param.unit, Unit::Hz) && min > 0.0 && max > min {
        (value.max(min) / min).ln() / (max / min).ln()
    } else if is_deep_db(param) {
        let deep = dsp::DEEP_CUT_DB as f64;

        if value <= deep {
            DEEP_SHARE * (value - min) / (deep - min)
        } else {
            DEEP_SHARE + (1.0 - DEEP_SHARE) * (value - deep) / (max - deep)
        }
    } else if max > min {
        (value - min) / (max - min)
    } else {
        0.0
    };

    (fraction.clamp(0.0, 1.0) * STEPS).round()
}

/// A slider position back to a parameter's value. The inverse of [`to_slider`].
pub(crate) fn from_slider(param: &ParamDesc, position: f64) -> f32 {
    let (min, max) = (param.min_f32() as f64, param.max_f32() as f64);
    let fraction = (position / STEPS).clamp(0.0, 1.0);

    let value = if matches!(param.unit, Unit::Hz) && min > 0.0 && max > min {
        min * (max / min).powf(fraction)
    } else if is_deep_db(param) {
        let deep = dsp::DEEP_CUT_DB as f64;

        if fraction <= DEEP_SHARE {
            min + (deep - min) * fraction / DEEP_SHARE
        } else {
            deep + (max - deep) * (fraction - DEEP_SHARE) / (1.0 - DEEP_SHARE)
        }
    } else {
        min + (max - min) * fraction
    };

    value as f32
}

/// A value rounded to the decimals the branch under a boundary prints it with.
///
/// **A scale boundary is decided on the number that will be printed, not on the
/// one being held.** `999.6` is below 1000 and prints as `1000 Hz` at zero
/// decimals; that reads back as 1000, which is not below 1000 and reprints as
/// `1.00 kHz`. A drag that lands in the window flickers between two spellings of
/// one value across a single edit. Rounding first puts a value on the side of
/// the boundary its own text lands on, so the second printing agrees with the
/// first. `a_scale_boundary_prints_what_it_reads_back_as` walks all four seams.
fn rounded(value: f32, decimals: i32) -> f32 {
    let scale = 10f32.powi(decimals);
    (value * scale).round() / scale
}

/// A parameter's value, as it should read on screen.
pub(crate) fn format_value(param: &ParamDesc, value: f32) -> String {
    match param.unit {
        Unit::Bool => if value >= 0.5 { "on" } else { "off" }.to_owned(),
        Unit::Count => format!("{value:.0}"),
        Unit::Semitones => format!("{value:.0} st"),
        Unit::Choice(names) => names
            .get(value.round().max(0.0) as usize)
            .copied()
            .unwrap_or("-")
            .to_owned(),
        Unit::Hz if rounded(value, 0) >= 1000.0 => format!("{:.2} kHz", value / 1000.0),
        Unit::Hz => format!("{value:.0} Hz"),
        Unit::Ratio if rounded(value, 1) >= dsp::INFINITE_RATIO => "∞:1".to_owned(),
        Unit::Ratio => format!("{value:.1}:1"),
        Unit::Ms if rounded(value, 1) < 10.0 => format!("{value:.1} ms"),
        Unit::Ms => format!("{value:.0} ms"),
        Unit::Q => format!("Q {value:.2}"),
        Unit::Percent => format!("{value:.0} %"),
        // Signed, because which way the shift goes is the whole of what this
        // control says and a bare 0 reads as unset rather than as unshifted.
        Unit::Cents => format!("{value:+.0} cents"),
        Unit::Db if rounded(value, 1) <= dsp::SILENCE_DB => "-∞ dB".to_owned(),
        Unit::Db if rounded(value, 1) >= -dsp::SILENCE_DB => "∞ dB".to_owned(),
        Unit::Db => format!("{value:.1} dB"),
    }
}

/// A reading typed back into the value it stands for, as the kind of thing the
/// parameter is. The inverse of [`format_value`], and it has to be that rather
/// than merely a number reader: what a hand types is what it just read off the
/// row, unit and all.
///
/// **A number past an end is clamped rather than refused.** Every other gesture
/// the control takes clamps — a drag past the travel, `End`, a wheel run into
/// the stop — and a typed number is one more way to drive the same slider, so
/// refusing it would make the field the odd one out. Nothing is lost quietly:
/// the knob lands on the stop and the row reprints the value that was actually
/// taken. What is refused is text this parameter does not read as at all, which
/// is a different thing from asking for more than there is.
pub(crate) fn parse_setting(param: &ParamDesc, typed: &str) -> Option<Setting> {
    let value = parse_unit(param.unit, typed)?;

    Some(match param.unit {
        Unit::Count | Unit::Semitones => {
            Setting::Int((value.round() as i64).clamp(param.min_i64(), param.max_i64()))
        }
        _ => Setting::Real(value.clamp(param.min_f32(), param.max_f32())),
    })
}

/// What a typed reading is worth before any ends are put on it. A switch and a
/// list of names are not typed into, so neither reads as anything.
///
/// **The unit rather than the parameter**, because a reading printed in a unit
/// is read back in it whether or not a plugin printed it: a strip's fader reads
/// in decibels and has no [`ParamDesc`] to describe it. See [`crate::gain`].
pub(crate) fn parse_unit(unit: Unit, typed: &str) -> Option<f32> {
    let typed = typed.trim();

    match unit {
        Unit::Bool | Unit::Choice(..) => None,
        // The one unit printed in two scales, so it is read in two: what a row
        // says in kilohertz has to be typeable back as it stands.
        Unit::Hz => match without_suffix(typed, "khz") {
            Some(rest) => Some(number(rest)? * 1000.0),
            None => number(without_suffix(typed, "hz").unwrap_or(typed)),
        },
        Unit::Q => number(without_prefix(typed, "q").unwrap_or(typed)),
        unit => number(without_suffix(typed, unit.suffix().trim()).unwrap_or(typed)),
    }
}

/// `text` with `mark` taken off its end, ignoring case, or nothing where it does
/// not end there.
fn without_suffix<'a>(text: &'a str, mark: &str) -> Option<&'a str> {
    if mark.is_empty() {
        return Some(text);
    }

    let at = text.len().checked_sub(mark.len())?;
    let (head, tail) = (text.get(..at)?, text.get(at..)?);
    tail.eq_ignore_ascii_case(mark).then_some(head)
}

/// The same, at the front: `Q` is the one unit written before its number.
fn without_prefix<'a>(text: &'a str, mark: &str) -> Option<&'a str> {
    let (head, tail) = (text.get(..mark.len())?, text.get(mark.len()..)?);
    head.eq_ignore_ascii_case(mark).then_some(tail)
}

/// The number a stripped reading is, where `∞` is one: it is what both ends of
/// a range print as, so it is what they have to read back as. The end it stands
/// for is put on by the clamp rather than named here.
fn number(text: &str) -> Option<f32> {
    let text = text.trim();

    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text).trim_start();

    if unsigned == "∞" {
        return Some(match text.starts_with('-') {
            true => f32::NEG_INFINITY,
            false => f32::INFINITY,
        });
    }

    let value = text.parse::<f32>().ok()?;
    (!value.is_nan()).then_some(value)
}

/// How many whole steps this parameter's travel has.
pub(crate) fn steps(param: &ParamDesc) -> i32 {
    match param.unit {
        Unit::Bool => 1,
        Unit::Choice(names) => names.len().saturating_sub(1) as i32,
        Unit::Count | Unit::Semitones => (param.max_i64() - param.min_i64()) as i32,
        _ => STEPS as i32,
    }
}

/// Where a value sits along [`steps`].
pub(crate) fn position_of(param: &ParamDesc, value: f32) -> i32 {
    match param.unit {
        Unit::Bool => i32::from(value >= 0.5),
        Unit::Choice(_) | Unit::Count | Unit::Semitones => (value - param.min_f32()).round() as i32,
        _ => to_slider(param, value) as i32,
    }
}

/// A position back to a value, as the kind of thing the parameter is. This is
/// what a controller writes through, so a switch it moves arrives as a
/// switch rather than as a number rounded back into one.
pub(crate) fn setting_at(param: &ParamDesc, position: i32) -> Setting {
    match param.unit {
        Unit::Bool => Setting::Bool(position != 0),
        Unit::Choice(_) | Unit::Count | Unit::Semitones => {
            Setting::Int(param.min_i64().saturating_add(i64::from(position)))
        }
        _ => Setting::Real(from_slider(param, f64::from(position))),
    }
}

/// A position back to a value. The inverse of [`position_of`].
pub(crate) fn value_at(param: &ParamDesc, position: i32) -> f32 {
    match param.unit {
        Unit::Bool => f32::from(u8::from(position != 0)),
        Unit::Choice(_) | Unit::Count | Unit::Semitones => param.min_f32() + position as f32,
        _ => from_slider(param, f64::from(position)),
    }
}

/// A readable name for a parameter key.
pub(crate) fn label_of(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);

    for part in key.split('.') {
        if !out.is_empty() {
            out.push(' ');
        }

        for ch in part.chars() {
            match ch {
                '-' => out.push(' '),
                '[' => out.push(' '),
                ']' => {}
                ch => out.push(ch),
            }
        }
    }

    let mut chars = out.chars();

    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => out,
    }
}

#[cfg(test)]
mod tests {
    use api::PluginKind;
    use dsp::{ParamDesc, Setting, Unit, compressor, descriptor, eq, expander};

    use super::{
        DEEP_SHARE, STEPS, format_value, from_slider, is_deep_db, label_of, parse_setting,
        to_slider,
    };

    fn param(kind: PluginKind, index: usize) -> &'static ParamDesc {
        &descriptor(kind).params[index]
    }

    /// What a parse came to, as one number, so a test can say what it expected
    /// without saying which kind of thing the parameter stores.
    fn read(param: &ParamDesc, typed: &str) -> Option<f32> {
        match parse_setting(param, typed)? {
            Setting::Real(value) => Some(value),
            Setting::Int(value) => Some(value as f32),
            Setting::Bool(_) => None,
        }
    }

    #[test]
    fn a_slider_position_survives_the_round_trip() {
        for &kind in PluginKind::ALL {
            for p in descriptor(kind).params {
                if p.unit.is_discrete() {
                    continue;
                }

                for step in 0..=STEPS as u32 {
                    let position = f64::from(step);
                    let value = from_slider(p, position);
                    assert_eq!(
                        to_slider(p, value),
                        position,
                        "{} at {position} became {value}",
                        p.key
                    );
                }
            }
        }
    }

    /// A gain deep enough to need the taper, which no shipped parameter is: the
    /// equalizer's gains stop at a symmetric ±24 dB, well above the line, and a
    /// threshold runs up to zero rather than past it.
    const DEEP: ParamDesc = ParamDesc {
        key: "deep.gain",
        range: dsp::Range::Real {
            min: dsp::SILENCE_DB,
            max: 24.0,
            default: 0.0,
        },
        unit: Unit::Db,
    };

    #[test]
    fn only_a_bipolar_gain_that_reaches_silence_is_tapered() {
        assert!(is_deep_db(&DEEP));

        assert!(!is_deep_db(param(PluginKind::Eq, eq::OUTPUT_GAIN)));
        assert!(!is_deep_db(param(
            PluginKind::Eq,
            eq::band(0, eq::BAND_GAIN)
        )));

        assert!(!is_deep_db(param(
            PluginKind::Compressor,
            compressor::THRESHOLD
        )));
        assert!(!is_deep_db(param(PluginKind::Compressor, compressor::KNEE)));
        assert!(!is_deep_db(param(
            PluginKind::Compressor,
            compressor::RATIO
        )));
    }

    #[test]
    fn a_tapered_gain_keeps_its_useful_region_at_full_resolution() {
        let p = &DEEP;

        assert_eq!(to_slider(p, dsp::DEEP_CUT_DB), DEEP_SHARE * STEPS);
        assert_eq!(from_slider(p, 0.0), p.min_f32());
        assert_eq!(from_slider(p, STEPS), p.max_f32());

        assert_ne!(to_slider(p, 0.0), to_slider(p, 1.0));
        assert_ne!(to_slider(p, 0.0), to_slider(p, -1.0));
    }

    /// An untapered gain is linear from end to end, and both ends read as the
    /// number they are: only a value that has actually reached the silence floor
    /// reads as gone.
    #[test]
    fn the_bottom_of_a_gain_reads_as_its_value() {
        let p = param(PluginKind::Eq, eq::OUTPUT_GAIN);
        assert_eq!(format_value(p, p.min_f32()), "-24.0 dB");
        assert_eq!(format_value(p, 0.0), "0.0 dB");
        assert_eq!(format_value(&DEEP, dsp::SILENCE_DB), "-∞ dB");
    }

    /// **Both ends of an expander read as infinite, and neither is a number
    /// somebody would rather see.** Its range reaches the floor `from_db` gives
    /// exactly zero at, so the gate shuts rather than leaving a trickle — `144.0
    /// dB` is that said in a way that invites the question of whether a little
    /// more would do it. Its ratio is the one past every ratio there is, which
    /// nothing stores: it is what the row reads while the switch beside it is
    /// on.
    #[test]
    fn what_takes_a_signal_away_entirely_reads_as_infinite() {
        let range = param(PluginKind::Expander, expander::RANGE);
        assert_eq!(format_value(range, range.max_f32()), "∞ dB");
        assert_eq!(format_value(range, 40.0), "40.0 dB");

        let ratio = param(PluginKind::Expander, expander::RATIO);
        assert_eq!(format_value(ratio, dsp::INFINITE_RATIO), "∞:1");
        assert_eq!(format_value(ratio, ratio.max_f32()), "20.0:1");
        assert_eq!(format_value(ratio, ratio.default_f32()), "2.0:1");
    }

    #[test]
    fn bend_range_reads_in_semitones_and_keeps_whole_steps() {
        let p = param(PluginKind::Synth, dsp::synth::BEND_RANGE);
        assert_eq!(p.unit, Unit::Semitones);
        assert!(p.unit.is_discrete());
        assert_eq!(format_value(p, 2.0), "2 st");
        assert_eq!(parse_setting(p, "12 st"), Some(Setting::Int(12)));
        assert_eq!(parse_setting(p, "2.6 ST"), Some(Setting::Int(3)));
        assert_eq!(parse_setting(p, "2"), Some(Setting::Int(2)));
        assert_eq!(parse_setting(p, "2 cents"), None);
        assert_eq!(parse_setting(p, "-1 st"), Some(Setting::Int(p.min_i64())));
        assert_eq!(parse_setting(p, "999 st"), Some(Setting::Int(p.max_i64())));
        assert_eq!(super::steps(p), (p.max_i64() - p.min_i64()) as i32);

        for value in p.min_i64()..=p.max_i64() {
            let position = super::position_of(p, value as f32);
            assert_eq!(position, (value - p.min_i64()) as i32);
            assert_eq!(super::setting_at(p, position), Setting::Int(value));
            assert_eq!(super::value_at(p, position), value as f32);
            assert_eq!(
                parse_setting(p, &format_value(p, value as f32)),
                Some(Setting::Int(value))
            );
        }
    }

    #[test]
    fn pitch_notes_read_in_semitones_and_keep_signed_whole_steps() {
        let p = param(PluginKind::Pitch, dsp::pitch::NOTES);
        assert_eq!(p.unit, Unit::Semitones);
        assert!(p.unit.is_discrete());
        assert_eq!(format_value(p, -12.0), "-12 st");
        assert_eq!(format_value(p, 0.0), "0 st");
        assert_eq!(parse_setting(p, "-2.6 ST"), Some(Setting::Int(-3)));
        assert_eq!(parse_setting(p, "-999 st"), Some(Setting::Int(p.min_i64())));
        assert_eq!(parse_setting(p, "999 st"), Some(Setting::Int(p.max_i64())));
        assert_eq!(super::steps(p), (p.max_i64() - p.min_i64()) as i32);

        for value in p.min_i64()..=p.max_i64() {
            let position = super::position_of(p, value as f32);
            assert_eq!(position, (value - p.min_i64()) as i32);
            assert_eq!(super::setting_at(p, position), Setting::Int(value));
            assert_eq!(super::value_at(p, position), value as f32);
            assert_eq!(
                parse_setting(p, &format_value(p, value as f32)),
                Some(Setting::Int(value))
            );
        }
    }

    /// A parameter of one unit, wide enough that nothing a test types lands on
    /// an end by accident.
    const fn real(unit: Unit, min: f32, max: f32) -> ParamDesc {
        ParamDesc {
            key: "typed",
            range: dsp::Range::Real {
                min,
                max,
                default: min,
            },
            unit,
        }
    }

    /// **A reading is typed back the way it was printed**, unit and all, and a
    /// bare number is taken as the unit the row is already in. This is what a
    /// hand does: it reads `1.20 kHz` off the row and types `1.20 kHz` back.
    #[test]
    fn a_reading_is_read_back_the_way_it_was_printed() {
        let hz = real(Unit::Hz, 20.0, 20_000.0);
        assert_eq!(read(&hz, "440 Hz"), Some(440.0));
        assert_eq!(read(&hz, "440"), Some(440.0));
        assert_eq!(read(&hz, "1.20 kHz"), Some(1200.0));
        assert_eq!(read(&hz, "1.2khz"), Some(1200.0));

        let db = real(Unit::Db, -24.0, 24.0);
        assert_eq!(read(&db, "-6.0 dB"), Some(-6.0));
        assert_eq!(read(&db, "-6"), Some(-6.0));
        assert_eq!(read(&db, "3.5db"), Some(3.5));

        let ratio = real(Unit::Ratio, 1.0, 20.0);
        assert_eq!(read(&ratio, "4.0:1"), Some(4.0));
        assert_eq!(read(&ratio, "4"), Some(4.0));

        let ms = real(Unit::Ms, 0.1, 500.0);
        assert_eq!(read(&ms, "5.0 ms"), Some(5.0));
        assert_eq!(read(&ms, "120 ms"), Some(120.0));

        let q = real(Unit::Q, 0.1, 18.0);
        assert_eq!(read(&q, "Q 0.71"), Some(0.71));
        assert_eq!(read(&q, "0.71"), Some(0.71));

        let percent = real(Unit::Percent, 0.0, 100.0);
        assert_eq!(read(&percent, "50 %"), Some(50.0));

        let cents = real(Unit::Cents, -1200.0, 1200.0);
        assert_eq!(read(&cents, "+12 cents"), Some(12.0));
        assert_eq!(read(&cents, "-12 cents"), Some(-12.0));

        let count = ParamDesc {
            key: "typed",
            range: dsp::Range::Int {
                min: 1,
                max: 8,
                default: 1,
            },
            unit: Unit::Count,
        };

        assert_eq!(read(&count, "5"), Some(5.0));
        assert_eq!(parse_setting(&count, "5"), Some(Setting::Int(5)));
    }

    /// **What the row prints, typed back, prints the same.** The reading and the
    /// field are two halves of one conversation, and every unit has to hold it.
    #[test]
    fn every_printed_reading_survives_being_typed_back() {
        for &kind in PluginKind::ALL {
            for p in descriptor(kind).params {
                if matches!(p.unit, Unit::Bool | Unit::Choice(..)) {
                    continue;
                }

                for share in [0.0, 0.2, 0.5, 0.8, 1.0] {
                    let (min, max) = (p.min_f32(), p.max_f32());

                    let value = match p.unit {
                        Unit::Count | Unit::Semitones => (min + (max - min) * share).round(),
                        _ => min + (max - min) * share,
                    };

                    let printed = format_value(p, value);

                    let Some(back) = read(p, &printed) else {
                        panic!("{} prints {printed:?} and reads nothing back", p.key);
                    };

                    assert_eq!(
                        format_value(p, back),
                        printed,
                        "{} printed {printed:?} and read back as {back}",
                        p.key
                    );
                }
            }
        }
    }

    /// **A number past an end is the end**, exactly as a drag past the travel
    /// is. `∞` is the same answer said the way the row says it, which is the
    /// only way to type back what a range that reaches the floor reads as.
    #[test]
    fn a_number_past_an_end_lands_on_it() {
        let db = real(Unit::Db, -24.0, 24.0);
        assert_eq!(read(&db, "60 dB"), Some(24.0));
        assert_eq!(read(&db, "-60 dB"), Some(-24.0));
        assert_eq!(read(&db, "∞ dB"), Some(24.0));
        assert_eq!(read(&db, "-∞ dB"), Some(-24.0));

        let range = param(PluginKind::Expander, expander::RANGE);
        assert_eq!(read(range, "∞ dB"), Some(range.max_f32()));
        assert_eq!(format_value(range, read(range, "∞ dB").unwrap()), "∞ dB");
    }

    /// **Text this parameter does not read as at all is refused**, which is what
    /// the field marks. A unit belonging to some other row is refused with it: a
    /// millisecond typed into a frequency is a mistake worth showing rather than
    /// a number to take the digits out of.
    #[test]
    fn what_is_not_a_reading_at_all_is_refused() {
        let hz = real(Unit::Hz, 20.0, 20_000.0);

        assert_eq!(read(&hz, ""), None);
        assert_eq!(read(&hz, "   "), None);
        assert_eq!(read(&hz, "loud"), None);
        assert_eq!(read(&hz, "5 ms"), None);
        assert_eq!(read(&hz, "440 Hz please"), None);
        assert_eq!(read(&hz, "NaN"), None);

        let q = real(Unit::Q, 0.1, 18.0);
        assert_eq!(read(&q, "Q"), None);

        let ratio = real(Unit::Ratio, 1.0, 20.0);
        assert_eq!(read(&ratio, "4:2"), None);
    }

    /// **A switch and a list of names are not typed into**: the row draws a
    /// press and a picker for them, and there is no reading beside either that
    /// a number would mean anything to.
    #[test]
    fn a_control_that_is_not_a_slider_reads_nothing_back() {
        let bool = ParamDesc {
            key: "typed",
            range: dsp::Range::Bool { default: false },
            unit: Unit::Bool,
        };

        assert_eq!(parse_setting(&bool, "on"), None);
        assert_eq!(parse_setting(&bool, "1"), None);

        let choice = ParamDesc {
            key: "typed",
            range: dsp::Range::Int {
                min: 0,
                max: 1,
                default: 0,
            },
            unit: Unit::Choice(&["peak", "rms"]),
        };

        assert_eq!(parse_setting(&choice, "rms"), None);
        assert_eq!(parse_setting(&choice, "1"), None);
    }

    /// **A reading has to print as what it reads back as**, at every value and
    /// not only at the ones a shipped parameter samples. Where a unit changes
    /// scale it prints one side of the boundary rounded, and a value close
    /// enough underneath prints as the boundary itself: `999.6` printed
    /// `1000 Hz`, which read back as 1000 and reprinted as `1.00 kHz`. Nothing
    /// ships a parameter that lands there, so the sweep above stayed green
    /// while a drag through the window made the readout flicker between two
    /// spellings across one edit.
    ///
    /// Walked rather than sampled, because the fault is only ever in the last
    /// fraction below a seam.
    #[test]
    fn a_scale_boundary_prints_what_it_reads_back_as() {
        fn desc(unit: Unit) -> ParamDesc {
            ParamDesc {
                key: "seam",
                range: dsp::Range::Real {
                    min: f32::MIN,
                    max: f32::MAX,
                    default: 0.0,
                },
                unit,
            }
        }

        // Every seam in `format_value`, walked from a little under to a little
        // over in steps finer than the coarsest side prints.
        let seams = [
            (Unit::Hz, 1000.0f32, 0.01f32),
            (Unit::Ms, 10.0, 0.001),
            (Unit::Ratio, dsp::INFINITE_RATIO, 0.001),
            (Unit::Db, dsp::SILENCE_DB, 0.001),
            (Unit::Db, -dsp::SILENCE_DB, 0.001),
        ];

        for (unit, boundary, step) in seams {
            let p = desc(unit);

            for n in -200..=200 {
                let value = boundary + n as f32 * step;

                let printed = format_value(&p, value);

                let back = super::parse_unit(unit, &printed).unwrap_or_else(|| {
                    panic!("{unit:?} printed {printed:?}, which reads as nothing")
                });

                assert_eq!(
                    format_value(&p, back),
                    printed,
                    "{unit:?} at {value} printed {printed:?}, which read back as \
                     {back} and reprinted differently"
                );
            }
        }
    }

    /// The punctuation a key is stored with is what makes the label, so a key
    /// standing for one of a run reads as that one rather than as an index.
    #[test]
    fn a_key_reads_back_as_a_phrase() {
        assert_eq!(label_of("band[0].gain"), "Band 0 gain");
        assert_eq!(label_of("stereo-link"), "Stereo link");
        assert_eq!(label_of("mix"), "Mix");
        assert_eq!(label_of(""), "");
    }
}
