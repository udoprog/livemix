use api::{BusUuid, Link, PortUuid};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;

use crate::Shared;
use crate::shared::Sampling;

// Exponential decay bias, this also limits the number of samples we can take to
// 10.
const BIAS: [f32; 10] = [
    1.0, 0.75, 0.5625, 0.4219, 0.3164, 0.2373, 0.1779, 0.1335, 0.1, 0.075,
];
const TIMEOUT: Duration = Duration::from_millis(250);
const SIGNAL_TIMEOUT: Duration = Duration::from_millis(10);
const MAX_QUEUE: usize = BIAS.len();

#[derive(Clone)]
struct Entry {
    timeout: Instant,
    port_samples: BTreeMap<PortUuid, f32>,
    bus_samples: BTreeMap<(BusUuid, Link), f32>,
}

impl Entry {
    #[inline]
    fn new(deadline: Instant) -> Self {
        Self {
            timeout: deadline,
            port_samples: BTreeMap::new(),
            bus_samples: BTreeMap::new(),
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
                port_samples: Vec::with_capacity(64),
                bus_samples: Vec::with_capacity(64),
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

        entry.port_samples.clear();
        entry.bus_samples.clear();

        entry.port_samples.extend(sampling.port_samples.drain(..));
        entry.bus_samples.extend(sampling.bus_samples.drain(..));

        _ = self.sampling_return.send(sampling);

        self.port_samples.clear();
        self.bus_samples.clear();

        self.queue.push_front(entry);

        if now > self.deadline {
            for (entry, bias) in self.queue.iter().zip(BIAS) {
                if now > entry.timeout {
                    continue;
                }

                for (&id, &s) in entry.port_samples.iter() {
                    let v = self.port_samples.entry(id).or_default();
                    *v = v.max(s * bias);
                }

                for (&key, &s) in entry.bus_samples.iter() {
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
