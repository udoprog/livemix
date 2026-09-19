//! Where the hand goes when the thing holding it goes away.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, HtmlElement};

/// **Put the hand back on the first of `homes` still on the page, once the
/// page has settled**, if nothing else took it in the meantime. A field or a menu that held focus and is
/// taken off the page leaves it on the body, where no window's keys reach;
/// waiting a turn lets whatever replaced it -- an editor opened from a menu,
/// say -- take the hand first.
///
/// A folder hands it to its heading's toggle, which is drawn afresh when the
/// folder's own name field goes.
pub(crate) fn refocus_later(homes: Vec<Element>) {
    let Some(window) = web_sys::window() else {
        return;
    };

    let later = Closure::once_into_js(move || {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };

        let lost = match document.active_element() {
            None => true,
            Some(active) => document.body().is_some_and(|body| {
                let body: &Element = body.as_ref();
                *body == active
            }),
        };

        if !lost {
            return;
        }

        let Some(home) = homes.into_iter().find(|home| home.is_connected()) else {
            return;
        };

        let target = if home.matches(".folder").unwrap_or(false) {
            home.query_selector(".folder-toggle").ok().flatten()
        } else {
            Some(home)
        };

        if let Some(target) = target.and_then(|t| t.dyn_into::<HtmlElement>().ok()) {
            _ = target.focus();
        }
    });

    _ = window.set_timeout_with_callback(later.unchecked_ref());
}

/// Where the hand should go back to from `from`: the nearest folder or
/// focusable thing around it, and the focusable thing around that, for when
/// the first is itself taken away.
pub(crate) fn homes_of(from: &Element) -> Vec<Element> {
    let mut homes = Vec::new();

    if let Some(home) = from.closest(".folder, [tabindex]").ok().flatten() {
        if let Some(outer) = home
            .parent_element()
            .and_then(|parent| parent.closest("[tabindex]").ok().flatten())
        {
            homes.push(home);
            homes.push(outer);
        } else {
            homes.push(home);
        }
    }

    homes
}
