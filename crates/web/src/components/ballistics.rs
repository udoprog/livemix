//! Display ballistics, shared by everything that draws a moving level.
//!
//! A channel meter and an analyzer bar are the same problem: a value that
//! arrives in jumps has to be shown as something that moves. Both rise at one
//! rate and fall at another, both are read at frame rate rather than sample
//! rate, and both want their rates named rather than given as raw numbers.
//!
//! The rates are expressed as *how long the value takes to cross the whole
//! display*, not as units per second. That is what lets one named setting mean
//! the same thing on a 60 dB analyzer and on a fader-scaled meter: each caller
//! passes the span its own display covers, and "Slow" looks equally slow on
//! both.

use musli::{Decode, Encode};
use web_sys::Performance;

/// How long a falling value takes to cross the display's full span.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Release {
    Fast,
    Medium,
    #[default]
    Slow,
}

impl Release {
    pub(crate) const ALL: [Self; 3] = [Self::Fast, Self::Medium, Self::Slow];

    /// The message this speed is named by. A key rather than the name itself:
    /// every one of these is read off a button in whatever language the surface
    /// is in.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Fast => "ballistics-fast",
            Self::Medium => "ballistics-medium",
            Self::Slow => "ballistics-slow",
        }
    }

    /// What a browser test picks this speed by. The speed rather than the label,
    /// for the reason a settings tab's is: a label is read off the page in
    /// whatever language the surface is in.
    pub(crate) fn test_name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
        }
    }

    fn duration_seconds(self) -> f32 {
        match self {
            Self::Fast => 0.15,
            Self::Medium => 0.6,
            Self::Slow => 2.0,
        }
    }

    /// How far a value falls in `elapsed` seconds on a display spanning `span`.
    #[inline]
    fn fall(self, elapsed: f32, span: f32) -> f32 {
        span / self.duration_seconds() * elapsed
    }
}

/// How long a rising value takes to cross the display's full span.
///
/// `Fast` is instantaneous: the raw peak reading, which is what both a
/// peak-reading meter and the untouched analyzer show.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum Attack {
    #[default]
    Fast,
    Medium,
    Slow,
}

impl Attack {
    pub(crate) const ALL: [Self; 3] = [Self::Fast, Self::Medium, Self::Slow];

    /// The message this speed is named by. A key rather than the name itself:
    /// every one of these is read off a button in whatever language the surface
    /// is in.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Fast => "ballistics-fast",
            Self::Medium => "ballistics-medium",
            Self::Slow => "ballistics-slow",
        }
    }

    /// See [`Release::test_name`]: the speed, not the label.
    pub(crate) fn test_name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
        }
    }

    /// `None` for an instantaneous rise, which has no rate to express: a
    /// zero-length duration would be an infinite rate multiplied by whatever
    /// the frame happened to be.
    fn duration_seconds(self) -> Option<f32> {
        match self {
            Self::Fast => None,
            Self::Medium => Some(0.15),
            Self::Slow => Some(0.6),
        }
    }
}

/// The rise and fall rates of one display.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ballistics {
    pub(crate) attack: Attack,
    pub(crate) release: Release,
}

impl Ballistics {
    #[inline]
    pub(crate) fn new(attack: Attack, release: Release) -> Self {
        Self { attack, release }
    }

    /// Move `displayed` towards `incoming` over `elapsed` seconds, on a display
    /// whose whole range is `span` units end to end.
    ///
    /// Never overshoots in either direction, so a value that has caught up stays
    /// caught up rather than oscillating around its target.
    pub(crate) fn advance(self, displayed: f32, incoming: f32, elapsed: f32, span: f32) -> f32 {
        if incoming > displayed {
            match self.attack.duration_seconds() {
                None => incoming,
                Some(duration) => incoming.min(displayed + span / duration * elapsed),
            }
        } else {
            incoming.max(displayed - self.release.fall(elapsed, span))
        }
    }
}

/// How long a peak marker sits at the loudest value it has seen.
///
/// A meter that only shows the moving bar hides exactly what it is there to
/// catch: a transient loud enough to matter is gone before the eye lands on it.
/// The marker is what stays behind.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum PeakHold {
    Off,
    Short,
    #[default]
    Medium,
    Long,
}

impl PeakHold {
    pub(crate) const ALL: [Self; 4] = [Self::Off, Self::Short, Self::Medium, Self::Long];

    /// See [`Release::label`]: a message key, not the name itself.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Off => "peak-hold-off",
            Self::Short => "peak-hold-short",
            Self::Medium => "peak-hold-medium",
            Self::Long => "peak-hold-long",
        }
    }

    /// How long the marker holds before it starts falling. `None` disables it.
    fn hold_seconds(self) -> Option<f32> {
        match self {
            Self::Off => None,
            Self::Short => Some(1.0),
            Self::Medium => Some(2.5),
            Self::Long => Some(8.0),
        }
    }
}

/// A peak marker: the loudest value seen recently, held and then let go.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PeakMarker {
    value: f32,
    /// Seconds since the marker was last pushed up. Accumulated rather than
    /// timestamped so the marker shares the frame clock driving the bar it sits
    /// above, and cannot drift away from it.
    held: f32,
}

impl Default for PeakMarker {
    /// A marker that has seen nothing yet sits below anything it can be shown,
    /// so the first level it is given is taken outright.
    ///
    /// Not the derived zero: these are dBFS, where zero is the *top* of the
    /// scale, so a fresh meter would pin its marker to full scale and hold it
    /// there: exactly the hanging marker the hold is written to avoid.
    #[inline]
    fn default() -> Self {
        Self {
            value: f32::NEG_INFINITY,
            held: 0.0,
        }
    }
}

impl PeakMarker {
    /// Advance the marker over one frame, returning where to draw it.
    ///
    /// A new high takes the marker immediately and restarts the hold. Once the
    /// hold expires it falls at the display's own release rate, so it meets the
    /// bar rather than hanging above it indefinitely.
    pub(crate) fn advance(
        &mut self,
        level: f32,
        elapsed: f32,
        hold: PeakHold,
        release: Release,
        span: f32,
    ) -> Option<f32> {
        let hold_seconds = hold.hold_seconds()?;

        if level >= self.value {
            self.value = level;
            self.held = 0.0;
        } else {
            self.held += elapsed;

            if self.held > hold_seconds {
                self.value = level.max(self.value - release.fall(elapsed, span));
            }
        }

        Some(self.value)
    }

    /// Drop the marker, so the next frame takes whatever the bar is at.
    ///
    /// **Back to the default rather than down to the bar**, which is what makes
    /// this one line: a marker that has seen nothing sits below anything it can
    /// be shown, so the very next `advance` takes the level outright. Dropping
    /// it *to* a level would need the level, and the whole point of clearing a
    /// held peak is that it is a press with nothing to say about where the
    /// signal is now.
    #[inline]
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The browser's monotonic clock, sampled once per drawn frame.
///
/// One clock per display rather than one per value it draws, so every series it
/// drives moves in lockstep instead of each measuring its own elapsed time.
#[derive(Default)]
pub(crate) struct FrameClock {
    performance: Option<Performance>,
    /// Whether the clock has been looked up yet. A component is constructed
    /// before it is ever drawn, and some are constructed and dropped without
    /// being drawn at all, so the lookup waits for the first frame that
    /// actually needs it, and then never happens again.
    acquired: bool,
    at_ms: Option<f64>,
}

impl FrameClock {
    /// Seconds since the previous frame, and zero on the first: a frame with no
    /// elapsed time moves nothing, which is the right answer before there is
    /// anything to move from.
    pub(crate) fn tick(&mut self) -> f32 {
        if !self.acquired {
            self.performance = web_sys::window().and_then(|window| window.performance());
            self.acquired = true;
        }

        let now_ms = self
            .performance
            .as_ref()
            .map(Performance::now)
            .unwrap_or_default();

        let elapsed = self
            .at_ms
            .map(|previous| ((now_ms - previous).max(0.0) / 1000.0) as f32)
            .unwrap_or(0.0);

        self.at_ms = Some(now_ms);
        elapsed
    }
}

#[cfg(test)]
mod tests {
    use super::{Attack, Ballistics, PeakHold, PeakMarker, Release};

    const SPAN: f32 = 60.0;

    #[test]
    fn a_fast_attack_takes_the_incoming_value_outright() {
        let b = Ballistics::new(Attack::Fast, Release::Medium);
        assert_eq!(b.advance(-60.0, -10.0, 0.016, SPAN), -10.0);
    }

    #[test]
    fn a_slowed_attack_rises_at_the_selected_rate_without_overshooting() {
        let b = Ballistics::new(Attack::Medium, Release::Medium);

        // Medium crosses the span in 0.15s, so a tenth of that covers 40 dB.
        assert!((b.advance(-60.0, 0.0, 0.015, SPAN) - -54.0).abs() < 1e-4);

        // A rise smaller than the step lands exactly on the target.
        assert_eq!(b.advance(-60.0, -59.0, 0.015, SPAN), -59.0);
    }

    #[test]
    fn release_falls_at_the_selected_rate_without_undershooting() {
        let b = Ballistics::new(Attack::Fast, Release::Fast);

        // Fast crosses the span in 0.15s.
        assert!((b.advance(0.0, -60.0, 0.015, SPAN) - -6.0).abs() < 1e-4);
        assert_eq!(b.advance(0.0, -1.0, 0.015, SPAN), -1.0);
    }

    #[test]
    fn a_peak_marker_holds_then_falls_to_meet_the_level() {
        let mut peak = PeakMarker::default();

        // A new high is taken outright.
        assert_eq!(
            peak.advance(-10.0, 0.0, PeakHold::Short, Release::Fast, SPAN),
            Some(-10.0)
        );

        // Within the hold it does not move, however far the level drops.
        assert_eq!(
            peak.advance(-60.0, 0.5, PeakHold::Short, Release::Fast, SPAN),
            Some(-10.0)
        );

        // Past it, the marker falls, and stops at the level rather than below.
        peak.advance(-60.0, 0.6, PeakHold::Short, Release::Fast, SPAN);
        assert!(peak.value < -10.0);
        assert!(peak.value >= -60.0);
    }

    /// **A marker cleared by hand takes the level it is given next**, rather
    /// than going on holding the loudest moment of whatever has already
    /// happened.
    ///
    /// The point of clearing a held peak is to ask the question again from here
    /// — you have changed something and want to know what it does now — so a
    /// reset that merely restarted the hold, leaving the old value in place,
    /// would answer the previous question more slowly.
    #[test]
    fn a_cleared_peak_marker_starts_again_from_the_level() {
        let mut peak = PeakMarker::default();

        assert_eq!(
            peak.advance(-3.0, 0.0, PeakHold::Long, Release::Fast, SPAN),
            Some(-3.0)
        );

        // Well inside a long hold, so nothing has begun to fall.
        assert_eq!(
            peak.advance(-40.0, 0.5, PeakHold::Long, Release::Fast, SPAN),
            Some(-3.0)
        );

        peak.reset();

        assert_eq!(
            peak.advance(-40.0, 0.016, PeakHold::Long, Release::Fast, SPAN),
            Some(-40.0),
            "a cleared marker takes the next level outright"
        );
    }

    #[test]
    fn a_disabled_peak_marker_reports_nothing() {
        let mut peak = PeakMarker::default();
        assert_eq!(
            peak.advance(-10.0, 0.0, PeakHold::Off, Release::Fast, SPAN),
            None
        );
    }
}
