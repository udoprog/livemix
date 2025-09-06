use api::{BusUuid, Link, PortUuid};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;
use tokio::sync::mpsc::Receiver;

use crate::Shared;
use crate::shared::Sampling;

#[derive(Default)]
struct Entry {
    buf: VecDeque<f32>,
    sample: f32,
}

/// Components which takes the raw samples coming out of the audio backend and
/// produces gain updates to all clients.
pub struct GainSampler {
    shared: Shared,
    port_samples: BTreeMap<PortUuid, Entry>,
    bus_samples: BTreeMap<(BusUuid, Link), Entry>,
    sampling_receive: Receiver<Sampling>,
    sampling_return: Sender<Sampling>,
    free: Vec<Vec<f32>>,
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
    pub async fn work(&mut self) {
        let Some(mut sampling) = self.sampling_receive.recv().await else {
            return;
        };

        for (id, buf) in sampling.port_samples.drain(..) {
            let entry = self.port_samples.entry(id).or_default();
            entry.buf.extend(&buf[..]);
            // Retain 256 samples.
            drop(entry.buf.drain(0..entry.buf.len().saturating_sub(256)));
            self.free.push(buf);
        }

        for (id, buf) in sampling.bus_samples.drain(..) {
            let entry = self.bus_samples.entry(id).or_default();
            entry.buf.extend(&buf[..]);
            // Retain 256 samples.
            drop(entry.buf.drain(0..entry.buf.len().saturating_sub(256)));
            self.free.push(buf);
        }

        for buf in self.free.drain(..) {
            sampling.free(buf);
        }

        _ = self.sampling_return.send(sampling);

        for entry in self.port_samples.values_mut() {
            entry.sample = 0.0;

            for &v in entry.buf.iter() {
                entry.sample = entry.sample.max(v.abs());
            }
        }

        for entry in self.bus_samples.values_mut() {
            entry.sample = 0.0;

            for &v in entry.buf.iter() {
                entry.sample = entry.sample.max(v.abs());
            }
        }

        let ports = self.port_samples.iter().map(|(key, e)| (key, e.sample));
        let buses = self.bus_samples.iter().map(|(key, e)| (key, e.sample));

        self.shared.shared().update_client_samples(ports, buses);
    }
}
