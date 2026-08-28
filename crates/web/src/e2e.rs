//! Which page the surface is showing, published as `data-page` on the document
//! body.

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
