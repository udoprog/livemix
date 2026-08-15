//! Whether a key press is the application's to act on.
//!
//! Every keyboard shortcut here is unaimed — it is listened for on the document,
//! because a shortcut that only worked while something particular had focus is a
//! shortcut you have to aim. Which means every one of them has to answer the
//! same question first: **is somebody typing?** Space is the transport in the
//! mixer and a space in a channel's name, and Delete removes a take and a
//! character.
//!
//! One answer rather than one per listener, because the list of things that
//! count as typing is exactly the sort that gets extended in one place and not
//! the others.

use wasm_bindgen::JsCast;
use web_sys::{Element, EventTarget, HtmlElement};

/// Whether the press landed in something being typed into.
///
/// A field, a text area, a select, or anything the page has made editable. The
/// last is not a formality: a `contenteditable` is what a rich text field is,
/// and it reports none of the tag names above.
pub(crate) fn is_typing(target: Option<EventTarget>) -> bool {
    let Some(element) = target.and_then(|target| target.dyn_into::<Element>().ok()) else {
        return false;
    };

    matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
        || element
            .dyn_into::<HtmlElement>()
            .is_ok_and(|element| element.is_content_editable())
}
