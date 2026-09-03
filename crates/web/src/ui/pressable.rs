//! What a press is when the thing being pressed is an element of the page's own
//! vocabulary rather than a `<button>`. `<menu-item>` and `<toggle>` both look
//! like buttons and are not, so both borrow from here.

use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, KeyboardEvent};
use yew::{AttrValue, Callback};

/// Enter or space over a focused element presses it, which is the half of a
/// button an ordinary element does not come with. Pair it with `tabindex`, or
/// there is nothing to focus and this never runs.
///
/// **One callback for the whole page.** It captures nothing, and a `Callback`
/// compares by pointer - so a fresh one per render would leave every pressable
/// element's props unequal to the last frame's and redraw it for nothing.
pub(crate) fn press() -> Callback<KeyboardEvent> {
    thread_local! {
        static PRESS: Callback<KeyboardEvent> = made();
    }

    PRESS.with(Callback::clone)
}

fn made() -> Callback<KeyboardEvent> {
    Callback::from(|e: KeyboardEvent| {
        if !matches!(e.key().as_str(), "Enter" | " ") {
            return;
        }

        let Some(pressed) = e
            .target()
            .and_then(|target| target.dyn_into::<HtmlElement>().ok())
        else {
            return;
        };

        e.prevent_default();
        pressed.click();
    })
}

/// How `aria-pressed` spells a state, without allocating to say it.
pub(crate) fn said(on: bool) -> AttrValue {
    AttrValue::from(if on { "true" } else { "false" })
}
