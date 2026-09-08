//! Which page the surface is showing, published as `data-page` on the document
//! body.
//!
//! **The attribute stands for as long as something is showing that page, and
//! goes when the last of them does.** A view claims it by holding a [`Showing`]
//! and lets it go by dropping one, so the reading answers *a page is on screen
//! now* rather than *a page was on screen once*. It used to answer the second:
//! one call set the attribute on every render and nothing ever cleared it, so
//! closing the last mix view left `page-mix` behind, and a test reading it back
//! agreed with a page that was no longer there.
//!
//! **One page is showing at a time**, which is what the count below assumes:
//! there is one page in the surface and every reader asks for it. A second
//! would need a count each, and conflating the two here would put the attribute
//! back to answering the wrong question.

use std::cell::Cell;

thread_local! {
    /// How many live views are showing the page, and which page that is. Zero
    /// is no attribute at all rather than an attribute nobody is standing
    /// behind.
    static SHOWING: Cell<Option<(&'static str, usize)>> = const { Cell::new(None) };
}

/// **A page that is on screen for as long as this is held.** Whoever renders
/// the page holds one and drops it when it goes, which is what keeps the
/// attribute honest without anything having to remember to clear it.
pub(crate) struct Showing {
    page: &'static str,
}

impl Drop for Showing {
    fn drop(&mut self) {
        let Some((page, count)) = SHOWING.get() else {
            return;
        };

        if page != self.page {
            return;
        }

        let count = count.saturating_sub(1);

        SHOWING.set((count > 0).then_some((page, count)));

        if count > 0 {
            return;
        }

        let Some(body) = body() else {
            return;
        };

        if body.get_attribute("data-page").as_deref() == Some(page) {
            _ = body.remove_attribute("data-page");
        }
    }
}

/// Say that `page` has rendered everything it has, until the token goes.
pub(crate) fn showing(page: &'static str) -> Showing {
    let held = match SHOWING.get() {
        Some((held, count)) if held == page => Some((page, count + 1)),
        _ => Some((page, 1)),
    };

    SHOWING.set(held);

    if let Some(body) = body() {
        _ = body.set_attribute("data-page", page);
    }

    Showing { page }
}

/// The document's body, where there is a document to have one.
fn body() -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.body())
}
