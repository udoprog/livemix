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
