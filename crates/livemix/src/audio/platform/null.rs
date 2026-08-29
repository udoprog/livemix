//! A mixer with nowhere to send the sound.
//!
//! Not the same as running without audio: `--without-audio` starts no audio thread
//! at all, where this runs the whole desk against a clock of its own and throws the
//! result away. So a headless livemix still processes, meters and records.
//!
//! It also keeps the dispatcher honest — compiled on every target, so
//! `AudioBackend` always has at least one variant.
//!
//! The clock is a sleep, which makes this the one backend whose timing is only as
//! good as the scheduler's. The deadline is advanced by a fixed step rather than
//! from now, or a late wake compounds into a clock that drifts.

use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::mixer::{
    Acquire, Acquired, Clock, Deliveries, Events, PROCESS_ARENA_BYTES, PortIndex, Processor,
    Published, Transport,
};
use crate::{SharedClient, Wake};

/// The rate the desk runs at with nothing to negotiate one with.
const RATE: u32 = 48_000;

/// How many frames a cycle covers.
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

    fn publish_events(&mut self, _: Acquired, _: &Events) -> Published {
        // Nothing was taken, which is the honest answer and the one that keeps
        // the mixer's carry from silently emptying: `acquire` never gives this
        // backend a buffer, so this is unreachable in practice.
        //
        // **Not `unsendable`**, for the same reason: nothing here says a message
        // could never go, only that this backend never took one.
        Published::default()
    }

    fn release(&mut self, _: Acquired) {
        // Unreachable for the reason `publish_events` gives: nothing was ever
        // handed out to give back.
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
