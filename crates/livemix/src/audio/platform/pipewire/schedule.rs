//! When a cycle's mix may run, with no links between livemix's own nodes to
//! say so.
//!
//! Every livemix node shares one `node.group`, so they run under one driver and
//! in one cycle, but a group adds no ordering. The input side (the anchor,
//! every capture stream and every virtual sink) runs as its own peers finish;
//! the mix runs once the last of them has, and then triggers the output side,
//! whose `node.trigger` keeps it waiting for exactly that. Nobody blocks in a
//! process callback.

use std::collections::HashMap;

use client::ClientNodeId;

/// Which way data crosses a livemix node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    /// Data enters livemix here, and the mix waits for it.
    Input,
    /// Data leaves livemix here, once the mix has triggered it.
    Output,
}

/// One cycle of one driver.
pub(super) type Cycle = (u32, u32);

/// Which input-side nodes have run in which cycle, and whether that cycle has
/// been mixed.
///
/// What a cycle waits for is every input-side node that ran in the cycle
/// before, so a node only counts once it is actually being scheduled: one just
/// created, or whose driver has not reached it yet, cannot hold the mix back.
/// One that stops running drops out after the one cycle it was missed in,
/// which the driver reports as an xrun like any other late node.
#[derive(Default)]
pub(super) struct Schedule {
    ran: HashMap<ClientNodeId, Cycle>,
    mixed: Option<Cycle>,
}

impl Schedule {
    /// Forget a node that has gone.
    pub(super) fn forget(&mut self, node: ClientNodeId) {
        self.ran.remove(&node);
    }

    /// Record that the input-side `node` ran in `cycle`, answering whether
    /// that leaves nothing else the cycle's mix waits for. `participants` is
    /// every input-side node there is, the arriving one included.
    pub(super) fn arrive(
        &mut self,
        node: ClientNodeId,
        (driver, cycle): Cycle,
        participants: impl IntoIterator<Item = ClientNodeId>,
    ) -> bool {
        self.ran.insert(node, (driver, cycle));

        if self.mixed == Some((driver, cycle)) {
            return false;
        }

        let previous = (driver, cycle.wrapping_sub(1));

        for participant in participants {
            match self.ran.get(&participant) {
                Some(&ran) if ran == (driver, cycle) => {}
                Some(&ran) if ran == previous => return false,
                _ => {}
            }
        }

        self.mixed = Some((driver, cycle));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHOR: ClientNodeId = ClientNodeId::new(0);
    const MIC: ClientNodeId = ClientNodeId::new(1);
    const SINK: ClientNodeId = ClientNodeId::new(2);

    const ALL: [ClientNodeId; 3] = [ANCHOR, MIC, SINK];

    /// **The last input to arrive starts the mix**, whichever one it is, and
    /// the mix runs once.
    #[test]
    fn the_last_input_to_arrive_starts_the_mix() {
        for order in [
            [ANCHOR, MIC, SINK],
            [SINK, ANCHOR, MIC],
            [MIC, SINK, ANCHOR],
        ] {
            let cycle = 2 + order.iter().map(|n| n.index() as u32).sum::<u32>();
            let mut schedule = Schedule::default();

            for node in ALL {
                schedule.arrive(node, (7, cycle - 1), ALL);
            }

            assert!(!schedule.arrive(order[0], (7, cycle), ALL));
            assert!(!schedule.arrive(order[1], (7, cycle), ALL));
            assert!(schedule.arrive(order[2], (7, cycle), ALL));
            assert!(
                !schedule.arrive(order[2], (7, cycle), ALL),
                "a cycle is mixed once"
            );
        }
    }

    /// **A node nobody has scheduled yet holds nothing back.** A capture stream
    /// just made, or not yet reached by the driver, would otherwise silence
    /// every output until it first ran.
    #[test]
    fn a_node_that_has_not_run_yet_is_not_waited_for() {
        let mut schedule = Schedule::default();

        assert!(schedule.arrive(ANCHOR, (7, 1), ALL), "the anchor alone");
        assert!(!schedule.arrive(MIC, (7, 1), ALL), "late, already mixed");

        assert!(!schedule.arrive(ANCHOR, (7, 2), ALL));
        assert!(schedule.arrive(MIC, (7, 2), ALL), "now it is waited for");
    }

    /// **A node that stops running stops being waited for** after the one
    /// cycle it was missed in.
    #[test]
    fn a_node_that_stops_running_drops_out() {
        let mut schedule = Schedule::default();

        for node in ALL {
            schedule.arrive(node, (7, 1), ALL);
        }

        assert!(!schedule.arrive(ANCHOR, (7, 2), ALL));
        assert!(!schedule.arrive(MIC, (7, 2), ALL));

        assert!(!schedule.arrive(ANCHOR, (7, 3), ALL));
        assert!(schedule.arrive(MIC, (7, 3), ALL), "the sink missed cycle 2");
    }

    /// A new driver is a new count: what ran under the old one is not waited
    /// for under it.
    #[test]
    fn a_new_driver_starts_a_new_count() {
        let mut schedule = Schedule::default();

        for node in ALL {
            schedule.arrive(node, (7, 1), ALL);
        }

        assert!(schedule.arrive(ANCHOR, (9, 100), ALL));
        assert!(!schedule.arrive(MIC, (9, 100), ALL));
        assert!(!schedule.arrive(ANCHOR, (9, 101), ALL));
        assert!(schedule.arrive(MIC, (9, 101), ALL));
    }

    /// The count survives the cycle counter wrapping.
    #[test]
    fn the_cycle_counter_wraps() {
        let mut schedule = Schedule::default();

        for node in ALL {
            schedule.arrive(node, (7, u32::MAX), ALL);
        }

        assert!(!schedule.arrive(ANCHOR, (7, 0), ALL));
        assert!(!schedule.arrive(MIC, (7, 0), ALL));
        assert!(schedule.arrive(SINK, (7, 0), ALL));
    }

    /// A node that has gone is not waited for.
    #[test]
    fn a_forgotten_node_is_not_waited_for() {
        let mut schedule = Schedule::default();

        for node in ALL {
            schedule.arrive(node, (7, 1), ALL);
        }

        schedule.forget(SINK);

        assert!(!schedule.arrive(ANCHOR, (7, 2), [ANCHOR, MIC]));
        assert!(schedule.arrive(MIC, (7, 2), [ANCHOR, MIC]));
    }
}
