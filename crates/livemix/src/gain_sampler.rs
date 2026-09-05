use std::time::Duration;

use anyhow::Result;
use api::{MeterLevels, SampleTarget};
use tokio::time::{self, Interval, MissedTickBehavior};

use crate::Shared;

/// Meter refresh interval (~60 fps).
const FRAME: Duration = Duration::from_millis(16);

/// Reads the audio backend's per-target meter levels at UI frame rate and fans
/// them out to all clients.
pub struct GainSampler {
    shared: Shared,
    interval: Interval,
    samples: Vec<(SampleTarget, MeterLevels)>,
}

impl GainSampler {
    pub fn new(shared: Shared) -> Self {
        let mut interval = time::interval(FRAME);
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
            let plugins = state.plugins().lock();

            for (&host, chain) in plugins.iter() {
                for plugin in chain {
                    let descriptor = dsp::descriptor(plugin.kind);

                    for input in 0..descriptor.inputs.len() {
                        self.samples.push((
                            SampleTarget::PluginIn {
                                host,
                                id: plugin.id,
                                input: input as u8,
                            },
                            plugin.meters.load(api::Direction::Input, input),
                        ));
                    }

                    for output in 0..descriptor.outputs.len() {
                        self.samples.push((
                            SampleTarget::PluginOut {
                                host,
                                id: plugin.id,
                                output: output as u8,
                            },
                            plugin.meters.load(api::Direction::Output, output),
                        ));
                    }
                }
            }
        }

        state.update_client_samples(self.samples.iter().map(|(t, v)| (t, *v)));
        Ok(())
    }
}
