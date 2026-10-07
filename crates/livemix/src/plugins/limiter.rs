//! A peak limiter with lookahead, which holds a ceiling rather than a ratio.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::limiter as param;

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
}

impl Plugin for Limiter {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Limiter, settings, index);
        let get_bool = |index| setting_bool(PluginKind::Limiter, settings, index);

        let lookahead = delay_samples(get(param::LOOKAHEAD), ctx.rate, self.lines[0].longest());

        for line in &mut self.lines {
            line.retarget(lookahead, ctx.rate);
        }

        self.config = Config {
            ceiling: dsp::from_db(get(param::CEILING)),
            lookahead,
            release: dsp::dynamics::time_coeff(get(param::RELEASE), ctx.rate),
            linked: get_bool(param::STEREO_LINK),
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

        let mut input_peak = 0.0f32;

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

                let wanted = if detected > config.ceiling {
                    config.ceiling / detected
                } else {
                    1.0
                };

                let target = self.windows[channel].push(wanted, window);
                let applied = &mut self.applied[channel];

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

            let block = &mut block[..frames];
            block.copy_from_slice(dry);
            line.process_block(block);

            for (sample, gain) in block.iter_mut().zip(gain) {
                *sample *= *gain;
                output_peak = output_peak.max(sample.abs());
            }
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));

        let detector_db = dsp::to_db(input_peak);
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

    fn configured(overrides: &[(usize, f32)]) -> Limiter {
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
