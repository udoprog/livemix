//! An echo: a delay that feeds back, damped as it repeats.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::delay as param;

use crate::audio_math as math;

use super::delay_line::{Delay, delay_samples, memory_for, pole};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, SILENT, Smoothed, approach, fresh_as,
    setting, tail_frames,
};

/// The strongest feedback the repeat count may be worked out from. The
/// parameter's own bound is below one already; this is what keeps a logarithm
/// off a gain of one if it ever is not.
const MAX_FEEDBACK: f32 = 0.999;

/// Everything the per-sample loop needs, derived once per parameter change.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    feedback: f32,
    damping: f32,
    low_cut: f32,
    mix: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        let Config {
            feedback,
            damping,
            low_cut,
            mix,
        } = self;

        let Config {
            feedback: to_feedback,
            damping: to_damping,
            low_cut: to_low_cut,
            mix: to_mix,
        } = target;

        approach(feedback, *to_feedback, alpha);
        approach(damping, *to_damping, alpha);
        approach(low_cut, *to_low_cut, alpha);
        approach(mix, *to_mix, alpha);
    }
}

pub(super) struct Echo {
    config: Smoothed<Config>,
    lines: [Delay; MAX_CHANNELS],
    damped: [f32; MAX_CHANNELS],
    cut: [f32; MAX_CHANNELS],
    dry: [Vec<f32>; MAX_CHANNELS],
    wet: [Vec<f32>; MAX_CHANNELS],
    tail: usize,
}

impl Default for Echo {
    fn default() -> Self {
        Self {
            config: Smoothed::default(),
            lines: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_TIME_MS))),
            damped: [0.0; MAX_CHANNELS],
            cut: [0.0; MAX_CHANNELS],
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            tail: 0,
        }
    }
}

impl Echo {
    /// Start again from silence, with `fresh`'s lines where there is one.
    fn forget(&mut self, fresh: Option<&mut Self>) {
        let mut spares = fresh.map(|fresh| fresh.lines.iter_mut());

        for line in &mut self.lines {
            line.clear_from(spares.as_mut().and_then(Iterator::next));
        }

        self.damped = [0.0; MAX_CHANNELS];
        self.cut = [0.0; MAX_CHANNELS];
    }

    /// One sample through one channel's loop, returning the repeat.
    #[inline]
    fn step(&mut self, config: &Config, channel: usize, input: f32) -> f32 {
        let delayed = self.lines[channel].peek();

        let damped = &mut self.damped[channel];
        *damped += config.damping * (delayed - *damped);

        let cut = &mut self.cut[channel];
        *cut += config.low_cut * (*damped - *cut);

        let filtered = *damped - *cut;

        self.lines[channel].push(input + filtered * config.feedback);

        delayed
    }
}

impl Plugin for Echo {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Delay, settings, index);

        let rate = ctx.rate;

        for line in &mut self.lines {
            let samples = delay_samples(get(param::TIME), rate, line.longest()).max(1);

            line.retarget(samples, rate);
        }

        // Each pass round the loop multiplies by the feedback, so the repeats
        // that are left is how many times that has to happen before one is
        // inaudible. Damping only shortens it, so this is an upper bound. The
        // clamp is the logarithm's alone: what the loop is driven with stays
        // the parameter's own bounded value.
        let held = (get(param::FEEDBACK) * 0.01).clamp(0.0, MAX_FEEDBACK);

        let repeats = if held <= 0.0 {
            1.0
        } else {
            1.0 + SILENT.ln() / held.ln()
        };

        self.tail = tail_frames(get(param::TIME) * 0.001 * repeats, rate);

        self.config.set(Config {
            feedback: get(param::FEEDBACK) * 0.01,
            damping: pole(get(param::DAMPING), rate),
            low_cut: pole(get(param::LOW_CUT), rate),
            mix: get(param::MIX) * 0.01,
        });
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        outs: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let frames = ctx.frames;

        if channels == 0 || frames == 0 {
            return;
        }

        for buffer in self.dry.iter_mut().chain(&mut self.wet) {
            buffer.resize(frames, 0.0);
        }

        let mut input_peak = 0.0f32;

        for channel in 0..channels {
            let Some(block) = audio.get(channel) else {
                continue;
            };

            for (sample, slot) in block.iter().zip(&mut self.dry[channel]) {
                input_peak = input_peak.max(sample.abs());
                *slot = *sample;
            }
        }

        let was = self.config.advance(ctx);
        let config = self.config.applied();

        for channel in 0..channels {
            for frame in 0..frames {
                let input = self.dry[channel][frame];
                let repeat = self.step(&config, channel, input);

                self.wet[channel][frame] = repeat;
            }
        }

        let start = was.mix;
        let end = config.mix;
        let mut output_peak = 0.0f32;

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            math::copy_ramp(block, &self.dry[channel], 1.0 - start, 1.0 - end);
            math::add_ramp(block, &self.wet[channel], start, end);

            for sample in block.iter() {
                output_peak = output_peak.max(sample.abs());
            }
        }

        if let Some(tap) = outs.get_mut(dsp::OUTPUT_DRY) {
            tap_into(&self.dry, channels, tap);
        }

        if let Some(tap) = outs.get_mut(dsp::OUTPUT_WET) {
            tap_into(&self.wet, channels, tap);
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        self.forget(None);
    }

    fn reset_from(&mut self, fresh: &mut dyn Plugin) {
        self.forget(fresh_as(fresh));
    }

    fn tail(&self) -> usize {
        self.tail
    }
}

/// Render one of the halves of the mix into whatever is listening to it.
fn tap_into(source: &[Vec<f32>; MAX_CHANNELS], channels: usize, tap: &mut Blocks<'_>) {
    for (channel, source) in source.iter().enumerate().take(channels.min(tap.channels())) {
        let Some(block) = tap.get_mut(channel) else {
            continue;
        };

        for (slot, sample) in block.iter_mut().zip(source) {
            *slot = *sample;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::delay as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Echo, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> Echo {
        let descriptor = dsp::descriptor(PluginKind::Delay);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut delay = Echo::default();
        delay.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        delay
    }

    fn run(delay: &mut Echo, input: &[f32]) -> Vec<f32> {
        let mut buffer = input.to_vec();
        let mut blocks = Blocks::new(std::iter::once(buffer.as_mut_slice()));

        delay.process(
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
    fn a_dry_delay_hands_the_block_straight_back() {
        let mut delay = configured(&[(param::MIX, 0.0)]);
        let input: Vec<f32> = (0..64).map(|i| i as f32 * 0.01).collect();

        run(&mut delay, &input);

        assert_eq!(run(&mut delay, &input), input);
    }

    #[test]
    fn the_first_repeat_lands_where_the_time_says() {
        let mut delay = configured(&[
            (param::TIME, 10.0),
            (param::FEEDBACK, 0.0),
            (param::MIX, 100.0),
            (param::DAMPING, 20_000.0),
            (param::LOW_CUT, 20.0),
        ]);

        let silence = vec![0.0f32; 1024];
        run(&mut delay, &silence);

        let mut input = vec![0.0f32; 1024];
        input[0] = 1.0;

        let out = run(&mut delay, &input);

        assert!(out[480] > 0.9, "repeat at 480 was {}", out[480]);
        assert!(out[0].abs() < 1e-6, "the dry signal survived a wet mix");
    }

    #[test]
    fn feedback_decays_rather_than_accumulating() {
        let descriptor = dsp::descriptor(PluginKind::Delay);
        let most = descriptor.params[param::FEEDBACK].max_f32();

        let mut delay = configured(&[
            (param::TIME, 1.0),
            (param::FEEDBACK, most),
            (param::MIX, 100.0),
        ]);

        let mut input = vec![0.0f32; 512];
        input[0] = 1.0;

        let first = run(&mut delay, &input);
        let early = first.iter().fold(0.0f32, |a, b| a.max(b.abs()));

        let silence = vec![0.0f32; 512];
        let mut late = early;

        for _ in 0..40 {
            let out = run(&mut delay, &silence);
            late = out.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        }

        assert!(
            late < early,
            "echo grew instead of decaying: {early} then {late}"
        );
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Delay);

        let input = vec![0.5f32; 128];

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                let mut delay = configured(&[(index, value)]);
                let out = run(&mut delay, &input);

                assert!(
                    out.iter().all(|s| s.is_finite()),
                    "{} at {value} produced something that is not a number",
                    p.key
                );
            }
        }
    }
}
