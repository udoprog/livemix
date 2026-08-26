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
//! the desk's setting, or under `Auto` the period of the endpoint the clock was
//! taken from, and every cycle is that many frames. Every endpoint has a period
//! of its own, and nothing makes the two agree — a machine's built-in
//! microphone and the interface somebody plugged in report different minimums,
//! different maximums, and different fundamentals to round to.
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
//!
//! # The cycle is a setting, so the render endpoint disagrees too
//!
//! The endpoint the clock is taken from used to be the one place the two periods
//! could not differ, because the cycle simply *was* its period. Once the block
//! size became a setting of its own, it could — and [`lead`], the one rule here
//! about the way out, was the last one still counting in cycles. A ceiling of two
//! cycles in front of a device that asks for sixteen of them at a time is a
//! device answered with an eighth of what it asked for, on a desk where nothing
//! is drifting and nothing is late.

/// How many blocks either side may fall behind before frames are dropped.
///
/// Four is enough to absorb a scheduler that missed a wake, and small enough that
/// the latency it can hide stays inaudible.
pub(crate) const FIFO_LIMIT: usize = 4;

/// How many blocks ahead of a render endpoint the mixer may work.
///
/// **Not [`FIFO_LIMIT`], which is where frames start being thrown away.** Those
/// are two different questions and they used to have one answer: a cycle ran
/// while the render FIFO was under the *drop* bound, so the mixer worked up to
/// four blocks ahead of the device and every one of them was latency.
///
/// It is worst on a desk with **no capture endpoint** — playing tracks out to
/// speakers, which is an ordinary way to use livemix. The input half of the rule
/// a cycle starts on is vacuously true when there is nothing to wait for, so
/// cycles run flat out until the FIFO reaches the bound and then stay there;
/// at a 3 ms period, four blocks is about twelve milliseconds given away for
/// nothing.
///
/// Two: one block on its way to the device and one of slack for a wake that came
/// late. Below that a wake which arrives a little early finds nothing to hand
/// over; above it, the extra is only ever delay. The real cushion against a
/// missed wake is the engine buffer behind the endpoint, not this.
///
/// **In blocks of what is [`lead`]'s question**, not this one's — as with
/// [`FIFO_LIMIT`] and [`bound`], and for the same reason.
pub(crate) const RENDER_LEAD: usize = 2;

// Working ahead as far as the guard turns the guard into latency, which is the
// state this was in. Stated here rather than in a test because it is a fact
// about two constants and there is no run of livemix that could make it true
// again.
const _: () = assert!(RENDER_LEAD < FIFO_LIMIT);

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
/// Reduces to `duration * FIFO_LIMIT` when the two agree, which is every
/// endpoint on a machine whose devices all answered alike and whose deck is set
/// to what they answered. The render endpoint the clock was taken from used to be
/// exempt by construction; it is not any more, since the cycle is a setting of
/// its own. See [`lead`].
pub(crate) fn bound(duration: usize, packet: usize) -> usize {
    duration.max(packet) * FIFO_LIMIT
}

/// How many frames a render FIFO may already hold before the mixer stops running
/// cycles into it.
///
/// **The one rule here where two periods disagreeing is a ceiling rather than a
/// cushion.** The others say how much a FIFO is allowed to *hold*; this one is
/// back-pressure, and measured in the cycle alone it does not merely buffer badly
/// — it caps how fast the desk can run. A deck of 32 in front of a device asking
/// for 512 may work two cycles ahead, so a wake of that device is answered with
/// 64 frames of the 512 it asked for: the endpoint is starved every period, the
/// capture FIFOs behind the throttled cycle fill until [`bound`] trims them, and
/// what that trim throws away is counted as clock drift on a desk whose clocks
/// are keeping perfect time.
///
/// So: whichever is larger of [`RENDER_LEAD`] cycles and **one whole packet plus
/// a block of slack**. A device is owed a packet at a time, and one block above
/// that is the same cushion the constant already means — where two whole packets
/// would be a second device period of latency bought for nothing.
///
/// Reduces to `duration * RENDER_LEAD` wherever the packet is the shorter of the
/// two, which is every matched machine and every deck set larger than the device
/// it plays through.
pub(crate) fn lead(duration: usize, packet: usize) -> usize {
    (duration * RENDER_LEAD).max(packet + duration)
}

#[cfg(test)]
mod tests {
    use super::{FIFO_LIMIT, RENDER_LEAD, bound, lead, target};

    /// **What the two functions did before, for the case they were written
    /// for.** An endpoint running at the cycle's own period is the whole of what
    /// a machine with matched devices has, and this is the assertion that says
    /// teaching them about a second period did not move it.
    #[test]
    fn one_period_is_what_it_always_was() {
        for duration in [16, 48, 128, 480, 1024, 8192] {
            assert_eq!(target(duration, duration), duration + duration / 2);
            assert_eq!(bound(duration, duration), duration * FIFO_LIMIT);
            assert_eq!(lead(duration, duration), duration * RENDER_LEAD);
        }
    }

    /// **A deck smaller than the device it plays through is a ceiling, not a
    /// cushion.** The reported case: a deck set to 32 while the playback device
    /// went on running at 512, which dropped samples on the *capture* side —
    /// because the only thing wrong was that the mixer was never allowed to work
    /// far enough ahead to fill one of the device's periods.
    #[test]
    fn a_render_packet_longer_than_the_cycle_is_led_by_its_own_length() {
        let (duration, packet) = (32, 512);

        // The old answer, which is what the cycle used to be gated at.
        let was = duration * RENDER_LEAD;

        assert!(
            was < packet,
            "the old lead was {was}, which is less than the {packet} frames one \
             wake of that device asks for, which is the fault being fixed"
        );

        assert!(
            lead(duration, packet) >= packet + duration,
            "a lead that cannot cover a whole packet is a device answered with \
             part of what it asked for, every period"
        );
    }

    /// **A lead nothing pays for twice.** One packet plus a block is the cushion;
    /// two packets would be a second device period of latency on every desk whose
    /// deck is set below its device.
    #[test]
    fn the_lead_is_one_packet_and_not_two() {
        for (duration, packet) in [(32, 512), (48, 480), (64, 1024), (128, 144)] {
            assert!(
                lead(duration, packet) <= duration.max(packet) * RENDER_LEAD,
                "at a cycle of {duration} and a packet of {packet} the lead is \
                 {}, which is past two of whichever period is longer",
                lead(duration, packet)
            );
        }
    }

    /// **The mixer stops well short of the bound frames are dropped at**, which
    /// is the invariant that keeps back-pressure and the drop guard two separate
    /// questions — restated for two periods, since `RENDER_LEAD < FIFO_LIMIT`
    /// only answers for the case where they agree.
    #[test]
    fn the_lead_always_sits_below_the_bound() {
        let sizes = [1, 16, 32, 48, 64, 128, 144, 240, 441, 480, 1024, 4096, 8192];

        for duration in sizes {
            for packet in sizes {
                let (lead, bound) = (lead(duration, packet), bound(duration, packet));

                assert!(
                    lead < bound,
                    "at a cycle of {duration} and a packet of {packet} the lead \
                     is {lead}, which is at or past the bound of {bound}"
                );

                // And a cycle can always run into an empty one, or the desk
                // stalls with nowhere to put a block it is owed.
                assert!(
                    lead >= duration,
                    "at a cycle of {duration} and a packet of {packet} the lead \
                     is {lead}, which is under one block"
                );
            }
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
             packets passes, which is the fault being fixed"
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
