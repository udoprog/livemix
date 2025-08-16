use std::collections::VecDeque;

use tokio::time;

use crate::Shared;

// Linear bias.
const BIAS: [f32; 10] = [1.0, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1];

pub struct Resampler {
    shared: Shared,
    interval: time::Interval,
    input_samples_queue: VecDeque<Vec<f32>>,
    output_samples_queue: VecDeque<Vec<f32>>,
    input_samples: Vec<f32>,
    output_samples: Vec<f32>,
}

impl Resampler {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            interval: time::interval(time::Duration::from_millis(50)),
            input_samples_queue: VecDeque::from(vec![Vec::new(); 2]),
            output_samples_queue: VecDeque::from(vec![Vec::new(); 2]),
            input_samples: Vec::new(),
            output_samples: Vec::new(),
        }
    }

    pub async fn tick(&mut self) {
        self.interval.tick().await;
    }

    /// Fetch all samples seen so far.
    pub fn work(&mut self) {
        let (Some(mut inputs), Some(mut outputs)) = (
            self.input_samples_queue.pop_back(),
            self.output_samples_queue.pop_back(),
        ) else {
            return;
        };

        self.shared.shared().take_samples(&mut inputs, &mut outputs);

        self.input_samples.clear();
        self.input_samples.resize(inputs.len(), 0.0);

        self.output_samples.clear();
        self.output_samples.resize(outputs.len(), 0.0);

        self.input_samples_queue.push_front(inputs);
        self.output_samples_queue.push_front(outputs);

        for samples in &self.input_samples_queue {
            for ((o, s), bias) in self.input_samples.iter_mut().zip(samples).zip(BIAS) {
                *o = o.max(*s * bias);
            }
        }

        for samples in &self.output_samples_queue {
            for ((o, s), bias) in self.output_samples.iter_mut().zip(samples).zip(BIAS) {
                *o = o.max(*s * bias);
            }
        }

        self.shared
            .shared()
            .update_client_samples(&self.input_samples, &self.output_samples);
    }
}
