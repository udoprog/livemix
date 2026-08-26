//! A mixer with nowhere to send the sound.
//!
//! **This is not the same as running without audio.** `--without-audio` starts no
//! audio thread: there is no clock, no cycle runs, no plugin is ever called and
//! every meter is dead. This runs the whole desk against a clock of its own and
//! throws the result away — so a headless livemix still processes, still meters,
//! still records, and a machine whose audio stack livemix cannot speak to is
//! still a mixer that can be configured and looked at.
//!
//! It is also what keeps the dispatcher honest. Because this backend is compiled
//! on every target, `AudioBackend` always has at least one variant, so there is
//! no "this platform has nothing" special case to write and no uninhabited enum
//! to match on.
//!
//! # The clock is a sleep, and that is the one thing to know about it
//!
//! Every other backend is paced by a device: a block is due when the hardware
//! says so, and the thread blocks until it does. There is no hardware here, so
//! the cycle is paced against [`Instant`] and the thread sleeps to the next
//! deadline. That makes it the one backend whose timing is only as good as the
//! scheduler's — which is fine, because nothing is listening, and it is why the
//! deadline is advanced by a fixed step rather than from "now": a late wake
//! otherwise compounds into a clock that drifts slower and slower.

use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::mixer::{
    Acquire, Acquired, Clock, Deliveries, Events, PROCESS_ARENA_BYTES, PortIndex, Processor,
    Transport,
};
use crate::{SharedClient, Wake};

/// The rate the desk runs at with nothing to negotiate one with.
///
/// Every rate is arbitrary here, so this is the one most of the machine is
/// already at.
const RATE: u32 = 48_000;

/// How many frames a cycle covers.
///
/// Larger than a device backend would ask for, deliberately: nothing is waiting
/// for this audio, so the only thing latency costs is wakeups.
const DURATION: usize = 1024;

/// The mixer with no audio stack under it.
pub(crate) struct AudioBackend<'a> {
    inner: Processor,
    transport: Silence,
    shutdown: &'a Wake,
    notify: &'a Wake,
    #[expect(dead_code, reason = "the desk is here; only the sound card is not")]
    client: &'a SharedClient,
}

impl<'a> AudioBackend<'a> {
    pub(crate) fn new(
        shutdown: &'a Wake,
        notify: &'a Wake,
        client: &'a SharedClient,
        _: Option<String>,
    ) -> Result<Self> {
        tracing::info!(
            rate = RATE,
            duration = DURATION,
            "Running with no audio backend: the desk works, the sound goes nowhere"
        );

        Ok(Self {
            inner: Processor::new(),
            transport: Silence::default(),
            shutdown,
            notify,
            client,
        })
    }

    pub(crate) fn run(&mut self) -> Result<()> {
        // Asked for here too: nothing is listening, but the cycle still has a
        // deadline it is meant to hold, and a null backend that drifted would
        // measure differently from a real one for no reason worth having.
        let _pro_audio = realtime::ProAudio::join();

        let step = Duration::from_nanos(
            (DURATION as u64)
                .saturating_mul(1_000_000_000)
                .checked_div(u64::from(RATE))
                .unwrap_or(0)
                .max(1),
        );

        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);
        let mut due = Instant::now();

        loop {
            // Advanced by a fixed step rather than from `now`, so a wake that
            // came late is one cycle late rather than the start of a clock that
            // runs progressively slower.
            due += step;

            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            } else {
                // So far behind that catching up one cycle at a time would spin
                // without sleeping. Give up the arrears and pace from here.
                due = Instant::now();
            }

            if self.shutdown.take()? {
                break;
            }

            if self.notify.take()? {
                // Where a control-plane pass will go, exactly as in the other
                // backends. Taken rather than left standing so the doorbell does
                // not spin the loop.
            }

            alloc.reset();
            self.inner.process(&alloc, &mut self.transport)?;
        }

        Ok(())
    }
}

/// A transport with no ports on either side.
///
/// **Cycles run; nothing is carried.** Giving the desk ports it could route to
/// would mean deciding what a strip is bound to here, and that is the control
/// plane's job rather than a backend's — so this answers the clock honestly and
/// answers everything else with nothing. When the control plane is shared, this
/// is where a set of purely notional ports would go, and the desk would meter
/// its own output with no device in sight.
#[derive(Default)]
struct Silence {
    cycle: u32,
}

impl Transport for Silence {
    fn clock(&self) -> Option<Clock> {
        Some(Clock {
            rate: RATE,
            duration: DURATION,
            cycle: self.cycle,
            nanos: Some(
                (DURATION as u64)
                    .saturating_mul(1_000_000_000)
                    .checked_div(u64::from(RATE))
                    .unwrap_or(0),
            ),
        })
    }

    fn start_cycle(&mut self) -> Result<bool> {
        Ok(true)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        self.cycle = self.cycle.wrapping_add(1);
        Ok(None)
    }

    fn inputs(&mut self, _: u32, _: &mut dyn FnMut(PortIndex, &mut dyn Deliveries)) -> Result<()> {
        Ok(())
    }

    fn output_ports(&self, _: &mut dyn FnMut(PortIndex)) {}

    fn has_peers(&self, _: PortIndex) -> bool {
        false
    }

    fn acquire(&mut self, _: PortIndex, _: u32) -> Result<(Acquired, usize), Acquire> {
        // `Unnegotiated` rather than `Busy`: there is no buffer because there is
        // no device, which is a setup state and not a missed deadline. Reporting
        // it as busy would paint an xrun across the health window every cycle.
        Err(Acquire::Unnegotiated)
    }

    fn publish(&mut self, _: Acquired, _: &[f32]) -> u32 {
        0
    }

    fn publish_events(&mut self, _: Acquired, _: &Events) -> (usize, u32) {
        // Nothing was taken, which is the honest answer and the one that keeps
        // the mixer's carry from silently emptying: `acquire` never gives this
        // backend a buffer, so this is unreachable in practice.
        (0, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::{DURATION, RATE, Silence};
    use crate::mixer::{Acquire, PortIndex, Transport};

    /// The clock advances by exactly one per cycle and reports the rate it was
    /// built with, which is the whole of what this backend promises.
    #[test]
    fn the_clock_runs_even_though_nothing_is_carried() {
        let mut silence = Silence::default();

        let clock = silence.clock().expect("a null backend still has a clock");
        assert_eq!(clock.rate, RATE);
        assert_eq!(clock.duration, DURATION);
        assert_eq!(clock.cycle, 0);

        assert!(silence.start_cycle().expect("a cycle to run"));
        silence.end_cycle().expect("a cycle to end");

        assert_eq!(silence.clock().expect("a clock").cycle, 1);
    }

    /// **A port with no device is unnegotiated, not busy.** The two are counted
    /// differently: busy is a missed deadline and shows as an xrun, and a desk
    /// with nowhere to send audio has not missed anything.
    #[test]
    fn having_nowhere_to_publish_is_not_an_xrun() {
        let mut silence = Silence::default();

        assert!(matches!(
            silence.acquire(PortIndex::new(0), 0),
            Err(Acquire::Unnegotiated)
        ));
    }
}
