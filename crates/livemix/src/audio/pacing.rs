//! How much a FIFO between two clocks is asked to hold.
//!
//! **Rules about numbers rather than about devices**, which is why they are here
//! and compiled everywhere rather than inside the one backend that uses them. The
//! cases worth stating — an endpoint that delivers in lumps far larger than the
//! cycle, a late wake carrying two of them — are ones no particular sound card
//! can be relied on to produce, so a test is the only place they happen on
//! purpose.
//!
//! # Two periods, not one
//!
//! A backend that opens its own devices runs the mixer at **one** block size:
//! whichever endpoint the clock was taken from decides it, and every cycle is
//! that many frames. Every *other* endpoint has a period of its own, and nothing
//! makes the two agree — a machine's built-in microphone and the interface
//! somebody plugged in report different minimums, different maximums, and
//! different fundamentals to round to.
//!
//! So a capture FIFO is filled in lumps of the endpoint's period and drained in
//! lumps of the cycle's, and its fill sawtooths by the larger of the two whatever
//! the clocks are doing. Sizing it against the cycle alone — which is what this
//! did, for every endpoint, because the cycle was the only period in hand —
//! bounds it below the height of its own sawtooth: ordinary bursts then overflow
//! it, frames are dropped, and the drop is counted as clock drift. Which is what
//! it is called on the DSP panel, so a desk in that state reports "Clock ahead"
//! against a pair of clocks that are keeping perfect time.
//!
//! It is worst under a quantum of `Auto`, because `Auto` asks each endpoint
//! separately for the shortest period it will take: an interface answering 144
//! frames beside a microphone answering 480 is the ordinary shape of a laptop
//! with something plugged into it.

/// How many blocks either side may fall behind before frames are dropped.
///
/// Four is enough to absorb a scheduler that missed a wake, and small enough that
/// the latency it can hide stays inaudible.
pub(crate) const FIFO_LIMIT: usize = 4;

/// The fill a drifting FIFO is held at, and so what it costs in latency.
///
/// **The floor is not zero, it is one whole block.** A cycle runs only once every
/// input is holding `duration` frames, so a target of one block is a target
/// sitting exactly on the edge at which the desk stalls: a wake that delivers a
/// few frames short defers the cycle for every endpoint at once, and the render
/// side goes on draining meanwhile. What is worth choosing is the *slack* above
/// that edge.
///
/// **The slack is half of whatever arrives at a time**, which is the endpoint's
/// own period rather than the cycle's. A fill that is topped up `packet` frames
/// at a time swings by `packet`, so aiming half a packet above the floor is
/// aiming at the middle of the swing — the one place a reading is as likely to be
/// high as low, which is what the loop in front of it is trying to average.
/// Aiming at half a *cycle* above the floor, where a packet is three cycles long,
/// is aiming below the bottom of the swing and asking the loop to correct a fill
/// that is never there.
///
/// Read the other way: a capture path costs one block plus this, so the way to
/// make it cheaper is a shorter block on both sides, not a thinner cushion.
pub(crate) fn target(duration: usize, packet: usize) -> usize {
    duration + packet / 2
}

/// The bound a FIFO is trimmed at, past which the oldest frames are dropped.
///
/// **Measured in whichever period is longer.** The bound exists to catch a
/// scheduler that stopped serving one side for a while, and "a while" is counted
/// in whatever that side moves at a time: four cycles is four wakes to the mixer
/// but less than one wake to an endpoint whose period is longer than the cycle.
/// A bound below one packet is a bound the very first delivery trips.
///
/// Reduces to `duration * FIFO_LIMIT` when the two agree, which is every render
/// endpoint the clock was taken from and every capture endpoint on a machine
/// whose devices all answered alike.
pub(crate) fn bound(duration: usize, packet: usize) -> usize {
    duration.max(packet) * FIFO_LIMIT
}

#[cfg(test)]
mod tests {
    use super::{FIFO_LIMIT, bound, target};

    /// **What the two functions did before, for the case they were written
    /// for.** An endpoint running at the cycle's own period is the whole of what
    /// a machine with matched devices has, and this is the assertion that says
    /// teaching them about a second period did not move it.
    #[test]
    fn one_period_is_what_it_always_was() {
        for duration in [16, 48, 128, 480, 1024, 8192] {
            assert_eq!(target(duration, duration), duration + duration / 2);
            assert_eq!(bound(duration, duration), duration * FIFO_LIMIT);
        }
    }

    /// **A packet longer than the cycle is held above its own height, not the
    /// cycle's.** The reported case: an interface that took 144 frames beside a
    /// microphone that would not go below 480.
    #[test]
    fn a_long_packet_is_bounded_by_its_own_length() {
        let (duration, packet) = (144, 480);

        // The old answer, which is what the bound used to be for this endpoint.
        let was = duration * FIFO_LIMIT;

        assert!(
            was < packet * 2,
            "the old bound was {was}, which a wake carrying two {packet}-frame \
             packets passes — which is the fault being fixed"
        );

        assert!(
            bound(duration, packet) >= packet * 2,
            "a bound that cannot hold two packets is one an ordinary late wake \
             trips"
        );
    }

    /// **A FIFO is never asked to hold more than it may.** The invariant the old
    /// pair had — a target at or past the bound is a FIFO that drops frames on
    /// the way to where it is being aimed — restated for two periods, and checked
    /// across the whole range livemix can be asked for rather than at the sizes
    /// somebody thought of.
    #[test]
    fn the_target_always_sits_below_the_bound() {
        let sizes = [1, 16, 32, 48, 64, 128, 144, 240, 441, 480, 1024, 4096, 8192];

        for duration in sizes {
            for packet in sizes {
                let (target, bound) = (target(duration, packet), bound(duration, packet));

                assert!(
                    target < bound,
                    "at a cycle of {duration} and a packet of {packet} the target \
                     is {target}, which is at or past the bound of {bound}"
                );

                // And it is never below the floor a cycle needs, or the desk
                // stalls waiting for frames the loop is holding it under.
                assert!(
                    target >= duration,
                    "at a cycle of {duration} and a packet of {packet} the target \
                     is {target}, which is under one block"
                );
            }
        }
    }
}
