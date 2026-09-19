//! Work put off until the page has finished what it is doing now.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use yew::Callback;

/// **Call `callback` once, `millis` from now.** For work a burst of events
/// would otherwise do once per event: the first event arms it and the rest
/// find it armed.
pub(crate) fn later(millis: i32, callback: Callback<()>) {
    let Some(window) = web_sys::window() else {
        callback.emit(());
        return;
    };

    let call = Closure::once_into_js(move || callback.emit(()));

    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(call.unchecked_ref(), millis)
        .is_err()
    {
        tracing::warn!("Could not put work off until later");
    }
}
