use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use api::{Insertion, SampleTarget};
use tokio::time::{self, Interval, MissedTickBehavior};

use crate::shared::AtomicSpectrum;
use crate::{Shared, SpectraFrame};

/// Spectrum refresh interval (~30 fps).
///
/// Spectra are much larger than the scalar meter levels, so they are sampled at
/// half the meter rate: still smooth for a bar display, but a fraction of the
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
            .filter_map(|view| Some((view.target?, view.insertion)))
            .fold(
                BTreeMap::<SampleTarget, [bool; Insertion::TAPS]>::new(),
                |mut wanted, (target, insertion)| {
                    wanted.entry(target).or_default()[insertion.tap_index()] = true;
                    wanted
                },
            );

        {
            let ports = state.ports().lock();

            for p in ports.values() {
                let target = SampleTarget::Port { id: p.id };

                push_taps(
                    &mut self.frame,
                    target,
                    &requested,
                    p.analyze.then_some(p.meter_insertion),
                    &p.spectra,
                );
            }
        }

        {
            let buses = state.buses().lock();

            for b in buses.values() {
                let target = SampleTarget::Bus { id: b.id };

                push_taps(
                    &mut self.frame,
                    target,
                    &requested,
                    b.analyze.then_some(b.meter_insertion),
                    &b.spectra,
                );

                for (&port, bi) in b.inputs.iter() {
                    let target = SampleTarget::BusInput { bus: b.id, port };

                    if !bi.enabled {
                        continue;
                    }

                    push_taps(
                        &mut self.frame,
                        target,
                        &requested,
                        bi.analyze.then_some(bi.meter_insertion),
                        &bi.spectra,
                    );
                }
            }
        }

        {
            // A plugin is only ever read by a view that named it (there is no
            // persistent toggle for one, the way a strip has its own RTA
            // switch), so the wanted set is the whole of the question. Its
            // entry is keyed at `Insertion::Unknown`, which is what
            // `SampleTarget::tap` answers for a plugin: one output, so no
            // point to choose between.
            let plugins = state.plugins().lock();

            for (&host, chain) in plugins.iter() {
                for p in chain.iter() {
                    let target = SampleTarget::Plugin { host, id: p.id };

                    if !requested.contains_key(&target) {
                        continue;
                    }

                    self.frame
                        .push_cell(target, target.tap(Insertion::Unknown), &p.spectrum);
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

/// Append one entry per point this target is being analysed at.
///
/// A strip's own analyzer reads where its meter does; every other want comes
/// from a view that named its own point. Two views on the same point share the
/// one entry, since they are asking for the same spectrum.
fn push_taps(
    frame: &mut SpectraFrame,
    target: SampleTarget,
    requested: &BTreeMap<SampleTarget, [bool; Insertion::TAPS]>,
    configured: Option<Insertion>,
    cells: &[Arc<AtomicSpectrum>; Insertion::TAPS],
) {
    let mut wanted = requested.get(&target).copied().unwrap_or_default();

    if let Some(insertion) = configured {
        wanted[insertion.tap_index()] = true;
    }

    for (index, on) in wanted.into_iter().enumerate() {
        if !on {
            continue;
        }

        frame.push_cell(target, Insertion::from_tap_index(index), &cells[index]);
    }
}
