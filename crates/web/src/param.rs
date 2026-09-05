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

/// A parameter's value, as it should read on screen.
pub(crate) fn format_value(param: &ParamDesc, value: f32) -> String {
    match param.unit {
        Unit::Bool => if value >= 0.5 { "on" } else { "off" }.to_owned(),
        Unit::Count => format!("{value:.0}"),
        Unit::Choice(names) => names
            .get(value.round().max(0.0) as usize)
            .copied()
            .unwrap_or("-")
            .to_owned(),
        Unit::Hz if value >= 1000.0 => format!("{:.2} kHz", value / 1000.0),
        Unit::Hz => format!("{value:.0} Hz"),
        Unit::Ratio if value >= dsp::INFINITE_RATIO => "∞:1".to_owned(),
        Unit::Ratio => format!("{value:.1}:1"),
        Unit::Ms if value < 10.0 => format!("{value:.1} ms"),
        Unit::Ms => format!("{value:.0} ms"),
        Unit::Q => format!("Q {value:.2}"),
        Unit::Percent => format!("{value:.0} %"),
        // Signed, because which way the shift goes is the whole of what this
        // control says and a bare 0 reads as unset rather than as unshifted.
        Unit::Cents => format!("{value:+.0} cents"),
        Unit::Db if value <= dsp::SILENCE_DB => "-∞ dB".to_owned(),
        Unit::Db if value >= -dsp::SILENCE_DB => "∞ dB".to_owned(),
        Unit::Db => format!("{value:.1} dB"),
    }
}

/// How many whole steps this parameter's travel has.
pub(crate) fn steps(param: &ParamDesc) -> i32 {
    match param.unit {
        Unit::Bool => 1,
        Unit::Choice(names) => names.len().saturating_sub(1) as i32,
        Unit::Count => (param.max_i64() - param.min_i64()) as i32,
        _ => STEPS as i32,
    }
}

/// Where a value sits along [`steps`].
pub(crate) fn position_of(param: &ParamDesc, value: f32) -> i32 {
    match param.unit {
        Unit::Bool => i32::from(value >= 0.5),
        Unit::Choice(_) | Unit::Count => (value - param.min_f32()).round() as i32,
        _ => to_slider(param, value) as i32,
    }
}

/// A position back to a value, as the kind of thing the parameter is. This is
/// what a control surface writes through, so a switch it moves arrives as a
/// switch rather than as a number rounded back into one.
pub(crate) fn setting_at(param: &ParamDesc, position: i32) -> Setting {
    match param.unit {
        Unit::Bool => Setting::Bool(position != 0),
        Unit::Choice(_) | Unit::Count => {
            Setting::Int(param.min_i64().saturating_add(i64::from(position)))
        }
        _ => Setting::Real(from_slider(param, f64::from(position))),
    }
}

/// A position back to a value. The inverse of [`position_of`].
pub(crate) fn value_at(param: &ParamDesc, position: i32) -> f32 {
    match param.unit {
        Unit::Bool => f32::from(u8::from(position != 0)),
        Unit::Choice(_) | Unit::Count => param.min_f32() + position as f32,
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
    use dsp::{ParamDesc, Unit, compressor, descriptor, eq, expander};

    use super::{DEEP_SHARE, STEPS, format_value, from_slider, is_deep_db, label_of, to_slider};

    fn param(kind: PluginKind, index: usize) -> &'static ParamDesc {
        &descriptor(kind).params[index]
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
