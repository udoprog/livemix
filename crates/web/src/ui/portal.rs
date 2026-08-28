//! Where a popover is drawn, as opposed to where it is written.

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
    pub(crate) fn draw(&self, content: Html) -> Html {
        match self.host.clone() {
            Some(host) => create_portal(content, host),
            None => content,
        }
    }
}
