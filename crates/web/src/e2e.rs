//! Which page the surface is showing, published as `data-page` on the document
//! body.
//!
//! This exists for the browser tests, which have to tell a page that has
//! finished rendering from one still catching up.
//!
//! Only the mixer writes it. It used to be written by the routing and graph
//! views as well, which was fine while those were pages and exactly one of them
//! was on screen; now they are windows, several can be up at once, and whichever
//! rendered last would be claiming to be the page. What is left is a document
//! attribute that means what it says: the surface is up and has the state it was
//! given. It is deliberately ordinary
//! DOM state rather than a side channel into the application: there is no global
//! object to install, nothing extra to ship to anyone who is not running the
//! tests, and what a test reads is the same thing devtools shows.
//!
//! Nothing else is *announced*. A window states which window it is on
//! `data-window` (`ui::window`), but that is a fact about the element rather
//! than a report from the application: it is written wherever a window is drawn,
//! by the same identity the render is keyed on, and it says what is on screen at
//! the moment it is read.
//!
//! Waiting for a *response* used to be announced here
//! too, which put a line of test scaffolding in every request handler in the
//! application and a string format on every websocket response. The tests retry
//! their assertions instead, which waits on the result being asserted rather
//! than on a proxy for it.

/// Record that `page` has rendered everything it has.
pub(crate) fn page(page: &str) {
    let Some(body) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.body())
    else {
        return;
    };

    // Nothing in the application reads this back, so failing to write it is not
    // worth reporting anywhere.
    _ = body.set_attribute("data-page", page);
}
