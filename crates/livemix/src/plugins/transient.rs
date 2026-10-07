//! A transient shaper: the start of every sound and the way it carries on
//! turned up or down on their own, however loud the sound is.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::transient as param;
use dsp::transients::{Times, Transients};

use crate::audio_math as math;

use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Signal, Smoothed, approach, lerp,
    setting,
};

/// Everything the per-sample loop glides between.
#[derive(Debug, Clone, Copy, Default)]
struct Config {
    /// How much of a start and of a tail is added, as shares either way.
    attack: f32,
    sustain: f32,
    /// The output trim, as a gain.
    trim: f32,
    mix: f32,
}

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        approach(&mut self.attack, target.attack, alpha);
        approach(&mut self.sustain, target.sustain, alpha);
        approach(&mut self.trim, target.trim, alpha);
        approach(&mut self.mix, target.mix, alpha);
    }
}

pub(super) struct Transient {
    config: Smoothed<Config>,
    times: Times,
    transients: Transients,
    dry: [Vec<f32>; MAX_CHANNELS],
    gain: Vec<f32>,
}

impl Default for Transient {
    fn default() -> Self {
        Self {
            config: Smoothed::default(),
            times: Times::default(),
            transients: Transients::default(),
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            gain: Vec::with_capacity(crate::MAX_BLOCK_FRAMES),
        }
    }
}

/// The loudest any channel of `signal` is at `index`.
fn loudest_of(signal: &Signal<'_>, index: usize) -> f32 {
    (0..signal.channels())
        .filter_map(|channel| signal.get(channel)?.get(index))
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()))
}

impl Plugin for Transient {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Transient, settings, index);

        self.times = Times::new(get(param::SPEED), ctx.rate);

        self.config.set(Config {
            attack: get(param::ATTACK) * 0.01,
            sustain: get(param::SUSTAIN) * 0.01,
            trim: dsp::from_db(get(param::OUTPUT_GAIN)),
            mix: get(param::MIX) * 0.01,
        });
    }

    /// One gain for every channel, so a stereo image keeps its shape. The
    /// sound read is the strip's own unless a key is routed in.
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

        for buffer in &mut self.dry {
            buffer.resize(frames, 0.0);
        }

        self.gain.resize(frames, 1.0);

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
        let key = aux.signal(dsp::INPUT_KEY);

        for frame in 0..frames {
            let t = (frame + 1) as f32 / frames as f32;

            let level = match &key {
                Some(signal) => loudest_of(signal, frame),
                None => (0..channels).fold(0.0f32, |peak, channel| {
                    peak.max(self.dry[channel][frame].abs())
                }),
            };

            let (attack, sustain) = self.transients.process(level, &self.times);

            let change = param::gain_db(
                attack,
                sustain,
                lerp(was.attack, now.attack, t),
                lerp(was.sustain, now.sustain, t),
            );

            self.gain[frame] = dsp::from_db(change) * lerp(was.trim, now.trim, t);
        }

        let mut output_peak = 0.0f32;

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for ((sample, gain), dry) in block.iter_mut().zip(&self.gain).zip(&self.dry[channel]) {
                *sample = dry * gain;
            }

            math::scale_ramp(block, was.mix, now.mix);
            math::add_ramp(block, &self.dry[channel], 1.0 - was.mix, 1.0 - now.mix);

            output_peak = output_peak.max(math::peak_abs(block));
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        self.transients.reset();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::transient as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, Signal, Transient};

    const RATE: f32 = 48_000.0;

    fn configured(overrides: &[(usize, f32)]) -> Transient {
        let descriptor = dsp::descriptor(PluginKind::Transient);
        let mut settings: BTreeMap<ConfigKey, Value> = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default_f32());

            settings.insert(desc.key.parse().unwrap(), desc.encode(value));
        }

        let mut transient = Transient::default();
        transient.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );
        transient
    }

    fn run_with(transient: &mut Transient, input: &[f32], aux: &Aux<'_>) -> Vec<f32> {
        let mut buffer = input.to_vec();
        let mut blocks = Blocks::new(std::iter::once(buffer.as_mut_slice()));

        transient.process(
            &mut blocks,
            aux,
            &mut Outs::default(),
            &Ctx {
                rate: RATE,
                frames: input.len(),
            },
            &mut Levels::default(),
        );

        buffer
    }

    fn run(transient: &mut Transient, input: &[f32]) -> Vec<f32> {
        run_with(transient, input, &Aux::default())
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |a, b| a.max(b.abs()))
    }

    /// A 1 kHz tone that starts, holds for 100 ms, and stops.
    fn note(level: f32) -> Vec<f32> {
        (0..12_000)
            .map(|i| {
                let on = if i < 4800 { level } else { 0.0 };
                (std::f32::consts::TAU * 1000.0 * i as f32 / RATE).sin() * on
            })
            .collect()
    }

    /// Settle the smoothing, then run `input` in blocks as the mixer would.
    fn played(transient: &mut Transient, input: &[f32]) -> Vec<f32> {
        run(transient, &vec![0.0; 4800]);
        input
            .chunks(256)
            .flat_map(|chunk| run(transient, chunk))
            .collect()
    }

    #[test]
    fn silence_in_is_silence_out() {
        let mut transient = configured(&[(param::ATTACK, 100.0), (param::SUSTAIN, 100.0)]);

        for _ in 0..8 {
            assert_eq!(peak(&run(&mut transient, &[0.0; 256])), 0.0);
        }
    }

    #[test]
    fn at_its_defaults_it_hands_the_block_straight_back() {
        let mut transient = configured(&[]);
        let input = note(0.5);

        let out = played(&mut transient, &input);

        for (i, (out, input)) in out.iter().zip(&input).enumerate() {
            assert!((out - input).abs() < 1e-6, "{i}: {out} against {input}");
        }
    }

    /// **More attack makes the start of a note louder than what follows**, and
    /// less makes it quieter, while the steady middle stays where it was.
    #[test]
    fn attack_turns_the_start_up_or_down() {
        let input = note(0.5);

        let start = |attack: f32| {
            let out = played(&mut configured(&[(param::ATTACK, attack)]), &input);
            (peak(&out[..480]), peak(&out[4000..4800]))
        };

        let (up, steady_up) = start(100.0);
        let (down, steady_down) = start(-100.0);

        assert!(up > 0.75, "a full attack started at {up}");
        assert!(down < 0.3, "no attack started at {down}");
        assert!((steady_up - 0.5).abs() < 0.03, "{steady_up}");
        assert!((steady_down - 0.5).abs() < 0.03, "{steady_down}");
    }

    /// **More sustain holds the end of a note up**, and less cuts it short.
    /// After its hold the note rings on, as a drum does in a room, for longer
    /// than the speed a tail is told apart over, so there is a tail to shape.
    #[test]
    fn sustain_lifts_or_sinks_the_tail() {
        let input: Vec<f32> = (0..24_000usize)
            .map(|i| {
                let t = i.saturating_sub(4800) as f32 / RATE;
                (std::f32::consts::TAU * 1000.0 * i as f32 / RATE).sin() * 0.5 * (-t / 0.08).exp()
            })
            .collect();

        // From 150 to 250 ms after the hold.
        let window = 4800 + 7200..4800 + 12_000;

        let tail = |sustain: f32| {
            let out = played(&mut configured(&[(param::SUSTAIN, sustain)]), &input);
            peak(&out[window.clone()])
        };

        let plain = peak(&input[window.clone()]);
        let held = tail(100.0);
        let cut = tail(-100.0);

        assert!(held > plain * 1.4, "{held} against {plain}");
        assert!(cut < plain * 0.7, "{cut} against {plain}");
    }

    /// **A quiet note is shaped exactly as a loud one**, a tenth the size.
    #[test]
    fn the_shaping_does_not_follow_the_level() {
        let loud = played(&mut configured(&[(param::ATTACK, 80.0)]), &note(0.5));
        let quiet = played(&mut configured(&[(param::ATTACK, 80.0)]), &note(0.05));

        for (i, (loud, quiet)) in loud.iter().zip(&quiet).enumerate().take(4800) {
            assert!((loud - quiet * 10.0).abs() < 1e-3, "{i}: {loud} {quiet}");
        }
    }

    /// **A routed key decides where the starts are**: a strip held steady,
    /// keyed off a sound that starts, is lifted where the key starts.
    #[test]
    fn a_key_decides_where_the_starts_are() {
        let steady: Vec<f32> = (0..4800)
            .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / RATE).sin() * 0.25)
            .collect();
        let key = note(0.5);

        let mut transient = configured(&[(param::ATTACK, 100.0)]);
        run(&mut transient, &steady);

        let signal = Signal::new(std::iter::once(&key[..4800]));
        let out = run_with(&mut transient, &steady, &Aux::keyed(signal));

        assert!(peak(&out[..480]) > 0.35, "{}", peak(&out[..480]));
        assert!((peak(&out[4000..]) - 0.25).abs() < 0.02);
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Transient);
        let input = note(0.99);

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                let mut transient = configured(&[(index, value)]);
                let out = played(&mut transient, &input);

                assert!(
                    out.iter().all(|s| s.is_finite() && s.abs() < 40.0),
                    "{} at {value} ran away",
                    p.key
                );
            }
        }
    }
}
