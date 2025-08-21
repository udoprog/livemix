use api::{BusUuid, Link, PortUuid};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;

use crate::Shared;
use crate::shared::Sampling;

// Linear bias.
const BIAS: [f32; 10] = [
    1.0, 0.75, 0.5625, 0.4219, 0.3164, 0.2373, 0.1779, 0.1335, 0.1, 0.075,
];
const TIMEOUT: Duration = Duration::from_millis(250);
const SIGNAL_TIMEOUT: Duration = Duration::from_millis(10);
const MAX_QUEUE: usize = BIAS.len();

#[derive(Clone)]
struct Entry {
    timeout: Instant,
    inputs: BTreeMap<PortUuid, f32>,
    outputs: BTreeMap<PortUuid, f32>,
    buses: BTreeMap<(BusUuid, Link), f32>,
}

impl Entry {
    #[inline]
    fn new(deadline: Instant) -> Self {
        Self {
            timeout: deadline,
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
            buses: BTreeMap::new(),
        }
    }
}

/// Components which takes the raw samples coming out of the audio backend and
/// produces gain updates to all clients.
pub struct GainSampler {
    deadline: Instant,
    shared: Shared,
    queue: VecDeque<Entry>,
    port_samples: BTreeMap<PortUuid, f32>,
    bus_samples: BTreeMap<(BusUuid, Link), f32>,
    sampling_receive: Receiver<Sampling>,
    sampling_return: Sender<Sampling>,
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
                inputs: Vec::with_capacity(64),
                outputs: Vec::with_capacity(64),
                buses: Vec::with_capacity(64),
            });
        }

        let now = Instant::now();

        Self {
            deadline: now + SIGNAL_TIMEOUT,
            shared,
            queue: VecDeque::new(),
            port_samples: BTreeMap::new(),
            bus_samples: BTreeMap::new(),
            sampling_receive,
            sampling_return,
        }
    }

    /// Fetch all samples seen so far.
    pub async fn work(&mut self) {
        let Some(mut sampling) = self.sampling_receive.recv().await else {
            return;
        };

        let now = Instant::now();

        let mut entry = match self.queue.pop_back() {
            Some(mut entry) => {
                // Use the entry *if* it has timed out.
                if now > entry.timeout || self.queue.len() >= MAX_QUEUE {
                    entry.timeout = now + TIMEOUT;
                    entry
                } else {
                    self.queue.push_back(entry);
                    Entry::new(now + TIMEOUT)
                }
            }
            None => Entry::new(now + TIMEOUT),
        };

        entry.inputs.clear();
        entry.outputs.clear();
        entry.buses.clear();

        entry.inputs.extend(sampling.inputs.drain(..));
        entry.outputs.extend(sampling.outputs.drain(..));
        entry.buses.extend(sampling.buses.drain(..));

        _ = self.sampling_return.send(sampling);

        self.port_samples.clear();
        self.bus_samples.clear();

        self.queue.push_front(entry);

        if now > self.deadline {
            for (entry, bias) in self.queue.iter().zip(BIAS) {
                if now > entry.timeout {
                    continue;
                }

                for (&id, &s) in entry.inputs.iter() {
                    let v = self.port_samples.entry(id).or_default();
                    *v = v.max(s * bias);
                }

                for (&key, &s) in entry.buses.iter() {
                    let v = self.bus_samples.entry(key).or_default();
                    *v = v.max(s * bias);
                }
            }

            self.shared
                .shared()
                .update_client_samples(&self.port_samples, &self.bus_samples);

            self.deadline = now + SIGNAL_TIMEOUT;
        }
    }
}
