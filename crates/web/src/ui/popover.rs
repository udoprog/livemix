//! Placing a fixed-position popover against whatever opened it.
//!
//! Shared by every popover in the application, so a menu and a help bubble are
//! clamped to the viewport in exactly the same way, and a change to how one is
//! kept on-screen is a change to how all of them are.

use web_sys::HtmlElement;

use crate::error::{CustomContext, Error, Message};

/// The distance a popover stands off the trigger it belongs to.
const GAP: f64 = 4.0;
/// How close to the edge of the viewport a popover may come.
const MARGIN: f64 = 8.0;

/// Position `popover` just below `anchor`, clamped to the viewport so it stays
/// on-screen without flipping to the far side. We measure the *actual* rendered
/// element rather than guessing its size, so wide layouts are placed correctly.
/// The coordinates are written into CSS custom properties, and the popover is
/// revealed only once positioned to avoid a first-frame flash in the top-left
/// corner.
pub(crate) fn place(anchor: &HtmlElement, popover: &HtmlElement) -> Result<(), Error> {
    let style = popover.style();

    style
        .set_property("visibility", "visible")
        .context(Message::PositioningMenu)?;

    let win = web_sys::window().context(Message::MissingWindow)?;

    let vw = win
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .context(Message::ReadingViewport)?;

    let vh = win
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .context(Message::ReadingViewport)?;

    let trig = anchor.get_bounding_client_rect();
    let m = popover.get_bounding_client_rect();

    // Line up with the trigger's left edge, then slide left only as much as
    // needed to keep the whole popover on-screen.
    let left = trig.left().min(vw - m.width() - MARGIN).max(MARGIN);

    // Prefer below the trigger; flip above if it would overflow the bottom.
    let top = if trig.bottom() + m.height() + GAP + MARGIN <= vh {
        trig.bottom() + GAP
    } else if trig.top() - m.height() - GAP >= MARGIN {
        trig.top() - m.height() - GAP
    } else {
        (vh - m.height() - MARGIN).max(MARGIN)
    };

    style
        .set_property("--pop-left", &format!("{left}px"))
        .context(Message::PositioningMenu)?;

    style
        .set_property("--pop-top", &format!("{top}px"))
        .context(Message::PositioningMenu)?;

    Ok(())
}
