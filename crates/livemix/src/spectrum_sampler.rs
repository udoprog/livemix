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
/// Only targets with analysis enabled are read, so when nothing is being
/// analyzed this does no work beyond the timer tick. The logarithmic filter
/// bank is advanced inline in the audio backend and published to shared cells;
/// this component only snapshots those cells, mirroring [`GainSampler`].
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

        {
            let ports = state.ports().lock();

            for p in ports.values() {
                if !p.analyze {
                    continue;
                }

                self.frame
                    .push_cell(SampleTarget::Port { id: p.id }, &p.spectrum);
            }
        }

        {
            let buses = state.buses().lock();

            for b in buses.values() {
                if !b.analyze {
                    continue;
                }

                self.frame
                    .push_cell(SampleTarget::Bus { id: b.id }, &b.spectrum);

                for (&link, bl) in b.links.iter() {
                    if !bl.enabled {
                        continue;
                    }

                    self.frame
                        .push_cell(SampleTarget::BusLink { id: b.id, link }, &bl.spectrum);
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
