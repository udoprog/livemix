/// Put some text on the clipboard.
pub(crate) fn copy(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };

    let _ = window.navigator().clipboard().write_text(text);
}
