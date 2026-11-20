//! Where the tracks timeline view was looking, so a reload lands back on it.
//!
//! Pan and zoom are one viewer's business: they are not mixer settings, and
//! they move with every wheel tick and drag, so they live in this browser's
//! localStorage rather than the session-config table the other tracks settings
//! use - see `crate::session` and `crate::l10n` for the same pattern.
//!
//! Lane scroll and explicit pitch ranges use separate versioned entries, so
//! scrolling does not rewrite the pitch map or replace the horizontal view.
//! Pitch ranges follow track identifiers; automatic note fitting is not stored.
//! An unsupported version or invalid range rejects the whole entry.

use std::collections::HashMap;
use std::fmt::Write;

use api::TrackId;
use web_sys::Storage;

use crate::components::Pitch;

/// localStorage key under which the view transform is remembered.
const STORAGE_KEY: &str = "tracks-view";
const SCROLL_KEY: &str = "tracks-lane-scroll";
const PITCH_KEY: &str = "tracks-pitch-view";
const FOLLOW_KEY: &str = "tracks-follow-playhead";

pub(super) fn load_scroll() -> i32 {
    read(SCROLL_KEY)
        .and_then(|raw| parse_scroll(&raw))
        .unwrap_or_default()
}

fn parse_scroll(raw: &str) -> Option<i32> {
    raw.strip_prefix("1 ")?.parse().ok().filter(|top| *top >= 0)
}

pub(super) fn store_scroll(top: i32) {
    write(SCROLL_KEY, &format!("1 {}", top.max(0)));
}

/// Only explicit ranges are stored. Missing lanes continue to fit their notes.
pub(super) fn load_pitch() -> HashMap<TrackId, Pitch> {
    read(PITCH_KEY)
        .and_then(|raw| parse_pitch(&raw))
        .unwrap_or_default()
}

fn parse_pitch(raw: &str) -> Option<HashMap<TrackId, Pitch>> {
    let mut fields = raw.split_whitespace();
    if fields.next()? != "1" {
        return None;
    }
    let mut pitch = HashMap::new();
    while let Some(id) = fields.next() {
        let id: TrackId = id.parse().ok()?;
        let range = Pitch {
            low: fields.next()?.parse().ok()?,
            span: fields.next()?.parse().ok()?,
        };
        if id == TrackId::EMPTY || range.held() != range || pitch.insert(id, range).is_some() {
            return None;
        }
    }
    Some(pitch)
}

pub(super) fn store_pitch(pitch: &HashMap<TrackId, Pitch>) {
    let mut raw = String::from("1");
    for (id, range) in pitch {
        let _ = write!(raw, " {id} {} {}", range.low, range.span);
    }
    write(PITCH_KEY, &raw);
}

fn read(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

fn write(key: &str, raw: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(key, raw);
    }
}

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

/// Whether the view was following the playhead last time this browser closed
/// it. Off when nothing is stored -- same as every other viewer preference
/// here, and it is one: this never leaves the browser or reaches another
/// client.
pub(super) fn load_follow() -> bool {
    read(FOLLOW_KEY).as_deref() == Some("1")
}

pub(super) fn store_follow(follow: bool) {
    write(FOLLOW_KEY, if follow { "1" } else { "0" });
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

    #[test]
    fn vertical_views_reject_obsolete_or_invalid_payloads() {
        assert_eq!(parse_scroll("1 240"), Some(240));
        for raw in ["240", "0 240", "1 -1", "1 NaN", "1 2147483648"] {
            assert_eq!(parse_scroll(raw), None, "{raw}");
        }
        let id = TrackId::new(1);
        let valid = format!("1 {id} 48 24");
        assert_eq!(parse_pitch(&valid).unwrap()[&id], Pitch::default());
        for raw in [
            format!("0 {id} 48 24"),
            format!("1 {id} 48 0"),
            format!("1 {id} 127 4"),
            format!("1 {id} 48"),
            format!("1 {id} 48 24 {id} 48 24"),
            "1 invalid 48 24".into(),
        ] {
            assert!(parse_pitch(&raw).is_none(), "{raw}");
        }
        assert!(parse_pitch("1").unwrap().is_empty());
    }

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
        const {
            assert!(super::super::MIN_SPAN < super::super::DEFAULT_SPAN);
            assert!(super::super::DEFAULT_SPAN < super::super::MAX_SPAN);
        };
    }
}
