/// Put some text on the clipboard.
///
/// **Best effort and deliberately quiet.** Every caller here is offering a
/// convenience — a control's address for a bug report, the path of a take to
/// paste into an editor — and a browser that refuses the clipboard (which is
/// most of them over plain HTTP on a name that is not `localhost`) is not a
/// reason to raise an error at somebody who was mixing.
///
/// One function rather than one per surface, which is what it was: the control
/// surface's menu had its own copy, and the take menu wanting the same thing is
/// exactly how a private helper becomes two that drift.
pub(crate) fn copy(text: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };

    let _ = window.navigator().clipboard().write_text(text);
}
