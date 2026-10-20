//! An instant on the server, read in the reader's own zone.

use wasm_bindgen::JsValue;
use yew::prelude::*;

/// **A moment as a date and time, in the reader's own zone.** `epoch_ms == 0`
/// is the caller's own "nothing recorded yet", not the epoch itself -- a
/// recording or a set-aside take made before the field existed reads as
/// unknown rather than as 1970.
pub(crate) fn when(epoch_ms: u64, unknown: impl Into<AttrValue>) -> String {
    if epoch_ms == 0 {
        return unknown.into().to_string();
    }

    let date = js_sys::Date::new(&JsValue::from_f64(epoch_ms as f64));

    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date(),
        date.get_hours(),
        date.get_minutes(),
    )
}

/// How much of a moment a narrow column shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Short {
    /// Today: the time alone.
    Time { hour: u32, minute: u32 },
    /// This year: the month and the day.
    Day { month: u32, day: u32 },
    /// Before this year: the month and the year.
    Month { month: u32, year: u32 },
}

/// A moment's parts in the reader's own zone: year, month from 1, day.
type Date = (u32, u32, u32);

fn shorten(at: Date, hour: u32, minute: u32, today: Date) -> Short {
    let (year, month, day) = at;

    if at == today {
        Short::Time { hour, minute }
    } else if year == today.0 {
        Short::Day { month, day }
    } else {
        Short::Month { month, year }
    }
}

fn local(epoch_ms: f64) -> (Date, u32, u32) {
    let date = js_sys::Date::new(&JsValue::from_f64(epoch_ms));
    let parts = (date.get_full_year(), date.get_month() + 1, date.get_date());

    (parts, date.get_hours(), date.get_minutes())
}

/// **A moment as short as a list column can hold it**, in the reader's own
/// zone: the time when it is today, the day when it is this year, and the
/// month and year before that. The whole moment goes in the column's
/// tooltip, from [`when`].
pub(crate) fn when_short(epoch_ms: u64, l10n: &crate::l10n::Phrases) -> String {
    use crate::l10n::{Value, args};

    if epoch_ms == 0 {
        return String::new();
    }

    let (at, hour, minute) = local(epoch_ms as f64);
    let (today, _, _) = local(js_sys::Date::now());

    match shorten(at, hour, minute, today) {
        Short::Time { hour, minute } => format!("{hour:02}:{minute:02}"),
        Short::Day { month, day } => l10n.msg(
            "moment-day",
            &args([("month", Value::from(month)), ("day", Value::from(day))]),
        ),
        Short::Month { month, year } => l10n.msg(
            "moment-month",
            &args([("month", Value::from(month)), ("year", Value::from(year))]),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{Short, shorten};

    /// **A short moment says as much as it needs to**: the time today, the
    /// day this year, and the month and year before that.
    #[test]
    fn a_short_moment_says_as_much_as_it_needs_to() {
        let today = (2026, 10, 20);

        assert_eq!(
            shorten((2026, 10, 20), 9, 5, today),
            Short::Time { hour: 9, minute: 5 }
        );
        assert_eq!(
            shorten((2026, 10, 19), 23, 59, today),
            Short::Day { month: 10, day: 19 }
        );
        assert_eq!(
            shorten((2026, 1, 2), 0, 0, today),
            Short::Day { month: 1, day: 2 }
        );
        assert_eq!(
            shorten((2025, 12, 31), 23, 59, today),
            Short::Month {
                month: 12,
                year: 2025
            }
        );
    }
}
