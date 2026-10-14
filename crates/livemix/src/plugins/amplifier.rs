//! An amplifier: the signal turned up or down by a set number of decibels,
//! and nothing else.

use std::collections::BTreeMap;

use api::{PluginKind, Value};
use dsp::descriptor::amplifier as param;

use crate::audio_math as math;

use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, lerp, setting,
};

/// What every sample is multiplied by, glided rather than stepped so moving
/// the control never clicks.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    gain: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.gain, target.gain, alpha);
    }
}

#[derive(Default)]
pub(super) struct Amplifier {
    config: Smoothed<Config>,
}

impl Plugin for Amplifier {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, _: &Ctx) {
        let gain = setting(PluginKind::Amplifier, settings, param::GAIN);

        self.config.set(Config {
            gain: dsp::from_db(gain),
        });
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let was = self.config.advance(ctx).gain;
        let now = self.config.applied().gain;

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        for channel in 0..audio.channels() {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            let frames = ctx.frames.min(block.len());
            let block = &mut block[..frames];

            input_peak = input_peak.max(math::peak_abs(block));

            if was == now {
                for sample in block.iter_mut() {
                    *sample *= now;
                }
            } else {
                for (frame, sample) in block.iter_mut().enumerate() {
                    let t = (frame + 1) as f32 / frames as f32;
                    *sample *= lerp(was, now, t);
                }
            }

            output_peak = output_peak.max(math::peak_abs(block));
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {}
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::amplifier as param;

    use super::{Amplifier, Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;

    fn settings(gain: f32) -> BTreeMap<ConfigKey, Value> {
        let desc = dsp::descriptor(PluginKind::Amplifier).params[param::GAIN];
        let mut settings = BTreeMap::new();
        settings.insert(desc.key.parse().unwrap(), desc.encode(gain));
        settings
    }

    fn configured(gain: f32) -> Amplifier {
        let mut amplifier = Amplifier::default();
        amplifier.reconfigure(
            &settings(gain),
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        amplifier
    }

    fn run(amplifier: &mut Amplifier, channels: &mut [Vec<f32>]) {
        let frames = channels[0].len();
        let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.as_mut_slice()));

        amplifier.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx { rate: RATE, frames },
            &mut Levels::default(),
        );
    }

    fn ramp(len: usize, scale: f32) -> Vec<f32> {
        (0..len)
            .map(|i| ((i as f32 * 0.37).sin() * scale).clamp(-1.0, 1.0))
            .collect()
    }

    #[test]
    fn unity_hands_every_sample_back_unchanged() {
        let mut amplifier = configured(0.0);
        let input = vec![ramp(256, 0.9), ramp(256, -0.4)];
        let mut output = input.clone();

        run(&mut amplifier, &mut output);

        assert_eq!(output, input);
    }

    /// **+6 dB and -12 dB scale by the factor they name**, on one channel and
    /// on two alike.
    #[test]
    fn a_setting_scales_by_its_factor_mono_and_stereo() {
        for (db, factor) in [(6.0f32, 1.995_262_3f32), (-12.0, 0.251_188_64)] {
            for width in [1, 2] {
                let mut amplifier = configured(db);
                let input: Vec<Vec<f32>> = (0..width)
                    .map(|c| ramp(128, 0.3 + 0.2 * c as f32))
                    .collect();
                let mut output = input.clone();

                run(&mut amplifier, &mut output);

                for (out, inp) in output.iter().zip(&input) {
                    for (o, i) in out.iter().zip(inp) {
                        assert!((o - i * factor).abs() < 1e-5, "{db} dB x{width}: {o} {i}");
                    }
                }
            }
        }
    }

    /// **A jump in the setting ramps rather than steps.** The first block after
    /// the change moves only part of the way, sample by sample, and the gain
    /// settles at the new factor once the glide has run.
    #[test]
    fn a_jump_in_the_setting_ramps() {
        let mut amplifier = configured(0.0);
        let mut ones = vec![vec![1.0f32; 64]];
        run(&mut amplifier, &mut ones);
        assert!(ones[0].iter().all(|s| *s == 1.0));

        amplifier.reconfigure(
            &settings(-12.0),
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );

        let mut ones = vec![vec![1.0f32; 64]];
        run(&mut amplifier, &mut ones);
        let block = &ones[0];

        for pair in block.windows(2) {
            assert!(pair[1] < pair[0], "{} then {}", pair[0], pair[1]);
            assert!(
                pair[0] - pair[1] < 0.01,
                "stepped {} to {}",
                pair[0],
                pair[1]
            );
        }

        assert!(
            block[63] > 0.5,
            "went most of the way at once: {}",
            block[63]
        );

        for _ in 0..400 {
            ones = vec![vec![1.0f32; 64]];
            run(&mut amplifier, &mut ones);
        }

        assert!((ones[0][63] - 0.251_188_64).abs() < 1e-4, "{}", ones[0][63]);
    }

    /// A stored gain beyond either end is played at that end.
    #[test]
    fn a_stored_gain_clamps_to_the_range() {
        for (stored, db) in [(-200.0, param::MIN_GAIN_DB), (90.0, param::MAX_GAIN_DB)] {
            let mut amplifier = Amplifier::default();
            amplifier.reconfigure(
                &BTreeMap::from([("gain".parse::<ConfigKey>().unwrap(), Value::f64(stored))]),
                &Ctx {
                    rate: RATE,
                    frames: 0,
                },
            );

            let mut ones = vec![vec![0.01f32; 16]];
            run(&mut amplifier, &mut ones);

            let expected = 0.01 * dsp::from_db(db);
            assert!(
                (ones[0][0] - expected).abs() < 1e-6,
                "{stored}: {}",
                ones[0][0]
            );
        }
    }
}
