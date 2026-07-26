use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::Result;
use api::SampleTarget;
use tokio::time::{self, Interval, MissedTickBehavior};

use crate::{Shared, SpectraFrame};

/// Spectrum refresh interval (~30 fps).
///
/// Spectra are much larger than the scalar meter levels, so they are sampled at
/// half the meter rate — still smooth for a bar display, but a fraction of the
/// bytes on the wire.
const FRAME: Duration = Duration::from_millis(33);

/// Reads the audio backend's per-target spectrum cells at UI frame rate and fans
/// them out to all clients.
///
/// Only targets with analysis enabled or temporarily requested by a rendered
/// view are read, so when nothing needs analysis this does no work beyond the
/// timer tick. The logarithmic filter bank is advanced inline in the audio
/// backend and published to shared cells; this component only snapshots those
/// cells, mirroring [`GainSampler`].
///
/// The per-frame snapshot is built into a reused [`SpectraFrame`] and handed to
/// each client's double-buffered exchange, so a steady stream of frames never
/// allocates.
///
/// [`GainSampler`]: crate::GainSampler
pub struct SpectrumSampler {
    shared: Shared,
    interval: Interval,
    /// Reused source frame built each tick and published to every client.
    frame: SpectraFrame,
}

impl SpectrumSampler {
    pub fn new(shared: Shared) -> Self {
        let mut interval = time::interval(FRAME);
        // If we fall behind, skip missed frames rather than bursting.
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

        Self {
            shared,
            interval,
            frame: SpectraFrame::default(),
        }
    }

    /// Wait for the next frame, then snapshot and broadcast enabled spectra.
    pub async fn work(&mut self) -> Result<()> {
        self.interval.tick().await;

        self.frame.clear();

        let state = self.shared.shared();
        let requested = state
            .analyzer_views()
            .lock()
            .values()
            .filter_map(|view| view.target)
            .collect::<BTreeSet<_>>();

        {
            let ports = state.ports().lock();

            for p in ports.values() {
                let target = SampleTarget::Port { id: p.id };

                if !p.analyze && !requested.contains(&target) {
                    continue;
                }

                self.frame.push_cell(target, &p.spectrum);
            }
        }

        {
            let buses = state.buses().lock();

            for b in buses.values() {
                let target = SampleTarget::Bus { id: b.id };

                if b.analyze || requested.contains(&target) {
                    self.frame.push_cell(target, &b.spectrum);
                }

                for (&port, bi) in b.inputs.iter() {
                    let target = SampleTarget::BusInput { bus: b.id, port };

                    if !bi.enabled || (!bi.analyze && !requested.contains(&target)) {
                        continue;
                    }

                    self.frame.push_cell(target, &bi.spectrum);
                }
            }
        }

        // Nothing is being analyzed; skip the broadcast entirely.
        if self.frame.is_empty() {
            return Ok(());
        }

        state.update_client_spectra(&self.frame);
        Ok(())
    }
}
