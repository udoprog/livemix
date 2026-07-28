//! A peak limiter with lookahead, which holds a ceiling rather than a ratio.
//!
//! This is not the compressor with its ratio wound up, and the difference is the
//! whole reason it exists. A compressor's attack is a time constant: it starts
//! reducing after the peak has arrived, so the transient that matters is the one
//! thing that gets through. A limiter delays the audio by its lookahead and
//! computes the gain from what is *about* to happen, so the reduction is already
//! in place when the peak lands and the ceiling actually holds.
//!
//! Three things are worth knowing before changing anything here:
//!
//! - **Lookahead is latency.** The signal really is held back by exactly that
//!   much, and nothing in livemix compensates any other path for it. A limiter
//!   on a master output with 1 ms of lookahead puts that output 1 ms behind
//!   every other one.
//! - Lookahead is *not* what makes the ceiling hold — the ceiling holds at any
//!   setting, including zero. What it buys is the *time to get there*: with a
//!   window the gain slides down over the samples before the peak, and without
//!   one it steps on the sample itself, which is a waveshaper and is audible as
//!   distortion rather than as an overshoot.
//! - The gain is the **minimum over the lookahead window**, not a filtered
//!   level, which is what [`SlidingMin`] is for. A one-pole would have to be
//!   fast enough to reach the target within the window, and one that fast is
//!   itself distortion on anything with low-frequency content.

use std::collections::BTreeMap;

use api::{ConfigValue, MAX_CHANNELS, PluginKind};
use dsp::descriptor::limiter as param;

use super::delay_line::{Delay, delay_samples, memory_for};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

/// Everything decoded from the limiter's parameters.
#[derive(Debug, Clone, Copy)]
struct Config {
    /// The most the output may reach, as a linear amplitude.
    ceiling: f32,
    lookahead: usize,
    /// How much of the previous gain is kept per sample as it recovers, in the
    /// same form [`dsp::dynamics::time_coeff`] gives every other time constant
    /// in the mixer.
    release: f32,
    linked: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ceiling: 1.0,
            lookahead: 0,
            release: 0.0,
            linked: true,
        }
    }
}

/// The running minimum of the last `window` values.
///
/// A monotonic deque over a fixed ring: each value is pushed once and dropped
/// once, so a window of any length costs amortized constant time per sample
/// rather than the length of the window. Rescanning the window per sample is
/// what would make a long lookahead unaffordable, and a lookahead long enough to
/// see the peak coming is the entire point.
struct SlidingMin {
    /// Candidates, increasing from `head` towards `tail`. A value larger than
    /// one arriving after it can never be the minimum again, so it is dropped as
    /// the newer one arrives.
    values: Vec<f32>,
    /// The index each candidate stops counting at.
    expiry: Vec<usize>,
    head: usize,
    tail: usize,
    /// How many values have been pushed, ever. What expiry is measured against.
    now: usize,
}

impl SlidingMin {
    /// A window able to hold up to `capacity` candidates at once.
    fn new(capacity: usize) -> Self {
        // One more slot than the window, so a full ring is never mistaken for
        // an empty one.
        let len = capacity + 1;

        Self {
            values: vec![0.0; len],
            expiry: vec![0; len],
            head: 0,
            tail: 0,
            now: 0,
        }
    }

    #[inline]
    fn next(&self, index: usize) -> usize {
        if index + 1 == self.values.len() {
            0
        } else {
            index + 1
        }
    }

    /// Push one value and answer with the minimum of the last `window` of them.
    #[inline]
    fn push(&mut self, value: f32, window: usize) -> f32 {
        // Retire first, and only then push. The other order is a bug rather than
        // a preference: entries live for `window` pushes, so retiring after
        // would let a strictly increasing run — which pops nothing off the tail —
        // hold `window + 1` of them at once and wrap the ring onto itself, where
        // a full deque is indistinguishable from an empty one.
        while self.head != self.tail && self.expiry[self.head] <= self.now {
            self.head = self.next(self.head);
        }

        // Drop every candidate this one has made irrelevant: it is no larger and
        // it lasts longer, so none of them can be the answer again.
        while self.head != self.tail {
            let last = if self.tail == 0 {
                self.values.len() - 1
            } else {
                self.tail - 1
            };

            if self.values[last] < value {
                break;
            }

            self.tail = last;
        }

        self.values[self.tail] = value;
        self.expiry[self.tail] = self.now + window;
        self.tail = self.next(self.tail);

        self.now += 1;

        self.values[self.head]
    }

    fn reset(&mut self) {
        self.head = 0;
        self.tail = 0;
        self.now = 0;
    }
}

pub(super) struct Limiter {
    config: Config,
    /// The audio, held back by the lookahead so the gain arrives before it does.
    lines: [Delay; MAX_CHANNELS],
    windows: [SlidingMin; MAX_CHANNELS],
    /// The gain actually applied, which may only rise at the release rate.
    applied: [f32; MAX_CHANNELS],
    /// The signal as it arrived. Processing is in place, and the delay line
    /// needs what went in after the block has been written over.
    dry: [Vec<f32>; MAX_CHANNELS],
    /// The gain for every sample of the block, computed before any of it is
    /// applied — the same order [`super::dynamics`] works in, and for the same
    /// reason: the detector never reads a sample the write has already touched.
    gain: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Limiter {
    fn default() -> Self {
        let longest = memory_for(param::MAX_LOOKAHEAD_MS);

        Self {
            config: Config::default(),
            lines: std::array::from_fn(|_| Delay::new(longest)),
            windows: std::array::from_fn(|_| SlidingMin::new(longest)),
            applied: [1.0; MAX_CHANNELS],
            // A graph quantum cannot exceed this size. Reserving here keeps a
            // first block, and every later block-size change within the graph's
            // contract, from asking the allocator for memory on the audio
            // thread.
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            gain: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Plugin for Limiter {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, ConfigValue>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Limiter, settings, index);

        let lookahead = delay_samples(get(param::LOOKAHEAD), ctx.rate, self.lines[0].longest());

        // The lines crossfade to a new lookahead rather than splicing the audio
        // they are holding. The detector's window moves at once, so for the
        // length of that fade the gain is computed a little ahead of where the
        // audio actually is — which is a limiter that is briefly early, against
        // a step in the middle of the programme. It is not close.
        for line in &mut self.lines {
            line.retarget(lookahead, ctx.rate);
        }

        self.config = Config {
            ceiling: dsp::from_db(get(param::CEILING)),
            lookahead,
            release: dsp::dynamics::time_coeff(get(param::RELEASE), ctx.rate),
            linked: get(param::STEREO_LINK) >= 0.5,
        };
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let frames = ctx.frames;

        if channels == 0 || frames == 0 {
            return;
        }

        for buffer in self.dry.iter_mut().chain(&mut self.gain) {
            // Every element below the block length is overwritten. In
            // particular, do not clear first: only a change in block size ever
            // touches the allocation.
            buffer.resize(frames, 0.0);
        }

        let config = self.config;

        // The window is never empty: a lookahead of zero means "this sample",
        // which still holds the ceiling, on the sample itself.
        let window = config.lookahead.max(1);

        let mut input_peak = 0.0f32;

        // The hardest the limiter pulls anywhere in the block. A limiter has a
        // detector like any dynamics plugin, so it has an operating point to
        // report; without one it would publish a gain reduction of nothing at
        // all while it was holding the ceiling down.
        let mut lowest_gain = 1.0f32;

        for channel in 0..channels {
            let Some(block) = audio.get(channel) else {
                continue;
            };

            for (sample, slot) in block.iter().zip(&mut self.dry[channel]) {
                input_peak = input_peak.max(sample.abs());
                *slot = *sample;
            }
        }

        for frame in 0..frames {
            // Linked means both channels are governed by whichever is louder,
            // so a stereo image is not pulled sideways by one side ducking on
            // its own.
            let level = if config.linked {
                let mut loudest = 0.0f32;

                for channel in 0..channels {
                    loudest = loudest.max(self.dry[channel][frame].abs());
                }

                Some(loudest)
            } else {
                None
            };

            for channel in 0..channels {
                let detected = level.unwrap_or_else(|| self.dry[channel][frame].abs());

                // What this sample needs on its own: unity below the ceiling,
                // and exactly what brings it back to the ceiling above it.
                let wanted = if detected > config.ceiling {
                    config.ceiling / detected
                } else {
                    1.0
                };

                let target = self.windows[channel].push(wanted, window);
                let applied = &mut self.applied[channel];

                // Down at once, up at the release rate. At once is right
                // because the lookahead has already made room for it: what the
                // reduction lands on has not been heard yet.
                *applied = if target < *applied {
                    target
                } else {
                    config.release * *applied + (1.0 - config.release) * target
                };

                lowest_gain = lowest_gain.min(*applied);
                self.gain[channel][frame] = *applied;
            }
        }

        let mut output_peak = 0.0f32;

        for channel in 0..channels {
            let line = &mut self.lines[channel];
            let dry = &self.dry[channel];
            let gain = &self.gain[channel];

            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for frame in 0..frames {
                let held = line.step(dry[frame]);
                let out = held * gain[frame];

                block[frame] = out;
                output_peak = output_peak.max(out.abs());
            }
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));

        // The limiter detects off its own audio — it takes no sidechain — so the
        // level it is sitting at is the input peak, and what its curve makes of
        // that is the same level with the reduction applied.
        let detector_db = dsp::to_db(input_peak);
        levels.set_operating(detector_db, detector_db + dsp::to_db(lowest_gain));
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }

        for window in &mut self.windows {
            window.reset();
        }

        self.applied = [1.0; MAX_CHANNELS];
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{ConfigValue, PluginKind};
    use dsp::descriptor::limiter as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Limiter, Outs, Plugin, SlidingMin};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> Limiter {
        let descriptor = dsp::descriptor(PluginKind::Limiter);
        let mut settings: BTreeMap<ConfigKey, ConfigValue> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default);

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut limiter = Limiter::default();

        limiter.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );

        limiter
    }

    fn run(limiter: &mut Limiter, input: &[f32]) -> Vec<f32> {
        let mut buffer = input.to_vec();
        let mut blocks = Blocks::new(std::iter::once(buffer.as_mut_slice()));

        limiter.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx {
                rate: RATE,
                frames: input.len(),
            },
            &mut Levels::default(),
        );

        buffer
    }

    #[test]
    fn a_sliding_minimum_answers_with_the_smallest_in_its_window() {
        let mut window = SlidingMin::new(8);

        assert_eq!(window.push(1.0, 4), 1.0);
        assert_eq!(window.push(0.5, 4), 0.5);
        assert_eq!(window.push(1.0, 4), 0.5);
        assert_eq!(window.push(1.0, 4), 0.5);
        assert_eq!(window.push(1.0, 4), 0.5);

        // The dip was pushed at index 1 with a window of 4, so it stops counting
        // at index 5 and unity governs again.
        assert_eq!(window.push(1.0, 4), 1.0);
    }

    #[test]
    fn a_full_window_of_rising_values_still_fits() {
        // The case that overflows a ring which retires after pushing rather
        // than before: nothing is ever popped off the tail, so the deque holds
        // one candidate per sample of the window and one more would wrap it.
        let mut window = SlidingMin::new(4);

        for step in 1..=4 {
            let min = window.push(step as f32, 4);
            assert_eq!(min, 1.0, "rising run lost its minimum at {step}");
        }

        // The 1.0 was pushed at index 0 and stops counting at index 4, leaving
        // the 2.0 pushed at index 1 as the smallest still in the window.
        assert_eq!(window.push(5.0, 4), 2.0);
    }

    #[test]
    fn a_sliding_minimum_never_outgrows_its_ring() {
        // The ring is sized for the window and the deque is bounded by it, so
        // pushing far more values than it holds must not wrap onto itself.
        let mut window = SlidingMin::new(4);

        for step in 0..1000 {
            let value = if step % 7 == 0 { 0.25 } else { 1.0 };
            let min = window.push(value, 4);

            assert!((0.25..=1.0).contains(&min), "answered {min} at {step}");
        }
    }

    #[test]
    fn a_signal_under_the_ceiling_is_untouched() {
        // A limiter that colours what it is not limiting is one nobody can
        // leave in circuit.
        let mut limiter = configured(&[(param::CEILING, 0.0), (param::LOOKAHEAD, 0.0)]);

        let input: Vec<f32> = (0..256).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let out = run(&mut limiter, &input);

        for (index, (a, b)) in out.iter().zip(&input).enumerate() {
            assert!((a - b).abs() < 1e-6, "sample {index} moved: {b} to {a}");
        }
    }

    #[test]
    fn nothing_gets_past_the_ceiling() {
        // The assertion the whole plugin exists for, and the one a compressor at
        // a high ratio fails: the peak arrives having already been paid for.
        let ceiling_db = -6.0;
        let ceiling = dsp::from_db(ceiling_db);

        let mut limiter = configured(&[
            (param::CEILING, ceiling_db),
            (param::LOOKAHEAD, 1.0),
            (param::RELEASE, 50.0),
        ]);

        // Silence, then a step straight to full scale: the hardest thing to
        // catch, and exactly what lookahead is for.
        let mut input = vec![0.0f32; 512];

        for sample in input.iter_mut().skip(128) {
            *sample = 1.0;
        }

        // Two blocks, so the line is full and the step has been through it.
        run(&mut limiter, &input);
        let out = run(&mut limiter, &input);

        for (index, sample) in out.iter().enumerate() {
            assert!(
                sample.abs() <= ceiling * 1.01,
                "sample {index} reached {sample}, over a ceiling of {ceiling}"
            );
        }
    }

    #[test]
    fn the_ceiling_holds_without_any_lookahead_at_all() {
        // Zero lookahead is the setting that costs no latency. It distorts,
        // because the gain steps on the sample rather than sliding down to it,
        // but it must still hold the ceiling.
        let ceiling_db = -6.0;
        let ceiling = dsp::from_db(ceiling_db);

        let mut limiter = configured(&[(param::CEILING, ceiling_db), (param::LOOKAHEAD, 0.0)]);

        let input: Vec<f32> = (0..512).map(|i| (i as f32 * 0.3).sin() * 2.0).collect();
        let out = run(&mut limiter, &input);

        for (index, sample) in out.iter().enumerate() {
            assert!(
                sample.abs() <= ceiling * 1.01,
                "sample {index} reached {sample}"
            );
        }
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Limiter);
        let input: Vec<f32> = (0..128)
            .map(|i| if i % 2 == 0 { 1.5 } else { -1.5 })
            .collect();

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min, p.default, p.max] {
                let mut limiter = configured(&[(index, value)]);
                let out = run(&mut limiter, &input);

                assert!(
                    out.iter().all(|s| s.is_finite()),
                    "{} at {value} produced something that is not a number",
                    p.key
                );
            }
        }
    }
}
