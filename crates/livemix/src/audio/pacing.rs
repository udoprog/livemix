//! How much a FIFO between two clocks is asked to hold.

/// How many blocks either side may fall behind before frames are dropped.
pub(crate) const FIFO_LIMIT: usize = 4;

/// How many blocks ahead of a render endpoint the mixer may work.
pub(crate) const RENDER_LEAD: usize = 2;

const _: () = assert!(RENDER_LEAD < FIFO_LIMIT);

/// The fill a drifting FIFO is held at, and so what it costs in latency.
pub(crate) fn target(duration: usize, packet: usize) -> usize {
    duration + packet / 2
}

/// The bound a FIFO is trimmed at, past which the oldest frames are dropped.
pub(crate) fn bound(duration: usize, packet: usize) -> usize {
    duration.max(packet) * FIFO_LIMIT
}

/// How many frames a render FIFO may already hold before the mixer stops running
/// cycles into it.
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

                assert!(
                    target >= duration,
                    "at a cycle of {duration} and a packet of {packet} the target \
                     is {target}, which is under one block"
                );
            }
        }
    }
}
