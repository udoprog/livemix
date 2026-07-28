//! A fixed-capacity delay line, and the arithmetic for sizing one.
//!
//! Every plugin that holds signal back — the reverb's network, an alignment
//! delay, an echo, a limiter's lookahead — is the same buffer read at an offset,
//! and the one thing they must all agree on is that **the buffer is provisioned
//! once, off the audio thread**. [`Plugin::reconfigure`](super::Plugin) runs on
//! the audio thread, so it may compute an *index* into that memory and never a
//! new allocation. [`memory_for`] is what a constructor asks for the longest it
//! will ever be asked to hold; [`delay_samples`] is what a reconfigure turns a
//! control into, bounded by what actually exists.

/// The highest sample rate delay memory is provisioned for.
///
/// Above it a delay is clamped to the memory that exists, so a graph running
/// faster than this holds a shorter time rather than reading past the end of a
/// buffer or asking the audio thread for more.
pub(super) const MAX_RATE: f32 = 192_000.0;

/// How much delay memory a line of `ms` needs, in samples.
pub(super) fn memory_for(ms: f32) -> usize {
    (ms * 0.001 * MAX_RATE).ceil() as usize + 1
}

/// A time in milliseconds as a number of samples, bounded by what exists.
pub(super) fn delay_samples(ms: f32, rate: f32, longest: usize) -> usize {
    let samples = (ms * 0.001 * rate).round();

    if !samples.is_finite() || samples <= 0.0 {
        return 0;
    }

    (samples as usize).min(longest)
}

/// The coefficient of a one-pole filter turning over at `hz`.
pub(super) fn pole(hz: f32, rate: f32) -> f32 {
    if rate <= 0.0 {
        return 1.0;
    }

    let coeff = 1.0 - (-std::f32::consts::TAU * hz / rate).exp();

    if !coeff.is_finite() {
        return 1.0;
    }

    coeff.clamp(0.0, 1.0)
}

/// A fixed-capacity delay line.
///
/// The buffer is the plugin's whole memory footprint and is never resized: a
/// shorter delay is a nearer read, not a smaller buffer.
pub(super) struct Delay {
    /// Visible to the rest of `plugins` so a test can assert that reconfiguring
    /// moves an index rather than the allocation.
    pub(super) buffer: Vec<f32>,
    write: usize,
}

impl Delay {
    pub(super) fn new(len: usize) -> Self {
        Self {
            buffer: vec![0.0; len.max(1)],
            write: 0,
        }
    }

    /// The longest delay this line can be asked for.
    #[inline]
    pub(super) fn longest(&self) -> usize {
        self.buffer.len()
    }

    /// The sample written `delay` steps ago.
    ///
    /// The clamp is deliberately kept here rather than hoisted to the caller.
    /// It is the second line of defence behind [`delay_samples`], and dropping
    /// it turns a total function into one whose misuse panics on the audio
    /// thread, worth more than the few percent it costs the feedback network.
    #[inline]
    pub(super) fn peek(&self, delay: usize) -> f32 {
        let len = self.buffer.len();
        let delay = delay.clamp(1, len);

        let read = if self.write >= delay {
            self.write - delay
        } else {
            self.write + len - delay
        };

        self.buffer[read]
    }

    #[inline]
    pub(super) fn push(&mut self, sample: f32) {
        self.buffer[self.write] = sample;
        self.write += 1;

        if self.write == self.buffer.len() {
            self.write = 0;
        }
    }

    /// Push a sample and take the one `delay` steps behind it.
    ///
    /// A delay of nothing is the sample itself rather than the nearest one the
    /// buffer holds, so a pre-delay turned all the way down is transparent
    /// instead of costing a sample.
    #[inline]
    pub(super) fn step(&mut self, input: f32, delay: usize) -> f32 {
        if delay == 0 {
            self.push(input);
            return input;
        }

        let out = self.peek(delay);
        self.push(input);
        out
    }

    /// One stage of allpass diffusion through this line.
    #[inline]
    pub(super) fn allpass(&mut self, input: f32, delay: usize, g: f32) -> f32 {
        let delayed = self.peek(delay);
        let stored = input + g * delayed;
        self.push(stored);
        delayed - g * stored
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{Delay, delay_samples, memory_for};

    #[test]
    fn a_delay_of_nothing_costs_no_samples() {
        // A delay line asked for nothing hands back what it was given, rather
        // than the nearest thing it holds, which would be a sample of latency
        // that a control turned all the way down did not ask for.
        let mut delay = Delay::new(16);
        assert_eq!(delay.step(1.0, 0), 1.0);
        assert_eq!(delay.step(2.0, 1), 1.0);
        assert_eq!(delay.step(3.0, 2), 1.0);
    }

    #[test]
    fn a_delay_longer_than_its_memory_is_clamped_rather_than_wrapped() {
        // Above the provisioned rate the time gets shorter; it does not
        // silently become a much shorter one by wrapping around the buffer.
        let mut delay = Delay::new(4);

        for sample in 1..=4 {
            delay.push(sample as f32);
        }

        assert_eq!(delay.peek(4), 1.0);
        assert_eq!(delay.peek(400), 1.0);
    }

    #[test]
    fn memory_covers_the_longest_time_at_the_highest_rate() {
        // The whole point of provisioning off the audio thread is that the
        // reconfigure which follows can never want more than this.
        for ms in [0.0, 1.0, 20.0, 250.0, 2000.0] {
            let longest = memory_for(ms);

            for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, super::MAX_RATE] {
                assert!(
                    delay_samples(ms, rate, longest) <= longest,
                    "{ms} ms at {rate} Hz overran {longest} samples"
                );
            }
        }
    }

    #[test]
    fn a_time_that_is_not_a_time_asks_for_no_delay() {
        // These reach here from a stored setting, so answering with a huge or
        // negative index would be a panic on the audio thread rather than a
        // control that reads as off.
        let longest = memory_for(100.0);

        // Note that an infinite time reads as *off* rather than as the longest
        // available. Neither is meaningful, and off is the answer that cannot
        // surprise anyone with a buffer's worth of signal arriving late.
        assert_eq!(delay_samples(f32::NAN, 48_000.0, longest), 0);
        assert_eq!(delay_samples(f32::INFINITY, 48_000.0, longest), 0);
        assert_eq!(delay_samples(-5.0, 48_000.0, longest), 0);
        assert_eq!(delay_samples(0.0, 48_000.0, longest), 0);
    }
}
