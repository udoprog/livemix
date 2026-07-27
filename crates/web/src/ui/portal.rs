//! Where a popover is drawn, as opposed to where it is written.
//!
//! `position: fixed` escapes an ancestor's *overflow*, but not its **stacking
//! context** — and a floating window is one, having both a position and a
//! `z-index`. A menu opened from inside a window was therefore painted within
//! that window, so any other window in front of it covered the menu too, however
//! high the menu's own `z-index` was.
//!
//! Every popover is therefore rendered into one host near the root of the
//! document, through a Yew portal. It arrives by context rather than each
//! popover reaching for `document.body` itself, so that where popovers land is
//! one decision in one place: pointing them at a dedicated overlay element
//! instead is then a change here and nowhere else. It also means a popover
//! cannot quietly disagree with its neighbours about the answer.
//!
//! A portal moves where a node is *painted*, not where it sits in the component
//! tree, so contexts still reach whatever is inside one.

use web_sys::Element;
use yew::prelude::*;

/// The element every popover is drawn into.
#[derive(Clone, PartialEq)]
pub(crate) struct PortalHost {
    host: Option<Element>,
}

impl PortalHost {
    /// The document body, which is what the application is mounted into and so
    /// is always there by the time anything can be opened.
    pub(crate) fn body() -> Self {
        Self {
            host: web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.body())
                .map(Element::from),
        }
    }

    /// Draw `content` in the host.
    ///
    /// Drawn in place if there is somehow no host: a popover in the wrong
    /// stacking order is still a popover, where none at all is a control that
    /// does nothing.
    pub(crate) fn draw(&self, content: Html) -> Html {
        match self.host.clone() {
            Some(host) => create_portal(content, host),
            None => content,
        }
    }
}
