//! A stereo imager: the signal split into what the two sides share and what
//! sets them apart, each set on its own level and put back together.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::stereo_width as param;
use dsp::{Biquad, Coeffs};

use crate::audio_math as math;

use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, lerp, setting,
};

/// How sharply the side low cut turns over: Butterworth.
const LOW_CUT_Q: f32 = core::f32::consts::FRAC_1_SQRT_2;

/// Everything the per-sample loop glides between.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    /// What the shared half is multiplied by.
    mid: f32,
    /// What the difference is multiplied by, width and side gain together.
    side: f32,
    /// What each side is multiplied by for balance.
    left: f32,
    right: f32,
    /// Where the difference is cut below, in hertz.
    low_cut: f32,
    /// How much of the difference is heard through the cut rather than around
    /// it: none with the cut at the bottom of its travel, where it is off.
    cut: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.mid, target.mid, alpha);
        approach(&mut self.side, target.side, alpha);
        approach(&mut self.left, target.left, alpha);
        approach(&mut self.right, target.right, alpha);
        approach(&mut self.low_cut, target.low_cut, alpha);
        approach(&mut self.cut, target.cut, alpha);
    }
}

pub(super) struct StereoWidth {
    config: Smoothed<Config>,
    low_cut: Biquad,
    rate: f32,
    mid: Vec<f32>,
    side: Vec<f32>,
}

impl Default for StereoWidth {
    fn default() -> Self {
        Self {
            config: Smoothed::default(),
            low_cut: Biquad::default(),
            rate: 48_000.0,
            mid: Vec::with_capacity(crate::MAX_BLOCK_FRAMES),
            side: Vec::with_capacity(crate::MAX_BLOCK_FRAMES),
        }
    }
}

impl Plugin for StereoWidth {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::StereoWidth, settings, index);

        self.rate = ctx.rate.max(1.0);

        let (left, right) = param::balance(get(param::BALANCE) * 0.01);

        self.config.set(Config {
            mid: dsp::from_db(get(param::MID_GAIN)),
            side: get(param::WIDTH) * 0.01 * dsp::from_db(get(param::SIDE_GAIN)),
            left,
            right,
            low_cut: get(param::SIDE_LOW_CUT),
            cut: if param::cuts(get(param::SIDE_LOW_CUT)) {
                1.0
            } else {
                0.0
            },
        });
    }

    /// **A signal of one channel is handed straight back.** It has no sides to
    /// set apart, and a picker that offers this only to stereo strips can
    /// still be overruled by an effect width set to mono.
    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let frames = ctx.frames;

        let Some((left, right)) = audio.pair_mut() else {
            if let Some(block) = audio.get(0) {
                let peak = dsp::to_db(math::peak_abs(block));
                levels.set(peak, peak);
            }

            return;
        };

        if frames == 0 {
            return;
        }

        let frames = frames.min(left.len()).min(right.len());

        self.mid.resize(frames, 0.0);
        self.side.resize(frames, 0.0);

        let input_peak = math::peak_abs(&left[..frames]).max(math::peak_abs(&right[..frames]));

        let was = self.config.advance(ctx);
        let now = self.config.applied();

        let coeffs = Coeffs::high_pass(self.rate, now.low_cut, LOW_CUT_Q);

        for frame in 0..frames {
            let (l, r) = (left[frame], right[frame]);
            self.mid[frame] = (l + r) * 0.5;
            let side = (l - r) * 0.5;
            let cut = self.low_cut.process(&coeffs, side);
            let t = (frame + 1) as f32 / frames as f32;
            self.side[frame] = lerp(side, cut, lerp(was.cut, now.cut, t));
        }

        let mut output_peak = 0.0f32;

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let mid = self.mid[frame] * lerp(was.mid, now.mid, t);
            let side = self.side[frame] * lerp(was.side, now.side, t);

            left[frame] = (mid + side) * lerp(was.left, now.left, t);
            right[frame] = (mid - side) * lerp(was.right, now.right, t);

            output_peak = output_peak.max(left[frame].abs()).max(right[frame].abs());
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        self.low_cut.reset();
    }
}

const _: () = assert!(MAX_CHANNELS >= 2);

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::stereo_width as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, StereoWidth};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> StereoWidth {
        let descriptor = dsp::descriptor(PluginKind::StereoWidth);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut width = StereoWidth::default();
        width.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        width
    }

    fn run(width: &mut StereoWidth, left: &[f32], right: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = left.to_vec();
        let mut r = right.to_vec();
        let mut blocks = Blocks::new([l.as_mut_slice(), r.as_mut_slice()].into_iter());

        width.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx {
                rate: RATE,
                frames: left.len(),
            },
            &mut Levels::default(),
        );

        (l, r)
    }

    fn tone(hz: f32, level: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * level)
            .collect()
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }

    #[test]
    fn silence_in_is_silence_out() {
        let mut width = configured(&[(param::WIDTH, 200.0), (param::MID_GAIN, 12.0)]);
        let silence = vec![0.0f32; 256];

        for _ in 0..4 {
            let (l, r) = run(&mut width, &silence, &silence);
            assert_eq!(peak(&l).max(peak(&r)), 0.0);
        }
    }

    /// At its defaults the imager hands back what it was given, apart from what
    /// the side low cut takes from the very bottom.
    #[test]
    fn at_its_defaults_it_changes_nothing_audible() {
        let mut width = configured(&[]);
        let left = tone(1000.0, 0.5, 4800);
        let right = tone(1500.0, 0.3, 4800);

        let (l, r) = run(&mut width, &left, &right);

        for i in 2400..4800 {
            assert!(
                (l[i] - left[i]).abs() < 2e-3,
                "left {i}: {} {}",
                l[i],
                left[i]
            );
            assert!((r[i] - right[i]).abs() < 2e-3, "right {i}");
        }
    }

    /// **No width is mono**: both sides carry what they share and nothing
    /// that sets them apart.
    #[test]
    fn no_width_is_mono() {
        let mut width = configured(&[(param::WIDTH, 0.0)]);
        let left = tone(1000.0, 0.5, 4800);
        let right = tone(1500.0, 0.3, 4800);

        let (l, r) = run(&mut width, &left, &right);

        for i in 2400..4800 {
            assert!((l[i] - r[i]).abs() < 1e-5, "{i}");
            assert!((l[i] - (left[i] + right[i]) * 0.5).abs() < 1e-5, "{i}");
        }
    }

    /// Twice the width doubles what sets the sides apart and leaves what
    /// they share as it was.
    #[test]
    fn double_width_doubles_the_difference() {
        let mut width = configured(&[(param::WIDTH, 200.0)]);
        let left = tone(1000.0, 0.5, 4800);
        let right = vec![0.0f32; 4800];

        let (l, r) = run(&mut width, &left, &right);

        for i in 2400..4800 {
            let sum = l[i] + r[i];
            let difference = l[i] - r[i];
            assert!((sum - left[i]).abs() < 1e-3, "{i} sum");
            assert!((difference - 2.0 * left[i]).abs() < 2e-3, "{i} difference");
        }
    }

    /// **The side low cut keeps the lows in the middle.** A bass on one side
    /// comes out of both alike, and a tone well above the cut keeps its side.
    #[test]
    fn the_side_low_cut_keeps_the_lows_mono() {
        let mut width = configured(&[(param::SIDE_LOW_CUT, 300.0)]);
        let bass = tone(40.0, 0.5, 48_000);
        let silence = vec![0.0f32; 48_000];

        let (l, r) = run(&mut width, &bass, &silence);
        let apart = l
            .iter()
            .zip(&r)
            .skip(24_000)
            .fold(0.0f32, |m, (l, r)| m.max((l - r).abs()));

        assert!(apart < 0.03, "the bass stayed {apart} apart");

        let mut width = configured(&[(param::SIDE_LOW_CUT, 300.0)]);
        let treble = tone(10_000.0, 0.5, 48_000);
        let (l, r) = run(&mut width, &treble, &silence);
        assert!(peak(&r[24_000..]) < 0.02, "{}", peak(&r[24_000..]));
        assert!(peak(&l[24_000..]) > 0.49, "{}", peak(&l[24_000..]));
    }

    /// Balance turns one side down and leaves the other at full level.
    #[test]
    fn balance_turns_one_side_down() {
        let mut width = configured(&[(param::BALANCE, 50.0)]);
        let both = tone(1000.0, 0.5, 4800);

        let (l, r) = run(&mut width, &both, &both);

        assert!(
            (peak(&l[2400..]) - 0.25).abs() < 0.01,
            "{}",
            peak(&l[2400..])
        );
        assert!(
            (peak(&r[2400..]) - 0.5).abs() < 0.01,
            "{}",
            peak(&r[2400..])
        );
    }

    #[test]
    fn one_channel_is_handed_straight_back() {
        let mut width = configured(&[(param::WIDTH, 0.0), (param::MID_GAIN, 12.0)]);
        let mut block: Vec<f32> = (0..64).map(|i| i as f32 * 0.01).collect();
        let input = block.clone();
        let mut blocks = Blocks::new(std::iter::once(block.as_mut_slice()));

        width.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &Ctx {
                rate: RATE,
                frames: 64,
            },
            &mut Levels::default(),
        );

        assert_eq!(block, input);
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::StereoWidth);
        let left = tone(3000.0, 0.99, 256);
        let right = tone(200.0, 0.99, 256);

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                let mut width = configured(&[(index, value)]);

                for _ in 0..20 {
                    let (l, r) = run(&mut width, &left, &right);

                    assert!(
                        l.iter().chain(&r).all(|s| s.is_finite() && s.abs() < 40.0),
                        "{} at {value} ran away",
                        p.key
                    );
                }
            }
        }
    }
}
