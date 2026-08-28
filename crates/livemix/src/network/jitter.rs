//! Holding a run back so that a later one can be waited for.
//!
//! A run that arrives out of order arrived fine and took a different way round.
//! Over the control socket that cannot happen, so until there were datagrams there
//! was nothing here to solve — a depth chosen before then would have been a default
//! picked against no evidence. On the datagram path a reordered run is
//! indistinguishable from a lost one downstream, and
//! [`super::stream::Arriving`] counts it as late and drops it, which is right with
//! no buffer and wrong with a small one.
//!
//! The trade is latency against dropouts, and only the person listening knows which
//! way they want it: waiting costs the time whether or not the run turns up, and
//! not waiting costs the run when it was merely late. So the depth is a setting and
//! its default is none.
//!
//! Depth is counted in runs — one wakeup's worth of one stream — so it is how many
//! runs out of order this will wait through. For a block of audio a run is a cycle
//! and the same number is a time; said in runs rather than converted, since the two
//! are not the same unit.

use std::collections::BTreeMap;

/// The most a link will hold, whatever the setting says.
pub(crate) const MAX_DEPTH: u32 = 64;

/// One stream's held runs.
#[derive(Debug, Default)]
pub(crate) struct Jitter {
    held: BTreeMap<u64, Vec<u8>>,
    next: Option<u64>,
}

impl Jitter {
    /// Take one run, and put whatever is now ready into `out`, in order.
    pub(crate) fn take(
        &mut self,
        depth: u32,
        seq: u64,
        messages: &[u8],
        out: &mut Vec<(u64, Vec<u8>)>,
    ) {
        out.clear();

        if depth == 0 {
            out.push((seq, messages.to_vec()));
            return;
        }

        // Older than what has already gone out. Dropped here rather than held,
        // because releasing it now would be a note-off arriving before the note
        // it stops — the one thing being *in order* is worth.
        if seq < self.wanted() {
            return;
        }

        self.held.insert(seq, messages.to_vec());

        // **Give up on the gap once the buffer is full**, oldest first. A run
        // held for a predecessor that is never coming is a link that stops
        // rather than one that loses a message, and stopping is the one thing
        // this path may not do.
        while self.held.len() as u32 > depth.min(MAX_DEPTH) {
            let Some((&first, _)) = self.held.iter().next() else {
                break;
            };

            self.release(first, out);
        }

        // And everything that is now consecutive, which on a link that is not
        // losing anything is every run, one at a time, the moment it arrives.
        while self.held.contains_key(&self.wanted()) {
            let wanted = self.wanted();
            self.release(wanted, out);
        }
    }

    /// The sequence this is waiting for; see [`Jitter::next`].
    #[inline]
    fn wanted(&self) -> u64 {
        self.next.unwrap_or(1)
    }

    /// Let one held run go, and say what follows it.
    fn release(&mut self, seq: u64, out: &mut Vec<(u64, Vec<u8>)>) {
        if let Some(messages) = self.held.remove(&seq) {
            out.push((seq, messages));
        }

        self.next = Some(seq + 1);
    }

    /// Let everything held go, in order.
    pub(crate) fn flush(&mut self, out: &mut Vec<(u64, Vec<u8>)>) {
        out.clear();

        let held = core::mem::take(&mut self.held);

        for (seq, messages) in held {
            self.next = Some(seq + 1);
            out.push((seq, messages));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Jitter, MAX_DEPTH};

    /// Everything that came out, as one list.
    fn took(jitter: &mut Jitter, depth: u32, runs: &[(u64, u8)]) -> Vec<u8> {
        let mut got = Vec::new();
        let mut out = Vec::new();

        for &(seq, byte) in runs {
            jitter.take(depth, seq, &[byte], &mut out);
            got.extend(out.iter().map(|(_, run)| run[0]));
        }

        got
    }

    /// **A depth of none is what every link had before this existed**, and it is
    /// the default: a run goes straight through, and a path that cannot reorder
    /// pays nothing for a buffer that would never hold anything.
    #[test]
    fn a_depth_of_none_holds_nothing() {
        let mut jitter = Jitter::default();
        assert_eq!(
            took(&mut jitter, 0, &[(1, 10), (3, 30), (2, 20)]),
            [10, 30, 20]
        );
    }

    /// **Out of order in, in order out.** The whole of what this buys: what
    /// comes out is what the network would have delivered had it not taken two
    /// ways round, so nothing below has to know this exists.
    #[test]
    fn a_run_that_took_the_long_way_round_is_put_back_in_place() {
        let mut jitter = Jitter::default();
        assert_eq!(
            took(&mut jitter, 4, &[(1, 10), (3, 30), (2, 20)]),
            [10, 20, 30]
        );
    }

    /// **A gap is given up on rather than waited on forever.** A run held for a
    /// predecessor that is never coming is a link that stops instead of one that
    /// loses a message, and stopping is the one thing this path may not do.
    #[test]
    fn a_gap_is_given_up_on_once_the_buffer_is_full() {
        let mut jitter = Jitter::default();

        // Two never arrive. With room for two, the third and fourth wait — and
        // the fifth is one too many, so the wait ends and what is held goes.
        assert_eq!(
            took(&mut jitter, 2, &[(1, 10), (3, 30), (4, 40), (5, 50)]),
            [10, 30, 40, 50]
        );
    }

    /// A run older than what has already gone out is dropped rather than held:
    /// releasing it now would be a note-off arriving before the note it stops.
    #[test]
    fn a_run_older_than_what_has_played_is_dropped() {
        let mut jitter = Jitter::default();

        assert_eq!(
            took(&mut jitter, 4, &[(1, 10), (2, 20), (3, 30), (2, 99)]),
            [10, 20, 30]
        );
    }

    /// **The depth a row asks for is not the depth it gets past a point.** The
    /// number comes out of stored configuration and a row can say anything; what
    /// an enormous one would buy is nothing, and what it would cost is a link
    /// that answers minutes late while appearing to work.
    #[test]
    fn a_depth_past_the_ceiling_is_the_ceiling() {
        let mut jitter = Jitter::default();

        // One that never arrives, and then more runs than the ceiling allows to
        // be held for it. The wait has to end at the ceiling rather than at what
        // was asked for.
        let runs = (2..=(MAX_DEPTH as u64 + 2))
            .map(|seq| (seq, seq as u8))
            .collect::<Vec<_>>();

        let got = took(&mut jitter, u32::MAX, &runs);

        assert!(
            !got.is_empty(),
            "an enormous depth held everything and answered nothing"
        );
    }

    /// What is held when a stream ends is signal that arrived. Let go rather
    /// than dropped, because losing it to tidiness is still losing it.
    #[test]
    fn what_is_held_when_a_stream_ends_is_let_go() {
        let mut jitter = Jitter::default();
        let mut out = Vec::new();

        jitter.take(4, 1, &[10], &mut out);
        jitter.take(4, 3, &[30], &mut out);
        assert!(out.is_empty(), "a run waiting on a gap was released early");

        jitter.flush(&mut out);
        assert_eq!(out, [(3, vec![30])]);
    }
}
