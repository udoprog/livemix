//! A mixer with nowhere to send the sound.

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
            due += step;

            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            } else {
                due = Instant::now();
            }

            if self.shutdown.take()? {
                break;
            }

            if self.notify.take()? {}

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
        Err(Acquire::Unnegotiated)
    }

    fn publish(&mut self, _: Acquired, _: &[f32]) -> u32 {
        0
    }

    fn publish_events(&mut self, _: Acquired, _: &Events) -> Published {
        Published::default()
    }

    fn release(&mut self, _: Acquired) {}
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
