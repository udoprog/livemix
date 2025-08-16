use std::collections::VecDeque;
use std::iter;
use std::sync::mpsc::Sender;
use tokio::sync::mpsc::Receiver;

use crate::Shared;
use crate::shared::Sampling;

// Linear bias.
const BIAS: [f32; 10] = [1.0, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1];

#[derive(Clone)]
struct Entry {
    inputs: Vec<f32>,
    outputs: Vec<f32>,
}

impl Entry {
    #[inline]
    fn new() -> Self {
        Self {
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }
}

pub struct GainSampler {
    shared: Shared,
    queue: VecDeque<Entry>,
    input_samples: Vec<f32>,
    output_samples: Vec<f32>,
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
            });
        }

        Self {
            shared,
            queue: VecDeque::from(vec![Entry::new(); 4]),
            input_samples: Vec::new(),
            output_samples: Vec::new(),
            sampling_receive,
            sampling_return,
        }
    }

    /// Fetch all samples seen so far.
    pub async fn work(&mut self) {
        let Some(sampling) = self.sampling_receive.recv().await else {
            return;
        };

        let Some(mut entry) = self.queue.pop_back() else {
            return;
        };

        entry.inputs.clear();
        entry.inputs.extend_from_slice(&sampling.inputs[..]);

        entry.outputs.clear();
        entry.outputs.extend_from_slice(&sampling.outputs[..]);

        _ = self.sampling_return.send(sampling);

        self.input_samples.clear();
        self.input_samples.resize(entry.inputs.len(), 0.0);
        self.output_samples.clear();
        self.output_samples.resize(entry.outputs.len(), 0.0);

        self.queue.push_front(entry);

        for (entry, bias) in self.queue.iter().zip(BIAS) {
            let fill = entry.inputs.iter().copied().chain(iter::repeat(0.0));

            for (o, s) in self.input_samples.iter_mut().zip(fill) {
                *o = o.max(s * bias);
            }

            let fill = entry.outputs.iter().copied().chain(iter::repeat(0.0));

            for (o, s) in self.output_samples.iter_mut().zip(fill) {
                *o = o.max(s * bias);
            }
        }

        self.shared
            .shared()
            .update_client_samples(&self.input_samples, &self.output_samples);
    }
}
