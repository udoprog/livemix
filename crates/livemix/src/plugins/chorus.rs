//! A chorus and a flanger: copies of the signal read off a delay line whose
//! length a slow oscillator sweeps, the flanger feeding its copy back.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::chorus as param;
use dsp::lfo::Lfo;

use crate::audio_math as math;

use super::delay_line::{Delay, MAX_RATE, memory_for};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, SILENT, Smoothed, approach, fresh_as,
    lerp, setting, setting_i64, tail_frames,
};

/// The strongest feedback the tail may be worked out from, which keeps a
/// logarithm off a gain of one.
const MAX_FEEDBACK: f32 = 0.999;

/// Everything the per-sample loop glides between, derived once per parameter
/// change.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    /// The centre delay, in samples.
    delay: f32,
    /// The depth, as a share.
    depth: f32,
    feedback: f32,
    /// How far apart the voices' sweeps are, as a share.
    spread: f32,
    /// How far the second side's sweep runs ahead of the first, in cycles.
    phase: f32,
    /// What each voice contributes: an even share for the voices playing and
    /// nothing for the rest, so a voice fades in or out rather than switching.
    gains: [f32; param::MAX_VOICES],
    mix: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.delay, target.delay, alpha);
        approach(&mut self.depth, target.depth, alpha);
        approach(&mut self.feedback, target.feedback, alpha);
        approach(&mut self.spread, target.spread, alpha);
        approach(&mut self.phase, target.phase, alpha);

        for (gain, to) in self.gains.iter_mut().zip(&target.gains) {
            approach(gain, *to, alpha);
        }

        approach(&mut self.mix, target.mix, alpha);
    }
}

pub(super) struct Chorus {
    config: Smoothed<Config>,
    lfo: Lfo,
    lines: [Delay; MAX_CHANNELS],
    dry: [Vec<f32>; MAX_CHANNELS],
    wet: [Vec<f32>; MAX_CHANNELS],
    tail: usize,
}

impl Default for Chorus {
    fn default() -> Self {
        let memory = memory_for(param::longest(param::MAX_DELAY_MS, 1.0)) + 4;

        Self {
            config: Smoothed::default(),
            lfo: Lfo::default(),
            lines: std::array::from_fn(|_| Delay::new(memory)),
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            tail: 0,
        }
    }
}

impl Plugin for Chorus {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Chorus, settings, index);

        let rate = ctx.rate.clamp(1.0, MAX_RATE);
        let effect = setting_i64(PluginKind::Chorus, settings, param::EFFECT).max(0) as usize;
        let voices = setting_i64(PluginKind::Chorus, settings, param::VOICES)
            .clamp(1, param::MAX_VOICES as i64) as usize;

        let feedback = if param::feeds_back(effect) {
            get(param::FEEDBACK) * 0.01
        } else {
            0.0
        };

        let delay_ms = get(param::DELAY);
        let depth = get(param::DEPTH) * 0.01;

        self.lfo.set_rate(get(param::RATE), rate);

        // A copy is heard once after its longest read, and the flanger's loop
        // repeats it until the repeats fall below hearing.
        let held = feedback.abs().clamp(0.0, MAX_FEEDBACK);

        let repeats = if held <= 0.0 {
            1.0
        } else {
            1.0 + SILENT.ln() / held.ln()
        };

        self.tail = tail_frames(param::longest(delay_ms, depth) * 0.001 * repeats, rate).max(1);

        let mut gains = [0.0; param::MAX_VOICES];

        for gain in gains.iter_mut().take(voices) {
            *gain = 1.0 / voices as f32;
        }

        self.config.set(Config {
            delay: delay_ms * rate / 1000.0,
            depth,
            feedback,
            spread: get(param::SPREAD) * 0.01,
            phase: get(param::PHASE) / 360.0,
            gains,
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

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let delay = lerp(was.delay, now.delay, t);
            let depth = lerp(was.depth, now.depth, t);
            let feedback = lerp(was.feedback, now.feedback, t);
            let spread = lerp(was.spread, now.spread, t);
            let phase = lerp(was.phase, now.phase, t);

            for channel in 0..channels {
                let side = phase * channel as f32;
                let line = &mut self.lines[channel];
                let mut copy = 0.0;

                for voice in 0..param::MAX_VOICES {
                    let gain = lerp(was.gains[voice], now.gains[voice], t);

                    if gain <= 0.0 {
                        continue;
                    }

                    let offset = side + param::voice_offset(voice, spread);
                    let at = param::swept(delay, depth, self.lfo.sine(offset));
                    copy += gain * line.tap(at);
                }

                let input = self.dry[channel][frame];
                line.push(input + feedback * copy);

                self.wet[channel][frame] = copy;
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
        for line in &mut self.lines {
            line.clear();
        }

        self.lfo.reset();
    }

    fn reset_from(&mut self, fresh: &mut dyn Plugin) {
        let mut spares = fresh_as::<Self>(fresh).map(|fresh| fresh.lines.iter_mut());

        for line in &mut self.lines {
            line.clear_from(spares.as_mut().and_then(Iterator::next));
        }

        self.lfo.reset();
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
    use dsp::descriptor::chorus as param;

    use super::{Aux, Blocks, Chorus, ConfigKey, Ctx, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> Chorus {
        let descriptor = dsp::descriptor(PluginKind::Chorus);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut chorus = Chorus::default();
        chorus.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        chorus
    }

    fn run_wide(chorus: &mut Chorus, input: &[&[f32]]) -> Vec<Vec<f32>> {
        let mut buffers: Vec<Vec<f32>> = input.iter().map(|side| side.to_vec()).collect();
        let frames = input[0].len();
        let mut blocks = Blocks::new(buffers.iter_mut().map(|b| b.as_mut_slice()));

        chorus.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx { rate: RATE, frames },
            &mut Levels::default(),
        );

        buffers
    }

    fn run(chorus: &mut Chorus, input: &[f32]) -> Vec<f32> {
        run_wide(chorus, &[input]).remove(0)
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }

    #[test]
    fn silence_in_is_silence_out() {
        for effect in [param::CHORUS, param::FLANGER] {
            let mut chorus = configured(&[(param::EFFECT, effect as f32), (param::MIX, 100.0)]);
            let silence = vec![0.0f32; 512];

            for _ in 0..8 {
                assert_eq!(peak(&run(&mut chorus, &silence)), 0.0);
            }
        }
    }

    #[test]
    fn a_dry_chorus_hands_the_block_straight_back() {
        let mut chorus = configured(&[(param::MIX, 0.0)]);
        let input: Vec<f32> = (0..64).map(|i| i as f32 * 0.01).collect();

        run(&mut chorus, &input);

        assert_eq!(run(&mut chorus, &input), input);
    }

    /// With the sweep held still, one copy is the input moved by the centre
    /// delay and nothing else.
    #[test]
    fn a_still_copy_lands_where_the_delay_says() {
        let mut chorus = configured(&[
            (param::DEPTH, 0.0),
            (param::DELAY, 10.0),
            (param::VOICES, 1.0),
            (param::MIX, 100.0),
        ]);

        let silence = vec![0.0f32; 1024];
        run(&mut chorus, &silence);

        let mut input = vec![0.0f32; 1024];
        input[0] = 1.0;

        let out = run(&mut chorus, &input);

        assert!(
            (out[480] - 1.0).abs() < 1e-5,
            "copy at 480 was {}",
            out[480]
        );
        assert!(peak(&out[..480]) < 1e-6, "something arrived early");
        assert!(peak(&out[481..]) < 1e-6, "the chorus repeated itself");
    }

    /// A flanger's copy comes back round its loop, a delay later and
    /// quieter each time, and goes on falling.
    #[test]
    fn a_flanger_repeats_and_decays() {
        let mut chorus = configured(&[
            (param::EFFECT, param::FLANGER as f32),
            (param::DEPTH, 0.0),
            (param::DELAY, 2.0),
            (param::FEEDBACK, 50.0),
            (param::VOICES, 1.0),
            (param::MIX, 100.0),
        ]);

        let silence = vec![0.0f32; 1024];
        run(&mut chorus, &silence);

        let mut input = vec![0.0f32; 1024];
        input[0] = 1.0;

        let out = run(&mut chorus, &input);

        assert!((out[96] - 1.0).abs() < 1e-5, "first copy {}", out[96]);
        assert!((out[192] - 0.5).abs() < 1e-5, "second copy {}", out[192]);
        assert!((out[288] - 0.25).abs() < 1e-5, "third copy {}", out[288]);
    }

    /// The same settings as a chorus read no feedback at all.
    #[test]
    fn a_chorus_does_not_feed_back() {
        let mut chorus = configured(&[
            (param::EFFECT, param::CHORUS as f32),
            (param::DEPTH, 0.0),
            (param::DELAY, 2.0),
            (param::FEEDBACK, 90.0),
            (param::VOICES, 1.0),
            (param::MIX, 100.0),
        ]);

        let silence = vec![0.0f32; 1024];
        run(&mut chorus, &silence);

        let mut input = vec![0.0f32; 1024];
        input[0] = 1.0;

        let out = run(&mut chorus, &input);

        assert!(peak(&out[97..]) < 1e-6, "a chorus repeated its copy");
    }

    /// The sweep moves the copy, so a steady tone through it does not come out
    /// as the same tone delayed: its level wobbles where copies meet.
    #[test]
    fn the_sweep_moves_the_copy() {
        let tone: Vec<f32> = (0..48_000)
            .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / RATE).sin() * 0.5)
            .collect();

        let mut still = configured(&[(param::DEPTH, 0.0), (param::MIX, 50.0)]);
        let mut swept = configured(&[(param::DEPTH, 100.0), (param::MIX, 50.0)]);

        let a = run(&mut still, &tone);
        let b = run(&mut swept, &tone);

        let difference = a
            .iter()
            .zip(&b)
            .skip(4800)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));

        assert!(difference > 0.05, "the sweep changed nothing: {difference}");
    }

    /// The two sides sweep apart by the stereo phase, and together at none.
    #[test]
    fn the_stereo_phase_sets_the_sides_apart() {
        let tone: Vec<f32> = (0..24_000)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / RATE).sin() * 0.5)
            .collect();

        let side_gap = |phase: f32| {
            let mut chorus = configured(&[
                (param::PHASE, phase),
                (param::DEPTH, 100.0),
                (param::MIX, 100.0),
            ]);

            let out = run_wide(&mut chorus, &[&tone, &tone]);

            out[0]
                .iter()
                .zip(&out[1])
                .fold(0.0f32, |m, (l, r)| m.max((l - r).abs()))
        };

        assert!(side_gap(0.0) < 1e-6, "the sides differ with no phase");
        assert!(side_gap(180.0) > 0.05, "the sides agree half a cycle apart");
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Chorus);
        let loud = vec![0.9f32; 256];

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                for effect in [param::CHORUS, param::FLANGER] {
                    let mut chorus = configured(&[
                        (param::EFFECT, effect as f32),
                        (
                            param::FEEDBACK,
                            descriptor.params[param::FEEDBACK].max_f32(),
                        ),
                        (index, value),
                    ]);

                    for _ in 0..200 {
                        let out = run(&mut chorus, &loud);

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

    #[test]
    fn its_tail_covers_the_longest_copy_and_the_flangers_repeats() {
        let chorus = configured(&[(param::DELAY, 20.0), (param::DEPTH, 100.0)]);
        assert!(chorus.tail >= (0.020 * 1.9 * RATE) as usize);

        let flanger = configured(&[
            (param::EFFECT, param::FLANGER as f32),
            (param::DELAY, 20.0),
            (param::FEEDBACK, 90.0),
        ]);

        assert!(flanger.tail > chorus.tail * 10);
    }
}
