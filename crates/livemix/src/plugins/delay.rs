//! An echo: a delay that feeds back, damped as it repeats.
//!
//! The filters sit *inside* the loop rather than across the output, which is the
//! difference between an echo that recedes and one that simply repeats until it
//! runs out. Each pass through is filtered again, so the tenth repeat has been
//! damped ten times over and has already sunk into the background by the time it
//! is quiet enough not to matter.
//!
//! Delay memory is provisioned once, when the plugin is instantiated, for
//! [`param::MAX_TIME_MS`] at the highest rate the graph might run at.
//! [`Plugin::reconfigure`] runs on the audio thread and may only ever compute an
//! index into it.

use std::collections::BTreeMap;

use api::{Global, MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::delay as param;

use crate::audio_math as math;

use super::delay_line::{Delay, delay_samples, memory_for, pole};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, setting,
};

/// Everything the per-sample loop needs, derived once per parameter change.
///
/// Every field is continuous. The time is not here: it is a read offset, which
/// no interpolation can express, and the line it belongs to crossfades it.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    feedback: f32,
    damping: f32,
    low_cut: f32,
    mix: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        // Exhaustive, with no `..`: a parameter added here has to be given a way
        // to move, or be an offset the line crossfades, before this compiles.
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
    /// The damping filter's memory, one per channel, living in the loop.
    damped: [f32; MAX_CHANNELS],
    /// The low-cut filter's memory, one per channel, likewise.
    cut: [f32; MAX_CHANNELS],
    /// The signal as it arrived. The main output is a mix *of* it and processing
    /// is in place, so by the time the mix happens the block no longer holds
    /// what went into it.
    dry: [Vec<f32>; MAX_CHANNELS],
    /// The repeats alone, with none of the signal that caused them.
    wet: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Echo {
    fn default() -> Self {
        Self {
            config: Smoothed::default(),
            lines: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_TIME_MS))),
            damped: [0.0; MAX_CHANNELS],
            cut: [0.0; MAX_CHANNELS],
            // A graph quantum cannot exceed this size. Reserving here keeps a
            // first block, and every later block-size change within the graph's
            // contract, from asking the allocator for memory on the audio
            // thread.
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Echo {
    /// One sample through one channel's loop, returning the repeat.
    ///
    /// `config` is handed in rather than read off `self` because it is one
    /// block's worth of glided parameters, held still for the whole of it.
    #[inline]
    fn step(&mut self, config: &Config, channel: usize, input: f32) -> f32 {
        let delayed = self.lines[channel].peek();

        // Damping is a one-pole low pass and the low cut is the same filter
        // subtracted from what it was given, so both are one multiply-add and
        // one memory each.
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
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value<Global>>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Delay, settings, index);

        let rate = ctx.rate;

        // A time of nothing would put the write and the read on the same sample,
        // which is a loop with no delay in it at all. One sample is the shortest
        // an echo can be.
        for line in &mut self.lines {
            let samples = delay_samples(get(param::TIME), rate, line.longest()).max(1);

            line.retarget(samples, rate);
        }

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
            // Every element below the block length is overwritten. In
            // particular, do not clear first: only a change in block size ever
            // touches the allocation.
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

        // One block's worth of movement toward wherever the controls have been
        // put, taken once and then held still: the loop is recursive, so a
        // coefficient that moved under it part way through a block would be a
        // different loop either side of the move.
        let was = self.config.advance(ctx);
        let config = self.config.applied();

        for channel in 0..channels {
            for frame in 0..frames {
                let input = self.dry[channel][frame];
                let repeat = self.step(&config, channel, input);

                self.wet[channel][frame] = repeat;
            }
        }

        // Both halves ramp to where the control now is, so moving it during a
        // block is a crossfade rather than a step at the block's edge.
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
        for line in &mut self.lines {
            line.clear();
        }

        self.damped = [0.0; MAX_CHANNELS];
        self.cut = [0.0; MAX_CHANNELS];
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

    use api::{Global, PluginKind, Value};
    use dsp::descriptor::delay as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Echo, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> Echo {
        let descriptor = dsp::descriptor(PluginKind::Delay);
        let mut settings: BTreeMap<ConfigKey, Value<Global>> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default);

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

        // Settle the block-to-block mix ramp before asserting on it.
        run(&mut delay, &input);

        assert_eq!(run(&mut delay, &input), input);
    }

    #[test]
    fn the_first_repeat_lands_where_the_time_says() {
        // 10 ms at 48 kHz is 480 samples, and no feedback means exactly one
        // repeat, so there is nothing to confuse it with.
        let mut delay = configured(&[
            (param::TIME, 10.0),
            (param::FEEDBACK, 0.0),
            (param::MIX, 100.0),
            // Filters in the loop would colour the repeat; the point here is
            // where it lands, not what it sounds like.
            (param::DAMPING, 20_000.0),
            (param::LOW_CUT, 20.0),
        ]);

        // Settle the block-to-block mix ramp first. Without this the repeat is
        // scaled by however far up the ramp it happens to land, which says
        // nothing about where the repeat is.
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
        // The parameter is bounded below unity, so however hard it is driven the
        // repeats must get smaller. This is the assertion that a runaway loop
        // would break.
        let descriptor = dsp::descriptor(PluginKind::Delay);
        let most = descriptor.params[param::FEEDBACK].max;

        let mut delay = configured(&[
            (param::TIME, 1.0),
            (param::FEEDBACK, most),
            (param::MIX, 100.0),
        ]);

        let mut input = vec![0.0f32; 512];
        input[0] = 1.0;

        let first = run(&mut delay, &input);
        let early = first.iter().fold(0.0f32, |a, b| a.max(b.abs()));

        // Run a long way past the impulse and confirm what is left is smaller.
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
        // Whatever the descriptor allows has to produce a loop that runs: a
        // stored extreme reaches the audio thread as-is.
        let descriptor = dsp::descriptor(PluginKind::Delay);

        let input = vec![0.5f32; 128];

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min, p.default, p.max] {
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
