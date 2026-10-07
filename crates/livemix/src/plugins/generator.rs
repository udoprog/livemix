//! A source of noise or a tone, mixed over whatever it was handed.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::generator as param;

use crate::audio_math as math;

use super::{
    Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting, setting_bool, setting_i64,
};

/// What the pink filter's output is multiplied by to sit at the same RMS as the
/// white noise driving it.
const PINK_SCALE: f32 = 0.328821;

/// The seed every noise stream starts from.
const SEEDS: [u32; MAX_CHANNELS] = [0x9e37_79b9, 0x85eb_ca6b];

/// Everything decoded from the generator's parameters.
#[derive(Debug, Clone, Copy)]
struct Config {
    waveform: usize,
    increment: f32,
    level: f32,
    stereo: bool,
    mix: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            waveform: param::SINE,
            increment: 0.0,
            level: 0.0,
            stereo: false,
            mix: 0.0,
        }
    }
}

/// A xorshift32, which is all a noise source needs.
#[derive(Debug, Clone, Copy)]
struct Noise {
    state: u32,
    pink: [f32; 7],
}

impl Noise {
    fn new(seed: u32) -> Self {
        Self {
            state: seed,
            pink: [0.0; 7],
        }
    }

    fn reset(&mut self, seed: u32) {
        self.state = seed;
        self.pink = [0.0; 7];
    }

    /// One white sample, uniform in `[-1, 1)`.
    #[inline]
    fn white(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;

        ((self.state >> 8) as f32) * (2.0 / 16_777_216.0) - 1.0
    }

    /// One pink sample, at roughly the same RMS as [`Self::white`].
    #[allow(clippy::excessive_precision)]
    #[inline]
    fn pink(&mut self) -> f32 {
        let white = self.white();
        let p = &mut self.pink;

        p[0] = 0.99886 * p[0] + white * 0.0555179;
        p[1] = 0.99332 * p[1] + white * 0.0750759;
        p[2] = 0.96900 * p[2] + white * 0.1538520;
        p[3] = 0.86650 * p[3] + white * 0.3104856;
        p[4] = 0.55000 * p[4] + white * 0.5329522;
        p[5] = -0.7616 * p[5] - white * 0.0168980;

        let out = p[0] + p[1] + p[2] + p[3] + p[4] + p[5] + p[6] + white * 0.5362;

        p[6] = white * 0.115926;

        out * PINK_SCALE
    }
}

/// `sin(phase * TAU)` for a phase in `[0, 1)`, within about -130 dB of exact.
///
/// The phase is folded onto a quarter turn and an odd minimax polynomial fitted
/// over it is evaluated there, which avoids a libm call per sample.
#[inline]
fn sine(phase: f32) -> f32 {
    const C: [f32; 5] = [
        1.5707963,
        -0.6459634,
        0.07968848,
        -0.004672229,
        0.00015082095,
    ];

    let half = 0.5 - phase;
    let quarter = 1.0 - (4.0 * half.abs() - 1.0).abs();
    let q2 = quarter * quarter;
    let poly = (((C[4] * q2 + C[3]) * q2 + C[2]) * q2 + C[1]) * q2 + C[0];
    (poly * quarter).copysign(half)
}

/// The polynomial correction that band-limits a discontinuity.
#[inline]
fn poly_blep(mut t: f32, increment: f32) -> f32 {
    if increment <= 0.0 {
        return 0.0;
    }

    if t < increment {
        t /= increment;
        t + t - t * t - 1.0
    } else if t > 1.0 - increment {
        t = (t - 1.0) / increment;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

pub(super) struct Generator {
    config: Config,
    phase: f32,
    noise: [Noise; MAX_CHANNELS],
    applied_wet: f32,
    applied_dry: f32,
    wet: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Generator {
    fn default() -> Self {
        Self {
            config: Config::default(),
            phase: 0.0,
            noise: std::array::from_fn(|channel| Noise::new(SEEDS[channel])),
            applied_wet: 0.0,
            applied_dry: 1.0,
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Generator {
    /// One sample of the selected tone, advancing the phase.
    #[inline]
    fn tone(&mut self) -> f32 {
        let increment = self.config.increment;
        let phase = self.phase;

        let out = match self.config.waveform {
            param::SINE => sine(phase),
            param::TRIANGLE => 4.0 * (phase - (phase + 0.5).floor()).abs() - 1.0,
            param::SAW => {
                let naive = 2.0 * phase - 1.0;
                naive - poly_blep(phase, increment)
            }
            param::SQUARE => {
                let naive = if phase < 0.5 { 1.0 } else { -1.0 };
                let half = if phase < 0.5 {
                    phase + 0.5
                } else {
                    phase - 0.5
                };
                naive + poly_blep(phase, increment) - poly_blep(half, increment)
            }
            _ => 0.0,
        };

        self.phase += increment;

        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }

        out
    }
}

impl Plugin for Generator {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Generator, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Generator, settings, index);
        let get_bool = |index| setting_bool(PluginKind::Generator, settings, index);

        let freq = get(param::FREQ);

        self.config = Config {
            waveform: get_i64(param::WAVEFORM).max(0) as usize,
            increment: if ctx.rate > 0.0 { freq / ctx.rate } else { 0.0 },
            level: dsp::from_db(get(param::LEVEL)),
            stereo: get_bool(param::STEREO_MODE),
            mix: get(param::MIX) * 0.01,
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

        for buffer in &mut self.wet {
            buffer.resize(frames, 0.0);
        }

        let tonal = param::is_tonal(self.config.waveform);

        let streams = if !tonal && self.config.stereo {
            channels
        } else {
            1
        };

        let pink = self.config.waveform == param::PINK;

        for frame in 0..frames {
            let sample = if tonal {
                self.tone()
            } else if pink {
                self.noise[0].pink()
            } else {
                self.noise[0].white()
            };

            self.wet[0][frame] = sample;
        }

        for stream in 1..streams {
            for frame in 0..frames {
                let sample = if pink {
                    self.noise[stream].pink()
                } else {
                    self.noise[stream].white()
                };

                self.wet[stream][frame] = sample;
            }
        }

        let dry_start = self.applied_dry;
        let dry_end = 1.0 - self.config.mix;
        let wet_start = self.applied_wet;
        let wet_end = self.config.mix * self.config.level;

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        for channel in 0..channels {
            let source = if channel < streams { channel } else { 0 };

            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for sample in block.iter() {
                input_peak = input_peak.max(sample.abs());
            }

            math::scale_ramp(block, dry_start, dry_end);
            math::add_ramp(block, &self.wet[source], wet_start, wet_end);

            for sample in block.iter() {
                output_peak = output_peak.max(sample.abs());
            }
        }

        self.applied_dry = dry_end;
        self.applied_wet = wet_end;

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        self.phase = 0.0;

        for (channel, noise) in self.noise.iter_mut().enumerate() {
            noise.reset(SEEDS[channel]);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::generator as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Generator, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;
    const FRAMES: usize = 512;

    /// Settings for the generator, starting from every descriptor default.
    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Generator);
        let mut settings = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse::<ConfigKey>().unwrap(), desc.encode(value));
        }

        settings
    }

    /// Run one block over `channels` copies of `input`, returning what came back.
    fn run(generator: &mut Generator, channels: usize, input: &[f32]) -> Vec<Vec<f32>> {
        let ctx = Ctx {
            rate: RATE,
            frames: input.len(),
        };

        let mut buffers: Vec<Vec<f32>> = (0..channels).map(|_| input.to_vec()).collect();

        let mut blocks = Blocks::new(buffers.iter_mut().map(|b| b.as_mut_slice()));
        let mut levels = Levels::default();

        generator.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx,
            &mut levels,
        );

        buffers
    }

    fn ramp() -> Vec<f32> {
        (0..FRAMES)
            .map(|i| i as f32 / FRAMES as f32 - 0.5)
            .collect()
    }

    /// Settle the block-to-block ramp, so what is asserted on is the steady
    /// state rather than the crossfade into it.
    fn settle(generator: &mut Generator, channels: usize, input: &[f32]) {
        run(generator, channels, input);
    }

    #[test]
    fn a_dry_generator_hands_the_block_straight_back() {
        let mut generator = Generator::default();
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };

        generator.reconfigure(&settings(&[(param::MIX, 0.0)]), &ctx);

        let input = ramp();
        settle(&mut generator, 2, &input);
        let out = run(&mut generator, 2, &input);

        assert_eq!(out[0], input);
        assert_eq!(out[1], input);
    }

    #[test]
    fn a_fully_wet_generator_keeps_nothing_of_the_input() {
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };
        let config = settings(&[(param::MIX, 100.0), (param::WAVEFORM, param::PINK as f32)]);

        let mut left = Generator::default();
        let mut right = Generator::default();

        left.reconfigure(&config, &ctx);
        right.reconfigure(&config, &ctx);

        let ramping = ramp();
        let silence = vec![0.0; FRAMES];

        settle(&mut left, 1, &ramping);
        settle(&mut right, 1, &silence);

        let from_ramp = run(&mut left, 1, &ramping);
        let from_silence = run(&mut right, 1, &silence);

        assert_eq!(
            from_ramp[0], from_silence[0],
            "a fully wet generator still let its input through"
        );
    }

    #[test]
    fn a_sine_comes_out_at_the_frequency_it_was_asked_for() {
        let mut generator = Generator::default();
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };

        generator.reconfigure(
            &settings(&[
                (param::WAVEFORM, param::SINE as f32),
                (param::FREQ, 1000.0),
                (param::LEVEL, 0.0),
                (param::MIX, 100.0),
            ]),
            &ctx,
        );

        let silence = vec![0.0; FRAMES];
        settle(&mut generator, 1, &silence);
        let out = run(&mut generator, 1, &silence);

        let crossings = out[0]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();

        assert!(
            (10..=11).contains(&crossings),
            "expected about 10 cycles of 1 kHz, saw {crossings}"
        );

        let peak = out[0].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((peak - 1.0).abs() < 0.01, "unity sine peaked at {peak}");
    }

    #[test]
    fn the_sine_stays_within_minus_120_db_of_exact_over_a_whole_turn() {
        const STEPS: u32 = 1 << 20;

        let mut worst = 0.0f64;

        for step in 0..STEPS {
            let phase = step as f32 / STEPS as f32;
            let exact = (phase as f64 * core::f64::consts::TAU).sin();
            worst = worst.max((super::sine(phase) as f64 - exact).abs());
        }

        assert!(
            worst < 1e-6,
            "the sine strayed {:.1} dB from exact",
            20.0 * worst.log10()
        );
    }

    #[test]
    fn mono_noise_is_the_same_on_both_channels_and_stereo_noise_is_not() {
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };
        let silence = vec![0.0; FRAMES];

        let mut mono = Generator::default();
        mono.reconfigure(
            &settings(&[
                (param::WAVEFORM, param::WHITE as f32),
                (param::STEREO_MODE, param::MONO as f32),
                (param::MIX, 100.0),
            ]),
            &ctx,
        );

        settle(&mut mono, 2, &silence);
        let out = run(&mut mono, 2, &silence);
        assert_eq!(out[0], out[1], "mono noise differed across the pair");

        let mut stereo = Generator::default();
        stereo.reconfigure(
            &settings(&[
                (param::WAVEFORM, param::WHITE as f32),
                (param::STEREO_MODE, 1.0),
                (param::MIX, 100.0),
            ]),
            &ctx,
        );

        settle(&mut stereo, 2, &silence);
        let out = run(&mut stereo, 2, &silence);
        assert_ne!(out[0], out[1], "stereo noise was the same on both channels");
    }

    #[test]
    fn a_tone_is_mono_whatever_the_stereo_control_says() {
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };
        let silence = vec![0.0; FRAMES];

        let mut generator = Generator::default();
        generator.reconfigure(
            &settings(&[
                (param::WAVEFORM, param::SAW as f32),
                (param::STEREO_MODE, 1.0),
                (param::MIX, 100.0),
            ]),
            &ctx,
        );

        settle(&mut generator, 2, &silence);
        let out = run(&mut generator, 2, &silence);

        assert_eq!(out[0], out[1]);
    }

    #[test]
    fn moving_the_frequency_does_not_step_the_waveform() {
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };
        let silence = vec![0.0; FRAMES];

        let mut generator = Generator::default();
        generator.reconfigure(
            &settings(&[
                (param::WAVEFORM, param::SINE as f32),
                (param::FREQ, 1000.0),
                (param::LEVEL, 0.0),
                (param::MIX, 100.0),
            ]),
            &ctx,
        );

        settle(&mut generator, 1, &silence);
        let before = run(&mut generator, 1, &silence);

        generator.reconfigure(
            &settings(&[
                (param::WAVEFORM, param::SINE as f32),
                (param::FREQ, 1500.0),
                (param::LEVEL, 0.0),
                (param::MIX, 100.0),
            ]),
            &ctx,
        );

        let after = run(&mut generator, 1, &silence);

        let last = before[0][FRAMES - 1];
        let first = after[0][0];

        assert!(
            (first - last).abs() < 0.25,
            "phase jumped across the block seam: {last} to {first}"
        );
    }

    #[test]
    fn white_and_pink_arrive_at_a_similar_level() {
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };
        let silence = vec![0.0; FRAMES];

        let rms = |waveform: usize| {
            let mut generator = Generator::default();
            generator.reconfigure(
                &settings(&[
                    (param::WAVEFORM, waveform as f32),
                    (param::LEVEL, 0.0),
                    (param::MIX, 100.0),
                ]),
                &ctx,
            );

            settle(&mut generator, 1, &silence);

            let mut sum = 0.0f32;
            let blocks = 64;

            for _ in 0..blocks {
                let out = run(&mut generator, 1, &silence);
                sum += out[0].iter().map(|s| s * s).sum::<f32>() / FRAMES as f32;
            }

            (sum / blocks as f32).sqrt()
        };

        let white = rms(param::WHITE);
        let pink = rms(param::PINK);
        let ratio = dsp::to_db(pink / white);

        assert!(
            ratio.abs() < 3.0,
            "pink sits {ratio} dB from white (white {white}, pink {pink})"
        );
    }
}
