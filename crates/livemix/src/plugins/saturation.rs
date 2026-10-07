//! A saturator: the signal driven into a curve that bends its peaks, at twice
//! the sample rate so the harmonics it makes do not fold back down as tones.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::saturation as param;
use dsp::oversample::{Halfband, LATENCY};

use crate::audio_math as math;

use super::delay_line::{Delay, pole};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, lerp, setting,
    setting_i64, swap_step,
};

/// Where the offset an off-centre curve leaves behind is taken away, in hertz:
/// below anything a mix is listened for.
const DC_HZ: f32 = 5.0;

/// Everything the per-sample loop glides between.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    /// How hard the signal is driven, as a gain.
    drive: f32,
    /// What the tone does below and above where it tilts, as gains.
    low: f32,
    high: f32,
    /// The output trim, as a gain.
    trim: f32,
    mix: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.drive, target.drive, alpha);
        approach(&mut self.low, target.low, alpha);
        approach(&mut self.high, target.high, alpha);
        approach(&mut self.trim, target.trim, alpha);
        approach(&mut self.mix, target.mix, alpha);
    }
}

/// One side's memory.
struct Side {
    band: Halfband,
    /// The dry signal, held back by the oversampler's latency so the two halves
    /// of the mix line up.
    held: Delay,
    /// The offset blocker's last input and output.
    dc_in: f32,
    dc_out: f32,
    /// The tone's low half.
    low: f32,
}

impl Default for Side {
    fn default() -> Self {
        let mut held = Delay::new(LATENCY + 1);
        held.retarget(LATENCY, 48_000.0);

        Self {
            band: Halfband::default(),
            held,
            dc_in: 0.0,
            dc_out: 0.0,
            low: 0.0,
        }
    }
}

impl Side {
    fn reset(&mut self) {
        self.band.reset();
        self.held.clear();
        self.dc_in = 0.0;
        self.dc_out = 0.0;
        self.low = 0.0;
    }
}

pub(super) struct Saturation {
    config: Smoothed<Config>,
    sides: [Side; MAX_CHANNELS],
    /// The curve being heard, the one asked for, and how far a crossing from
    /// the first to the second has got.
    playing: usize,
    wanted: usize,
    crossing: f32,
    /// The coefficients of the offset blocker and of the tone's split.
    dc: f32,
    tilt: f32,
    rate: f32,
    dry: [Vec<f32>; MAX_CHANNELS],
    wet: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Saturation {
    fn default() -> Self {
        Self {
            config: Smoothed::default(),
            sides: std::array::from_fn(|_| Side::default()),
            playing: param::SOFT,
            wanted: param::SOFT,
            crossing: 1.0,
            dc: 1.0,
            tilt: 1.0,
            rate: 48_000.0,
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Saturation {
    /// Step a change of curve by one sample, answering the curve crossed from
    /// and how much of the one crossed to is heard.
    #[inline]
    fn cross(&mut self, step: f32) -> (usize, f32) {
        if self.crossing >= 1.0 && self.wanted != self.playing {
            self.crossing = 0.0;
        }

        let from = self.playing;

        if self.crossing < 1.0 {
            self.crossing = (self.crossing + step).min(1.0);

            if self.crossing >= 1.0 {
                self.playing = self.wanted;
            }

            return (from, self.crossing);
        }

        (from, 0.0)
    }
}

impl Plugin for Saturation {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Saturation, settings, index);

        self.rate = ctx.rate.max(1.0);
        self.wanted = (setting_i64(PluginKind::Saturation, settings, param::CURVE).max(0) as usize)
            .min(param::CURVES.len() - 1);
        self.dc = 1.0 - pole(DC_HZ, self.rate);
        self.tilt = pole(param::TILT_HZ, self.rate);

        let tone = get(param::TONE);

        self.config.set(Config {
            drive: dsp::from_db(get(param::DRIVE)),
            low: dsp::from_db(-tone * 0.5),
            high: dsp::from_db(tone * 0.5),
            trim: dsp::from_db(get(param::OUTPUT_GAIN)),
            mix: get(param::MIX) * 0.01,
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
        let (dc, tilt) = (self.dc, self.tilt);

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let drive = lerp(was.drive, now.drive, t);
            let low_gain = lerp(was.low, now.low, t);
            let high_gain = lerp(was.high, now.high, t);
            let trim = lerp(was.trim, now.trim, t);
            let (from, share) = self.cross(step);
            let to = self.wanted;

            for channel in 0..channels {
                let side = &mut self.sides[channel];
                let input = self.dry[channel][frame];

                let bent = side.band.up(input * drive).map(|x| {
                    let old = param::shape(from, x);

                    if share > 0.0 {
                        lerp(old, param::shape(to, x), share)
                    } else {
                        old
                    }
                });

                let y = side.band.down(bent);

                let blocked = y - side.dc_in + dc * side.dc_out;
                side.dc_in = y;
                side.dc_out = blocked;

                side.low += tilt * (blocked - side.low);
                let high = blocked - side.low;

                self.wet[channel][frame] = (side.low * low_gain + high * high_gain) * trim;
                self.dry[channel][frame] = side.held.step(input);
            }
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

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        for side in &mut self.sides {
            side.reset();
        }

        self.playing = self.wanted;
        self.crossing = 1.0;
    }

    /// What the oversampler and the dry line are still holding.
    fn tail(&self) -> usize {
        LATENCY
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::saturation as param;
    use dsp::oversample::LATENCY;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, Saturation};

    const RATE: f32 = 48_000.0;

    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Saturation);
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

    fn ctx(frames: usize) -> Ctx {
        Ctx { rate: RATE, frames }
    }

    fn configured(overrides: &[(usize, f32)]) -> Saturation {
        let mut saturation = Saturation::default();
        saturation.reconfigure(&settings(overrides), &ctx(0));
        saturation.reset();
        saturation
    }

    fn run(saturation: &mut Saturation, input: &[f32]) -> Vec<f32> {
        let mut buffer = input.to_vec();
        let mut blocks = Blocks::new(std::iter::once(buffer.as_mut_slice()));

        saturation.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx(input.len()),
            &mut Levels::default(),
        );

        buffer
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }

    fn tone(hz: f32, level: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * level)
            .collect()
    }

    #[test]
    fn silence_in_is_silence_out() {
        for curve in 0..param::CURVES.len() {
            let mut saturation = configured(&[
                (param::CURVE, curve as f32),
                (param::DRIVE, param::MAX_DRIVE_DB),
            ]);

            for _ in 0..8 {
                assert_eq!(peak(&run(&mut saturation, &[0.0; 256])), 0.0);
            }
        }
    }

    /// **A quiet signal undriven comes through as it went in**, the declared
    /// latency later, whichever curve it passes.
    #[test]
    fn a_quiet_signal_comes_through_a_latency_late() {
        let input = tone(1000.0, 0.01, 9600);

        for curve in 0..param::CURVES.len() {
            let mut saturation = configured(&[(param::CURVE, curve as f32), (param::DRIVE, 0.0)]);
            let out = run(&mut saturation, &input);

            for i in 4800..4900 {
                let expected = input[i - LATENCY];
                assert!(
                    (out[i] - expected).abs() < 2e-4,
                    "curve {curve} at {i}: {} against {expected}",
                    out[i]
                );
            }
        }
    }

    /// **The dry half of the mix is held back with the wet one**, so half of
    /// each of a quiet undriven signal is the signal and not a comb.
    #[test]
    fn the_dry_half_lines_up_with_the_wet_one() {
        let input = tone(5000.0, 0.01, 9600);
        let mut saturation = configured(&[(param::DRIVE, 0.0), (param::MIX, 50.0)]);
        let out = run(&mut saturation, &input);

        assert!(
            (peak(&out[4800..]) - 0.01).abs() < 5e-4,
            "{}",
            peak(&out[4800..])
        );
    }

    /// Driven hard, a hard clip stops at full scale and a soft one just short
    /// of it, and both come out louder than undriven.
    #[test]
    fn drive_pushes_a_signal_into_the_curve() {
        let input = tone(1000.0, 0.5, 9600);

        let mut hard = configured(&[(param::CURVE, param::HARD as f32), (param::DRIVE, 24.0)]);
        let hard = peak(&run(&mut hard, &input)[4800..]);
        assert!((hard - 1.0).abs() < 0.15, "a hard clip peaked at {hard}");

        let mut soft = configured(&[(param::CURVE, param::SOFT as f32), (param::DRIVE, 24.0)]);
        let soft = peak(&run(&mut soft, &input)[4800..]);
        assert!(soft > 0.9 && soft < 1.15, "a soft clip peaked at {soft}");
    }

    /// **A tone near the top of the band driven hard makes harmonics above
    /// half the sample rate**, and the oversampler keeps them from folding
    /// back down: a driven 7 kHz tone has next to nothing at 13 kHz, where its
    /// fifth harmonic, at 35 kHz, would land.
    #[test]
    fn harmonics_above_the_band_do_not_fold_back() {
        let input = tone(7000.0, 0.5, 48_000);
        let mut saturation =
            configured(&[(param::CURVE, param::SOFT as f32), (param::DRIVE, 12.0)]);
        let out = run(&mut saturation, &input);

        let level = |hz: f32| {
            let (mut re, mut im) = (0.0f32, 0.0f32);

            for (i, s) in out[24_000..].iter().enumerate() {
                let phase = std::f32::consts::TAU * hz * i as f32 / RATE;
                re += s * phase.cos();
                im += s * phase.sin();
            }

            2.0 * (re * re + im * im).sqrt() / 24_000.0
        };

        let fundamental = level(7000.0);
        let folded = level(13_000.0);

        assert!(fundamental > 0.5, "{fundamental}");
        assert!(
            folded < fundamental * 0.005,
            "the fifth harmonic folded back at {folded} against {fundamental}"
        );
    }

    /// A tilt up lifts the top and lowers the bottom by the same amount.
    #[test]
    fn the_tone_tilts_about_its_centre() {
        let level = |hz: f32, tilt: f32| {
            let mut saturation = configured(&[(param::DRIVE, 0.0), (param::TONE, tilt)]);
            peak(&run(&mut saturation, &tone(hz, 0.01, 19_200))[9600..])
        };

        let top = level(10_000.0, 12.0) / level(10_000.0, 0.0);
        let bottom = level(60.0, 12.0) / level(60.0, 0.0);

        assert!(top > 1.6, "a tilt up lifted the top by {top}");
        assert!(bottom < 0.62, "a tilt up lowered the bottom by {bottom}");
    }

    /// **A change of curve crosses rather than switching**, so a driven tone
    /// moves by no more in one sample across it than it already did.
    #[test]
    fn a_change_of_curve_crosses_without_a_jump() {
        let input = tone(100.0, 0.5, 4800);
        let steepest = |out: &[f32]| {
            out.windows(2)
                .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
        };

        let mut saturation =
            configured(&[(param::CURVE, param::SOFT as f32), (param::DRIVE, 24.0)]);
        let mut out = run(&mut saturation, &input);
        let most = steepest(&out[2400..]);

        saturation.reconfigure(
            &settings(&[(param::CURVE, param::HARD as f32), (param::DRIVE, 24.0)]),
            &ctx(0),
        );

        for chunk in input.chunks(64) {
            out.extend(run(&mut saturation, chunk));
        }

        let jump = steepest(&out[2400..]);
        assert!(jump < most * 1.5, "a jump of {jump} against {most}");
        assert_eq!(saturation.playing, param::HARD);
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Saturation);
        let loud = tone(3000.0, 0.99, 256);

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                for curve in 0..param::CURVES.len() {
                    let mut saturation = configured(&[
                        (param::CURVE, curve as f32),
                        (param::DRIVE, param::MAX_DRIVE_DB),
                        (index, value),
                    ]);

                    for _ in 0..50 {
                        let out = run(&mut saturation, &loud);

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
