//! A polyphonic synthesizer: notes in, samples out, inside one chain.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, MidiControlKind, MidiMessage, PluginKind, Value};
use dsp::descriptor::generator as wave;
use dsp::descriptor::synth as param;

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting, setting_i64, tail_frames};

/// The controller number that ends every note a channel is holding, and the one
/// beside it that stops the sound outright. Both are answered the same way here:
/// a synthesizer with no pedal and no tail to cut has one honest response to
/// either, which is to release everything.
const ALL_SOUND_OFF: u8 = 120;
const ALL_NOTES_OFF: u8 = 123;

/// The velocity a note struck at the top of the scale plays at, which is what
/// divides a seven-bit velocity into a gain.
const MAX_VELOCITY: f32 = 127.0;

/// The lowest an envelope may sit and still count as sounding. Below this a
/// voice is inaudible at any sane level, and holding it open costs a whole
/// voice of the pool.
const ENVELOPE_FLOOR: f32 = 1e-4;

/// The seed the noise waveforms start from. One stream serves every voice
/// because two voices of noise at once are two seeds apart in the same
/// sequence, which is what a synthesizer wants and a stereo generator does not.
const NOISE_SEED: u32 = 0x9e37_79b9;

/// Where one voice has got to in its envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

/// Everything decoded from the synthesizer's parameters. Held as one value so
/// that a reconfigure is a single assignment and a block is rendered against
/// one settled answer rather than against twelve fields read one at a time.
#[derive(Debug, Clone, Copy)]
struct Config {
    waveform: usize,
    voices: usize,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    /// The same release as a count of frames rather than as a per-sample step,
    /// which is the shape [`Plugin::tail`] asks its question in.
    release_frames: usize,
    cutoff: dsp::Coeffs,
    /// Semitones added to every note, which is the octave and the detune read
    /// as the one offset they amount to.
    transpose: f32,
    /// How much of the distance to a new pitch one sample covers, or `1.0`
    /// where there is no glide to make.
    glide: f32,
    /// Half the sample rate, which is the highest pitch it can carry. Read off
    /// [`Ctx::rate`] on every reconfigure, so a rate change moves it.
    nyquist: f32,
    level: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            waveform: wave::SAW,
            voices: param::DEFAULT_VOICES,
            attack: 1.0,
            decay: 1.0,
            sustain: 1.0,
            release: 1.0,
            release_frames: 0,
            cutoff: dsp::Coeffs::default(),
            transpose: 0.0,
            glide: 1.0,
            nyquist: f32::INFINITY,
            level: 0.0,
        }
    }
}

impl Config {
    /// **Whether the sample rate can carry a pitch, which is what decides
    /// whether the note sounds at all.** A period shorter than two samples is
    /// not the note anybody asked for: what comes out is whatever it folds down
    /// to, a pitch nobody played and one that moves the wrong way as the key
    /// goes up. Neither mistuning it down to the top playable note nor letting
    /// it fold is honest, so it does not sound.
    ///
    /// **The fundamental is what this asks about, and not the harmonics a
    /// waveform builds on top of it.** A saw just under the limit is mostly
    /// energy above it. Keeping those in their place is what `poly_blep` is
    /// for, and how far it gets is a separate question from this one.
    ///
    /// Noise is never refused. It has no pitch to put out of reach, and a
    /// voice's `hz` means nothing while the waveform is white or pink.
    #[inline]
    fn carries(&self, hz: f32) -> bool {
        !wave::is_tonal(self.waveform) || (hz > 0.0 && hz < self.nyquist)
    }
}

/// A xorshift32, which is all a noise source needs. The generator's, kept to
/// itself here because a voice pool wants one stream and not one per channel.
#[derive(Debug, Clone, Copy)]
struct Noise {
    state: u32,
    pink: [f32; 7],
}

impl Noise {
    const fn new() -> Self {
        Self {
            state: NOISE_SEED,
            pink: [0.0; 7],
        }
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

        out * 0.328821
    }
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

/// The phase half a cycle from this one, which is where a waveform's second
/// corner or second edge stands.
#[inline]
fn half_phase(phase: f32) -> f32 {
    if phase < 0.5 {
        phase + 0.5
    } else {
        phase - 0.5
    }
}

/// **The same correction for a corner rather than a jump**, which is what a
/// triangle has and what [`poly_blep`] is the wrong shape for. A saw and a
/// square leave the value they were at; a triangle keeps its value and changes
/// its slope, and a step correction applied to that would put a jump where
/// there was none.
///
/// This is the integral of [`poly_blep`]'s residual, which is what turns a
/// correction for a step into a correction for the ramp whose derivative that
/// step is. One sample either side of the corner, as a distance `u` in samples,
/// it comes to `(1 - |u|)^3 / 3` - zero at both ends and in slope at both ends,
/// so it joins the uncorrected stretch without a seam of its own.
///
/// **What it costs is two comparisons on a sample nowhere near a corner**, and
/// on the two that are, a divide and three multiplies. That is what a square
/// already pays for its two [`poly_blep`] calls.
#[inline]
fn poly_blamp(t: f32, increment: f32) -> f32 {
    if increment <= 0.0 {
        return 0.0;
    }

    let u = if t < increment {
        t / increment
    } else if t > 1.0 - increment {
        (t - 1.0) / increment
    } else {
        return 0.0;
    };

    let d = 1.0 - u.abs();

    d * d * d * (1.0 / 3.0)
}

/// **One voice of the pool: a key somebody is holding, or the tail of one they
/// let go of.** There are always [`param::MAX_VOICES`] of these and never more,
/// which is the whole of how a chord is played without the audio thread
/// allocating; how many of them a strike may reach is what the voice count
/// decides.
#[derive(Debug, Clone, Copy)]
struct Voice {
    stage: Stage,
    /// The note that started this voice, which is what a release has to find
    /// again. Only meaningful while the stage is not [`Stage::Idle`].
    note: u8,
    /// Whether the key is still down. A voice past its attack and released is
    /// finishing, and cannot be found by a note-off a second time.
    held: bool,
    velocity: f32,
    /// Where the pitch is now and where it is going, in hertz. They differ only
    /// while a glide is in flight.
    hz: f32,
    target: f32,
    phase: f32,
    envelope: f32,
    /// Which strike started this voice, so the oldest can be found when a chord
    /// asks for more voices than there are.
    age: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            stage: Stage::Idle,
            note: 0,
            held: false,
            velocity: 0.0,
            hz: 0.0,
            target: 0.0,
            phase: 0.0,
            envelope: 0.0,
            age: 0,
        }
    }
}

impl Voice {
    /// Whether this voice is making anything at all.
    #[inline]
    fn sounding(&self) -> bool {
        self.stage != Stage::Idle
    }

    /// Advance the envelope by one sample, answering where it now stands.
    #[inline]
    fn envelope(&mut self, config: &Config) -> f32 {
        match self.stage {
            Stage::Idle => return 0.0,
            Stage::Attack => {
                self.envelope += config.attack;

                if self.envelope >= 1.0 {
                    self.envelope = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.envelope -= config.decay;

                if self.envelope <= config.sustain {
                    self.envelope = config.sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => {
                self.envelope = config.sustain;

                // A sustain of nothing is a note that has finished sounding
                // while the key is still down, and holding the voice open for it
                // costs a voice of the pool for silence.
                if self.envelope <= ENVELOPE_FLOOR {
                    self.stage = Stage::Idle;
                    self.envelope = 0.0;
                    return 0.0;
                }
            }
            Stage::Release => {
                self.envelope -= config.release;

                if self.envelope <= ENVELOPE_FLOOR {
                    self.stage = Stage::Idle;
                    self.envelope = 0.0;
                    self.held = false;
                    return 0.0;
                }
            }
        }

        self.envelope
    }

    /// Start this voice on `note`, from wherever its envelope now stands. A
    /// voice taken from a note still sounding restarts from that level rather
    /// than from zero, which is what keeps a steal from clicking.
    fn strike(&mut self, note: u8, velocity: f32, target: f32, from: Option<f32>, age: u64) {
        if !self.sounding() {
            self.envelope = 0.0;
            self.phase = 0.0;
        }

        self.stage = Stage::Attack;
        self.note = note;
        self.held = true;
        self.velocity = velocity;
        self.target = target;
        self.hz = from.unwrap_or(target);
        self.age = age;
    }

    /// Let go of this voice, if it is one somebody is still holding.
    #[inline]
    fn release(&mut self) {
        if !self.held {
            return;
        }

        self.held = false;
        self.stage = Stage::Release;
    }
}

pub(super) struct Synth {
    config: Config,
    voices: [Voice; param::MAX_VOICES],
    noise: Noise,
    filter: dsp::Biquad,
    /// The block the voices are summed into before it reaches the strip, which
    /// is one render however many channels are listening.
    wet: Vec<f32>,
    /// Where the last note started, so the next one has somewhere to glide from.
    last_hz: Option<f32>,
    /// How many strikes this synthesizer has seen, which is what orders the pool
    /// when a chord asks for more of it than there is.
    struck: u64,
}

impl Default for Synth {
    fn default() -> Self {
        Self {
            config: Config::default(),
            voices: [Voice::default(); param::MAX_VOICES],
            noise: Noise::new(),
            filter: dsp::Biquad::default(),
            wet: Vec::with_capacity(crate::MAX_BLOCK_FRAMES),
            last_hz: None,
            struck: 0,
        }
    }
}

impl Synth {
    /// The voices a strike may reach, which is the front of the pool and never
    /// the whole of it.
    #[inline]
    fn pool(&mut self) -> &mut [Voice] {
        let voices = self.config.voices.min(param::MAX_VOICES);
        self.voices.get_mut(..voices).unwrap_or_default()
    }

    /// Take a note-on. The voice that answers is a free one where there is one,
    /// the voice already on that note where the key is being struck again, and
    /// otherwise the oldest thing sounding - which is stolen rather than
    /// refused, because a chord that silently drops its last note is worse than
    /// one that drops its first.
    fn note_on(&mut self, note: u8, velocity: u8) {
        let target = param::note_hz(f32::from(note) + self.config.transpose);

        // **Refused before it reaches the pool, and not merely muted there.** A
        // voice that cannot be heard must not steal one that can, and it must
        // not become the pitch the next note glides from either.
        if !self.config.carries(target) {
            return;
        }

        let from = (self.config.glide < 1.0).then_some(self.last_hz).flatten();

        self.struck = self.struck.wrapping_add(1);
        let age = self.struck;

        let velocity = f32::from(velocity) / MAX_VELOCITY;
        let pool = self.pool();

        let mut free = None;
        let mut oldest: Option<usize> = None;

        for (index, voice) in pool.iter().enumerate() {
            if voice.note == note && voice.sounding() {
                free = Some(index);
                break;
            }

            if !voice.sounding() {
                free = free.or(Some(index));
                continue;
            }

            let older = oldest
                .and_then(|at| pool.get(at))
                .is_none_or(|held| voice.age < held.age);

            if older {
                oldest = Some(index);
            }
        }

        let Some(at) = free.or(oldest) else {
            return;
        };

        if let Some(voice) = pool.get_mut(at) {
            voice.strike(note, velocity, target, from, age);
        }

        self.last_hz = Some(target);
    }

    /// Take a note-off. Every voice on that note is released, since a key
    /// struck twice without an intervening release leaves more than one.
    fn note_off(&mut self, note: u8) {
        for voice in self.pool() {
            if voice.note == note && voice.held {
                voice.release();
            }
        }
    }

    /// Let go of everything, which is what a panic controller asks for.
    fn release_all(&mut self) {
        for voice in self.pool() {
            voice.release();
        }
    }

    /// Take one message. Anything that is not a note or a panic is carried on
    /// down the chain untouched and read by nothing here; see the report on
    /// pitch bend in `TODO.md`.
    fn observe(&mut self, data: &[u8]) {
        let MidiMessage::Voice {
            control,
            value,
            held,
        } = MidiMessage::read(data)
        else {
            return;
        };

        match control.kind {
            MidiControlKind::Note if held => {
                self.note_on(control.number, value.clamp(0, 127) as u8)
            }
            MidiControlKind::Note => self.note_off(control.number),
            MidiControlKind::Controller
                if matches!(control.number, ALL_SOUND_OFF | ALL_NOTES_OFF) =>
            {
                self.release_all()
            }
            _ => {}
        }
    }

    /// One sample of one voice's oscillator, advancing its phase.
    #[inline]
    fn oscillator(&mut self, at: usize, rate: f32) -> f32 {
        let waveform = self.config.waveform;

        if !wave::is_tonal(waveform) {
            return match waveform {
                wave::PINK => self.noise.pink(),
                _ => self.noise.white(),
            };
        }

        let Some(voice) = self.voices.get_mut(at) else {
            return 0.0;
        };

        let increment = if rate > 0.0 { voice.hz / rate } else { 0.0 };
        let phase = voice.phase;

        let out = match waveform {
            // **The trough is at the wrap and the peak half a cycle from it**,
            // and the two corners bend opposite ways: the correction is added
            // at one and taken off at the other, which is why a triangle picks
            // up no offset from being band-limited.
            //
            // Four increments is the slope the corner turns through, read per
            // sample: the naive triangle runs at four units of amplitude per
            // unit of phase and reverses, so eight over two.
            wave::TRIANGLE => {
                let naive = 4.0 * (phase - (phase + 0.5).floor()).abs() - 1.0;
                let corner = 4.0 * increment;
                let half = half_phase(phase);

                naive + corner * (poly_blamp(phase, increment) - poly_blamp(half, increment))
            }
            wave::SAW => (2.0 * phase - 1.0) - poly_blep(phase, increment),
            wave::SQUARE => {
                let naive = if phase < 0.5 { 1.0 } else { -1.0 };
                let half = half_phase(phase);

                naive + poly_blep(phase, increment) - poly_blep(half, increment)
            }
            _ => (phase * core::f32::consts::TAU).sin(),
        };

        // One subtraction wraps an increment below one and nothing above it.
        // `transpose` reaches +49 semitones, which puts the top of a keyboard
        // over the sample rate, and an unbounded phase makes `poly_blep`'s
        // `(t - 1) / increment` unbounded with it.
        voice.phase = (voice.phase + increment).fract();

        out
    }

    /// Render `frames` samples from `at` into the wet block, which is the whole
    /// of the audio pass: every voice summed once, filtered once, and left for
    /// the strip to take.
    fn render(&mut self, at: usize, frames: usize, rate: f32) {
        let voices = self
            .voices
            .iter()
            .rposition(Voice::sounding)
            .map_or(0, |at| at + 1);
        let glide = self.config.glide;
        let config = self.config;

        for frame in at..at.saturating_add(frames) {
            let mut sum = 0.0;

            for index in 0..voices {
                let gain = {
                    let Some(voice) = self.voices.get_mut(index) else {
                        continue;
                    };

                    if !voice.sounding() {
                        continue;
                    }

                    voice.hz += (voice.target - voice.hz) * glide;

                    let gain = voice.envelope(&config) * voice.velocity;

                    // **A rate the pitch has gone out of reach of mutes the
                    // voice where it stands.** The envelope is advanced either
                    // way, so a key let go of while muted still finishes its
                    // release and gives its voice back, and a rate that goes up
                    // again finds the note still there.
                    if config.carries(voice.hz) { gain } else { 0.0 }
                };

                if gain <= 0.0 {
                    continue;
                }

                sum += self.oscillator(index, rate) * gain;
            }

            // **One filter over the sum and not one per voice.** The cutoff is
            // a setting and never an envelope, so the filter is time-invariant
            // between reconfigures and filtering the sum is the same arithmetic
            // as filtering each voice - at a thirty-second of the cost.
            let out = self.filter.process(&config.cutoff, sum);

            if let Some(slot) = self.wet.get_mut(frame) {
                *slot = out;
            }
        }
    }
}

/// How much of the way to its end one sample of a stage covers. A stage of no
/// time at all arrives in one sample rather than dividing by zero.
#[inline]
fn stage_step(ms: f32, rate: f32) -> f32 {
    let samples = rate * (ms / 1000.0);

    if !samples.is_finite() || samples <= 1.0 {
        return 1.0;
    }

    1.0 / samples
}

impl Plugin for Synth {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Synth, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Synth, settings, index);

        let rate = ctx.rate;
        let sustain = (get(param::SUSTAIN) * 0.01).clamp(0.0, 1.0);

        self.config = Config {
            waveform: get_i64(param::WAVEFORM).max(0) as usize,
            voices: param::voices(get_i64(param::VOICES)),
            attack: stage_step(get(param::ATTACK), rate),
            // Decay falls to the sustain rather than to nothing, so what one
            // sample of it covers is a share of the distance it has to travel:
            // a decay to a sustain of most of the scale is a short way to go,
            // and a decay dialled to the same time has to take as long either
            // way. Release is not scaled, because where it starts from is
            // wherever the key was let go of and not a setting.
            decay: stage_step(get(param::DECAY), rate) * (1.0 - sustain).max(ENVELOPE_FLOOR),
            sustain,
            release: stage_step(get(param::RELEASE), rate),
            release_frames: tail_frames(get(param::RELEASE) / 1000.0, rate),
            cutoff: dsp::Coeffs::low_pass(rate, get(param::CUTOFF), get(param::RESONANCE)),
            transpose: (get_i64(param::OCTAVE) * 12) as f32 + get(param::DETUNE) / 100.0,
            glide: stage_step(get(param::GLIDE), rate),
            // A rate of nothing, or of NaN, leaves every comparison against
            // this false, which is the answer a graph carrying no samples
            // deserves.
            nyquist: rate * 0.5,
            level: dsp::from_db(get(param::LEVEL)),
        };

        // A reduced pool stops accepting strikes there, but still owes the
        // sounding voices their releases. Rendering and tail accounting walk
        // those voices until their envelopes finish.
        for voice in self.voices.iter_mut().skip(self.config.voices) {
            voice.release();
        }
    }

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

        self.wet.clear();
        self.wet.resize(frames, 0.0);

        // **The event pass, which decides where the audio pass is cut.** A
        // message is placed in the block, so the block is rendered up to it,
        // taken, and rendered on - once through, in order, with no queue of its
        // own and nothing to allocate.
        let mut cursor = 0usize;

        for event in aux.notes().iter() {
            let at = (event.offset as usize).min(frames);

            if at > cursor {
                self.render(cursor, at - cursor, ctx.rate);
                cursor = at;
            }

            self.observe(event.data);
        }

        self.render(cursor, frames.saturating_sub(cursor), ctx.rate);

        let level = self.config.level;

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        // **Added and not mixed.** A synthesizer plays alongside what the bus is
        // already carrying, exactly as a second source routed in would; a
        // generator replaces it, and that is what a generator's `mix` is for.
        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for sample in block.iter() {
                input_peak = input_peak.max(sample.abs());
            }

            crate::audio_math::add_ramp(block, &self.wet, level, level);

            for sample in block.iter() {
                output_peak = output_peak.max(sample.abs());
            }
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    /// **What a synthesizer owes is a state and not a setting.** A reverb's
    /// tail is its decay however long it has been silent; a synthesizer with
    /// nothing sounding owes nothing at all, and with a chord down owes the
    /// release the merge is about to ask for. So this is asked of the pool
    /// rather than read off the configuration alone.
    ///
    /// **Floored at a frame, because the release has to be heard to happen.**
    /// The note-offs a route falling away generates arrive in the first block
    /// the tail buys; a release dialled to nothing would buy no block, and the
    /// voices would be left held with no key anywhere to let go of.
    fn tail(&self) -> usize {
        if !self.voices.iter().any(Voice::sounding) {
            return 0;
        }

        self.config.release_frames.max(1)
    }

    fn panic(&mut self) {
        // Unlike ordinary note-offs, emergency stop does not wait for the
        // release envelope. Clearing the instrument's filter prevents its
        // residual samples from sounding after every voice has stopped.
        self.reset();
    }

    fn reset(&mut self) {
        self.voices = [Voice::default(); param::MAX_VOICES];
        self.noise = Noise::new();
        self.filter.reset();
        self.last_hz = None;
        self.struck = 0;
    }
}

/// The messages a plugin is handed, which the chain borrows off its host. Only
/// the mixer can build one from a real merge, so this is how the plugin's own
/// tests strike a note.
#[cfg(test)]
fn messages(events: &[(u32, &[u8])]) -> crate::mixer::Events {
    let mut out = crate::mixer::Events::default();

    for &(offset, data) in events {
        out.push(crate::mixer::Event {
            offset,
            kind: crate::mixer::MIDI_1_0,
            data,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::generator as wave;
    use dsp::descriptor::synth as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, Stage, Synth, messages};
    use crate::plugins::Messages;

    const RATE: f32 = 48_000.0;
    const FRAMES: usize = 512;

    /// Below this nothing is audible at any level a desk runs at, which is what
    /// "silent" means once a filter has rung: the low pass keeps decaying long
    /// after the voice that drove it went idle, and the cycle's own denormal
    /// flush is what finally takes the last of it.
    const INAUDIBLE: f32 = 1e-6;

    /// Settings for the synthesizer, starting from every descriptor default.
    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Synth);
        let mut settings = BTreeMap::new();

        for (index, desc) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| *value)
                .unwrap_or_else(|| desc.default_f32());

            settings.insert(
                desc.key.parse::<ConfigKey>().expect("a descriptor key"),
                desc.encode(value),
            );
        }

        settings
    }

    /// A synthesizer configured from `overrides`, at the test rate.
    fn synth(overrides: &[(usize, f32)]) -> (Synth, Ctx) {
        synth_at(RATE, overrides)
    }

    /// The same, at a rate the test names, which is what a Nyquist question has
    /// to be asked at more than one of.
    fn synth_at(rate: f32, overrides: &[(usize, f32)]) -> (Synth, Ctx) {
        let ctx = Ctx {
            rate,
            frames: FRAMES,
        };

        let mut synth = Synth::default();
        synth.reconfigure(&settings(overrides), &ctx);

        (synth, ctx)
    }

    /// Run one block through `synth` with `events` placed in it, answering the
    /// peak of what came out.
    fn block(synth: &mut Synth, ctx: &Ctx, events: &[(u32, &[u8])]) -> f32 {
        samples(synth, ctx, events)
            .iter()
            .fold(0.0f32, |peak, s| peak.max(s.abs()))
    }

    fn samples(synth: &mut Synth, ctx: &Ctx, events: &[(u32, &[u8])]) -> Vec<f32> {
        let held = messages(events);
        let aux = Aux::default().with_notes(Messages::new(&held));

        let mut left = vec![0.0f32; ctx.frames];
        let mut blocks = Blocks::new([left.as_mut_slice()].into_iter());

        synth.process(
            &mut blocks,
            &aux,
            &mut Outs::default(),
            ctx,
            &mut Levels::default(),
        );

        drop(blocks);

        left
    }

    /// The furthest apart two runs got, which is what says two blocks are the
    /// same one without printing a thousand samples to say it.
    fn worst(left: &[f32], right: &[f32]) -> f32 {
        assert_eq!(left.len(), right.len(), "two runs of different lengths");

        left.iter()
            .zip(right)
            .fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()))
    }

    /// How many voices of the pool are making anything.
    fn sounding(synth: &Synth) -> usize {
        synth
            .voices
            .iter()
            .filter(|v| v.stage != Stage::Idle)
            .count()
    }

    /// **Nothing at all comes out until a note does.** The whole of what
    /// `Source::Notes` claims, at the one end that can be measured.
    #[test]
    fn a_synthesizer_with_no_notes_is_silent() {
        let (mut synth, ctx) = synth(&[]);

        assert_eq!(block(&mut synth, &ctx, &[]), 0.0);
        assert_eq!(sounding(&synth), 0);
    }

    /// A note struck makes a sound, and the sound stops once it is let go of
    /// and its release has run out.
    #[test]
    fn a_note_sounds_and_a_release_ends_it() {
        let (mut synth, ctx) = synth(&[(param::RELEASE, 1.0)]);

        assert!(block(&mut synth, &ctx, &[(0, &[0x90, 60, 100])]) > 0.0);
        assert_eq!(sounding(&synth), 1);

        block(&mut synth, &ctx, &[(0, &[0x80, 60, 0])]);

        assert_eq!(sounding(&synth), 0, "the note was left sounding");
        assert!(block(&mut synth, &ctx, &[]) < INAUDIBLE);
    }

    /// **A note-on at zero velocity is a release**, which is how a great many
    /// keyboards let go of a key. Read as a strike it would leave every note
    /// ever played sounding.
    #[test]
    fn a_note_on_at_no_velocity_releases() {
        let (mut synth, ctx) = synth(&[(param::RELEASE, 1.0)]);

        block(&mut synth, &ctx, &[(0, &[0x90, 60, 100])]);
        assert_eq!(sounding(&synth), 1);

        block(&mut synth, &ctx, &[(0, &[0x90, 60, 0])]);
        assert_eq!(sounding(&synth), 0);
    }

    /// A chord inside the pool takes a voice per note and no more.
    #[test]
    fn a_chord_takes_one_voice_a_note() {
        let (mut synth, ctx) = synth(&[]);

        block(
            &mut synth,
            &ctx,
            &[
                (0, &[0x90, 60, 100]),
                (0, &[0x90, 64, 100]),
                (0, &[0x90, 67, 100]),
            ],
        );

        assert_eq!(sounding(&synth), 3);
    }

    /// **A pool that is full steals its oldest voice.** The defined answer, and
    /// the one a person can hear: the note just played sounds, and the one that
    /// made way for it does not. Refusing the strike instead would drop the top
    /// of a chord, which is the note being listened for.
    #[test]
    fn a_note_past_the_pool_takes_the_oldest_voice() {
        let (mut synth, ctx) = synth(&[(param::VOICES, 2.0)]);

        block(
            &mut synth,
            &ctx,
            &[(0, &[0x90, 60, 100]), (0, &[0x90, 64, 100])],
        );

        assert_eq!(sounding(&synth), 2);

        block(&mut synth, &ctx, &[(0, &[0x90, 67, 100])]);

        assert_eq!(
            sounding(&synth),
            2,
            "the pool grew past what it was sized to"
        );

        let notes = synth
            .voices
            .iter()
            .filter(|v| v.stage != Stage::Idle)
            .map(|v| v.note)
            .collect::<Vec<_>>();

        assert!(
            notes.contains(&67),
            "the note that was played did not sound"
        );
        assert!(
            !notes.contains(&60),
            "the oldest voice was not the one taken"
        );
    }

    /// **A voice count is honoured however many voices the pool holds.** The
    /// array is always `MAX_VOICES` long, so a count that was read but never
    /// applied would look exactly like this test passing for the wrong reason -
    /// which is why the assertion is on what sounds and not on the array.
    #[test]
    fn only_as_many_voices_as_the_count_allows_ever_sound() {
        let (mut synth, ctx) = synth(&[(param::VOICES, 1.0)]);

        block(
            &mut synth,
            &ctx,
            &[
                (0, &[0x90, 60, 100]),
                (0, &[0x90, 64, 100]),
                (0, &[0x90, 67, 100]),
            ],
        );

        assert_eq!(sounding(&synth), 1);
    }

    #[test]
    fn lowering_polyphony_sounds_like_releasing_the_removed_voice() {
        let config = |voices| {
            settings(&[
                (param::VOICES, voices),
                (param::ATTACK, 1.0),
                (param::DECAY, 1.0),
                (param::SUSTAIN, 100.0),
                (param::RELEASE, 100.0),
            ])
        };
        let ctx = Ctx {
            rate: RATE,
            frames: FRAMES,
        };
        let mut reduced = Synth::default();
        let mut released = Synth::default();
        for synth in [&mut reduced, &mut released] {
            synth.reconfigure(&config(2.0), &ctx);
            block(synth, &ctx, &[(0, &[0x90, 60, 100]), (0, &[0x90, 67, 100])]);
            block(synth, &ctx, &[(0, &[0x80, 60, 0])]);
            for _ in 0..12 {
                block(synth, &ctx, &[]);
            }
            assert_eq!(synth.voices[0].stage, Stage::Idle);
            assert_eq!(synth.voices[1].stage, Stage::Sustain);
        }

        reduced.reconfigure(&config(1.0), &ctx);
        assert_eq!(reduced.voices[1].stage, Stage::Release);
        assert!(!reduced.voices[1].held);
        assert!(
            reduced.tail() >= RATE as usize / 10,
            "the retiring voice still owes its release"
        );
        let actual = samples(&mut reduced, &ctx, &[]);
        let expected = samples(&mut released, &ctx, &[(0, &[0x80, 67, 0])]);
        assert!(actual.iter().any(|sample| sample.abs() > INAUDIBLE));
        assert_eq!(
            actual, expected,
            "lowering the count spliced the signal instead of releasing it"
        );

        for count in [1.0, 1.0, 2.0] {
            reduced.reconfigure(&config(count), &ctx);
            assert_eq!(
                samples(&mut reduced, &ctx, &[]),
                samples(&mut released, &ctx, &[]),
                "reconfiguring or widening restarted a retiring voice"
            );
        }
        for _ in 0..12 {
            block(&mut reduced, &ctx, &[]);
        }
        assert_eq!(sounding(&reduced), 0);
        assert_eq!(reduced.tail(), 0);
        assert!(block(&mut reduced, &ctx, &[]) < INAUDIBLE);
    }

    #[test]
    fn new_notes_cannot_restrike_or_steal_voices_outside_the_reduced_pool() {
        let config = |voices| settings(&[(param::VOICES, voices), (param::RELEASE, 100.0)]);
        let (mut synth, ctx) = synth(&[(param::VOICES, 3.0), (param::RELEASE, 100.0)]);
        block(
            &mut synth,
            &ctx,
            &[
                (0, &[0x90, 60, 100]),
                (0, &[0x90, 64, 100]),
                (0, &[0x90, 67, 100]),
            ],
        );
        let retired = [
            (synth.voices[1].note, synth.voices[1].age),
            (synth.voices[2].note, synth.voices[2].age),
        ];
        synth.reconfigure(&config(1.0), &ctx);

        for note in [64, 67, 72] {
            assert!(block(&mut synth, &ctx, &[(0, &[0x90, note, 100])]) > INAUDIBLE);
            assert_eq!(synth.voices[0].note, note);
            assert!(synth.voices[0].held);
            for (voice, &(note, age)) in synth.voices[1..3].iter().zip(&retired) {
                assert_eq!((voice.note, voice.age), (note, age));
                assert!(!voice.held, "a new strike reached a retiring voice");
                assert_eq!(voice.stage, Stage::Release);
            }
        }

        for _ in 0..12 {
            block(&mut synth, &ctx, &[]);
        }
        assert_eq!(sounding(&synth), 1);
        synth.reconfigure(&config(3.0), &ctx);
        block(&mut synth, &ctx, &[]);
        assert_eq!(
            sounding(&synth),
            1,
            "widening revived notes whose releases had ended"
        );
    }

    /// **A panic controller releases everything.** A note left on with nothing
    /// on screen holding it is the worst kind of stuck: there is no key to let
    /// go of.
    #[test]
    fn a_panic_controller_lets_go_of_every_note() {
        let (mut synth, ctx) = synth(&[(param::RELEASE, 1.0)]);

        block(
            &mut synth,
            &ctx,
            &[(0, &[0x90, 60, 100]), (0, &[0x90, 64, 100])],
        );

        assert_eq!(sounding(&synth), 2);

        block(&mut synth, &ctx, &[(0, &[0xb0, 123, 0])]);

        assert_eq!(sounding(&synth), 0);
    }

    /// **A message is placed, and where it is placed is where it sounds.** A
    /// synthesizer that took every message at the top of the block would put a
    /// note up to a buffer early, which is the whole of what a sample-accurate
    /// event offset is for.
    #[test]
    fn a_note_placed_late_in_a_block_sounds_only_from_there() {
        let (mut synth, ctx) = synth(&[]);

        let held = messages(&[(384, &[0x90, 60, 100])]);
        let aux = Aux::default().with_notes(Messages::new(&held));

        let mut left = vec![0.0f32; FRAMES];
        let mut blocks = Blocks::new([left.as_mut_slice()].into_iter());

        synth.process(
            &mut blocks,
            &aux,
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );

        drop(blocks);

        let before = left[..384].iter().fold(0.0f32, |p, s| p.max(s.abs()));
        let after = left[384..].iter().fold(0.0f32, |p, s| p.max(s.abs()));

        assert_eq!(before, 0.0, "the note sounded before it was played");
        assert!(after > 0.0, "the note did not sound where it was played");
    }

    /// **What a synthesizer makes is added to what the strip carries.** A bus
    /// with a microphone on it and a synthesizer in its chain is both, and a
    /// plugin that replaced the block would take the microphone away.
    #[test]
    fn a_synthesizer_adds_to_the_signal_it_was_handed() {
        let (mut synth, ctx) = synth(&[]);

        let held = messages(&[]);
        let aux = Aux::default().with_notes(Messages::new(&held));

        let mut left = vec![0.5f32; FRAMES];
        let mut blocks = Blocks::new([left.as_mut_slice()].into_iter());

        synth.process(
            &mut blocks,
            &aux,
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );

        drop(blocks);

        assert!(
            left.iter().all(|&s| s == 0.5),
            "a silent synthesizer changed the signal it was handed"
        );
    }

    /// **A pitch over the sample rate no longer reaches the oscillator, so what
    /// is worth asserting is the fastest phase a strike can still reach.**
    /// This test used to strike note 108 with the octave up, where the phase
    /// increment passed one and `.fract()` wrapped nothing: saw, the descriptor
    /// default, was measured at -7.9e4 after a thousand samples and still
    /// growing. `Config::carries` refuses that strike now, so the old bound
    /// measured a flat zero and held for the wrong reason - and three tests
    /// either side of this one already assert the refusal itself.
    ///
    /// What is left unasserted is the other end of the same rule: the loudest
    /// increment `carries` lets through, which is just under a half and is
    /// where `poly_blep`'s `(t - 1) / increment` is at its largest. Note 88 at
    /// 44.1k and note 90 at 48k, both with the octave at its limit, come to
    /// 0.478 and 0.493 of a cycle a sample; the note above each is refused,
    /// which is what pins this to the boundary rather than near it.
    ///
    /// Held there, all four tonal waveforms settle within a block and stay put:
    /// saw reads 0.0518 at 44.1k and 0.00146 at 48k, and no block after the
    /// strike is louder than the strike. Steady is the whole of it - a phase
    /// that failed to wrap did not go out of scale on the first block either,
    /// it grew.
    #[test]
    fn the_highest_pitch_that_still_sounds_never_runs_away() {
        let held = |waveform: usize| {
            [
                (param::WAVEFORM, waveform as f32),
                (param::ATTACK, 0.0),
                (param::DECAY, 0.0),
                (param::SUSTAIN, 100.0),
                (param::LEVEL, 0.0),
                (param::OCTAVE, param::MAX_OCTAVES as f32),
            ]
        };

        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            for waveform in [wave::SINE, wave::TRIANGLE, wave::SAW, wave::SQUARE] {
                let top = (0u8..=127).rev().find(|&note| {
                    let (mut synth, ctx) = synth_at(rate, &held(waveform));
                    block(&mut synth, &ctx, &[(0, &[0x90, note, 127])]) > 0.0
                });

                let Some(note) = top else {
                    panic!("at {rate} waveform {waveform} sounded at no pitch at all");
                };

                let (mut above, ctx) = synth_at(rate, &held(waveform));
                let over = block(&mut above, &ctx, &[(0, &[0x90, note + 1, 127])]);

                assert_eq!(
                    over, 0.0,
                    "at {rate} waveform {waveform} note {note} is not the top \
                     one: the note above it sounded at {over}"
                );

                let (mut synth, ctx) = synth_at(rate, &held(waveform));
                let struck = block(&mut synth, &ctx, &[(0, &[0x90, note, 127])]);

                assert!(
                    struck > 0.0,
                    "at {rate} waveform {waveform} note {note} did not sound"
                );

                for _ in 0..40 {
                    let seen = samples(&mut synth, &ctx, &[]);

                    assert!(
                        seen.iter().all(|s| s.is_finite()),
                        "at {rate} waveform {waveform} note {note} left the \
                         numbers behind entirely"
                    );

                    let peak = seen.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));

                    assert!(
                        peak <= 1.0,
                        "at {rate} waveform {waveform} note {note} reached \
                         {peak}, which is outside the scale a strip can take"
                    );

                    assert!(
                        peak <= struck,
                        "at {rate} waveform {waveform} note {note} grew from \
                         {struck} to {peak} while it was held"
                    );
                }
            }
        }
    }

    /// **The corner correction grows with pitch, so it is worth knowing where
    /// it stops growing.** It comes to four increments of a third at the corner
    /// itself, and the increment runs up to a half before the Nyquist rule
    /// refuses the note outright - so there is a stretch near the top of the
    /// range where the correction is a sizeable share of the wave, and the
    /// question of whether it can push one out of the scale is a real one.
    ///
    /// Measured, and it cannot. At 44.1k the peak falls away as the pitch
    /// climbs, from 0.983 at the bottom of the sweep to 0.288 at the last note
    /// that sounds at all, and never reaches the top of the scale anywhere in
    /// between. Which is what band-limiting should look like: the corner is what
    /// the height was made of, and rounding it takes some of the height along.
    ///
    /// **The fall is not asserted step by step, because it is not monotone.**
    /// Where the samples happen to land either side of a corner moves the peak
    /// of a single block by a few thousandths, and one note in this sweep does
    /// read higher than the note below it. What is asserted is the scale, and
    /// the size of the drop across the range.
    #[test]
    fn a_band_limited_triangle_never_leaves_the_scale() {
        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            let mut peaks = Vec::new();

            for note in 60u8..=127 {
                let (mut synth, ctx) = synth_at(
                    rate,
                    &[
                        (param::WAVEFORM, wave::TRIANGLE as f32),
                        (param::ATTACK, 0.0),
                        (param::DECAY, 0.0),
                        (param::SUSTAIN, 100.0),
                        (param::LEVEL, 0.0),
                        (param::OCTAVE, 1.0),
                    ],
                );

                block(&mut synth, &ctx, &[(0, &[0x90, note, 127])]);

                let seen = block(&mut synth, &ctx, &[]);

                assert!(
                    seen <= 1.0,
                    "at {rate} note {note} reached {seen}, which is outside the \
                     scale a strip can take"
                );

                peaks.push(seen);
            }

            let low = peaks.first().copied().unwrap_or_default();
            let high = peaks.get(60).copied().unwrap_or_default();

            assert!(
                high < low * 0.75,
                "at {rate} the top of the sweep peaked at {high} against {low} \
                 at the bottom, so the corner is not being rounded off at all"
            );
        }
    }

    /// **A note the sample rate cannot reproduce does not sound at all.** Note
    /// 127 an octave up is 25087.7 hz, and 44.1k carries 22050 of them; what
    /// used to come out was that note folded down to 19012 hz, which is a pitch
    /// nobody played and one that walks *down* as the key walks up.
    ///
    /// The strike is refused rather than muted, so it costs no voice either.
    #[test]
    fn a_pitch_the_rate_cannot_carry_never_takes_a_voice() {
        let (mut synth, ctx) = synth_at(44_100.0, &[(param::OCTAVE, 1.0)]);

        let peak = block(&mut synth, &ctx, &[(0, &[0x90, 127, 100])]);

        assert_eq!(peak, 0.0, "a pitch over Nyquist sounded at {peak}");
        assert_eq!(sounding(&synth), 0, "a pitch over Nyquist took a voice");
    }

    /// **Where the limit falls moves with the sample rate.** The same note and
    /// the same octave: silent at 44.1k and at 48k, and sounding at 96k, where
    /// 25087.7 hz is well inside the 48000 the rate carries. A test at one rate
    /// would prove the note silent and say nothing about why.
    #[test]
    fn where_a_pitch_falls_silent_moves_with_the_sample_rate() {
        let struck = |rate: f32| {
            let (mut synth, ctx) = synth_at(rate, &[(param::OCTAVE, 1.0)]);
            block(&mut synth, &ctx, &[(0, &[0x90, 127, 100])])
        };

        assert_eq!(struck(44_100.0), 0.0, "25087.7 hz sounded at 44.1k");
        assert_eq!(struck(48_000.0), 0.0, "25087.7 hz sounded at 48k");

        let high = struck(96_000.0);

        assert!(high > 0.0, "25087.7 hz did not sound at 96k, where it fits");
    }

    /// **A note already sounding when the rate changes is muted where it
    /// stands, not dropped.** The key is still down and the pitch has not
    /// changed; what changed is what the graph can carry. So the voice goes
    /// quiet, keeps running its envelope, and sounds again if the rate comes
    /// back - which is the same rule read at the other end, and the opposite of
    /// a strike, which is refused outright because there is nothing to keep.
    ///
    /// `Slot::advance` in `chain.rs` reconfigures on any rate change before the
    /// next `process`, so this is the sequence a real rate change produces.
    #[test]
    fn a_rate_change_mutes_a_held_note_and_gives_it_back() {
        let overrides = [(param::OCTAVE, 1.0)];
        let (mut synth, high) = synth_at(96_000.0, &overrides);

        assert!(
            block(&mut synth, &high, &[(0, &[0x90, 127, 100])]) > 0.0,
            "the note did not sound at the rate that carries it"
        );

        let low = Ctx {
            rate: 44_100.0,
            frames: FRAMES,
        };

        synth.reconfigure(&settings(&overrides), &low);

        // The low pass rings on for a block after the voice driving it stops,
        // so silence is what is left once it has.
        block(&mut synth, &low, &[]);

        assert!(
            block(&mut synth, &low, &[]) < INAUDIBLE,
            "a held note the new rate cannot carry went on sounding"
        );

        assert_eq!(
            sounding(&synth),
            1,
            "a rate change threw away a key that is still held"
        );

        synth.reconfigure(&settings(&overrides), &high);

        assert!(
            block(&mut synth, &high, &[]) > 0.0,
            "the rate came back and the held note did not"
        );
    }

    /// **A pitch that cannot sound must not steal one that can, and must not
    /// leave a trace of any other kind.** One voice in the pool and a note held
    /// on it, against the same synthesizer struck over Nyquist on top: the two
    /// have to put out the same samples, because the second strike is one the
    /// rate cannot make and there is nothing else it may do instead.
    ///
    /// Refusing the strike at the pool is what buys this. Muting it in the
    /// render alone would have let it take the voice first, and what came out
    /// would have been silence where the held note was.
    #[test]
    fn an_unplayable_pitch_steals_nothing() {
        let overrides = [(param::OCTAVE, 1.0), (param::VOICES, 1.0)];
        let (mut synth, ctx) = synth_at(44_100.0, &overrides);
        let (mut alone, _) = synth_at(44_100.0, &overrides);

        let held = block(&mut synth, &ctx, &[(0, &[0x90, 60, 100])]);
        block(&mut alone, &ctx, &[(0, &[0x90, 60, 100])]);

        assert!(held > 0.0, "the note that fits did not sound");

        let struck = samples(&mut synth, &ctx, &[(0, &[0x90, 127, 100])]);
        let untouched = samples(&mut alone, &ctx, &[]);
        let drift = worst(&struck, &untouched);

        assert_eq!(
            drift, 0.0,
            "an unplayable strike moved the held note's samples by {drift}"
        );

        assert_eq!(sounding(&synth), 1);
        assert_eq!(
            synth.voices[0].note, 60,
            "an unplayable strike took the voice the held note was on"
        );
    }

    /// **Noise has no pitch, so no rate can put it out of reach.** White at the
    /// top of the keyboard with the octave at its limit is the same white it is
    /// anywhere else; a Nyquist test that read `hz` without asking what the
    /// waveform is would have silenced it.
    #[test]
    fn noise_is_never_refused_for_its_pitch() {
        let (mut synth, ctx) = synth_at(
            44_100.0,
            &[
                (param::WAVEFORM, wave::WHITE as f32),
                (param::OCTAVE, param::MAX_OCTAVES as f32),
            ],
        );

        assert!(
            block(&mut synth, &ctx, &[(0, &[0x90, 127, 100])]) > 0.0,
            "noise was silenced for a pitch it does not have"
        );

        assert_eq!(sounding(&synth), 1);
    }

    /// A reset leaves nothing sounding, which is what a plugin taken out of
    /// circuit and put back has to look like.
    #[test]
    fn a_reset_lets_go_of_everything() {
        let (mut synth, ctx) = synth(&[]);

        block(&mut synth, &ctx, &[(0, &[0x90, 60, 100])]);
        assert_eq!(sounding(&synth), 1);

        synth.reset();

        assert_eq!(sounding(&synth), 0);
        assert!(block(&mut synth, &ctx, &[]) < INAUDIBLE);
    }

    /// **Bytes no working controller sends reach this**, because nothing
    /// upstream filters them: livemix routes what arrived. What is asserted is
    /// that none of it panics and that none of it leaves a voice on.
    #[test]
    fn arbitrary_bytes_neither_panic_nor_leave_a_note_on() {
        let (mut synth, ctx) = synth(&[]);

        for byte in 0u8..=255 {
            block(&mut synth, &ctx, &[(0, &[byte, byte, byte])]);
            block(&mut synth, &ctx, &[(0, &[byte])]);
            block(&mut synth, &ctx, &[(0, &[])]);
        }

        block(&mut synth, &ctx, &[(0, &[0xb0, 120, 0])]);

        for _ in 0..64 {
            block(&mut synth, &ctx, &[]);
        }

        assert_eq!(sounding(&synth), 0);
    }
}
