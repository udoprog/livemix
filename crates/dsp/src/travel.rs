//! **Where a parameter sits along a control's travel.** Shared by the browser,
//! which draws the travel, and the server, which moves a parameter when a
//! controller mapped to it does, so both agree on what a position means.

use crate::{ParamDesc, Setting, Unit};

/// How many steps a continuous parameter's slider has. Fine enough that a drag
/// feels smooth on a frequency control spanning three decades.
pub const STEPS: f64 = 1200.0;

/// The share of a deep gain slider's travel spent below [`crate::DEEP_CUT_DB`].
pub const DEEP_SHARE: f64 = 0.25;

/// Whether this parameter reaches so far below zero that a slider linear in
/// decibels would spend most of its travel on cuts nobody dials in by ear.
pub fn is_deep_db(param: &ParamDesc) -> bool {
    matches!(param.unit, Unit::Db) && param.max_f32() > 0.0 && param.min_f32() < crate::DEEP_CUT_DB
}

/// A parameter's value as a slider position.
pub fn to_slider(param: &ParamDesc, value: f32) -> f64 {
    let (min, max, value) = (param.min_f32() as f64, param.max_f32() as f64, value as f64);

    let fraction = if matches!(param.unit, Unit::Hz) && min > 0.0 && max > min {
        (value.max(min) / min).ln() / (max / min).ln()
    } else if is_deep_db(param) {
        let deep = crate::DEEP_CUT_DB as f64;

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
pub fn from_slider(param: &ParamDesc, position: f64) -> f32 {
    let (min, max) = (param.min_f32() as f64, param.max_f32() as f64);
    let fraction = (position / STEPS).clamp(0.0, 1.0);

    let value = if matches!(param.unit, Unit::Hz) && min > 0.0 && max > min {
        min * (max / min).powf(fraction)
    } else if is_deep_db(param) {
        let deep = crate::DEEP_CUT_DB as f64;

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

/// How many whole steps this parameter's travel has.
pub fn steps(param: &ParamDesc) -> i32 {
    match param.unit {
        Unit::Bool => 1,
        Unit::Choice(names) => names.len().saturating_sub(1) as i32,
        Unit::Count | Unit::Semitones => (param.max_i64() - param.min_i64()) as i32,
        _ => STEPS as i32,
    }
}

/// Where a value sits along [`steps`].
pub fn position_of(param: &ParamDesc, value: f32) -> i32 {
    match param.unit {
        Unit::Bool => i32::from(value >= 0.5),
        Unit::Choice(_) | Unit::Count | Unit::Semitones => (value - param.min_f32()).round() as i32,
        _ => to_slider(param, value) as i32,
    }
}

/// A position back to a value, as the kind of thing the parameter is. This is
/// what a controller writes through, so a switch it moves arrives as a
/// switch rather than as a number rounded back into one.
pub fn setting_at(param: &ParamDesc, position: i32) -> Setting {
    match param.unit {
        Unit::Bool => Setting::Bool(position != 0),
        Unit::Choice(_) | Unit::Count | Unit::Semitones => {
            Setting::Int(param.min_i64().saturating_add(i64::from(position)))
        }
        _ => Setting::Real(from_slider(param, f64::from(position))),
    }
}

/// A position back to a value. The inverse of [`position_of`].
pub fn value_at(param: &ParamDesc, position: i32) -> f32 {
    match param.unit {
        Unit::Bool => f32::from(u8::from(position != 0)),
        Unit::Choice(_) | Unit::Count | Unit::Semitones => param.min_f32() + position as f32,
        _ => from_slider(param, f64::from(position)),
    }
}
