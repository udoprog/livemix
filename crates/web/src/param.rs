//! What a plugin parameter is worth, as a position, and as it reads on screen.
//!
//! A parameter is a float with a range and a unit, and every surface that offers
//! one has to answer the same three questions about it: where along its travel
//! this value sits, what value a position on that travel means, and what to
//! print beside it. Those answers live here rather than beside any one of the
//! surfaces asking, because a parameter drawn as a slider in the effects window
//! and as a knob on a control surface is the *same* parameter: the two reading
//! differently is the drift `plugin_curve` exists to prevent from the other
//! direction, where a curve is evaluated with the very functions the audio
//! backend runs.
//!
//! The mappings are not linear, and that is the point of having them in one
//! place. A frequency moves logarithmically because that is how it is heard; a
//! bipolar gain reaching down to silence is split, so its deep tail cannot crowd
//! out the region the control is actually used in.

use dsp::{ParamDesc, Unit};

/// How many steps a continuous parameter's slider has. Fine enough that a drag
/// feels smooth on a frequency control spanning three decades.
pub(crate) const STEPS: f64 = 1000.0;

/// The share of a deep gain slider's travel spent below [`dsp::DEEP_CUT_DB`].
///
/// Everything under that line is one gesture, taking the band, the output or
/// the makeup out of circuit entirely, so it needs enough travel to be
/// reachable and no more. The rest of the slider keeps the resolution it had
/// when the range stopped at -24 dB.
pub(crate) const DEEP_SHARE: f64 = 0.25;

/// Whether this parameter reaches so far below zero that a slider linear in
/// decibels would spend most of its travel on cuts nobody dials in by ear.
///
/// Only a *bipolar* gain qualifies. A threshold runs from silence up to zero
/// and is used across its whole span, so it stays linear, which is also how
/// every other compressor's threshold behaves.
pub(crate) fn is_deep_db(param: &ParamDesc) -> bool {
    matches!(param.unit, Unit::Db) && param.max > 0.0 && param.min < dsp::DEEP_CUT_DB
}

/// A parameter's value as a slider position.
///
/// Frequencies move logarithmically, because that is how they are heard and how
/// the analyzer they are drawn over lays them out. A gain that reaches down to
/// silence is split in two, so its deep tail cannot crowd out the region the
/// control is actually used in. Everything else is linear.
pub(crate) fn to_slider(param: &ParamDesc, value: f32) -> f64 {
    let (min, max, value) = (param.min as f64, param.max as f64, value as f64);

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
    let (min, max) = (param.min as f64, param.max as f64);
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
        // No slope left is a step, which is a gate and not a very steep
        // expander; see `dsp::INFINITE_RATIO`. Nothing *stores* this — the
        // expander's gate is a switch of its own — but the row reading beside
        // that switch is this same function asked what the ratio now is.
        Unit::Ratio if value >= dsp::INFINITE_RATIO => "∞:1".to_owned(),
        Unit::Ratio => format!("{value:.1}:1"),
        Unit::Ms if value < 10.0 => format!("{value:.1} ms"),
        Unit::Ms => format!("{value:.0} ms"),
        Unit::Q => format!("Q {value:.2}"),
        Unit::Percent => format!("{value:.0} %"),
        // **Both ends of what a decibel can say.** At the bottom of a gain's
        // travel the signal is gone rather than very quiet; a *depth* as deep as
        // that floor is one that takes the signal away entirely, which is an
        // expander's range shutting rather than leaving a trickle. Reading
        // either as a number invites the question of whether a little more would
        // do it.
        Unit::Db if value <= dsp::SILENCE_DB => "-∞ dB".to_owned(),
        Unit::Db if value >= -dsp::SILENCE_DB => "∞ dB".to_owned(),
        Unit::Db => format!("{value:.1} dB"),
    }
}

/// How many whole steps this parameter's travel has.
///
/// [`to_slider`] and [`from_slider`] answer for the continuous ones; a
/// parameter that counts things, picks from a list or is simply on or off has a
/// travel of its own and no business being interpolated to a thousandth. The
/// three below generalize the pair above to every unit, and they are what both
/// the resolver and a knob's own readout go through — a control and the label
/// under it disagreeing about the same position is the one bug this shape makes
/// impossible.
pub(crate) fn steps(param: &ParamDesc) -> i32 {
    match param.unit {
        Unit::Bool => 1,
        Unit::Choice(names) => names.len().saturating_sub(1) as i32,
        Unit::Count => (param.max - param.min) as i32,
        _ => STEPS as i32,
    }
}

/// Where a value sits along [`steps`].
pub(crate) fn position_of(param: &ParamDesc, value: f32) -> i32 {
    match param.unit {
        Unit::Bool => i32::from(value >= 0.5),
        Unit::Choice(_) | Unit::Count => (value - param.min).round() as i32,
        _ => to_slider(param, value) as i32,
    }
}

/// A position back to a value. The inverse of [`position_of`].
pub(crate) fn value_at(param: &ParamDesc, position: i32) -> f32 {
    match param.unit {
        Unit::Bool => f32::from(u8::from(position != 0)),
        Unit::Choice(_) | Unit::Count => param.min + position as f32,
        _ => from_slider(param, f64::from(position)),
    }
}

/// A readable name for a parameter key.
///
/// The keys are structured for storage, `band[0].gain`, and that structure is
/// exactly what makes a good label once the punctuation is turned back into
/// words.
pub(crate) fn label_of(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);

    for part in key.split('.') {
        if !out.is_empty() {
            out.push(' ');
        }

        for ch in part.chars() {
            match ch {
                '_' => out.push(' '),
                '[' => out.push(' '),
                ']' => {}
                ch => out.push(ch),
            }
        }
    }

    // Only the first letter is capitalized: these read as phrases, not titles.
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
        min: dsp::SILENCE_DB,
        max: 24.0,
        default: 0.0,
        unit: Unit::Db,
    };

    #[test]
    fn only_a_bipolar_gain_that_reaches_silence_is_tapered() {
        assert!(is_deep_db(&DEEP));

        // The equalizer's gains are dialled across the whole of their span, so
        // they stay linear: nothing below the deep line to keep out of the way.
        assert!(!is_deep_db(param(PluginKind::Eq, eq::OUTPUT_GAIN)));
        assert!(!is_deep_db(param(
            PluginKind::Eq,
            eq::band(0, eq::BAND_GAIN)
        )));

        // A threshold runs from silence up to zero and is dialled across its
        // whole span, so it stays linear like every other console's.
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

        // Unity sits where the deep tail leaves off plus its share of what
        // remains, not at 120/144 of the travel.
        assert_eq!(to_slider(p, dsp::DEEP_CUT_DB), DEEP_SHARE * STEPS);
        assert_eq!(from_slider(p, 0.0), p.min);
        assert_eq!(from_slider(p, STEPS), p.max);

        // A decibel either side of unity is still a distinct position, which is
        // the whole point of not spending the slider on the tail.
        assert_ne!(to_slider(p, 0.0), to_slider(p, 1.0));
        assert_ne!(to_slider(p, 0.0), to_slider(p, -1.0));
    }

    /// An untapered gain is linear from end to end, and both ends read as the
    /// number they are: only a value that has actually reached the silence floor
    /// reads as gone.
    #[test]
    fn the_bottom_of_a_gain_reads_as_its_value() {
        let p = param(PluginKind::Eq, eq::OUTPUT_GAIN);
        assert_eq!(format_value(p, p.min), "-24.0 dB");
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
        assert_eq!(format_value(range, range.max), "∞ dB");
        assert_eq!(format_value(range, 40.0), "40.0 dB");

        let ratio = param(PluginKind::Expander, expander::RATIO);
        assert_eq!(format_value(ratio, dsp::INFINITE_RATIO), "∞:1");
        assert_eq!(format_value(ratio, ratio.max), "20.0:1");
        assert_eq!(format_value(ratio, ratio.default), "2.0:1");
    }

    /// The punctuation a key is stored with is what makes the label, so a key
    /// standing for one of a run reads as that one rather than as an index.
    #[test]
    fn a_key_reads_back_as_a_phrase() {
        assert_eq!(label_of("band[0].gain"), "Band 0 gain");
        assert_eq!(label_of("stereo_link"), "Stereo link");
        assert_eq!(label_of("mix"), "Mix");
        assert_eq!(label_of(""), "");
    }
}
