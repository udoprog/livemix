//! Where the tracks timeline view was looking, so a reload lands back on it.
//!
//! Pan and zoom are one viewer's business: they are not mixer settings, and
//! they move with every wheel tick and drag, so they live in this browser's
//! localStorage rather than the session-config table the other tracks settings
//! use - see `crate::session` and `crate::l10n` for the same pattern.

use web_sys::Storage;

/// localStorage key under which the view transform is remembered.
const STORAGE_KEY: &str = "tracks-view";

/// The view transform: how much of the timeline is on screen, and where its
/// left edge sits.
pub(super) struct View {
    /// The zoom level, in seconds across the timeline.
    pub(super) span: f64,
    /// The pan position, in seconds at the left edge of the view.
    pub(super) start: f64,
}

/// The view to start in: where this browser last left it, if that is something
/// sane, and the plain defaults otherwise.
pub(super) fn load() -> View {
    let Some(view) = (|| {
        let storage = storage()?;
        let raw = storage.get_item(STORAGE_KEY).ok()??;

        // Written by `store` as "span start", but nothing here may trust that:
        // anything at all can be sitting in localStorage, and a stale entry from
        // another build is corrupt as far as this one is concerned.
        let (span, start) = raw.split_once(' ')?;
        let span = parse(span)?;
        let start = parse(start)?;

        ((super::MIN_SPAN..=super::MAX_SPAN).contains(&span) && start.is_finite() && start >= 0.0)
            .then_some(View { span, start })
    })() else {
        return View {
            span: super::DEFAULT_SPAN,
            start: 0.0,
        };
    };

    view
}

/// Remember this view so it survives a reload. Best effort, like every other
/// localStorage write here: a browser that refuses it is not an error worth
/// raising.
pub(super) fn store(span: f64, start: f64) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(STORAGE_KEY, &format!("{span} {start}"));
    }
}

fn storage() -> Option<Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

/// One stored number, which has to be finite to be one at all.
fn parse(raw: &str) -> Option<f64> {
    raw.parse::<f64>().ok().filter(|at| at.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `parse` stands in for the whole of what `load` may trust: a payload that
    /// parses to a non-finite number is corrupt, not a position.
    #[test]
    fn a_number_is_a_finite_one() {
        assert_eq!(parse("60"), Some(60.0));
        assert_eq!(parse("1.5e3"), Some(1500.0));
        assert_eq!(parse("nan"), None);
        assert_eq!(parse("inf"), None);
        assert_eq!(parse("-inf"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("sixty"), None);
    }

    /// The bounds a stored zoom is held to are the zoom's own, read from the
    /// component rather than restated here.
    #[test]
    fn a_view_is_held_to_the_bounds_the_view_holds_itself_to() {
        assert!(super::super::MIN_SPAN < super::super::DEFAULT_SPAN);
        assert!(super::super::DEFAULT_SPAN < super::super::MAX_SPAN);
    }
}
