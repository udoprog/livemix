//! A fixed-capacity delay line, and the arithmetic for sizing one.

/// The highest sample rate delay memory is provisioned for.
pub(super) const MAX_RATE: f32 = 192_000.0;

/// How long a change of read offset takes to cross over, in milliseconds.
const FADE_MS: f32 = 30.0;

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

/// How much of a crossfade one sample covers at `rate`.
fn fade_step(rate: f32) -> f32 {
    let samples = FADE_MS * 0.001 * rate;

    if !samples.is_finite() || samples < 1.0 {
        return 1.0;
    }

    1.0 / samples
}

/// A fixed-capacity delay line.
pub(super) struct Delay {
    pub(super) buffer: Vec<f32>,
    write: usize,
    delay: usize,
    previous: usize,
    fade: f32,
    fade_step: f32,
    wanted: usize,
    primed: bool,
}

impl Delay {
    pub(super) fn new(len: usize) -> Self {
        Self {
            buffer: vec![0.0; len.max(1)],
            write: 0,
            delay: 0,
            previous: 0,
            fade: 1.0,
            fade_step: 1.0,
            wanted: 0,
            primed: false,
        }
    }

    /// The longest delay this line can be asked for.
    #[inline]
    pub(super) fn longest(&self) -> usize {
        self.buffer.len()
    }

    /// Ask this line to read `delay` samples back.
    pub(super) fn retarget(&mut self, delay: usize, rate: f32) {
        self.fade_step = fade_step(rate);
        self.wanted = delay;

        if !self.primed {
            self.delay = delay;
            self.previous = delay;
            self.fade = 1.0;
            return;
        }

        if self.fade >= 1.0 {
            self.begin();
        }
    }

    /// Start fading toward the offset most recently asked for.
    #[inline]
    fn begin(&mut self) {
        if self.wanted == self.delay {
            return;
        }

        self.previous = self.delay;
        self.delay = self.wanted;
        self.fade = 0.0;
    }

    /// One offset's worth of the buffer, with no fade applied.
    #[inline]
    fn at(&self, delay: usize) -> f32 {
        let len = self.buffer.len();
        let delay = delay.clamp(1, len);

        let read = if self.write >= delay {
            self.write - delay
        } else {
            self.write + len - delay
        };

        self.buffer[read]
    }

    /// The sample the current offset points at, crossfaded across a change of
    /// it.
    #[inline]
    pub(super) fn peek(&self) -> f32 {
        let near = self.at(self.delay);

        if self.fade >= 1.0 {
            return near;
        }

        let far = self.at(self.previous);
        far + (near - far) * self.fade
    }

    #[inline]
    pub(super) fn push(&mut self, sample: f32) {
        self.buffer[self.write] = sample;
        self.write += 1;

        if self.write == self.buffer.len() {
            self.write = 0;
        }

        self.primed = true;

        // The fade advances with the writing rather than with the reading,
        // because writing is what happens exactly once per sample in every line
        // there is: the reverb's network reads all eight of its lines before it
        // writes any of them, and an allpass reads and writes the same one.
        if self.fade < 1.0 {
            self.fade += self.fade_step;

            if self.fade >= 1.0 {
                self.fade = 1.0;
                self.begin();
            }
        }
    }

    /// Push a sample and take the one the current offset points at.
    #[inline]
    pub(super) fn step(&mut self, input: f32) -> f32 {
        let near = self.read(input, self.delay);

        let out = if self.fade >= 1.0 {
            near
        } else {
            let far = self.read(input, self.previous);
            far + (near - far) * self.fade
        };

        self.push(input);
        out
    }

    /// One offset's worth, where nothing at all answers with the sample about to
    /// be written.
    #[inline]
    fn read(&self, input: f32, delay: usize) -> f32 {
        if delay == 0 {
            return input;
        }

        self.at(delay)
    }

    /// One stage of allpass diffusion through this line.
    #[inline]
    pub(super) fn allpass(&mut self, input: f32, g: f32) -> f32 {
        let delayed = self.peek();
        let stored = input + g * delayed;
        self.push(stored);
        delayed - g * stored
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;

        // Any fade in flight was between two reads of signal that is now gone,
        // and a line holding nothing takes its next offset rather than fading
        // to it from silence.
        self.previous = self.delay;
        self.wanted = self.delay;
        self.fade = 1.0;
        self.primed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{Delay, FADE_MS, delay_samples, memory_for};

    const RATE: f32 = 48_000.0;

    /// A rate at which a crossfade is about four samples long, so a whole fade
    /// can be run past in a handful of pushes.
    fn quick() -> f32 {
        4.0 / (FADE_MS * 0.001)
    }

    /// The smallest and largest step between one read and the next.
    fn steps(reads: &[f32]) -> (f32, f32) {
        reads
            .windows(2)
            .fold((f32::MAX, f32::MIN), |(low, high), pair| {
                let step = pair[1] - pair[0];
                (low.min(step), high.max(step))
            })
    }

    #[test]
    fn a_delay_of_nothing_costs_no_samples() {
        // A delay line asked for nothing hands back what it was given, rather
        // than the nearest thing it holds, which would be a sample of latency
        // that a control turned all the way down did not ask for.
        let mut delay = Delay::new(16);
        delay.retarget(0, RATE);

        assert_eq!(delay.step(1.0), 1.0);
        assert_eq!(delay.step(2.0), 2.0);
    }

    #[test]
    fn a_first_offset_is_taken_rather_than_faded_to() {
        // An alignment delay is a measurement, and a chain is rebuilt for
        // reasons that have nothing to do with it. It has to be exactly what it
        // says from the first sample, so the fade is for *changes* only.
        let mut delay = Delay::new(16);
        delay.retarget(4, RATE);

        for value in 1..=4 {
            delay.push(value as f32);
        }

        assert_eq!(delay.peek(), 1.0);
    }

    #[test]
    fn a_delay_longer_than_its_memory_is_clamped_rather_than_wrapped() {
        // Above the provisioned rate the time gets shorter; it does not
        // silently become a much shorter one by wrapping around the buffer.
        let filled = |delay| {
            let mut line = Delay::new(4);
            line.retarget(delay, RATE);

            for value in 1..=4 {
                line.push(value as f32);
            }

            line.peek()
        };

        assert_eq!(filled(4), 1.0);
        assert_eq!(filled(400), 1.0);
    }

    #[test]
    fn a_moved_offset_crossfades_rather_than_splicing() {
        // The line is filled with a signal that says how far back it is: the
        // sample `d` steps behind the one about to be written is always exactly
        // `d` less than it, so a blend of two offsets reads straight off the
        // output and a splice is unmistakable.
        let mut delay = Delay::new(64);
        delay.retarget(2, quick());

        for value in 1..=19 {
            delay.push(value as f32);
        }

        let mut reads = vec![delay.peek()];
        delay.push(20.0);

        delay.retarget(5, quick());

        for value in 21..=27 {
            reads.push(delay.peek());
            delay.push(value as f32);
        }

        // Reading two behind a signal climbing by one is a signal climbing by
        // one. Moving to five behind it can only make that climb *slower*, never
        // send it backwards and never speed it up: the offset is retreating
        // through the signal while the signal advances. Spliced, the read would
        // have dropped by three the moment the offset moved.
        let (low, high) = steps(&reads);

        assert!(low >= -1e-3, "the read fell by {}", -low);
        assert!(high <= 1.0 + 1e-3, "the read jumped by {high}");

        // And it arrives: five behind the twenty-seventh sample is the
        // twenty-second.
        assert_eq!(reads.last().copied(), Some(22.0), "{reads:?}");
    }

    #[test]
    fn a_second_ask_waits_for_the_first_to_land() {
        // What a drag looks like from here: an offset per cycle, for as long as
        // the hand is moving. Each fade has to finish, because restarting one
        // half way through steps by whatever was left of it.
        let mut delay = Delay::new(64);
        delay.retarget(2, quick());

        for value in 1..=19 {
            delay.push(value as f32);
        }

        let mut reads = vec![delay.peek()];
        delay.push(20.0);

        delay.retarget(5, quick());

        for value in 21..=31 {
            reads.push(delay.peek());
            delay.push(value as f32);

            // Asked for while the first fade is still in flight, so it is only
            // remembered; it begins the moment that one lands.
            if value == 22 {
                delay.retarget(9, quick());
            }
        }

        // Two fades back to back, and the same holds across both of them: the
        // read never goes backwards and never outruns the signal. Restarting the
        // first fade instead would have stepped by whatever was left of it.
        let (low, high) = steps(&reads);

        assert!(low >= -1e-3, "the read fell by {}", -low);
        assert!(high <= 1.0 + 1e-3, "the read jumped by {high}");

        // And it is the *second* ask it arrives at, not the one it was already
        // heading for: nine behind the thirty-first sample is the twenty-second.
        assert_eq!(reads.last().copied(), Some(22.0), "{reads:?}");
    }

    #[test]
    fn clearing_forgets_a_fade_in_flight() {
        // Clearing means the plugin is starting from silence, so there is
        // nothing left for a crossfade to be continuous with, and the offset
        // asked for last is simply where the line now reads.
        let mut delay = Delay::new(64);
        delay.retarget(2, quick());

        for value in 1..=19 {
            delay.push(value as f32);
        }

        delay.retarget(9, quick());
        delay.clear();

        for value in 1..=19 {
            delay.push(value as f32);
        }

        assert_eq!(delay.peek(), 11.0);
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
