use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use api::{ChainHost, Insertion, MeterLevels, MeterTaps, SampleTarget};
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
    /// Which strips have a chain, so that the two chain ends are read off the
    /// hosts that have one rather than off every port and bus on the desk.
    hosted: Vec<ChainHost>,
}

impl GainSampler {
    pub fn new(shared: Shared) -> Self {
        let mut interval = time::interval(FRAME);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

        Self {
            shared,
            interval,
            samples: Vec::new(),
            hosted: Vec::new(),
        }
    }

    /// Wait for the next frame, then snapshot and broadcast meter levels.
    pub async fn work(&mut self) -> Result<()> {
        self.interval.tick().await;

        self.samples.clear();
        self.hosted.clear();

        let state = self.shared.shared();

        {
            let plugins = state.plugins().lock();

            for (&host, chain) in plugins.iter() {
                if chain.is_empty() {
                    continue;
                }

                self.hosted.push(host);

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

        {
            let ports = state.ports().lock();

            for p in ports.values() {
                self.samples
                    .push((SampleTarget::Port { id: p.id }, p.meter.load()));
                Self::taps(
                    &mut self.samples,
                    ChainHost::Port { id: p.id },
                    p.meter_taps,
                    &p.tap_meters,
                );
                self.samples.push((
                    SampleTarget::Arriving {
                        host: ChainHost::Port { id: p.id },
                    },
                    p.arriving.load(),
                ));

                Self::chain_ends(
                    &mut self.samples,
                    &self.hosted,
                    ChainHost::Port { id: p.id },
                    &p.chain_meters,
                );
            }
        }

        {
            let buses = state.buses().lock();

            for b in buses.values() {
                self.samples
                    .push((SampleTarget::Bus { id: b.id }, b.meter.load()));
                Self::taps(
                    &mut self.samples,
                    ChainHost::Bus { id: b.id },
                    b.meter_taps,
                    &b.tap_meters,
                );
                self.samples.push((
                    SampleTarget::Arriving {
                        host: ChainHost::Bus { id: b.id },
                    },
                    b.arriving.load(),
                ));

                Self::chain_ends(
                    &mut self.samples,
                    &self.hosted,
                    ChainHost::Bus { id: b.id },
                    &b.chain_meters,
                );

                for (&port, bi) in b.inputs.iter() {
                    if !bi.enabled {
                        continue;
                    }

                    self.samples
                        .push((SampleTarget::BusInput { bus: b.id, port }, bi.meter.load()));
                }
            }
        }

        state.update_client_samples(self.samples.iter().map(|(t, v)| (t, *v)));
        Ok(())
    }

    /// The reading at each tap a strip meters at.
    fn taps(
        samples: &mut Vec<(SampleTarget, MeterLevels)>,
        host: ChainHost,
        taps: MeterTaps,
        cells: &[Arc<crate::shared::AtomicMeter>; Insertion::TAPS],
    ) {
        for at in taps.iter() {
            if let Some(cell) = cells.get(at.tap_index()) {
                samples.push((SampleTarget::Tap { host, at }, cell.load()));
            }
        }
    }

    /// Both ends of one host's chain, where it has a chain at all. A strip with
    /// no effects has no chain end on the matrix and so has nothing to say here.
    fn chain_ends(
        samples: &mut Vec<(SampleTarget, MeterLevels)>,
        hosted: &[ChainHost],
        host: ChainHost,
        meters: &crate::shared::AtomicChainMeters,
    ) {
        if !hosted.contains(&host) {
            return;
        }

        samples.push((
            SampleTarget::ChainIn { host },
            meters.load(api::Direction::Input),
        ));

        samples.push((
            SampleTarget::ChainOut { host },
            meters.load(api::Direction::Output),
        ));
    }
}
