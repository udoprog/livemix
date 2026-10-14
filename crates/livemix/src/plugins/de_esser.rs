//! A de-esser: a compressor whose detector listens to the band sibilance sits
//! in, pulling either that band or the whole signal down while it is loud.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::de_esser as param;
use dsp::{Biquad, Coeffs, Detector, EnvelopeFollower};

use crate::audio_math as math;

use super::dynamics::time_coeff;
use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, lerp, setting,
    setting_bool, setting_i64,
};

/// Everything the per-sample loop glides between.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    freq: f32,
    q: f32,
    threshold: f32,
    range: f32,
    /// How much of the reduction is applied to the whole signal rather than
    /// to the band alone.
    wide: f32,
    /// How much of what is heard is the detector's band rather than the
    /// processed signal.
    listen: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.freq, target.freq, alpha);
        approach(&mut self.q, target.q, alpha);
        approach(&mut self.threshold, target.threshold, alpha);
        approach(&mut self.range, target.range, alpha);
        approach(&mut self.wide, target.wide, alpha);
        approach(&mut self.listen, target.listen, alpha);
    }
}

#[derive(Default)]
pub(super) struct DeEsser {
    config: Smoothed<Config>,
    rate: f32,
    attack: f32,
    release: f32,
    follower: EnvelopeFollower,
    /// The band the detector hears, per channel of whatever it listens to.
    detector: [Biquad; MAX_CHANNELS],
    /// The same band of the strip's own signal, which split-band reduction
    /// turns down.
    band: [Biquad; MAX_CHANNELS],
}

impl Plugin for DeEsser {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::DeEsser, settings, index);

        self.rate = ctx.rate.max(1.0);
        self.attack = time_coeff(param::ATTACK_MS, ctx);
        self.release = time_coeff(param::RELEASE_MS, ctx);

        let wide = setting_i64(PluginKind::DeEsser, settings, param::BAND) as usize == param::WIDE;
        let listen = setting_bool(PluginKind::DeEsser, settings, param::LISTEN);

        self.config.set(Config {
            freq: get(param::FREQ),
            q: get(param::Q),
            threshold: get(param::THRESHOLD),
            range: get(param::RANGE),
            wide: if wide { 1.0 } else { 0.0 },
            listen: if listen { 1.0 } else { 0.0 },
        });
    }

    /// One reduction for every channel, so a stereo image keeps its shape.
    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        aux: &Aux<'_>,
        _: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let frames = ctx.frames;

        if channels == 0 || frames == 0 {
            return;
        }

        let was = self.config.advance(ctx);
        let now = self.config.applied();
        let coeffs = Coeffs::band_pass(self.rate, now.freq, now.q);
        let key = aux.signal(dsp::INPUT_KEY);

        let wanted = levels.is_wanted();
        let peak = |audio: &Blocks<'_>| {
            (0..channels)
                .filter_map(|channel| audio.get(channel))
                .fold(0.0f32, |peak, block| peak.max(math::peak_abs(block)))
        };

        let input_peak = if wanted { peak(audio) } else { 0.0 };
        let mut loudest = (dsp::SILENCE_DB, 0.0f32);

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let mut heard = [0.0f32; MAX_CHANNELS];
            let mut level = 0.0f32;

            let listened = match &key {
                Some(signal) => signal.channels().min(MAX_CHANNELS),
                None => channels,
            };

            for (channel, heard) in heard.iter_mut().enumerate().take(listened) {
                let sample = match &key {
                    Some(signal) => signal
                        .get(channel)
                        .and_then(|block| block.get(frame))
                        .copied()
                        .unwrap_or(0.0),
                    None => audio
                        .get(channel)
                        .and_then(|block| block.get(frame))
                        .copied()
                        .unwrap_or(0.0),
                };

                *heard = self.detector[channel].process(&coeffs, sample);
                level = level.max(heard.abs());
            }

            let followed = self
                .follower
                .process(level, Detector::Peak, self.attack, self.release);

            let level_db = dsp::to_db(followed);
            let reduction = param::reduction_db(
                level_db,
                lerp(was.threshold, now.threshold, t),
                lerp(was.range, now.range, t),
            );

            if level_db > loudest.0 {
                loudest = (level_db, reduction);
            }

            let gain = dsp::from_db(reduction);
            let wide = lerp(was.wide, now.wide, t);
            let listen = lerp(was.listen, now.listen, t);

            for channel in 0..channels {
                let Some(block) = audio.get_mut(channel) else {
                    continue;
                };

                let Some(sample) = block.get_mut(frame) else {
                    continue;
                };

                let input = *sample;

                let band = self.band[channel].process(&coeffs, input);
                let split = input - band * (1.0 - gain);
                let processed = lerp(split, input * gain, wide);

                let detected = heard[channel.min(listened.saturating_sub(1))];
                *sample = lerp(processed, detected, listen);
            }
        }

        if wanted {
            levels.set(dsp::to_db(input_peak), dsp::to_db(peak(audio)));
        }

        levels.set_operating(loudest.0, loudest.0 + loudest.1);
    }

    fn reset(&mut self) {
        self.follower.reset();

        for filter in self.detector.iter_mut().chain(&mut self.band) {
            filter.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::de_esser as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, DeEsser, Levels, Outs, Plugin};
    use crate::plugins::Signal;

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> DeEsser {
        let descriptor = dsp::descriptor(PluginKind::DeEsser);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut de_esser = DeEsser::default();
        de_esser.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        de_esser
    }

    fn run_with(
        de_esser: &mut DeEsser,
        input: &[f32],
        aux: &Aux<'_>,
        levels: &mut Levels,
    ) -> Vec<f32> {
        let mut buffer = input.to_vec();
        let mut blocks = Blocks::new(std::iter::once(buffer.as_mut_slice()));

        de_esser.process(
            &mut blocks,
            aux,
            &mut Outs::default(),
            &Ctx {
                rate: RATE,
                frames: input.len(),
            },
            levels,
        );

        buffer
    }

    fn run(de_esser: &mut DeEsser, input: &[f32]) -> Vec<f32> {
        run_with(de_esser, input, &Aux::default(), &mut Levels::default())
    }

    fn tone(hz: f32, level: f32) -> Vec<f32> {
        (0..48_000)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE).sin() * level)
            .collect()
    }

    fn mixed(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    /// How much of `hz` the second half of `out` carries, as a peak level.
    fn level_of(out: &[f32], hz: f32) -> f32 {
        let tail = &out[out.len() / 2..];
        let (mut re, mut im) = (0.0f32, 0.0f32);

        for (i, s) in tail.iter().enumerate() {
            let phase = std::f32::consts::TAU * hz * i as f32 / RATE;
            re += s * phase.cos();
            im += s * phase.sin();
        }

        2.0 * (re * re + im * im).sqrt() / tail.len() as f32
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }

    #[test]
    fn silence_in_is_silence_out() {
        let mut de_esser = configured(&[(param::THRESHOLD, -60.0)]);

        for _ in 0..8 {
            assert_eq!(peak(&run(&mut de_esser, &[0.0; 256])), 0.0);
        }
    }

    /// Sibilance under the threshold is handed back untouched.
    #[test]
    fn quiet_sibilance_is_left_alone() {
        let input = tone(6000.0, 0.01);
        let out = run(&mut configured(&[]), &input);

        for (i, (out, input)) in out.iter().zip(&input).enumerate() {
            assert!((out - input).abs() < 1e-6, "{i}");
        }
    }

    /// **Loud sibilance is turned down by the range, and only it.** A voice's
    /// body an octave below middle C is left where it was.
    #[test]
    fn loud_sibilance_is_turned_down_and_the_rest_is_not() {
        let input = mixed(&tone(6000.0, 0.5), &tone(200.0, 0.5));
        let out = run(&mut configured(&[]), &input);

        let ess = level_of(&out, 6000.0);
        let body = level_of(&out, 200.0);

        assert!(
            (ess - 0.125).abs() < 0.02,
            "the sibilance came out at {ess}"
        );
        assert!((body - 0.5).abs() < 0.02, "the body came out at {body}");
    }

    /// Wideband reduction turns the whole signal down, the body with it.
    #[test]
    fn wideband_reduction_turns_everything_down() {
        let input = mixed(&tone(6000.0, 0.5), &tone(200.0, 0.5));
        let out = run(
            &mut configured(&[(param::BAND, param::WIDE as f32)]),
            &input,
        );

        let ess = level_of(&out, 6000.0);
        let body = level_of(&out, 200.0);

        assert!((ess - 0.125).abs() < 0.02, "{ess}");
        assert!((body - 0.125).abs() < 0.02, "{body}");
    }

    /// A loud low note is not sibilance and does not set the detector off.
    #[test]
    fn a_loud_low_note_is_not_sibilance() {
        let input = tone(200.0, 0.8);
        let out = run(&mut configured(&[]), &input);

        assert!((level_of(&out, 200.0) - 0.8).abs() < 0.01);
    }

    /// **Listening hears what the detector hears**: the band and little else.
    #[test]
    fn listening_hears_the_band() {
        let input = mixed(&tone(6000.0, 0.01), &tone(200.0, 0.5));
        let out = run(&mut configured(&[(param::LISTEN, 1.0)]), &input);

        assert!((level_of(&out, 6000.0) - 0.01).abs() < 0.001);
        assert!(level_of(&out, 200.0) < 0.02, "{}", level_of(&out, 200.0));
    }

    /// **A routed key decides when to reduce**: a strip of plain tone, keyed
    /// off loud sibilance, is turned down by the range.
    #[test]
    fn a_key_decides_when_to_reduce() {
        let input = tone(200.0, 0.5);
        let key = tone(6000.0, 0.5);

        let mut de_esser = configured(&[(param::BAND, param::WIDE as f32)]);
        let signal = Signal::new(std::iter::once(key.as_slice()));
        let mut levels = Levels::wanted(true);
        let out = run_with(&mut de_esser, &input, &Aux::keyed(signal), &mut levels);

        assert!((level_of(&out, 200.0) - 0.125).abs() < 0.02);

        let (detector, curve) = levels.operating().expect("a reading");
        assert!((curve - detector + 12.0).abs() < 0.5, "{detector} {curve}");
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::DeEsser);
        let input = mixed(&tone(6000.0, 0.99), &tone(200.0, 0.5));

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                let mut de_esser = configured(&[(index, value)]);

                for chunk in input.chunks(4800) {
                    let out = run(&mut de_esser, chunk);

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
