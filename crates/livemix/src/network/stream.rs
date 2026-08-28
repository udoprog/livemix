//! One run of signal across a link, and what a gap in it means.
//!
//! # A counter, not a clock
//!
//! Two machines' clocks disagree, and a link that reasoned about *when* a
//! message was sent would be reasoning about that disagreement. So what a frame
//! carries is how many runs have gone before it, which answers the only question
//! a receiver can act on: was anything lost, and how much.
//!
//! # What is done about a gap
//!
//! Nothing, and that is deliberate. The messages are gone and cannot be invented
//! — a note-on that did not arrive is not something to synthesize, because the
//! note-off that follows it *will* arrive and would then stop a note nothing
//! started. What a gap gets is a count, which is what says a link is losing
//! signal rather than that a desk is behaving strangely.
//!
//! The exception is what the panic is for: a gap on a MIDI stream may have taken
//! a note-off with it, and the honest answer to "something was lost and it might
//! have been the thing that stops a note" is a button somebody presses.

use peer::StreamId;

/// What has arrived on one stream, and what has not.
#[derive(Debug, Default)]
pub(crate) struct Arriving {
    last: u64,
    lost: u64,
    late: u64,
}

impl Arriving {
    /// Take one run's sequence, answering whether it is one to act on.
    pub(crate) fn take(&mut self, seq: u64) -> bool {
        if seq <= self.last {
            self.late += 1;
            return false;
        }

        // Everything between them never arrived. Counted rather than waited for:
        // this is not a reassembly buffer, and a run held back for a
        // predecessor that is never coming is a link that stops instead of one
        // that loses a message.
        self.lost += seq - self.last - 1;
        self.last = seq;
        true
    }

    /// How many runs never arrived, and how many arrived too late, since the
    /// last time this was asked.
    pub(crate) fn take_faults(&mut self) -> (u64, u64) {
        (
            core::mem::take(&mut self.lost),
            core::mem::take(&mut self.late),
        )
    }
}

/// What is being sent on one stream.
#[derive(Debug, Default)]
pub(crate) struct Sending {
    seq: u64,
}

impl Sending {
    /// The sequence for the next run.
    pub(crate) fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

/// One live socket between this machine and another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LinkId(u64);

impl LinkId {
    /// The next one, which is only ever compared against others from here.
    pub(crate) fn next() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};

        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl LinkId {
    /// This link's own number, for the identifiers a peer's ports are published
    /// under; see [`super::remote`].
    #[inline]
    pub(crate) fn index(self) -> u64 {
        self.0
    }
}

impl core::fmt::Display for LinkId {
    #[inline]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

/// Which end of a link numbered a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Offered {
    Here,
    There,
}

impl Offered {
    /// How a run on this stream says whose numbering it is in, from the point of
    /// view of the end *sending* it.
    #[inline]
    pub(crate) fn mine(self) -> bool {
        matches!(self, Offered::Here)
    }

    /// And the way back: what a run that arrived saying `mine` is, from here.
    #[inline]
    pub(crate) fn heard(mine: bool) -> Self {
        match mine {
            true => Offered::There,
            false => Offered::Here,
        }
    }
}

/// Which stream a run belongs to, on which link, in whose numbering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Stream {
    pub(crate) link: LinkId,
    pub(crate) offered: Offered,
    pub(crate) stream: StreamId,
}

#[cfg(test)]
mod tests {
    use super::{Arriving, Sending};

    /// Sequences count from one, so a receiver's first run is never mistaken
    /// for the absence of one.
    #[test]
    fn a_stream_counts_from_one() {
        let mut sending = Sending::default();

        assert_eq!(sending.next(), 1);
        assert_eq!(sending.next(), 2);
    }

    /// **A gap is counted and moved past.** The messages are gone and cannot be
    /// invented: a note-on that never arrived must not be synthesized, or the
    /// note-off that *does* arrive stops a note nothing started.
    #[test]
    fn a_gap_is_counted_and_the_run_is_still_taken() {
        let mut arriving = Arriving::default();

        assert!(arriving.take(1));
        assert!(arriving.take(2));
        assert_eq!(arriving.take_faults(), (0, 0));

        // Three and four never came.
        assert!(arriving.take(5));
        assert_eq!(arriving.take_faults(), (2, 0));
        assert_eq!(arriving.take_faults(), (0, 0), "it counted them twice");
    }

    /// **A run that arrives after a later one is not played.** Its messages are
    /// older than what has already gone out, and a note-off arriving before the
    /// note it stops is a note that never stops.
    #[test]
    fn a_late_run_is_refused_rather_than_reordered() {
        let mut arriving = Arriving::default();

        // Consecutive, so that what is counted below is lateness alone and not
        // a gap this test is not about.
        assert!(arriving.take(1));
        assert!(arriving.take(2));

        assert!(!arriving.take(1));
        assert!(!arriving.take(2), "the same run twice is one of them late");

        assert_eq!(arriving.take_faults(), (0, 2));

        // And the stream carries on from where it had got to.
        assert!(arriving.take(3));
        assert_eq!(arriving.take_faults(), (0, 0));
    }

    /// **A stream begins at one, so a first run of four is three lost.**
    #[test]
    fn a_stream_that_starts_late_started_at_one() {
        let mut arriving = Arriving::default();

        assert!(arriving.take(4));
        assert_eq!(arriving.take_faults(), (3, 0));

        // And a stream whose first run is its first run has lost nothing.
        let mut arriving = Arriving::default();

        assert!(arriving.take(1));
        assert_eq!(arriving.take_faults(), (0, 0));
    }
}
