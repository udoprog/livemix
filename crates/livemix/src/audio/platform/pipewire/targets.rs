//! Pointing an application's stream at a strip rather than linking it.
//!
//! WirePlumber links every stream with `node.autoconnect` to wherever its
//! target points, the default device when nothing is chosen. A link livemix
//! made beside that would have the app playing to two places, and WirePlumber
//! has no notion of a stream already linked by somebody else. What it does
//! honour is `target.object` in the default metadata, keyed by the stream's
//! node (what a desktop mixer's move writes). So where a rule matches the
//! whole of such a stream, livemix writes the strip's node there and lets
//! WirePlumber make the one link, which satisfies the rule like any link
//! somebody else made. How firmly it holds the app is the strip's
//! [`AppHold`].

use std::time::{Duration, Instant};

use api::AppHold;

/// How long livemix waits for the session manager to link an app it pointed
/// at a strip before it links the app itself.
pub(super) const TARGET_GRACE: Duration = Duration::from_secs(3);

/// Where pointing one app at a strip stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    /// The target is written; the session manager's link has not been seen.
    Waiting,
    /// The session manager linked the app to the strip.
    Held,
    /// The app was moved elsewhere, and the strip's hold respects that.
    Moved,
    /// No link came in time: livemix links the app itself.
    Fallback,
}

/// What livemix did about one app a rule matches.
#[derive(Debug, Clone)]
pub(super) struct AppTarget {
    /// The `object.serial` written as the app's target.
    pub(super) serial: String,
    /// When it was last written.
    pub(super) since: Instant,
    pub(super) stage: Stage,
    /// The rule changed since: point the app at the strip again.
    pub(super) refresh: bool,
}

/// Everything one pass knows about one app a rule matches.
#[derive(Debug, Clone, Copy)]
pub(super) struct Seen<'a> {
    /// Whether the app is a stream the session manager links, that may be
    /// moved, and the rule covers all of it.
    pub(super) eligible: bool,
    /// Whether its properties are known yet; until they are, it is neither
    /// pointed nor linked.
    pub(super) known: bool,
    pub(super) hold: AppHold,
    /// The `object.serial` of the livemix node the rule lands on.
    pub(super) ours: &'a str,
    /// Where the default metadata points the app now.
    pub(super) current: Option<&'a str>,
    /// Whether a link joins the app and the livemix node.
    pub(super) linked: bool,
}

/// What to do about one app this pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Decision {
    /// Link it as livemix always has.
    Link,
    /// Neither link it nor touch its target.
    Leave,
    /// Write `target.object` = this serial, and do not link it.
    Point(String),
}

/// **Decide what to do about one app a rule matches**, updating what is
/// remembered of it. `None` in `record` is an app livemix has not pointed.
pub(super) fn decide(record: &mut Option<AppTarget>, seen: Seen<'_>, now: Instant) -> Decision {
    if !seen.known {
        return Decision::Leave;
    }

    if !seen.eligible || seen.hold == AppHold::LinkDirectly {
        return Decision::Link;
    }

    let point = |record: &mut Option<AppTarget>| {
        *record = Some(AppTarget {
            serial: seen.ours.to_owned(),
            since: now,
            stage: Stage::Waiting,
            refresh: false,
        });
        Decision::Point(seen.ours.to_owned())
    };

    let Some(target) = record else {
        return point(record);
    };

    if target.refresh || target.serial != seen.ours {
        return point(record);
    }

    if target.stage == Stage::Fallback {
        return Decision::Link;
    }

    let ours = seen.current == Some(target.serial.as_str());

    match target.stage {
        Stage::Held | Stage::Moved if !ours => match seen.hold {
            AppHold::Enforce => point(record),
            _ => {
                target.stage = Stage::Moved;
                Decision::Leave
            }
        },
        _ if ours && seen.linked => {
            target.stage = Stage::Held;
            Decision::Leave
        }
        Stage::Held | Stage::Moved => {
            target.stage = Stage::Waiting;
            target.since = now;
            Decision::Leave
        }
        _ if now.saturating_duration_since(target.since) >= TARGET_GRACE => {
            target.stage = Stage::Fallback;
            Decision::Link
        }
        _ => Decision::Leave,
    }
}

/// Whether a target livemix wrote should be taken back now that no rule
/// wants the app: only while it still points where livemix put it.
pub(super) fn clears(target: &AppTarget, current: Option<&str>) -> bool {
    current == Some(target.serial.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(hold: AppHold, current: Option<&'static str>, linked: bool) -> Seen<'static> {
        Seen {
            eligible: true,
            known: true,
            hold,
            ours: "65",
            current,
            linked,
        }
    }

    /// **An app a rule matches is pointed at the strip, not linked**, and the
    /// link the session manager makes holds it.
    #[test]
    fn an_app_is_pointed_at_the_strip_and_held() {
        let now = Instant::now();
        let mut record = None;

        assert_eq!(
            decide(&mut record, seen(AppHold::Suggest, None, false), now),
            Decision::Point("65".to_owned())
        );
        assert_eq!(
            decide(&mut record, seen(AppHold::Suggest, None, false), now),
            Decision::Leave,
            "the write has not come back yet, which is no move"
        );
        assert_eq!(
            decide(&mut record, seen(AppHold::Suggest, Some("65"), false), now),
            Decision::Leave,
            "waiting for the session manager"
        );
        assert_eq!(
            decide(&mut record, seen(AppHold::Suggest, Some("65"), true), now),
            Decision::Leave
        );
        assert_eq!(record.as_ref().map(|t| t.stage), Some(Stage::Held));
    }

    /// **A rule never silently does nothing**: with no link in time (no
    /// session manager, moving streams turned off, a target refused) livemix
    /// links the app itself, and keeps doing so.
    #[test]
    fn no_link_in_time_falls_back_to_linking() {
        let now = Instant::now();
        let mut record = None;

        decide(&mut record, seen(AppHold::Suggest, None, false), now);

        assert_eq!(
            decide(
                &mut record,
                seen(AppHold::Suggest, Some("65"), false),
                now + TARGET_GRACE / 2
            ),
            Decision::Leave
        );
        assert_eq!(
            decide(
                &mut record,
                seen(AppHold::Suggest, Some("65"), false),
                now + TARGET_GRACE
            ),
            Decision::Link
        );
        assert_eq!(
            decide(
                &mut record,
                seen(AppHold::Suggest, Some("65"), true),
                now + TARGET_GRACE * 2
            ),
            Decision::Link,
            "it stays linked by livemix"
        );
    }

    /// **A move made elsewhere holds under Suggest, and is undone under
    /// Enforce.** Under Suggest the app is pointed again only once the rule
    /// changes (or the app restarts, which is a record of its own).
    #[test]
    fn a_move_holds_under_suggest_and_not_under_enforce() {
        let now = Instant::now();

        let mut record = None;
        decide(&mut record, seen(AppHold::Suggest, None, false), now);
        decide(&mut record, seen(AppHold::Suggest, Some("65"), true), now);

        assert_eq!(
            decide(&mut record, seen(AppHold::Suggest, Some("28"), false), now),
            Decision::Leave
        );
        assert_eq!(record.as_ref().map(|t| t.stage), Some(Stage::Moved));
        assert_eq!(
            decide(
                &mut record,
                seen(AppHold::Suggest, Some("28"), false),
                now + TARGET_GRACE * 2
            ),
            Decision::Leave,
            "a moved app is neither linked nor pointed back"
        );

        if let Some(target) = &mut record {
            target.refresh = true;
        }

        assert_eq!(
            decide(&mut record, seen(AppHold::Suggest, Some("28"), false), now),
            Decision::Point("65".to_owned()),
            "the rule changed"
        );

        let mut record = None;
        decide(&mut record, seen(AppHold::Enforce, None, false), now);
        decide(&mut record, seen(AppHold::Enforce, Some("65"), true), now);

        assert_eq!(
            decide(&mut record, seen(AppHold::Enforce, Some("28"), false), now),
            Decision::Point("65".to_owned())
        );
    }

    /// **Link directly, a stream that may not be moved, and a rule covering
    /// only part of an app are linked as always**, and nothing is pointed.
    #[test]
    fn otherwise_livemix_links() {
        let now = Instant::now();
        let mut record = None;

        assert_eq!(
            decide(&mut record, seen(AppHold::LinkDirectly, None, false), now),
            Decision::Link
        );

        let mut partial = seen(AppHold::Suggest, None, false);
        partial.eligible = false;
        assert_eq!(decide(&mut record, partial, now), Decision::Link);
        assert!(record.is_none());

        let mut unknown = seen(AppHold::Suggest, None, false);
        unknown.known = false;
        assert_eq!(
            decide(&mut record, unknown, now),
            Decision::Leave,
            "an app whose properties are not known yet is not linked either"
        );
    }

    /// **A target livemix set is taken back only while it is still where
    /// livemix put it**, so the app returns to the default device, and a move
    /// made since is left alone.
    #[test]
    fn a_target_is_cleared_only_while_still_ours() {
        let target = AppTarget {
            serial: "65".to_owned(),
            since: Instant::now(),
            stage: Stage::Held,
            refresh: false,
        };

        assert!(clears(&target, Some("65")));
        assert!(!clears(&target, Some("28")));
        assert!(!clears(&target, None));
    }
}
