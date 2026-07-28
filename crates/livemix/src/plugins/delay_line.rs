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
//!
//! The offset lives *here* rather than in each plugin's configuration, because
//! moving one is the one parameter change that cannot be interpolated and so is
//! the one that has to be crossfaded. See [`Delay::retarget`]: a line is asked
//! for a new offset and reaches it over [`FADE_MS`] on its own, so no plugin has
//! to remember to do it and no plugin can do it differently.

/// The highest sample rate delay memory is provisioned for.
///
/// Above it a delay is clamped to the memory that exists, so a graph running
/// faster than this holds a shorter time rather than reading past the end of a
/// buffer or asking the audio thread for more.
pub(super) const MAX_RATE: f32 = 192_000.0;

/// How long a change of read offset takes to cross over, in milliseconds.
///
/// Long enough that neither end of it is heard as an edge, short enough that a
/// control being dragged does not feel like it is trailing the hand.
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
///
/// The buffer is the plugin's whole memory footprint and is never resized: a
/// shorter delay is a nearer read, not a smaller buffer.
pub(super) struct Delay {
    /// Visible to the rest of `plugins` so a test can assert that reconfiguring
    /// moves an index rather than the allocation.
    pub(super) buffer: Vec<f32>,
    write: usize,
    /// The offset being read.
    delay: usize,
    /// The offset being faded out of. Meaningless once the fade has landed.
    previous: usize,
    /// How far through a change of offset, `0.0` to `1.0`. At `1.0` nothing is
    /// crossfading and only [`Self::delay`] is read.
    fade: f32,
    /// How much of the fade one sample covers, from the rate the line was last
    /// retargeted at.
    fade_step: f32,
    /// The offset most recently asked for, which is [`Self::delay`] unless a
    /// fade is in flight and something has since asked for a third one.
    wanted: usize,
    /// Whether anything has been written since the line was last cleared.
    ///
    /// A line holding nothing has no signal to be continuous with, so the first
    /// offset it is given is simply taken. Fading in from a buffer of zeros
    /// would put a fade nobody asked for on the front of the first block, and
    /// for an alignment delay it would put one there every time a chain is
    /// built.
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
    ///
    /// Control rate, and the only way the offset ever moves. Moving it outright
    /// splices the signal the line is already holding: the read lands somewhere
    /// the write never was, which is a step discontinuity — and inside a
    /// feedback network it is not even a discontinuity that passes, it is fed
    /// back and smeared through everything after it. So the old offset is kept
    /// and faded out of instead.
    ///
    /// A change asked for while a fade is still in flight is *remembered*
    /// rather than started. Restarting would step by however much of the
    /// previous fade was left, which for a control being dragged is a step
    /// every cycle — precisely the artefact this exists to remove. A drag is
    /// therefore a staircase of complete crossfades, each one continuous, at
    /// the cost of the line settling a moment behind the hand.
    ///
    /// The blend is **linear** rather than equal-power, which is a choice about
    /// which caller is protected. Two taps of the same programme are correlated,
    /// so linear leaves the level alone — and for an alignment or a pre-delay,
    /// where the fade is across the dry signal itself, that matters more than
    /// anything else. Two taps of a reverb tail are not correlated, so the same
    /// blend dips about 3 dB half way through: an equal-power one would hold that
    /// level, at the price of *lifting* the dry signal by as much whenever the
    /// two taps happen to agree, which is exactly the case a short move is.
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
    ///
    /// Only ever called with the fade landed, so it is safe to overwrite what it
    /// is fading out of.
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
    ///
    /// The clamp is deliberately kept here rather than hoisted to the caller.
    /// It is the second line of defence behind [`delay_samples`], and dropping
    /// it turns a total function into one whose misuse panics on the audio
    /// thread, worth more than the few percent it costs the feedback network.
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
    ///
    /// Settled, which is almost always, this is the single read it was before
    /// the offset could move.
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
    ///
    /// A delay of nothing is the sample itself rather than the nearest one the
    /// buffer holds, so a pre-delay turned all the way down is transparent
    /// instead of costing a sample. That has to hold at either *end* of a
    /// crossfade, which is why it is here and not in [`Self::at`].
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
    ///
    /// Mid-crossfade this is a two-tap comb rather than an allpass, since the
    /// stage reads a blend of two offsets and recirculates through both. It
    /// stays bounded for the same reason the allpass does: the two taps *share*
    /// `g` between them, so the total gain around the loop is `g` however far
    /// through the fade it is, and `g` is bounded below one by whoever set it.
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
    ///
    /// Asserted on rather than the reads themselves, because exactly which
    /// sample a fade lands on is a matter of how `1.0 / (30 ms × rate)`
    /// accumulates in binary, and a test that pins that down is a test about
    /// floating point rather than about crossfading.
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
