//! What the tray displays.
//!
//! This is the whole of the domain the backends are exposed to: they are handed
//! a [`Level`] to tint an icon by and two lines of text to render, and know
//! nothing about quanta, cycles or glitch counters.

/// What the DSP is doing, as the tray reports it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Status {
    /// The cycle load, once there is one to report.
    pub load: Option<Load>,
    /// How many glitches have been counted since the mixer started. The tray
    /// only says whether there have been any and how many; which of them, and
    /// what each means, is what opening the web UI is for.
    pub glitches: u64,
}

impl Status {
    /// How bad things are, which is all a backend needs in order to pick an
    /// icon.
    pub fn level(&self) -> Level {
        match self.load {
            Some(load) => load.level(),
            None => Level::Unknown,
        }
    }

    /// One line saying what the DSP is spending of the time it is given.
    pub fn summary(&self) -> String {
        match self.load {
            Some(load) => format!("DSP {}% of {}", load.percent(), load.budget()),
            None => String::from("DSP idle"),
        }
    }

    /// One line saying what it has already dropped.
    pub fn glitches_text(&self) -> String {
        match self.glitches {
            0 => String::from("No glitches"),
            1 => String::from("1 glitch"),
            n => format!("{n} glitches"),
        }
    }
}

/// What the DSP is spending of the time it is given: the deadline one cycle
/// sets, and the slowest cycle of the last window measured against it.
///
/// The worst cycle is the reading that matters rather than the average one. The
/// graph hands the DSP a cycle's worth of time to produce a cycle's worth of
/// audio and passes the result on whether or not it is finished, so a single
/// cycle which runs long is not slowness, it is a gap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    /// Nanoseconds one graph cycle amounts to.
    budget: f64,
    /// Nanoseconds the slowest cycle of the last window took.
    worst: u64,
}

impl Load {
    /// `None` until every side of the comparison exists: the graph has to have
    /// reported a quantum *and* a rate, since a quantum is a number of frames
    /// and not an amount of time without one, and the DSP has to have measured
    /// at least one cycle, since before the first window every timing is zero,
    /// which would otherwise read as a machine with nothing to do.
    pub fn new(quantum: u32, rate: u32, cycles: u64, worst: u64) -> Option<Self> {
        if cycles == 0 || quantum == 0 || rate == 0 {
            return None;
        }

        Some(Self {
            budget: f64::from(quantum) * 1e9 / f64::from(rate),
            worst,
        })
    }

    /// The share of a cycle the worst one took.
    ///
    /// Deliberately not clamped: past 1.0 is the case worth knowing about, and
    /// by how much is exactly the thing being reported.
    fn share(self) -> f64 {
        self.worst as f64 / self.budget
    }

    fn level(self) -> Level {
        Level::of(self.share())
    }

    /// The worst cycle as a whole-number percentage of its budget. Fractions of
    /// a percent say nothing about a figure that moves every second.
    fn percent(self) -> String {
        format!("{:.0}", self.share() * 100.0)
    }

    /// The time one cycle has, in whichever unit keeps it to four significant
    /// digits: cycle times span microseconds to milliseconds across machines.
    fn budget(self) -> String {
        let nanos = self.budget as u64;

        if nanos < 1_000 {
            format!("{nanos}ns")
        } else if nanos < 1_000_000 {
            format!("{}.{:03}\u{b5}s", nanos / 1_000, nanos % 1_000)
        } else {
            format!("{}.{:03}ms", nanos / 1_000_000, (nanos % 1_000_000) / 1_000)
        }
    }
}

/// Where a cycle time falls against the time a cycle has.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Nothing measured yet, which is not the same as nothing to do: a mixer
    /// which has never run a cycle must not read as one with headroom to spare.
    #[default]
    Unknown,
    Clear,
    /// Not over the deadline, but close enough that the next scheduling hiccup
    /// will be. Worth showing while there is still time to act on it.
    Tight,
    Over,
}

impl Level {
    /// Every level, which is what anything rendering a set of icons iterates so
    /// that it draws one per band.
    ///
    /// A new variant belongs here as well as in `Level::index`, and the match
    /// there is what makes forgetting land you back in this file.
    pub const ALL: [Level; 4] = [Level::Unknown, Level::Clear, Level::Tight, Level::Over];

    /// Where this level sits in [`Level::ALL`], so that a set of icons can be an
    /// array rather than a search.
    pub(crate) const fn index(self) -> usize {
        match self {
            Level::Unknown => 0,
            Level::Clear => 1,
            Level::Tight => 2,
            Level::Over => 3,
        }
    }

    /// Where "close enough to the deadline to worry" begins. A fifth of a cycle
    /// in hand is about the least that survives an unlucky preemption.
    ///
    /// The same threshold the web UI's DSP dialog bands by, restated here so
    /// that the tray does not depend on the frontend; the two must agree, since
    /// a user reads them side by side.
    const TIGHT: f64 = 0.8;

    fn of(share: f64) -> Level {
        if share >= 1.0 {
            Level::Over
        } else if share >= Self::TIGHT {
            Level::Tight
        } else {
            Level::Clear
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Level, Load, Status};

    /// A quantum of 256 at 48kHz is 5.333ms, and the bands are read off the
    /// worst cycle rather than off the average.
    #[test]
    fn load_is_the_worst_cycle_against_the_deadline() {
        let load = Load::new(256, 48000, 100, 2_100_000).unwrap();
        assert_eq!(load.level(), Level::Clear);
        assert_eq!(load.percent(), "39");
        assert_eq!(load.budget(), "5.333ms");

        let tight = Load::new(256, 48000, 100, 4_500_000).unwrap();
        assert_eq!(tight.level(), Level::Tight);

        let over = Load::new(256, 48000, 100, 6_000_000).unwrap();
        assert_eq!(over.level(), Level::Over);
    }

    /// A graph which has not reported itself yet, and a DSP which has not run,
    /// both have to read as unknown rather than as idle.
    #[test]
    fn load_needs_both_sides_of_the_comparison() {
        assert!(Load::new(0, 48000, 100, 1).is_none());
        assert!(Load::new(256, 0, 100, 1).is_none());
        assert!(Load::new(256, 48000, 0, 0).is_none());

        assert_eq!(Status::default().level(), Level::Unknown);
        assert_eq!(Status::default().summary(), "DSP idle");
    }

    /// `ALL` is what a renderer walks and `index` is what an icon set is keyed
    /// by, so the two disagreeing would silently point a level at another
    /// level's icon.
    #[test]
    fn all_agrees_with_index() {
        for (i, level) in Level::ALL.into_iter().enumerate() {
            assert_eq!(level.index(), i, "{level:?}");
        }
    }

    #[test]
    fn glitches_are_counted_not_listed() {
        let mut status = Status::default();
        assert_eq!(status.glitches_text(), "No glitches");

        status.glitches = 1;
        assert_eq!(status.glitches_text(), "1 glitch");

        status.glitches = 7;
        assert_eq!(status.glitches_text(), "7 glitches");
    }
}
