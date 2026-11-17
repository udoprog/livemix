use plinth::{Glyph, IconSet};
use yew::prelude::*;

/// plinth's glyphs drawn with the app's own icons.
pub(crate) fn plinth_icons() -> IconSet {
    let glyphs = [
        (Glyph::Close, "x-mark"),
        (Glyph::ChevronDown, "chevron-down"),
        (Glyph::ChevronUp, "chevron-up"),
        (Glyph::ChevronRight, "chevron-right"),
        (Glyph::Check, "check"),
        (Glyph::Plus, "plus"),
        (Glyph::Minus, "minus"),
        (Glyph::Spinner, "arrow-path"),
        (Glyph::Ellipsis, "ellipsis-horizontal"),
        (Glyph::Search, "magnifying-glass"),
        (Glyph::Eye, "eye"),
        (Glyph::EyeOff, "eye-slash"),
        (Glyph::Copy, "document-duplicate"),
    ];

    glyphs
        .into_iter()
        .fold(IconSet::default(), |set, (glyph, name)| {
            set.with(glyph, html! { <icon {name} aria-hidden="true" /> })
        })
}
