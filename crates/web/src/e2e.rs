//! Which page the surface is showing, published as `data-page` on the document
//! body.
//!
//! **One thing sets this and nothing clears it**: a mix view that has rendered
//! everything it has says `page-mix`, and the attribute then stands until the
//! document is replaced. So it says *a mix view has rendered since this page
//! loaded*, which is not the same as *a mix view is showing now* - close the
//! last one and the attribute stays behind. A test reading it back is asking
//! the first question.

/// Record that `page` has rendered everything it has.
pub(crate) fn page(page: &str) {
    let Some(body) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.body())
    else {
        return;
    };

    _ = body.set_attribute("data-page", page);
}
