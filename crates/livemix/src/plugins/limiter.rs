//! A peak limiter with lookahead, which holds a ceiling rather than a ratio.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::limiter as param;

use crate::audio_math as math;

use super::delay_line::{Delay, delay_samples, memory_for};
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, fresh_as, setting, setting_bool};

/// Everything decoded from the limiter's parameters.
#[derive(Debug, Clone, Copy)]
struct Config {
    ceiling: f32,
    lookahead: usize,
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
struct SlidingMin {
    values: Vec<f32>,
    expiry: Vec<usize>,
    head: usize,
    tail: usize,
    now: usize,
}

impl SlidingMin {
    /// A window able to hold up to `capacity` candidates at once.
    fn new(capacity: usize) -> Self {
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
        while self.head != self.tail && self.expiry[self.head] <= self.now {
            self.head = self.next(self.head);
        }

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

    /// Take on `other`'s candidates, as if it had heard the same values.
    fn copy_from(&mut self, other: &Self) {
        self.values.copy_from_slice(&other.values);
        self.expiry.copy_from_slice(&other.expiry);
        self.head = other.head;
        self.tail = other.tail;
        self.now = other.now;
    }
}

/// One detector step: the gain wanted for `detected`, held over the lookahead
/// window and released towards.
#[inline]
fn step(
    config: &Config,
    window_state: &mut SlidingMin,
    applied: &mut f32,
    detected: f32,
    window: usize,
) -> f32 {
    let wanted = param::gain(detected, config.ceiling);

    let target = window_state.push(wanted, window);

    *applied = if target < *applied {
        target
    } else {
        config.release * *applied + (1.0 - config.release) * target
    };

    *applied
}

pub(super) struct Limiter {
    config: Config,
    lines: [Delay; MAX_CHANNELS],
    windows: [SlidingMin; MAX_CHANNELS],
    applied: [f32; MAX_CHANNELS],
    dry: [Vec<f32>; MAX_CHANNELS],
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
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            gain: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Limiter {
    /// Start again from silence, with `fresh`'s lines where there is one.
    fn forget(&mut self, fresh: Option<&mut Self>) {
        let mut spares = fresh.map(|fresh| fresh.lines.iter_mut());

        for line in &mut self.lines {
            line.clear_from(spares.as_mut().and_then(Iterator::next));
        }

        for window in &mut self.windows {
            window.reset();
        }

        self.applied = [1.0; MAX_CHANNELS];
    }

    /// Hand channel 0's detector to every channel, since a linked limiter only
    /// steps channel 0's and the others' went stale while it was linked.
    fn unlink(&mut self) {
        let (first, rest) = self.windows.split_at_mut(1);

        for window in rest {
            window.copy_from(&first[0]);
        }

        self.applied = [self.applied[0]; MAX_CHANNELS];
    }
}

impl Plugin for Limiter {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Limiter, settings, index);
        let get_bool = |index| setting_bool(PluginKind::Limiter, settings, index);

        let lookahead = delay_samples(get(param::LOOKAHEAD), ctx.rate, self.lines[0].longest());

        for line in &mut self.lines {
            line.retarget(lookahead, ctx.rate);
        }

        let linked = get_bool(param::STEREO_LINK);

        if self.config.linked && !linked {
            self.unlink();
        }

        self.config = Config {
            ceiling: dsp::from_db(get(param::CEILING)),
            lookahead,
            release: dsp::dynamics::time_coeff(get(param::RELEASE), ctx.rate),
            linked,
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
            buffer.resize(frames, 0.0);
        }

        let config = self.config;

        let window = config.lookahead.max(1);

        let mut lowest_gain = 1.0f32;

        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for channel in 0..channels {
            let Some(block) = audio.get(channel) else {
                continue;
            };

            for (sample, slot) in block.iter().zip(&mut self.dry[channel]) {
                *slot = *sample;
            }
        }

        if config.linked {
            let window_state = &mut self.windows[0];
            let applied = &mut self.applied[0];

            for frame in 0..frames {
                let mut loudest = 0.0f32;

                for dry in &self.dry[..channels] {
                    loudest = loudest.max(dry[frame].abs());
                }

                let gain = step(&config, window_state, applied, loudest, window);
                lowest_gain = lowest_gain.min(gain);
                self.gain[0][frame] = gain;
            }
        } else {
            for frame in 0..frames {
                for channel in 0..channels {
                    let detected = self.dry[channel][frame].abs();
                    let gain = step(
                        &config,
                        &mut self.windows[channel],
                        &mut self.applied[channel],
                        detected,
                        window,
                    );
                    lowest_gain = lowest_gain.min(gain);
                    self.gain[channel][frame] = gain;
                }
            }
        }

        for channel in 0..channels {
            let line = &mut self.lines[channel];
            let dry = &self.dry[channel];
            let gain = &self.gain[if config.linked { 0 } else { channel }];

            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            let block = &mut block[..frames];
            block.copy_from_slice(dry);
            line.process_block(block);

            for (sample, gain) in block.iter_mut().zip(gain) {
                *sample *= *gain;
            }
        }

        if !levels.is_wanted() {
            return;
        }

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for channel in 0..channels {
            input_peak = input_peak.max(math::peak_abs(&self.dry[channel][..frames]));

            if let Some(block) = audio.get(channel) {
                output_peak = output_peak.max(math::peak_abs(&block[..frames.min(block.len())]));
            }
        }

        let detector_db = dsp::to_db(input_peak);

        levels.set(detector_db, dsp::to_db(output_peak));
        levels.set_operating(detector_db, detector_db + dsp::to_db(lowest_gain));
    }

    fn reset(&mut self) {
        self.forget(None);
    }

    fn reset_from(&mut self, fresh: &mut dyn Plugin) {
        self.forget(fresh_as(fresh));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::limiter as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Limiter, Outs, Plugin, SlidingMin};

    const RATE: f32 = 48_000.0;

    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Limiter);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        settings
    }

    fn reconfigure(limiter: &mut Limiter, overrides: &[(usize, f32)]) {
        limiter.reconfigure(
            &settings(overrides),
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
    }

    fn configured(overrides: &[(usize, f32)]) -> Limiter {
        let mut limiter = Limiter::default();
        reconfigure(&mut limiter, overrides);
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

    fn run_stereo(limiter: &mut Limiter, left: &[f32], right: &[f32]) -> [Vec<f32>; 2] {
        let mut left = left.to_vec();
        let mut right = right.to_vec();
        let frames = left.len();
        let mut blocks = Blocks::new([left.as_mut_slice(), right.as_mut_slice()].into_iter());

        limiter.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx { rate: RATE, frames },
            &mut Levels::default(),
        );

        [left, right]
    }

    #[test]
    fn a_linked_pair_lands_on_one_gain() {
        let mut limiter = configured(&[
            (param::CEILING, -6.0),
            (param::LOOKAHEAD, 0.0),
            (param::STEREO_LINK, 1.0),
        ]);

        let left: Vec<f32> = (0..512).map(|i| (i as f32 * 0.3).sin() * 2.0).collect();
        let right = vec![0.25f32; 512];

        let [out_left, out_right] = run_stereo(&mut limiter, &left, &right);

        for (index, ((a, b), (x, y))) in out_left
            .iter()
            .zip(&out_right)
            .zip(left.iter().zip(&right))
            .enumerate()
        {
            let left_gain = if *x == 0.0 { continue } else { a / x };
            let right_gain = b / y;

            assert!(
                (left_gain - right_gain).abs() < 1e-5,
                "frame {index}: left gain {left_gain}, right gain {right_gain}"
            );
        }
    }

    #[test]
    fn unlinking_carries_the_shared_detector_to_every_channel() {
        let linked = [
            (param::CEILING, -6.0),
            (param::LOOKAHEAD, 0.0),
            (param::RELEASE, 200.0),
            (param::STEREO_LINK, 1.0),
        ];
        let mut limiter = configured(&linked);

        let loud = vec![2.0f32; 256];
        run_stereo(&mut limiter, &loud, &loud);

        reconfigure(
            &mut limiter,
            &[linked[0], linked[1], linked[2], (param::STEREO_LINK, 0.0)],
        );

        let quiet = vec![0.1f32; 256];
        let [left, right] = run_stereo(&mut limiter, &quiet, &quiet);

        assert!(
            left[0] < 0.1,
            "the shared detector did not carry over: {}",
            left[0]
        );
        assert_eq!(left, right);
    }

    #[test]
    fn a_sliding_minimum_answers_with_the_smallest_in_its_window() {
        let mut window = SlidingMin::new(8);

        assert_eq!(window.push(1.0, 4), 1.0);
        assert_eq!(window.push(0.5, 4), 0.5);
        assert_eq!(window.push(1.0, 4), 0.5);
        assert_eq!(window.push(1.0, 4), 0.5);
        assert_eq!(window.push(1.0, 4), 0.5);

        assert_eq!(window.push(1.0, 4), 1.0);
    }

    #[test]
    fn a_full_window_of_rising_values_still_fits() {
        let mut window = SlidingMin::new(4);

        for step in 1..=4 {
            let min = window.push(step as f32, 4);
            assert_eq!(min, 1.0, "rising run lost its minimum at {step}");
        }

        assert_eq!(window.push(5.0, 4), 2.0);
    }

    #[test]
    fn a_sliding_minimum_never_outgrows_its_ring() {
        let mut window = SlidingMin::new(4);

        for step in 0..1000 {
            let value = if step % 7 == 0 { 0.25 } else { 1.0 };
            let min = window.push(value, 4);

            assert!((0.25..=1.0).contains(&min), "answered {min} at {step}");
        }
    }

    #[test]
    fn a_signal_under_the_ceiling_is_untouched() {
        let mut limiter = configured(&[(param::CEILING, 0.0), (param::LOOKAHEAD, 0.0)]);

        let input: Vec<f32> = (0..256).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let out = run(&mut limiter, &input);

        for (index, (a, b)) in out.iter().zip(&input).enumerate() {
            assert!((a - b).abs() < 1e-6, "sample {index} moved: {b} to {a}");
        }
    }

    #[test]
    fn nothing_gets_past_the_ceiling() {
        let ceiling_db = -6.0;
        let ceiling = dsp::from_db(ceiling_db);

        let mut limiter = configured(&[
            (param::CEILING, ceiling_db),
            (param::LOOKAHEAD, 1.0),
            (param::RELEASE, 50.0),
        ]);

        let mut input = vec![0.0f32; 512];

        for sample in input.iter_mut().skip(128) {
            *sample = 1.0;
        }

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
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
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
