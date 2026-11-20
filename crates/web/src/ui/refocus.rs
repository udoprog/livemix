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
    refocus_later_with(move || homes);
}

/// The same, with `homes` asked for once the page has settled rather than
/// now: an anchor that is a component's element is rebuilt by the render
/// that takes the menu away, and only its new element is on the page.
pub(crate) fn refocus_later_with(homes: impl FnOnce() -> Vec<Element> + 'static) {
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

        let Some(home) = homes().into_iter().find(|home| home.is_connected()) else {
            return;
        };

        let target = if home.matches(".livemix-folder").unwrap_or(false) {
            home.query_selector(".livemix-folder-toggle").ok().flatten()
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

    if let Some(home) = from.closest(".livemix-folder, [tabindex]").ok().flatten() {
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

/// **Move the hand along a list of items the way a file manager does**:
/// up and down a row at a time, Home and End to either end, and left from an
/// item to the heading of the folder it is in. Every item carries `data-row`
/// and the list around them carries `data-rows`; a folder that is closed
/// draws none of its items, so they are passed over.
///
/// Answers whether the key was one of these, arriving at an item, so the
/// caller can keep it from doing anything else.
pub(crate) fn walk_rows(event: &web_sys::KeyboardEvent) -> bool {
    let Some(from) = at_item(event) else {
        return false;
    };

    let key = event.key();

    let target = if key == "ArrowLeft" {
        if from.matches(".livemix-folder-toggle").unwrap_or(false) {
            return false;
        }

        from.closest(".livemix-folder")
            .ok()
            .flatten()
            .and_then(|folder| {
                folder
                    .query_selector(".livemix-folder-toggle")
                    .ok()
                    .flatten()
            })
    } else {
        let Some(rows) = from
            .closest("[data-rows]")
            .ok()
            .flatten()
            .and_then(|list| list.query_selector_all("[data-row]").ok())
        else {
            return false;
        };

        // A row a page keeps but does not draw, such as a folder's own heading
        // where that folder is the one being shown, cannot take the keyboard.
        let rows = (0..rows.length())
            .filter_map(|n| rows.item(n))
            .filter_map(|row| row.dyn_into::<Element>().ok())
            .filter(|row| {
                row.dyn_ref::<HtmlElement>()
                    .is_some_and(|row| row.offset_parent().is_some())
            })
            .collect::<Vec<_>>();

        let at = rows.iter().position(|row| *row == from);

        let to = match (key.as_str(), at) {
            ("ArrowDown", Some(at)) => at + 1,
            ("ArrowUp", Some(at)) if at > 0 => at - 1,
            ("ArrowUp", _) => return true,
            ("Home", _) => 0,
            ("End", _) => rows.len().saturating_sub(1),
            _ => return false,
        };

        rows.get(to).cloned()
    };

    if let Some(target) = target.and_then(|t| t.dyn_into::<HtmlElement>().ok()) {
        _ = target.focus();
    }

    true
}

/// The item a key arrived at, when it arrived at the item itself rather than
/// at a control inside it, which answers its own keys.
pub(crate) fn at_item(event: &web_sys::KeyboardEvent) -> Option<Element> {
    event
        .target()
        .and_then(|target| target.dyn_into::<Element>().ok())
        .filter(|target| target.matches("[data-row]").unwrap_or(false))
}

/// What the item holding the hand names itself by, read off `attr`: which
/// item an arrow key has just moved to.
pub(crate) fn focused_item(attr: &str) -> Option<String> {
    web_sys::window()?
        .document()?
        .active_element()?
        .get_attribute(attr)
}

/// **Give the hand to the item a press landed in**, so the list's own keys
/// -- the arrows, Escape, Ctrl+A -- reach it: they answer the item, not a
/// button inside it, and a press on a button in some browsers leaves the hand
/// on the button or nowhere at all.
pub(crate) fn hold_item(target: Option<web_sys::EventTarget>) {
    let item = target
        .and_then(|target| target.dyn_into::<Element>().ok())
        .and_then(|target| target.closest("[data-row]").ok().flatten())
        .and_then(|item| item.dyn_into::<HtmlElement>().ok());

    if let Some(item) = item {
        _ = item.focus();
    }
}

/// **Follow an item that moved** to wherever it is drawn now: filing an item
/// draws it afresh under its new folder, and the hand it had, or that the
/// page had lost to the body, goes with it. Nothing happens when the hand is
/// somewhere else on purpose.
pub(crate) fn follow_item(root: &Element, selector: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    let free = match document.active_element() {
        None => true,
        Some(active) => {
            let node: &web_sys::Node = active.as_ref();
            document.body().is_some_and(|body| {
                let body: &Element = body.as_ref();
                *body == active
            }) || root.contains(Some(node))
        }
    };

    if !free {
        return;
    }

    if let Some(item) = root
        .query_selector(selector)
        .ok()
        .flatten()
        .and_then(|item| item.dyn_into::<HtmlElement>().ok())
    {
        _ = item.focus();
    }
}

/// Where the hand goes once the folder on screen changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Landing {
    /// Onto the first row drawn in the folder entered, or the up press when
    /// it has none.
    Inside,
    /// Onto the heading of the named folder, the one just left.
    Back(String),
}

/// **Put the hand where a file manager would once the folder on screen has
/// changed**: `list` holds the rows and `up` names the press that goes to the
/// parent. Nothing happens when the hand is somewhere else on purpose.
pub(crate) fn land(root: &Element, list: &str, up: &str, landing: &Landing) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };

    let free = match document.active_element() {
        None => true,
        Some(active) => {
            let node: &web_sys::Node = active.as_ref();
            document.body().is_some_and(|body| {
                let body: &Element = body.as_ref();
                *body == active
            }) || root.contains(Some(node))
        }
    };

    if !free {
        return;
    }

    let drawn = |element: &Element| {
        element
            .dyn_ref::<HtmlElement>()
            .is_some_and(|element| element.offset_parent().is_some())
    };

    let all = |selector: &str| {
        root.query_selector_all(selector)
            .ok()
            .map(|found| {
                (0..found.length())
                    .filter_map(|n| found.item(n))
                    .filter_map(|node| node.dyn_into::<Element>().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };

    let back = match landing {
        Landing::Inside => None,
        Landing::Back(folder) => all(&format!("{list} .livemix-folder"))
            .into_iter()
            .find(|element| element.get_attribute("data-folder").as_deref() == Some(folder))
            .and_then(|element| {
                element
                    .query_selector(".livemix-folder-toggle")
                    .ok()
                    .flatten()
            })
            .filter(drawn),
    };

    let target = back
        .or_else(|| all(&format!("{list} [data-row]")).into_iter().find(drawn))
        .or_else(|| root.query_selector(up).ok().flatten());

    if let Some(target) = target.and_then(|t| t.dyn_into::<HtmlElement>().ok()) {
        _ = target.focus();
    }
}
