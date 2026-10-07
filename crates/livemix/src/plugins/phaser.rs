//! A phaser: a chain of allpass stages whose turnover a slow oscillator
//! sweeps, mixed against the signal it came from so their disagreement carves
//! moving notches.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::allpass::{self, FirstOrder};
use dsp::descriptor::phaser as param;
use dsp::lfo::Lfo;

use crate::audio_math as math;

use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, lerp, setting,
    setting_i64, swap_step,
};

/// Everything the per-sample loop glides between.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    /// The centre of the sweep, in hertz.
    center: f32,
    /// The depth, as a share.
    depth: f32,
    feedback: f32,
    /// How far the second side's sweep runs ahead of the first, in cycles.
    phase: f32,
    mix: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.center, target.center, alpha);
        approach(&mut self.depth, target.depth, alpha);
        approach(&mut self.feedback, target.feedback, alpha);
        approach(&mut self.phase, target.phase, alpha);
        approach(&mut self.mix, target.mix, alpha);
    }
}

pub(super) struct Phaser {
    config: Smoothed<Config>,
    lfo: Lfo,
    stages: [[FirstOrder; param::MAX_STAGES]; MAX_CHANNELS],
    /// The last thing each side's chain put out, which the loop feeds back.
    last: [f32; MAX_CHANNELS],
    /// How many stages are being heard, and how many were asked for. A change
    /// dips the wet path to nothing and back rather than splicing in a chain
    /// of another length.
    playing: usize,
    wanted: usize,
    /// How much of the wet path is heard while a change of stages crosses.
    level: f32,
    rate: f32,
    dry: [Vec<f32>; MAX_CHANNELS],
    wet: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Phaser {
    fn default() -> Self {
        let stages = param::stages(param::DEFAULT_STAGES as i64);

        Self {
            config: Smoothed::default(),
            lfo: Lfo::default(),
            stages: [[FirstOrder::default(); param::MAX_STAGES]; MAX_CHANNELS],
            last: [0.0; MAX_CHANNELS],
            playing: stages,
            wanted: stages,
            level: 1.0,
            rate: 48_000.0,
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Phaser {
    /// Step the crossing of a change of stage count by one sample, answering
    /// how much of the wet path is heard.
    #[inline]
    fn cross(&mut self, step: f32) -> f32 {
        if self.wanted == self.playing {
            self.level = (self.level + step).min(1.0);
            return self.level;
        }

        self.level -= step;

        if self.level <= 0.0 {
            self.level = 0.0;
            self.playing = self.wanted;
            self.last = [0.0; MAX_CHANNELS];

            for side in &mut self.stages {
                for stage in side {
                    stage.reset();
                }
            }
        }

        self.level
    }
}

impl Plugin for Phaser {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Phaser, settings, index);

        self.rate = ctx.rate.max(1.0);
        self.wanted = param::stages(setting_i64(PluginKind::Phaser, settings, param::STAGES));
        self.lfo.set_rate(get(param::RATE), self.rate);

        self.config.set(Config {
            center: get(param::CENTER),
            depth: get(param::DEPTH) * 0.01,
            feedback: get(param::FEEDBACK) * 0.01,
            phase: get(param::PHASE) / 360.0,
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
        let now = self.config.applied();
        let step = swap_step(self.rate);

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let center = lerp(was.center, now.center, t);
            let depth = lerp(was.depth, now.depth, t);
            let feedback = lerp(was.feedback, now.feedback, t);
            let phase = lerp(was.phase, now.phase, t);
            let level = self.cross(step);
            let stages = self.playing;

            for channel in 0..channels {
                let swept = param::swept(center, depth, self.lfo.sine(phase * channel as f32));
                let a = allpass::coefficient(swept, self.rate);

                let mut signal = self.dry[channel][frame] + feedback * self.last[channel];

                for stage in &mut self.stages[channel][..stages] {
                    signal = stage.process(a, signal);
                }

                self.last[channel] = signal;
                self.wet[channel][frame] = signal * level;
            }

            self.lfo.advance();
        }

        let mut output_peak = 0.0f32;

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            math::copy_ramp(block, &self.dry[channel], 1.0 - was.mix, 1.0 - now.mix);
            math::add_ramp(block, &self.wet[channel], was.mix, now.mix);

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
        for side in &mut self.stages {
            for stage in side {
                stage.reset();
            }
        }

        self.last = [0.0; MAX_CHANNELS];
        self.playing = self.wanted;
        self.level = 1.0;
        self.lfo.reset();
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
    use dsp::descriptor::phaser as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Phaser, Plugin};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> Phaser {
        let descriptor = dsp::descriptor(PluginKind::Phaser);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut phaser = Phaser::default();
        phaser.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        phaser.reset();
        phaser
    }

    fn run_wide(phaser: &mut Phaser, input: &[&[f32]]) -> Vec<Vec<f32>> {
        let mut buffers: Vec<Vec<f32>> = input.iter().map(|side| side.to_vec()).collect();
        let frames = input[0].len();
        let mut blocks = Blocks::new(buffers.iter_mut().map(|b| b.as_mut_slice()));

        phaser.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx { rate: RATE, frames },
            &mut Levels::default(),
        );

        buffers
    }

    fn run(phaser: &mut Phaser, input: &[f32]) -> Vec<f32> {
        run_wide(phaser, &[input]).remove(0)
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }

    fn tone(hz: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * 0.5)
            .collect()
    }

    /// The level a steady tone settles to through `phaser`, after a second of
    /// it.
    fn settled(phaser: &mut Phaser, hz: f32) -> f32 {
        let tone = tone(hz, 48_000);
        let out = run(phaser, &tone);
        peak(&out[24_000..])
    }

    #[test]
    fn silence_in_is_silence_out() {
        let mut phaser = configured(&[(param::FEEDBACK, 90.0)]);
        let silence = vec![0.0f32; 512];

        for _ in 0..8 {
            assert_eq!(peak(&run(&mut phaser, &silence)), 0.0);
        }
    }

    #[test]
    fn a_dry_phaser_hands_the_block_straight_back() {
        let mut phaser = configured(&[(param::MIX, 0.0)]);
        let input: Vec<f32> = (0..64).map(|i| i as f32 * 0.01).collect();

        run(&mut phaser, &input);

        assert_eq!(run(&mut phaser, &input), input);
    }

    /// **Two stages turn a tone at their centre half a cycle round**, so an
    /// even mix of it and the original cancels there and leaves a tone far
    /// below the centre as it was.
    #[test]
    fn two_stages_notch_their_centre_and_pass_the_rest() {
        let still = [
            (param::STAGES, 0.0),
            (param::DEPTH, 0.0),
            (param::CENTER, 1000.0),
            (param::FEEDBACK, 0.0),
            (param::MIX, 50.0),
        ];

        let notch = settled(&mut configured(&still), 1000.0);
        let low = settled(&mut configured(&still), 30.0);

        assert!(notch < 0.01, "the centre came through at {notch}");
        assert!(low > 0.45, "a tone far below the centre fell to {low}");
    }

    /// Four stages turn the centre a whole cycle round, so it is in step with
    /// the original and passes, and the notches move either side of it.
    #[test]
    fn four_stages_pass_their_centre() {
        let mut phaser = configured(&[
            (param::STAGES, 1.0),
            (param::DEPTH, 0.0),
            (param::CENTER, 1000.0),
            (param::FEEDBACK, 0.0),
            (param::MIX, 50.0),
        ]);

        let centre = settled(&mut phaser, 1000.0);
        assert!(centre > 0.45, "the centre fell to {centre}");
    }

    /// The sweep moves the notches, so a steady tone comes out of a swept
    /// phaser differently from a still one.
    #[test]
    fn the_sweep_moves_the_notch() {
        let mut still = configured(&[(param::DEPTH, 0.0), (param::MIX, 50.0)]);
        let mut swept = configured(&[(param::DEPTH, 100.0), (param::MIX, 50.0)]);

        let tone = tone(700.0, 48_000);
        let a = run(&mut still, &tone);
        let b = run(&mut swept, &tone);

        let difference = a
            .iter()
            .zip(&b)
            .skip(4800)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));

        assert!(difference > 0.05, "the sweep changed nothing: {difference}");
    }

    #[test]
    fn the_stereo_phase_sets_the_sides_apart() {
        let tone = tone(700.0, 24_000);

        let side_gap = |phase: f32| {
            let mut phaser = configured(&[(param::PHASE, phase), (param::DEPTH, 100.0)]);
            let out = run_wide(&mut phaser, &[&tone, &tone]);

            out[0]
                .iter()
                .zip(&out[1])
                .fold(0.0f32, |m, (l, r)| m.max((l - r).abs()))
        };

        assert!(side_gap(0.0) < 1e-6, "the sides differ with no phase");
        assert!(side_gap(180.0) > 0.05, "the sides agree half a cycle apart");
    }

    /// A change of stage count dips the wet path rather than splicing a chain
    /// of another length in, so no sample jumps further than the tone itself
    /// moves.
    #[test]
    fn a_change_of_stages_crosses_without_a_jump() {
        let tone = tone(200.0, 4800);
        let most = tone
            .windows(2)
            .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));

        let mut phaser = configured(&[(param::STAGES, 0.0), (param::MIX, 100.0)]);
        let mut out = run(&mut phaser, &tone);

        let descriptor = dsp::descriptor(PluginKind::Phaser);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();
        let stages = &descriptor.params[param::STAGES];
        settings.insert(stages.key.parse().unwrap(), stages.encode(5.0));

        phaser.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );

        for chunk in tone.chunks(64) {
            out.extend(run(&mut phaser, chunk));
        }

        let jump = out
            .windows(2)
            .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(jump < most * 3.0, "a jump of {jump} against {most}");
        assert_eq!(phaser.playing, param::MAX_STAGES);
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Phaser);
        let loud = vec![0.9f32; 256];

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                for feedback in [
                    descriptor.params[param::FEEDBACK].min_f32(),
                    descriptor.params[param::FEEDBACK].max_f32(),
                ] {
                    let mut phaser = configured(&[(param::FEEDBACK, feedback), (index, value)]);

                    for _ in 0..200 {
                        let out = run(&mut phaser, &loud);

                        assert!(
                            out.iter().all(|s| s.is_finite() && s.abs() < 40.0),
                            "{} at {value} ran away",
                            p.key
                        );
                    }
                }
            }
        }
    }
}
