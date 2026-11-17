//! Placing a fixed-position popover against whatever opened it, by sockel's
//! placement.

use sockel::{Fit, PopoverAlign, Rect, Side};
use web_sys::HtmlElement;

use crate::error::{CustomContext, Error, Message};

/// A window, which is what holds a popover raised from inside one.
const WINDOW: &str = ".livemix-window";

/// Position `popover` just below `anchor`, kept inside the viewport: above it
/// when only that fits, and slid over it when neither side does.
pub(crate) fn place(anchor: &HtmlElement, popover: &HtmlElement) -> Result<(), Error> {
    place_within(anchor, popover, None)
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
    place_within(anchor, popover, Some(WINDOW))
}

/// Everything a placement is decided from: where the anchor stands, how big
/// the popover came out, and the edges it is held inside.
///
/// A popover that is already up has to be placed again when any of these
/// moves, and nothing else moves it. Whoever is watching an open popover
/// therefore asks this rather than guessing at a narrower signal -- a window
/// resize moves the edges without moving the anchor, and a reflow inside the
/// page moves the anchor without resizing anything at all.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    anchor: Rect,
    popover: (f64, f64),
    bounds: Rect,
}

/// Read what [`place_in_window`] would be deciding from right now.
pub(crate) fn placement_in_window(
    anchor: &HtmlElement,
    popover: &HtmlElement,
) -> Option<Placement> {
    let pop = popover.get_bounding_client_rect();

    Some(Placement {
        anchor: rect_of(anchor),
        popover: (pop.width(), pop.height()),
        bounds: sockel::placement_bounds(anchor, Some(WINDOW))?,
    })
}

fn rect_of(element: &HtmlElement) -> Rect {
    let r = element.get_bounding_client_rect();

    Rect {
        left: r.left(),
        top: r.top(),
        width: r.width(),
        height: r.height(),
    }
}

/// Place `popover` under `anchor` inside the bounds `within` names.
///
/// The width the bounds allow is written out (`--pop-max-width`) before the
/// popover is measured, so the element measured is already the width it is
/// drawn at. Its place goes into sockel's `--popover-left`, `--popover-top`
/// and `--popover-max-height`, and it is revealed only once placed.
fn place_within(
    anchor: &HtmlElement,
    popover: &HtmlElement,
    within: Option<&str>,
) -> Result<(), Error> {
    let bounds = sockel::placement_bounds(anchor, within).context(Message::ReadingViewport)?;
    let style = popover.style();
    let set = |name: &str, value: f64| {
        style
            .set_property(name, &format!("{value}px"))
            .context(Message::PositioningMenu)
    };

    set("--pop-max-width", (bounds.width - 16.0).max(0.0))?;

    // Its natural height with its borders, whatever max-height cuts it to.
    let edges = popover.offset_height() - popover.client_height();
    let size = (
        f64::from(popover.offset_width()),
        f64::from(popover.scroll_height() + edges),
    );
    let placed = sockel::place_fit(
        rect_of(anchor),
        size,
        bounds,
        Side::Below,
        PopoverAlign::Start,
        Fit::Slide,
    );

    set("--popover-left", placed.left)?;
    set("--popover-top", placed.top)?;
    set("--popover-max-height", placed.max_height)?;

    style
        .set_property("visibility", "visible")
        .context(Message::PositioningMenu)
}
