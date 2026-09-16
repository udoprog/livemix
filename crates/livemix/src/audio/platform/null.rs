//! A mixer with nowhere to send the sound.

use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::audio::control;
use crate::mixer::{
    Acquire, Acquired, Clock, Deliveries, Events, PROCESS_ARENA_BYTES, PortIndex, Processor,
    Published, Transport,
};
use crate::{SharedClient, Wake};

/// The rate the desk runs at with nothing to negotiate one with.
pub(super) const RATE: u32 = 48_000;

/// How many frames a cycle covers.
const DURATION: usize = 1024;

/// The mixer with no audio stack under it.
pub(crate) struct AudioBackend<'a> {
    inner: Processor,
    control: super::null_control::Control,
    transport: Silence,
    shutdown: &'a Wake,
    notify: &'a Wake,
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
            control: super::null_control::Control::default(),
            transport: Silence::default(),
            shutdown,
            notify,
            client,
        })
    }

    pub(crate) fn run(&mut self) -> Result<()> {
        self.client.initialize(false);
        self.reconcile()?;
        self.client.shared().set_graph_rate(RATE);
        self.client.shared().set_graph_quantum(DURATION as u32);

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

            if self.notify.take()? {
                self.reconcile()?;
            }

            self.cycle(&mut alloc)?;
        }

        Ok(())
    }

    fn reconcile(&mut self) -> Result<()> {
        self.control
            .update(self.client, &mut self.inner, &mut self.transport.inject)?;
        self.control.inputs(&mut self.transport.inputs);
        Ok(())
    }

    fn cycle(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        alloc.reset();
        {
            let shared = self.client.shared();
            control::deliver_auditions(&mut self.inner, &shared);
        }
        self.inner.process(alloc, &mut self.transport)?;
        let shared = self.client.shared();
        control::deliver_controllers(&mut self.control.feedback, &mut self.inner, &shared);
        control::deliver_feedback(&mut self.control.feedback, &mut self.inner, &shared);
        control::publish_carries(&mut self.inner, self.client);
        Ok(())
    }
}

/// Internal sources can arrive, but no endpoint delivers to external devices.
#[derive(Default)]
struct Silence {
    cycle: u32,
    inputs: Vec<PortIndex>,
    inject: Option<crate::mixer::Injection>,
}

struct EmptyDeliveries;

impl Deliveries for EmptyDeliveries {
    fn carries_events(&mut self, _: bool) {}

    fn next(&mut self) -> Option<crate::mixer::Delivery<'_>> {
        None
    }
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

    fn inputs(
        &mut self,
        _: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        // An attached endpoint is present even on a quiet MIDI cycle. Omitting
        // it would look like a disconnected source and release held notes.
        for &port in &self.inputs {
            visit(port, &mut EmptyDeliveries);
        }
        if let Some(inject) = self.inject.as_mut() {
            inject.visit(visit);
        }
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

    /// The connection a strike on the virtual instrument comes from, where a
    /// test is not about whose strike it is. A key held down belongs to the
    /// browser that struck it, and every test here has one browser in it.
    const HAND: usize = 0;

    #[test]
    fn internal_cycles_fan_out_and_release_across_endpoint_changes() {
        use api::{Direction, Kind};
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        state.set_virtual_instrument(true);
        let pairs = [Kind::None, Kind::Mono, Kind::Stereo].map(|kind| {
            let input = state.add_port(Direction::Input, kind, true);
            let output = state.add_port(Direction::Output, Kind::None, true);
            state.set_port_output_channels(input, output, api::ChannelMap::AUTO);
            state.add_graph_link(
                input,
                kind.channels() as u32,
                crate::shared::virtual_instrument::rule(),
            );
            (input, output)
        });
        let client = shared.notify_client();
        client.initialize(false);
        let shutdown = crate::Wake::new().unwrap();
        let notify = crate::Wake::new().unwrap();
        let mut backend = super::AudioBackend::new(&shutdown, &notify, &client, None).unwrap();
        let mut alloc = bumpalo::Bump::with_capacity(crate::mixer::PROCESS_ARENA_BYTES);
        backend.reconcile().unwrap();
        state.virtual_note(HAND, 0, 60, 96);
        backend.reconcile().unwrap();
        backend.cycle(&mut alloc).unwrap();
        for (input, output) in pairs {
            for id in [input, output] {
                let meter = state.ports().lock()[&id].meter.load();
                assert_eq!(meter.midi, 97.0 / 128.0);
                assert!(matches!(
                    meter.message.read(),
                    api::MidiMessage::Voice { held: true, .. }
                ));
            }
        }

        // These mutations reuse the strip, but not its old event endpoint.
        state.set_port_kind(pairs[2].0, Kind::None);
        state.set_port_config(
            pairs[1].0,
            api::ConfigField::MidiEnabled.key(),
            false.into(),
        );
        state.remove_port(pairs[0].0);
        backend.reconcile().unwrap();
        backend.cycle(&mut alloc).unwrap();
        for (_, output) in pairs.into_iter().skip(1) {
            let destination = backend
                .inner
                .outputs
                .iter()
                .find(|p| p.id == output)
                .unwrap();
            assert_eq!(
                destination.channels[0]
                    .events
                    .iter()
                    .map(|event| event.data.to_vec())
                    .collect::<Vec<_>>(),
                [vec![0x80, 60, 0]],
                "the destination must receive the old held note's release"
            );
        }
        let retired_output = backend
            .inner
            .outputs
            .iter()
            .position(|p| p.id == pairs[0].1)
            .unwrap();
        assert!(
            backend
                .inner
                .output_release_pending(retired_output, pairs[0].1),
            "without a source or external receiver the release waits for a ready destination"
        );
        let replacement = state.add_port(Direction::Input, Kind::None, true);
        state.set_port_output_channels(replacement, pairs[0].1, api::ChannelMap::AUTO);
        state.add_graph_link(replacement, 0, crate::shared::virtual_instrument::rule());
        state.virtual_note(HAND, 0, 64, 80);
        backend.reconcile().unwrap();
        backend.cycle(&mut alloc).unwrap();
        let events = backend.inner.outputs[retired_output].channels[0]
            .events
            .iter()
            .map(|event| event.data.to_vec())
            .collect::<Vec<_>>();
        assert_eq!(
            events,
            [vec![0x80, 60, 0], vec![0x90, 64, 80]],
            "retained releases precede the replacement route's new strike"
        );
        assert!(
            backend.inner.midi_pending.is_empty(),
            "release debt was admitted into the internal output"
        );
        backend.cycle(&mut alloc).unwrap();
        assert!(
            backend.inner.outputs[retired_output].channels[0]
                .events
                .is_empty(),
            "the internal output must not replay the admitted release or strike"
        );
        state.virtual_note(HAND, 0, 62, 80);
        backend.reconcile().unwrap();
        backend.cycle(&mut alloc).unwrap();
        assert!(matches!(
            state.ports().lock()[&pairs[2].1]
                .meter
                .load()
                .message
                .read(),
            api::MidiMessage::Voice {
                control: api::MidiControl { number: 62, .. },
                held: true,
                ..
            }
        ));
        state.set_virtual_instrument(false);
        backend.reconcile().unwrap();
        backend.cycle(&mut alloc).unwrap();
        let destination = backend
            .inner
            .outputs
            .iter()
            .find(|p| p.id == pairs[2].1)
            .unwrap();
        let released = destination.channels[0]
            .events
            .iter()
            .map(|event| event.data.to_vec())
            .collect::<Vec<_>>();
        assert_eq!(released, [vec![0x80, 62, 0], vec![0x80, 64, 0]]);
    }

    #[test]
    fn the_internal_backend_loop_delivers_real_keyboard_meter_updates() {
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let input = state.add_port(api::Direction::Input, api::Kind::None, true);
        let meter = state.ports().lock()[&input].meter.clone();
        let fixture_node = api::GraphNode {
            id: api::GlobalId::new(42),
            props: Default::default(),
        };
        state.upsert_graph_node(fixture_node.clone());
        state.set_virtual_instrument(true);
        state.add_graph_link(input, 0, crate::shared::virtual_instrument::rule());
        let notify = Arc::new(crate::Wake::new().unwrap());
        let shutdown = Arc::new(crate::Wake::new().unwrap());
        let client = shared.wake_client(notify.clone());
        let worker = std::thread::spawn({
            let shutdown = shutdown.clone();
            move || {
                super::AudioBackend::new(&shutdown, &notify, &client, None)
                    .unwrap()
                    .run()
            }
        });
        let wait = |held: bool| {
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until {
                let levels = meter.load();
                if levels.midi > 0.0
                    && matches!(levels.message.read(),
                    api::MidiMessage::Voice { held: actual, .. } if actual == held)
                {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        };
        state.virtual_note(HAND, 0, 60, 100);
        let played = wait(true);
        state.virtual_note(HAND, 0, 60, 0);
        let released = wait(false);
        shutdown.signal().unwrap();
        worker.join().unwrap().unwrap();
        assert!(played, "no production meter update from the internal loop");
        assert!(released, "no production note-off from the internal loop");
        assert_eq!(state.graph_rate(), RATE);
        assert_eq!(
            state.graph_nodes().lock().get(&fixture_node.id),
            Some(&fixture_node),
            "an internal backend must leave externally published fixture nodes alone"
        );
    }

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
