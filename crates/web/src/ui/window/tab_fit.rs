//! How a row of tabs gives way when it runs out of room.
//!
//! A tab's glyph never shrinks and its name is shown whole or not at all, so
//! the row gives way in steps rather than squeezing every tab alike: every
//! name, then only the name of the window that is up, then glyphs alone. What
//! still does not fit scrolls sideways. A step is taken by looking: the row is
//! drawn, and if it overflows it is drawn again one step narrower. When what
//! the row holds or how wide it stands changes, it starts again from every
//! name, since only drawing it says whether that fits now.
//!
//! A row that scrolls fades out at whichever end has tabs scrolled past it,
//! which takes no room and says there is more without saying how much.

use web_sys::{Element, HtmlElement, WheelEvent};
use yew::{Callback, NodeRef};

use crate::class;
use crate::ui::SizeWatch;

/// How much of each tab a row shows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum TabFit {
    /// Every tab shows its glyph and its name.
    #[default]
    Named,
    /// The tab that is up shows its name, the rest their glyph alone.
    FrontNamed,
    /// Every tab shows its glyph alone.
    Glyphs,
}

impl TabFit {
    /// The next step down, or `None` from glyphs alone.
    fn narrower(self) -> Option<Self> {
        match self {
            TabFit::Named => Some(TabFit::FrontNamed),
            TabFit::FrontNamed => Some(TabFit::Glyphs),
            TabFit::Glyphs => None,
        }
    }

    /// The class the row wears for this step.
    pub(super) fn class(self) -> Option<&'static str> {
        match self {
            TabFit::Named => None,
            TabFit::FrontNamed => Some(class::TABS_FRONT_NAMED),
            TabFit::Glyphs => Some(class::TABS_GLYPHS),
        }
    }
}

/// What a drawn row was asked to hold: how wide it stands, how many tabs,
/// and what they are called. None of it changes with the step the row is
/// drawn at, which is what keeps the steps from undoing each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) width: i32,
    pub(super) tabs: u32,
    pub(super) names: String,
}

/// What to do after a row has been looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Settle {
    /// Draw the row again at the step it now stands at.
    Redraw,
    /// The row has settled for the first time since it last changed: bring
    /// the tab that is up into sight.
    Reveal,
    /// Nothing to do.
    Rest,
}

/// One row of tabs, as it has been fitted so far.
#[derive(Debug, Default)]
pub(super) struct TabStrip {
    pub(super) fit: TabFit,
    seen: Option<Seen>,
    revealed: bool,
}

impl TabStrip {
    /// Take one look at the drawn row. `redrawn` says the row is a new
    /// element, drawn from scratch and scrolled back to its start, as it is
    /// when its window moves between docked, floating and maximized.
    pub(super) fn settle(&mut self, seen: Seen, overflowing: bool, redrawn: bool) -> Settle {
        if redrawn {
            self.revealed = false;
        }

        if self.seen.as_ref() != Some(&seen) {
            self.seen = Some(seen);
            self.revealed = false;

            if self.fit != TabFit::Named {
                self.fit = TabFit::Named;
                return Settle::Redraw;
            }
        }

        if overflowing && let Some(narrower) = self.fit.narrower() {
            self.fit = narrower;
            return Settle::Redraw;
        }

        if !self.revealed {
            self.revealed = true;
            return Settle::Reveal;
        }

        Settle::Rest
    }
}

/// Which ends of a row have tabs scrolled past them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Hidden {
    pub(super) start: bool,
    pub(super) end: bool,
}

impl Hidden {
    /// The classes the row wears for the ends it fades at.
    pub(super) fn classes(self) -> [Option<&'static str>; 2] {
        [
            self.start.then_some(class::TABS_HIDDEN_START),
            self.end.then_some(class::TABS_HIDDEN_END),
        ]
    }

    /// Which ends hide tabs, for a row scrolled `at` pixels into `travel`
    /// pixels of tabs with `room` pixels to show them in. A pixel short of
    /// the end counts as the end, since a zoomed page scrolls in fractions
    /// the element rounds away.
    fn of(at: i32, travel: i32, room: i32) -> Self {
        Self {
            start: at > 0,
            end: at + room + 1 < travel,
        }
    }
}

/// One drawn row of tabs: how far it has given way, which of its ends hide
/// tabs, the element it was last seen in, and a watch that has it fitted
/// again when it changes width, which a window can do without anything
/// around it being drawn again.
pub(super) struct TabRow {
    strip: TabStrip,
    hidden: Hidden,
    element: Option<HtmlElement>,
    watch: SizeWatch,
}

impl TabRow {
    pub(super) fn new() -> Self {
        Self {
            strip: TabStrip::default(),
            hidden: Hidden::default(),
            element: None,
            watch: SizeWatch::new(),
        }
    }

    pub(super) fn fit(&self) -> TabFit {
        self.strip.fit
    }

    pub(super) fn hidden(&self) -> Hidden {
        self.hidden
    }

    /// Look at the row as it is drawn now, bringing the tab that is up into
    /// sight if it has just settled. Says whether the row must be drawn
    /// again, for a step it gave way or an end that started or stopped
    /// hiding tabs.
    pub(super) fn look(&mut self, node: &NodeRef, on_resize: Callback<f64>) -> bool {
        self.watch.measure(node, on_resize);

        let Some(element) = node.cast::<HtmlElement>() else {
            return false;
        };

        let redrawn = self.element.as_ref() != Some(&element);

        if redrawn {
            self.element = Some(element.clone());
        }

        let (seen, overflowing) = look(&element);
        let settle = self.strip.settle(seen, overflowing, redrawn);

        if settle == Settle::Reveal {
            reveal(&element);
        }

        let moved = self.scrolled(node);
        settle == Settle::Redraw || moved
    }

    /// Look again at which ends of the row hide tabs, as it is scrolled now.
    /// Says whether that changed.
    pub(super) fn scrolled(&mut self, node: &NodeRef) -> bool {
        let Some(element) = node.cast::<HtmlElement>() else {
            return false;
        };

        let hidden = Hidden::of(
            element.scroll_left(),
            element.scroll_width(),
            element.client_width(),
        );

        std::mem::replace(&mut self.hidden, hidden) != hidden
    }
}

/// Look at a drawn row and say what it holds and whether it overflows.
fn look(strip: &HtmlElement) -> (Seen, bool) {
    let width = strip.client_width();

    let seen = Seen {
        width,
        tabs: strip.child_element_count(),
        names: strip.text_content().unwrap_or_default(),
    };

    (seen, strip.scroll_width() > width)
}

/// Scroll the row so the tab that is up stands wholly inside it.
fn reveal(strip: &HtmlElement) {
    let Ok(Some(up)) = strip.query_selector(":scope > .livemix-tab.livemix-active") else {
        return;
    };

    let row = strip.get_bounding_client_rect();
    let tab = up.get_bounding_client_rect();

    let by = if tab.left() < row.left() {
        tab.left() - row.left()
    } else if tab.right() > row.right() {
        tab.right() - row.right()
    } else {
        return;
    };

    strip.set_scroll_left(strip.scroll_left() + by.round() as i32);
}

/// A wheel turned over a row that scrolls moves it sideways, since a row of
/// tabs has nowhere to go up or down and most wheels only turn one way.
pub(super) fn onwheel(strip: NodeRef) -> Callback<WheelEvent> {
    Callback::from(move |e: WheelEvent| {
        let Some(strip) = strip.cast::<Element>() else {
            return;
        };

        if strip.scroll_width() <= strip.client_width() || e.delta_x().abs() >= e.delta_y().abs() {
            return;
        }

        let lines = match e.delta_mode() {
            WheelEvent::DOM_DELTA_LINE => 16.0,
            WheelEvent::DOM_DELTA_PAGE => f64::from(strip.client_width()),
            _ => 1.0,
        };

        e.prevent_default();
        strip.set_scroll_left(strip.scroll_left() + (e.delta_y() * lines).round() as i32);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(width: i32) -> Seen {
        Seen {
            width,
            tabs: 8,
            names: "MixerTracksRules".into(),
        }
    }

    #[test]
    fn a_row_that_fits_rests_at_every_name() {
        let mut strip = TabStrip::default();

        assert_eq!(strip.settle(seen(600), false, false), Settle::Reveal);
        assert_eq!(strip.settle(seen(600), false, false), Settle::Rest);
        assert_eq!(strip.fit, TabFit::Named);
    }

    #[test]
    fn an_overflowing_row_steps_down_to_glyphs_and_no_further() {
        let mut strip = TabStrip::default();

        assert_eq!(strip.settle(seen(100), true, false), Settle::Redraw);
        assert_eq!(strip.fit, TabFit::FrontNamed);
        assert_eq!(strip.settle(seen(100), true, false), Settle::Redraw);
        assert_eq!(strip.fit, TabFit::Glyphs);
        assert_eq!(strip.settle(seen(100), true, false), Settle::Reveal);
        assert_eq!(strip.settle(seen(100), true, false), Settle::Rest);
        assert_eq!(strip.fit, TabFit::Glyphs);
    }

    #[test]
    fn a_row_that_stops_overflowing_stays_at_its_step() {
        let mut strip = TabStrip::default();

        assert_eq!(strip.settle(seen(300), true, false), Settle::Redraw);
        assert_eq!(strip.settle(seen(300), false, false), Settle::Reveal);
        assert_eq!(strip.settle(seen(300), false, false), Settle::Rest);
        assert_eq!(strip.fit, TabFit::FrontNamed);
    }

    #[test]
    fn a_row_drawn_anew_reveals_again_at_the_step_it_stood_at() {
        let mut strip = TabStrip::default();

        strip.settle(seen(100), true, false);
        strip.settle(seen(100), true, false);
        assert_eq!(strip.settle(seen(100), true, false), Settle::Reveal);
        assert_eq!(strip.settle(seen(100), true, false), Settle::Rest);

        assert_eq!(strip.settle(seen(100), true, true), Settle::Reveal);
        assert_eq!(strip.fit, TabFit::Glyphs);
    }

    #[test]
    fn a_wider_row_starts_again_from_every_name() {
        let mut strip = TabStrip::default();

        strip.settle(seen(100), true, false);
        strip.settle(seen(100), true, false);
        assert_eq!(strip.fit, TabFit::Glyphs);

        assert_eq!(strip.settle(seen(900), false, false), Settle::Redraw);
        assert_eq!(strip.fit, TabFit::Named);
        assert_eq!(strip.settle(seen(900), false, false), Settle::Reveal);
        assert_eq!(strip.fit, TabFit::Named);
    }

    #[test]
    fn a_row_hides_tabs_past_whichever_end_it_is_scrolled_from() {
        assert_eq!(Hidden::of(0, 200, 200), Hidden::default());
        assert_eq!(
            Hidden::of(0, 206, 76),
            Hidden {
                start: false,
                end: true
            }
        );
        assert_eq!(
            Hidden::of(60, 206, 76),
            Hidden {
                start: true,
                end: true
            }
        );
        assert_eq!(
            Hidden::of(130, 206, 76),
            Hidden {
                start: true,
                end: false
            }
        );
    }

    #[test]
    fn a_renamed_tab_is_fitted_again() {
        let mut strip = TabStrip::default();

        strip.settle(seen(300), true, false);
        strip.settle(seen(300), false, false);

        let renamed = Seen {
            names: "MixerTracksRulesAndMore".into(),
            ..seen(300)
        };

        assert_eq!(strip.settle(renamed, false, false), Settle::Redraw);
        assert_eq!(strip.fit, TabFit::Named);
    }
}
