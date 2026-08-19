//! A source of noise or a tone, mixed over whatever it was handed.
//!
//! This is the one builtin that *produces* signal rather than transforming it,
//! which is only unusual from the outside: it is handed the same block every
//! other plugin is, and it turns the block down and adds its own signal in its
//! place. At `mix` fully wet nothing of the input survives, which is what makes
//! it a test oscillator rather than an effect.
//!
//! Two things are worth knowing before changing anything here:
//!
//! - The phase accumulator is kept across parameter changes. Moving the
//!   frequency control changes how fast it advances, never where it is, so a
//!   swept tone glides instead of clicking on every step of the control.
//! - Saw and square are band-limited with PolyBLEP. A naive square at 1 kHz is
//!   mostly aliasing above 10 kHz, which would make the generator useless for
//!   the one thing it exists for: looking at a system and believing what comes
//!   back. Triangle is left naive deliberately: its harmonics fall away as
//!   1/n², so what it folds back is already below the noise floor of anything
//!   being measured with it.

use std::collections::BTreeMap;

use api::{Global, MAX_CHANNELS, PluginKind, Value};
use dsp::descriptor::generator as param;

use crate::audio_math as math;

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

/// What the pink filter's output is multiplied by to sit at the same RMS as the
/// white noise driving it.
///
/// Measured rather than guessed: the filter has a power gain of 3.041 against
/// uniform white, so this is its reciprocal. Getting it wrong is not subtle:
/// the widely copied value of `0.11` puts pink about 9 dB under white, and then
/// switching between the two sources moves the level while the control that is
/// supposed to say how loud the signal is stays where it was.
///
/// Note that this makes `level` an **RMS** statement, which is the convention a
/// test signal is specified at. Pink noise has a crest factor around 4.4, so
/// above roughly -8 dB its peaks pass full scale. That is a fact about pink
/// noise rather than a fault here, and quietly attenuating it to hide the fact
/// would make every measurement taken with it read low.
const PINK_SCALE: f32 = 0.328821;

/// The seed every noise stream starts from.
///
/// Fixed rather than drawn from the clock so that two runs of the same test
/// produce the same noise, and so a capture can be compared against an earlier
/// one. The second stream is seeded from a different constant; two streams from
/// one seed would be the same stream, which is exactly what stereo mode is
/// asking not to have.
const SEEDS: [u32; MAX_CHANNELS] = [0x9e37_79b9, 0x85eb_ca6b];

/// Everything decoded from the generator's parameters.
#[derive(Debug, Clone, Copy)]
struct Config {
    waveform: usize,
    /// Cycles per sample, which is what the phase accumulator advances by. Held
    /// in this form rather than in hertz because the sample rate is only known
    /// where it is decoded.
    increment: f32,
    /// Linear amplitude, already out of decibels.
    level: f32,
    /// Whether the two channels get their own noise stream.
    stereo: bool,
    /// The share of the output that is generated signal, 0 to 1.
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
///
/// Held per stream rather than taken from a shared generator so that the two
/// channels are independent, and so nothing on the audio thread reaches for
/// state it shares with another thread.
#[derive(Debug, Clone, Copy)]
struct Noise {
    state: u32,
    /// Paul Kellett's pink filter memory: seven one-poles whose corner
    /// frequencies are spaced an octave apart, summed to approximate a 3 dB per
    /// octave slope across the audible band.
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
        // Zero is a fixed point of a xorshift: reach it and the stream is
        // silence from then on. It cannot be reached from a non-zero state,
        // which is the whole reason [`SEEDS`] are constants rather than
        // anything that could arrive as a zero.
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;

        // The top 24 bits are the well-mixed ones, and 24 is what an f32
        // mantissa holds anyway.
        ((self.state >> 8) as f32) * (2.0 / 16_777_216.0) - 1.0
    }

    /// One pink sample, at roughly the same RMS as [`Self::white`].
    ///
    /// See [`PINK_SCALE`] for why the scaling matters more than it looks.
    // The coefficients are a published table, transcribed digit for digit. One
    // of them carries a digit past what an `f32` distinguishes, and it stays:
    // the value is identical either way, and a table with one entry rewritten
    // to a different number of places is one that can no longer be checked
    // against the source it came from at a glance.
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

/// The polynomial correction that band-limits a discontinuity.
///
/// A jump in a waveform is a step, and a step sampled directly folds every
/// harmonic above Nyquist back down into the audible band. PolyBLEP subtracts a
/// two-sample polynomial approximation of that step's spectrum around wherever
/// the jump lands between samples, which is cheap enough to do per sample and
/// removes most of what would have folded.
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
    /// Where in the cycle the oscillator is, in `[0, 1)`.
    phase: f32,
    noise: [Noise; MAX_CHANNELS],
    /// The two gains the previous block ended on, so a moved control crossfades
    /// across a block rather than stepping at its edge. They are not simply
    /// complements of each other: the wet side carries the level as well as the
    /// mix, and the dry side carries only the mix.
    applied_wet: f32,
    applied_dry: f32,
    /// The generated signal, before it is mixed in. Held separately because a
    /// mono source is written once and read by both channels.
    wet: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Generator {
    fn default() -> Self {
        Self {
            config: Config::default(),
            phase: 0.0,
            noise: std::array::from_fn(|channel| Noise::new(SEEDS[channel])),
            // A generator that has never run has produced nothing, so the first
            // block ramps up from silence rather than stepping into whatever
            // the control happens to say.
            applied_wet: 0.0,
            applied_dry: 1.0,
            // A graph quantum cannot exceed this size. Reserving here keeps a
            // first block, and every later block-size change within the graph's
            // contract, from asking the allocator for memory on the audio
            // thread.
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
            param::SINE => (phase * core::f32::consts::TAU).sin(),
            param::TRIANGLE => 4.0 * (phase - (phase + 0.5).floor()).abs() - 1.0,
            param::SAW => {
                let naive = 2.0 * phase - 1.0;
                naive - poly_blep(phase, increment)
            }
            // A square is two saws a half cycle apart, so it takes two
            // corrections: one at the rising edge and one at the falling.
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
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value<Global>>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Generator, settings, index);

        let freq = get(param::FREQ);

        self.config = Config {
            waveform: get(param::WAVEFORM).round().max(0.0) as usize,
            // A rate of zero is not a rate; leaving the increment at zero holds
            // the phase still rather than making it infinite.
            increment: if ctx.rate > 0.0 { freq / ctx.rate } else { 0.0 },
            level: dsp::from_db(get(param::LEVEL)),
            stereo: get(param::STEREO_MODE) >= 0.5,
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
            // Every element below the block length is overwritten. In
            // particular, do not clear first: only a change in block size ever
            // touches the allocation.
            buffer.resize(frames, 0.0);
        }

        let tonal = param::is_tonal(self.config.waveform);

        // A tone is the same oscillator on both channels whatever the stereo
        // control says: two oscillators at one frequency would either be the
        // same signal, or a fixed phase offset that combs the moment the two
        // sides meet in a room. Only noise has anything to decorrelate.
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

        // Both halves ramp to where the controls now are, so moving one during a
        // block is a crossfade rather than a step at the block's edge. Level and
        // mix are folded into a single wet gain: the product of two ramps is not
        // itself a ramp, but across one block the difference is inaudible and the
        // alternative is two passes over the block to say the same thing.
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

            // Unlike the reverb, nothing here consumed the block, so the signal
            // that arrived is still in it and can simply be turned down in
            // place. No copy of the dry side is needed at all.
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

    use api::{Global, PluginKind, Value};
    use dsp::descriptor::generator as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Generator, Levels, Outs, Plugin};

    const RATE: f32 = 48_000.0;
    const FRAMES: usize = 512;

    /// Settings for the generator, starting from every descriptor default.
    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value<Global>> {
        let descriptor = dsp::descriptor(PluginKind::Generator);
        let mut settings = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or(desc.default);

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

        // Not "close to": a mix of nothing is the block itself, and anything
        // that makes it merely close has put a multiply in the path that should
        // not be there.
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

        // Two generators seeded alike produce the same noise, so anything that
        // differs between their outputs can only have come from the input. That
        // is a stricter statement than any correlation would be, and it does not
        // need a threshold to be argued about.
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

        // Counting rising zero crossings is enough to tell 1 kHz from anything
        // else, and unlike an FFT it needs nothing this crate does not have.
        let crossings = out[0]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();

        // 512 frames at 48 kHz is 10.67 ms, so a 1 kHz tone crosses 10 or 11
        // times depending on where the block starts.
        assert!(
            (10..=11).contains(&crossings),
            "expected about 10 cycles of 1 kHz, saw {crossings}"
        );

        let peak = out[0].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((peak - 1.0).abs() < 0.01, "unity sine peaked at {peak}");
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
        // The stereo control is about decorrelating noise. A tone that honoured
        // it would be two oscillators at one frequency, which combs.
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

        // Retune between blocks, which is exactly what a drag on the control
        // does, and check the seam.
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

        // One sample of a 1.5 kHz sine at unity spans at most 0.2; a phase that
        // was reset would jump by up to 2.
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

            // One block of noise is a short look, and pink noise in particular
            // carries energy slow enough that a tenth of a second of it has not
            // settled. Two thirds of a second has.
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

        // Pink is not white and never will be, but a switch between them must
        // not be a jump in loudness: the level control is what says how loud a
        // test signal is, and a 10 dB step under it makes that a lie.
        assert!(
            ratio.abs() < 3.0,
            "pink sits {ratio} dB from white (white {white}, pink {pink})"
        );
    }
}
