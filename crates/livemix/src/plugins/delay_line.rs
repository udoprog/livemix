//! A fixed-capacity delay line, and the arithmetic for sizing one.

/// The highest sample rate delay memory is provisioned for.
pub(crate) const MAX_RATE: f32 = 192_000.0;

/// How long a change of read offset takes to cross over, in milliseconds.
const FADE_MS: f32 = 30.0;

/// How much delay memory a line of `ms` needs, in samples.
pub(crate) fn memory_for(ms: f32) -> usize {
    (ms * 0.001 * MAX_RATE).ceil() as usize + 1
}

/// A time in milliseconds as a number of samples, bounded by what exists.
pub(crate) fn delay_samples(ms: f32, rate: f32, longest: usize) -> usize {
    let samples = (ms * 0.001 * rate).round();

    if !samples.is_finite() || samples <= 0.0 {
        return 0;
    }

    (samples as usize).min(longest)
}

/// `index % len`, for an index that is almost always under `len` already:
/// a modulus by a length only known at run time is a divide, and these run per
/// sample.
#[inline]
pub(super) fn wrap(index: usize, len: usize) -> usize {
    if index < len { index } else { index % len }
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

/// The longest run the block paths hold on the stack at once.
pub(super) const RUN: usize = 256;

/// A fixed-capacity delay line.
pub(crate) struct Delay {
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
    pub(crate) fn new(len: usize) -> Self {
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
    pub(crate) fn longest(&self) -> usize {
        self.buffer.len()
    }

    /// Ask this line to read `delay` samples back.
    pub(crate) fn retarget(&mut self, delay: usize, rate: f32) {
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

        if self.fade < 1.0 {
            self.fade += self.fade_step;

            if self.fade >= 1.0 {
                self.fade = 1.0;
                self.begin();
            }
        }
    }

    /// **The signal `delay` samples back, between whole samples where it falls
    /// between them**: a four-point Hermite curve through the neighbours, so a
    /// read swept smoothly along the line comes out smooth. One sample back is
    /// the newest sample there is, and a whole number of samples reads exactly
    /// the sample stored there. Bounded to what the line holds.
    #[inline]
    pub(crate) fn tap(&self, delay: f32) -> f32 {
        let longest = self.buffer.len().saturating_sub(2).max(1) as f32;

        let delay = if delay.is_finite() {
            delay.clamp(1.0, longest)
        } else {
            1.0
        };

        let whole = delay as usize;
        let t = delay - whole as f32;

        let y0 = self.at(whole.saturating_sub(1).max(1));
        let y1 = self.at(whole);
        let y2 = self.at(whole + 1);
        let y3 = self.at(whole + 2);

        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);

        ((c3 * t + c2) * t + c1) * t + y1
    }

    /// Push a sample and take the one the current offset points at.
    #[inline]
    pub(crate) fn step(&mut self, input: f32) -> f32 {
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

    /// The settled offset, while no crossfade is running and it reads at least
    /// one sample back.
    ///
    /// A run no longer than this reads nothing back that the same run writes,
    /// so it can be read out whole with [`Delay::read_run`] and then written in
    /// whole with [`Delay::write_run`], exactly as stepping it would.
    #[inline]
    pub(super) fn settled(&self) -> Option<usize> {
        if self.fade < 1.0 || self.delay == 0 {
            return None;
        }

        Some(self.delay.min(self.buffer.len()))
    }

    /// The next `out.len()` samples `delay` back, which must be the settled
    /// offset and no shorter than `out`.
    #[inline]
    pub(super) fn read_run(&self, delay: usize, out: &mut [f32]) {
        let len = self.buffer.len();

        let read = if self.write >= delay {
            self.write - delay
        } else {
            self.write + len - delay
        };

        let (tail, head) = out.split_at_mut((len - read).min(out.len()));
        tail.copy_from_slice(&self.buffer[read..read + tail.len()]);
        head.copy_from_slice(&self.buffer[..head.len()]);
    }

    /// Push a run no longer than the line while no crossfade is running.
    #[inline]
    pub(super) fn write_run(&mut self, run: &[f32]) {
        let len = self.buffer.len();

        let (tail, head) = run.split_at((len - self.write).min(run.len()));
        self.buffer[self.write..self.write + tail.len()].copy_from_slice(tail);
        self.buffer[..head.len()].copy_from_slice(head);

        self.write += run.len();

        if self.write >= len {
            self.write -= len;
        }

        self.primed = true;
    }

    /// Run a block through the line in place, exactly as `step` would sample by
    /// sample.
    pub(crate) fn process_block(&mut self, block: &mut [f32]) {
        if self.fade >= 1.0 && self.delay == 0 {
            for run in block.chunks(self.buffer.len()) {
                self.write_run(run);
            }

            return;
        }

        let Some(delay) = self.settled() else {
            for sample in block {
                *sample = self.step(*sample);
            }

            return;
        };

        let mut held = [0.0f32; RUN];

        for run in block.chunks_mut(delay.min(RUN)) {
            let held = &mut held[..run.len()];

            self.read_run(delay, held);
            self.write_run(run);
            run.copy_from_slice(held);
        }
    }

    /// Run a block through one stage of allpass diffusion in place, exactly as
    /// `allpass` would sample by sample.
    pub(super) fn allpass_block(&mut self, block: &mut [f32], g: f32) {
        let Some(delay) = self.settled() else {
            for sample in block {
                *sample = self.allpass(*sample, g);
            }

            return;
        };

        let mut delayed = [0.0f32; RUN];
        let mut stored = [0.0f32; RUN];

        for run in block.chunks_mut(delay.min(RUN)) {
            let delayed = &mut delayed[..run.len()];
            let stored = &mut stored[..run.len()];

            self.read_run(delay, delayed);

            for ((sample, delayed), stored) in run.iter_mut().zip(&*delayed).zip(&mut *stored) {
                *stored = *sample + g * *delayed;
                *sample = *delayed - g * *stored;
            }

            self.write_run(stored);
        }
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
        self.clear_from(None);
    }

    /// [`Delay::clear`], taking `spare`'s buffer in exchange for this one's
    /// where it is as long, rather than writing every sample. `spare` must be
    /// silent: what [`super::Plugin::reset_from`] is handed always is.
    #[inline]
    pub(super) fn clear_from(&mut self, spare: Option<&mut Delay>) {
        match spare {
            Some(spare) if spare.buffer.len() == self.buffer.len() => {
                std::mem::swap(&mut self.buffer, &mut spare.buffer);
            }
            _ => self.buffer.fill(0.0),
        }

        self.write = 0;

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
    fn clearing_from_a_spare_takes_its_buffer_rather_than_writing_its_own() {
        let mut line = Delay::new(16);
        line.retarget(4, RATE);

        for value in 1..=8 {
            line.push(value as f32);
        }

        let mut spare = Delay::new(16);
        let theirs = spare.buffer.as_ptr();
        let ours = line.buffer.as_ptr();

        line.clear_from(Some(&mut spare));

        assert_eq!(line.buffer.as_ptr(), theirs);
        assert_eq!(spare.buffer.as_ptr(), ours);
        assert_eq!(line.peek(), 0.0);

        let mut short = Delay::new(8);
        let theirs = short.buffer.as_ptr();
        line.push(1.0);
        line.clear_from(Some(&mut short));

        assert_eq!(
            short.buffer.as_ptr(),
            theirs,
            "a spare of another length is left alone"
        );
        assert!(line.buffer.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn a_delay_of_nothing_costs_no_samples() {
        let mut delay = Delay::new(16);
        delay.retarget(0, RATE);

        assert_eq!(delay.step(1.0), 1.0);
        assert_eq!(delay.step(2.0), 2.0);
    }

    #[test]
    fn a_first_offset_is_taken_rather_than_faded_to() {
        let mut delay = Delay::new(16);
        delay.retarget(4, RATE);

        for value in 1..=4 {
            delay.push(value as f32);
        }

        assert_eq!(delay.peek(), 1.0);
    }

    #[test]
    fn a_delay_longer_than_its_memory_is_clamped_rather_than_wrapped() {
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

        let (low, high) = steps(&reads);

        assert!(low >= -1e-3, "the read fell by {}", -low);
        assert!(high <= 1.0 + 1e-3, "the read jumped by {high}");

        assert_eq!(reads.last().copied(), Some(22.0), "{reads:?}");
    }

    #[test]
    fn a_second_ask_waits_for_the_first_to_land() {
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

            if value == 22 {
                delay.retarget(9, quick());
            }
        }

        let (low, high) = steps(&reads);

        assert!(low >= -1e-3, "the read fell by {}", -low);
        assert!(high <= 1.0 + 1e-3, "the read jumped by {high}");

        assert_eq!(reads.last().copied(), Some(22.0), "{reads:?}");
    }

    #[test]
    fn clearing_forgets_a_fade_in_flight() {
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

    /// A signal with no two samples alike, so a misplaced read cannot hide.
    fn ramp(start: usize, frames: usize) -> Vec<f32> {
        (start..start + frames)
            .map(|i| ((i as f32) * 0.37).sin() + i as f32 * 1e-3)
            .collect()
    }

    #[test]
    fn a_block_is_bit_identical_to_stepping_each_sample() {
        let len = 97;

        for delay in [0, 1, 2, 5, 31, 64, 96, 97, 400] {
            for frames in [1, 3, 64, 96, 97, 98, 300, 1024] {
                let mut stepped = Delay::new(len);
                let mut blocked = Delay::new(len);

                stepped.retarget(delay, quick());
                blocked.retarget(delay, quick());

                let mut at = 0;

                for round in 0..6 {
                    if round == 3 {
                        stepped.retarget(delay / 2 + 3, quick());
                        blocked.retarget(delay / 2 + 3, quick());
                    }

                    let input = ramp(at, frames);
                    at += frames;

                    let expected: Vec<u32> =
                        input.iter().map(|s| stepped.step(*s).to_bits()).collect();

                    let mut output = input.clone();
                    blocked.process_block(&mut output);
                    let output: Vec<u32> = output.iter().map(|s| s.to_bits()).collect();

                    assert_eq!(
                        output, expected,
                        "delay {delay}, {frames} frames, round {round}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_allpass_block_is_bit_identical_to_stepping_each_sample() {
        let len = 61;

        for delay in [1, 2, 9, 60, 61, 300] {
            for frames in [1, 5, 60, 61, 62, 257, 1024] {
                let mut stepped = Delay::new(len);
                let mut blocked = Delay::new(len);

                stepped.retarget(delay, quick());
                blocked.retarget(delay, quick());

                let mut at = 0;

                for round in 0..6 {
                    if round == 3 {
                        stepped.retarget(delay / 3 + 1, quick());
                        blocked.retarget(delay / 3 + 1, quick());
                    }

                    let input = ramp(at, frames);
                    at += frames;

                    let expected: Vec<u32> = input
                        .iter()
                        .map(|s| stepped.allpass(*s, 0.6).to_bits())
                        .collect();

                    let mut output = input.clone();
                    blocked.allpass_block(&mut output, 0.6);
                    let output: Vec<u32> = output.iter().map(|s| s.to_bits()).collect();

                    assert_eq!(
                        output, expected,
                        "delay {delay}, {frames} frames, round {round}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_tap_reads_whole_samples_exactly_and_between_them_smoothly() {
        let mut delay = Delay::new(64);

        for value in 1..=32 {
            delay.push(value as f32);
        }

        assert_eq!(delay.tap(1.0), 32.0);
        assert_eq!(delay.tap(4.0), 29.0);

        // A ramp is a line, and the curve through four points of a line is
        // that line.
        assert!((delay.tap(4.5) - 28.5).abs() < 1e-4, "{}", delay.tap(4.5));
        assert!((delay.tap(10.25) - 22.75).abs() < 1e-4);

        // Past the ends is the ends, and nonsense is the newest sample.
        assert_eq!(delay.tap(0.0), 32.0);
        assert_eq!(delay.tap(f32::NAN), 32.0);
        assert!(delay.tap(1e9).is_finite());
    }

    #[test]
    fn memory_covers_the_longest_time_at_the_highest_rate() {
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
        let longest = memory_for(100.0);

        assert_eq!(delay_samples(f32::NAN, 48_000.0, longest), 0);
        assert_eq!(delay_samples(f32::INFINITY, 48_000.0, longest), 0);
        assert_eq!(delay_samples(-5.0, 48_000.0, longest), 0);
        assert_eq!(delay_samples(0.0, 48_000.0, longest), 0);
    }
}
