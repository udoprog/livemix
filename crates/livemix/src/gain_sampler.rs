use api::{BusUuid, Link, PortUuid};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;

use anyhow::Result;
use tokio::sync::mpsc::Receiver;

use crate::Shared;
use crate::shared::{SampleBuf, Sampling};

const NANOS_PER_SEC: u64 = 1_000_000_000;

#[derive(Default)]
struct Entry {
    start: u64,
    buf: VecDeque<f32>,
    sample: f32,
    rate: u32,
    duration: u64,
}

/// Components which takes the raw samples coming out of the audio backend and
/// produces gain updates to all clients.
pub struct GainSampler {
    shared: Shared,
    port_samples: BTreeMap<PortUuid, Entry>,
    bus_samples: BTreeMap<(BusUuid, Link), Entry>,
    sampling_receive: Receiver<Sampling>,
    sampling_return: Sender<Sampling>,
    free: Vec<SampleBuf>,
}

impl GainSampler {
    pub fn new(
        shared: Shared,
        sampling_receive: Receiver<Sampling>,
        sampling_return: Sender<Sampling>,
    ) -> Self {
        // Seed the channel.
        for _ in 0..4 {
            _ = sampling_return.send(Sampling {
                port_samples: Vec::with_capacity(64),
                bus_samples: Vec::with_capacity(64),
                buffers: VecDeque::from(vec![Vec::with_capacity(256); 64]),
            });
        }

        Self {
            shared,
            port_samples: BTreeMap::new(),
            bus_samples: BTreeMap::new(),
            sampling_receive,
            sampling_return,
            free: Vec::new(),
        }
    }

    /// Fetch all samples seen so far.
    pub async fn work(&mut self) -> Result<()> {
        let Some(mut sampling) = self.sampling_receive.recv().await else {
            return Ok(());
        };

        let now = client::utils::get_monotonic_nsec()?;

        for (id, buf) in sampling.port_samples.drain(..) {
            let e = self.port_samples.entry(id).or_default();

            if e.rate != buf.rate || e.duration != buf.duration {
                e.start = now;
                e.rate = buf.rate;
                e.duration = buf.duration;
                e.buf.clear();
            }

            e.buf.extend(&buf.data[..]);
            self.free.push(buf);
        }

        for (id, buf) in sampling.bus_samples.drain(..) {
            let e = self.bus_samples.entry(id).or_default();

            if e.rate != buf.rate || e.duration != buf.duration {
                e.start = now;
                e.rate = buf.rate;
                e.duration = buf.duration;
                e.buf.clear();
            }

            e.buf.extend(&buf.data[..]);
            self.free.push(buf);
        }

        for buf in self.free.drain(..) {
            sampling.free(buf);
        }

        _ = self.sampling_return.send(sampling);

        for e in self.port_samples.values_mut() {
            e.sample = 0.0;

            if e.duration == 0 || e.rate == 0 {
                continue;
            }

            let delta = now - e.start;
            let max_samples = (e.rate as u64 * delta) / NANOS_PER_SEC;
            let min_diff = (e.duration / 16).max(1);

            if e.duration > max_samples && e.duration - max_samples > min_diff {
                continue;
            }

            let max_samples = max_samples.next_multiple_of(e.duration) as usize;

            for v in e.buf.drain(..max_samples.min(e.buf.len())) {
                e.sample = e.sample.max(v.abs());
            }

            e.start = now;
        }

        for e in self.bus_samples.values_mut() {
            e.sample = 0.0;

            if e.duration == 0 || e.rate == 0 {
                continue;
            }

            let delta = now - e.start;
            let max_samples = (e.rate as u64 * delta) / NANOS_PER_SEC;
            let min_diff = (e.duration / 16).max(1);

            if e.duration > max_samples && e.duration - max_samples > min_diff {
                continue;
            }

            let max_samples = max_samples.next_multiple_of(e.duration) as usize;

            for v in e.buf.drain(..max_samples.min(e.buf.len())) {
                e.sample = e.sample.max(v.abs());
            }

            e.start = now;
        }

        let ports = self.port_samples.iter().map(|(key, e)| (key, e.sample));
        let buses = self.bus_samples.iter().map(|(key, e)| (key, e.sample));

        self.shared.shared().update_client_samples(ports, buses);

        self.port_samples.retain(|_, e| e.rate != 0);
        self.bus_samples.retain(|_, e| e.rate != 0);
        Ok(())
    }
}
