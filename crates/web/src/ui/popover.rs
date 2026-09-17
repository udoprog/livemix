//! Placing a fixed-position popover against whatever opened it.

use web_sys::HtmlElement;

use crate::error::{CustomContext, Error, Message};

/// The distance a popover stands off the trigger it belongs to.
const GAP: f64 = 4.0;
/// How close to the edge of whatever holds it a popover may come.
const MARGIN: f64 = 8.0;
/// A window, which is what holds a popover raised from inside one.
const WINDOW: &str = ".window";

/// The edges a popover is kept inside, in viewport coordinates, which is what
/// `position: fixed` is measured in whatever the popover is held by.
struct Bounds {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Bounds {
    fn width(&self) -> f64 {
        self.right - self.left
    }
}

/// The whole viewport, which is what holds a popover standing for the desk
/// rather than for anything inside one window.
fn viewport() -> Result<Bounds, Error> {
    let win = web_sys::window().context(Message::MissingWindow)?;

    let right = win
        .inner_width()
        .ok()
        .and_then(|v| v.as_f64())
        .context(Message::ReadingViewport)?;

    let bottom = win
        .inner_height()
        .ok()
        .and_then(|v| v.as_f64())
        .context(Message::ReadingViewport)?;

    Ok(Bounds {
        left: 0.0,
        top: 0.0,
        right,
        bottom,
    })
}

/// The window `anchor` stands in, when it stands in one at all.
fn window_of(anchor: &HtmlElement) -> Option<Bounds> {
    let rect = anchor
        .closest(WINDOW)
        .ok()
        .flatten()?
        .get_bounding_client_rect();

    Some(Bounds {
        left: rect.left(),
        top: rect.top(),
        right: rect.right(),
        bottom: rect.bottom(),
    })
}

/// Position `popover` just below `anchor`, clamped to the viewport so it stays
/// on-screen without flipping to the far side.
pub(crate) fn place(anchor: &HtmlElement, popover: &HtmlElement) -> Result<(), Error> {
    place_within(anchor, popover, viewport()?)
}

/// The same, but held inside the window `anchor` was raised from rather than
/// inside the viewport, falling back to the viewport for a trigger that stands
/// in no window.
///
/// This is for a popover that explains one window's own contents. Such a thing
/// is still drawn through the `PortalHost` into the document body, because that
/// is the only way it outranks a floating window standing in front of the one
/// that raised it; but being in the body it is bounded by nothing, and a desk
/// docks its windows edge to edge, so a bubble bounded only by the viewport is
/// drawn straight over the neighbour and reads as the neighbour's. Holding it
/// to the raising window's edges is what says which window is talking.
pub(crate) fn place_in_window(anchor: &HtmlElement, popover: &HtmlElement) -> Result<(), Error> {
    let bounds = match window_of(anchor) {
        Some(bounds) => bounds,
        None => viewport()?,
    };

    place_within(anchor, popover, bounds)
}

/// Everything a placement is decided from: where the anchor stands, how big
/// the popover came out, and the edges it is held inside.
///
/// A popover that is already up has to be placed again when any of these
/// moves, and nothing else moves it. Whoever is watching an open popover
/// therefore asks this rather than guessing at a narrower signal -- a window
/// resize moves the edges without moving the anchor, and a reflow inside the
/// page moves the anchor without resizing anything at all. It lives here so
/// that a placement which starts reading something new is a placement whose
/// answer to "has it moved" changes in the same file.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    anchor: (f64, f64, f64, f64),
    popover: (f64, f64),
    bounds: (f64, f64, f64, f64),
}

/// Read what [`place_in_window`] would be deciding from right now.
pub(crate) fn placement_in_window(
    anchor: &HtmlElement,
    popover: &HtmlElement,
) -> Option<Placement> {
    let bounds = match window_of(anchor) {
        Some(bounds) => bounds,
        None => viewport().ok()?,
    };

    let trig = anchor.get_bounding_client_rect();
    let pop = popover.get_bounding_client_rect();

    Some(Placement {
        anchor: (trig.left(), trig.top(), trig.right(), trig.bottom()),
        popover: (pop.width(), pop.height()),
        bounds: (bounds.left, bounds.top, bounds.right, bounds.bottom),
    })
}

/// Place `popover` under `anchor` inside `bounds`.
///
/// We measure the *actual* rendered element rather than guessing its size, so
/// wide layouts are placed correctly, and the width `bounds` allows is written
/// out before that measurement so the element being measured is already the
/// width it will be drawn at. The coordinates are written into CSS custom
/// properties, and the popover is revealed only once positioned to avoid a
/// first-frame flash in the top-left corner.
fn place_within(anchor: &HtmlElement, popover: &HtmlElement, bounds: Bounds) -> Result<(), Error> {
    let style = popover.style();

    style
        .set_property("visibility", "visible")
        .context(Message::PositioningMenu)?;

    let room = (bounds.width() - MARGIN * 2.0).max(0.0);

    style
        .set_property("--pop-max-width", &format!("{room}px"))
        .context(Message::PositioningMenu)?;

    let trig = anchor.get_bounding_client_rect();
    let m = popover.get_bounding_client_rect();

    let left = trig
        .left()
        .min(bounds.right - m.width() - MARGIN)
        .max(bounds.left + MARGIN);

    let top = if trig.bottom() + m.height() + GAP + MARGIN <= bounds.bottom {
        trig.bottom() + GAP
    } else if trig.top() - m.height() - GAP >= bounds.top + MARGIN {
        trig.top() - m.height() - GAP
    } else {
        (bounds.bottom - m.height() - MARGIN).max(bounds.top + MARGIN)
    };

    style
        .set_property("--pop-left", &format!("{left}px"))
        .context(Message::PositioningMenu)?;

    style
        .set_property("--pop-top", &format!("{top}px"))
        .context(Message::PositioningMenu)?;

    Ok(())
}
