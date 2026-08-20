use std::time::Duration;

use anyhow::Result;
use api::{MeterLevels, SampleTarget};
use tokio::time::{self, Interval, MissedTickBehavior};

use crate::Shared;

/// Meter refresh interval (~60 fps).
const FRAME: Duration = Duration::from_millis(16);

/// Reads the audio backend's per-target meter levels at UI frame rate and fans
/// them out to all clients.
///
/// The metering itself, a peak envelope with fast-attack / slow-release
/// ballistics, is computed inline in the audio backend and published to
/// lock-free per-target cells. This component only snapshots those cells on a
/// timer, so it can never drift out of sync with the audio and no sample
/// buffers are shuffled across the thread boundary.
pub struct GainSampler {
    shared: Shared,
    interval: Interval,
    /// Reused scratch buffer for the per-frame snapshot.
    samples: Vec<(SampleTarget, MeterLevels)>,
}

impl GainSampler {
    pub fn new(shared: Shared) -> Self {
        let mut interval = time::interval(FRAME);
        // If we fall behind, skip missed frames rather than bursting.
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

        Self {
            shared,
            interval,
            samples: Vec::new(),
        }
    }

    /// Wait for the next frame, then snapshot and broadcast meter levels.
    pub async fn work(&mut self) -> Result<()> {
        self.interval.tick().await;

        self.samples.clear();

        let state = self.shared.shared();

        {
            let ports = state.ports().lock();

            for p in ports.values() {
                self.samples
                    .push((SampleTarget::Port { id: p.id }, p.meter.load()));
            }
        }

        {
            let buses = state.buses().lock();

            for b in buses.values() {
                // A bus is a fader like any other and has a meter
                // beside it for the same reason.
                self.samples
                    .push((SampleTarget::Bus { id: b.id }, b.meter.load()));

                for (&port, bi) in b.inputs.iter() {
                    if !bi.enabled {
                        continue;
                    }

                    self.samples
                        .push((SampleTarget::BusInput { bus: b.id, port }, bi.meter.load()));
                }
            }
        }

        {
            // An effect's outputs, which are channels somebody routes: each has
            // a level beside its name in the routing matrix, exactly as a port's
            // channel does. One entry per output the *descriptor* declares, so a
            // cell for an output this kind has not got is never read.
            let plugins = state.plugins().lock();

            for (&host, chain) in plugins.iter() {
                for plugin in chain {
                    for output in 0..dsp::descriptor(plugin.kind).outputs.len() {
                        self.samples.push((
                            SampleTarget::PluginOut {
                                host,
                                id: plugin.id,
                                output: output as u8,
                            },
                            plugin.meters.load(output),
                        ));
                    }
                }
            }
        }

        state.update_client_samples(self.samples.iter().map(|(t, v)| (t, *v)));
        Ok(())
    }
}
