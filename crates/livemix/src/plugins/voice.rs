//! A voice changer: one plugin whose character is a preset.
//!
//! Every voice is a preset over the same machinery rather than a code path of
//! its own, which is what lets one slot in a chain change character instead of
//! seven slots sitting there with six bypassed. The ratios and corner
//! frequencies come from AndroidMic's `postprocessing.rs`, where somebody tuned
//! them by ear; what is written here is the structure, not the arithmetic.

use std::collections::BTreeMap;

use api::{MAX_CHANNELS, PluginKind, Value};
use dsp::biquad::{Biquad, Coeffs, Pass};
use dsp::descriptor::voice as param;

use super::delay_line::MAX_RATE;
use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting, setting_i64};

/// The window a pitch shifter crossfades over. Long enough that a voice keeps
/// its body, short enough that the doubling it makes reads as character rather
/// than as an echo.
const WINDOW_MS: f32 = 40.0;

/// The longest delay the flanger sweeps to.
const FLANGE_MS: f32 = 12.0;

/// How long the wet path takes to fall to silence and come back when the voice
/// is changed. Long enough not to click, short enough to feel like a switch.
const SWAP_MS: f32 = 12.0;

/// How many all-pass stages the phaser sweeps. Four is the usual number: enough
/// notches to be heard as movement rather than as a filter.
const PHASER_STAGES: usize = 4;

/// Samples of memory for a per-sample ring buffer holding `ms` at the fastest
/// rate the mixer runs at. Sized once so that neither a voice nor a rate change
/// can allocate on the audio thread.
fn memory_for(ms: f32) -> usize {
    ((MAX_RATE * (ms / 1000.0)).ceil() as usize).max(1)
}

/// Everything decoded from the voice changer's parameters.
#[derive(Debug, Clone, Copy)]
struct Config {
    voice: usize,
    amount: f32,
    mix: f32,
    gain: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            voice: param::CHIPMUNK,
            amount: 0.5,
            mix: 1.0,
            gain: 1.0,
        }
    }
}

/// `a` at nothing, `b` at everything.
#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A soft clip that costs a divide rather than a transcendental, which is what a
/// drive on the audio thread is worth.
#[inline]
fn saturate(sample: f32) -> f32 {
    sample / (1.0 + sample.abs())
}

/// **A pitch shifter, as a delay line read at a phase that moves.** Two taps a
/// half-window apart, each under a triangle envelope, so that the read wrapping
/// past the write is crossfaded rather than heard. The artefacts are the
/// well-known ones for this construction and are part of the character.
struct Shifter {
    buffer: Vec<f32>,
    write: usize,
    phase: f32,
}

impl Shifter {
    fn new() -> Self {
        Self {
            buffer: vec![0.0; memory_for(WINDOW_MS) * 2],
            write: 0,
            phase: 0.0,
        }
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
    }

    /// One sample in, one out, at `ratio` times the pitch. `window` is in
    /// samples and never exceeds half the buffer, which is what keeps the read
    /// behind the write.
    fn process(&mut self, input: f32, ratio: f32, window: f32) -> f32 {
        let len = self.buffer.len();

        if len == 0 || window < 1.0 {
            return input;
        }

        if let Some(slot) = self.buffer.get_mut(self.write) {
            *slot = input;
        }

        self.phase += 1.0 - ratio;

        if self.phase >= window {
            self.phase -= window;
        }

        if self.phase < 0.0 {
            self.phase += window;
        }

        let first = self.phase;
        let mut second = self.phase + window * 0.5;

        if second >= window {
            second -= window;
        }

        let out = self.read(first) * envelope(first, window)
            + self.read(second) * envelope(second, window);

        self.write = (self.write + 1) % len;
        out
    }

    /// The sample `delay` behind the write head, interpolated between the two
    /// it falls between.
    fn read(&self, delay: f32) -> f32 {
        let len = self.buffer.len();

        if len == 0 {
            return 0.0;
        }

        let mut at = self.write as f32 - delay;
        let span = len as f32;

        while at < 0.0 {
            at += span;
        }

        while at >= span {
            at -= span;
        }

        let index = at.floor() as usize;
        let fraction = at - index as f32;

        let first = self.buffer.get(index).copied().unwrap_or(0.0);
        let second = self.buffer.get((index + 1) % len).copied().unwrap_or(0.0);

        first + fraction * (second - first)
    }
}

/// The triangle one tap fades under, so that two taps a half-window apart sum
/// to unity wherever they are read.
#[inline]
fn envelope(phase: f32, window: f32) -> f32 {
    let half = window * 0.5;

    if half <= 0.0 {
        return 0.0;
    }

    if phase < half {
        phase / half
    } else {
        1.0 - (phase - half) / half
    }
}

/// A modulated short delay with feedback, which is a flanger.
struct Flange {
    buffer: Vec<f32>,
    write: usize,
}

impl Flange {
    fn new() -> Self {
        Self {
            buffer: vec![0.0; memory_for(FLANGE_MS) + 2],
            write: 0,
        }
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
    }

    fn process(&mut self, input: f32, delay: f32, feedback: f32) -> f32 {
        let len = self.buffer.len();

        if len == 0 {
            return input;
        }

        let delay = delay.clamp(1.0, (len - 2) as f32);

        let mut at = self.write as f32 - delay;
        let span = len as f32;

        while at < 0.0 {
            at += span;
        }

        let index = at.floor() as usize % len;
        let fraction = at - at.floor();

        let first = self.buffer.get(index).copied().unwrap_or(0.0);
        let second = self.buffer.get((index + 1) % len).copied().unwrap_or(0.0);
        let delayed = first + fraction * (second - first);

        if let Some(slot) = self.buffer.get_mut(self.write) {
            *slot = input + delayed * feedback;
        }

        self.write = (self.write + 1) % len;
        delayed
    }
}

/// One first-order all-pass, which passes everything and turns the phase. A
/// chain of them swept by an oscillator is a phaser.
#[derive(Default, Clone, Copy)]
struct AllPass {
    x1: f32,
    y1: f32,
}

impl AllPass {
    #[inline]
    fn process(&mut self, input: f32, coeff: f32) -> f32 {
        let out = coeff * input + self.x1 - coeff * self.y1;
        self.x1 = input;
        self.y1 = out;
        out
    }

    fn clear(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
}

/// The coefficient an all-pass turns about `freq`.
#[inline]
fn allpass_coeff(freq: f32, rate: f32) -> f32 {
    if rate <= 0.0 {
        return 0.0;
    }

    let tan = (core::f32::consts::PI * (freq / rate).clamp(0.0001, 0.49)).tan();
    (tan - 1.0) / (tan + 1.0)
}

/// Everything one channel carries, since a voice is a filter state and two
/// channels cannot share one.
struct Channel {
    shifter: Shifter,
    flange: Flange,
    stages: [AllPass; PHASER_STAGES],
    feedback: f32,
    high: Biquad,
    low: Biquad,
}

impl Channel {
    fn new() -> Self {
        Self {
            shifter: Shifter::new(),
            flange: Flange::new(),
            stages: [AllPass::default(); PHASER_STAGES],
            feedback: 0.0,
            high: Biquad::default(),
            low: Biquad::default(),
        }
    }

    fn clear(&mut self) {
        self.shifter.clear();
        self.flange.clear();

        for stage in &mut self.stages {
            stage.clear();
        }

        self.feedback = 0.0;
        self.high.reset();
        self.low.reset();
    }
}

/// **What the wet path is doing about a voice that changed.** A voice is a
/// different signal path, so taking up a new one is a dip rather than a splice:
/// the wet output falls to silence, the paths are cleared and the new voice
/// adopted, and it rises again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Swap {
    Settled,
    Falling(usize),
    Rising,
}

pub(crate) struct Voice {
    config: Config,
    /// The voice actually being processed, which lags [`Config::voice`] by the
    /// fall of a swap.
    playing: usize,
    swap: Swap,
    fade: f32,
    channels: [Channel; MAX_CHANNELS],
    carrier: f32,
    sweep: f32,
    applied_dry: f32,
    applied_wet: f32,
}

impl Default for Voice {
    fn default() -> Self {
        let config = Config::default();

        Self {
            config,
            playing: config.voice,
            swap: Swap::Settled,
            fade: 1.0,
            channels: std::array::from_fn(|_| Channel::new()),
            carrier: 0.0,
            sweep: 0.0,
            applied_dry: 0.0,
            applied_wet: 0.0,
        }
    }
}

impl Voice {
    /// The pitch a voice asks for, where it asks for one at all.
    fn ratio(&self) -> f32 {
        let amount = self.config.amount;

        match self.playing {
            param::CHIPMUNK => lerp(1.2, 2.0, amount),
            param::GIANT => lerp(1.0, 0.5, amount),
            param::DEMON => lerp(0.9, 0.65, amount),
            _ => 1.0,
        }
    }

    /// One channel of the wet path, sample by sample. `dry` is what arrived,
    /// and what comes back is what the voice makes of it before any mix.
    /// `carrier` and `sweep` are this frame's oscillator readings, shared across
    /// the channels so a stereo voice moves together.
    fn voice_sample(&mut self, at: At) -> f32 {
        let At {
            channel,
            dry,
            rate,
            window,
            carrier,
            sweep,
        } = at;

        let voice = self.playing;
        let amount = self.config.amount;
        let ratio = self.ratio();

        let Some(state) = self.channels.get_mut(channel) else {
            return dry;
        };

        match voice {
            param::CHIPMUNK | param::GIANT => state.shifter.process(dry, ratio, window),
            // The growl is the beating between the shifted voice and the one
            // that made it, which is why this blends where the others replace.
            param::DEMON => state.shifter.process(dry, ratio, window) * 0.65 + dry * 0.35,
            // A ring modulator rather than the reference's four-band vocoder,
            // whose own author recorded that it does not sound good. This is the
            // robot everybody knows, and it is one multiply.
            param::ROBOT => dry * carrier,
            param::RADIO => {
                let drive = lerp(1.0, 12.0, amount);
                let band = state.low.process(
                    &Coeffs::pass(Pass::Low, rate, 3000.0, 0.707),
                    state
                        .high
                        .process(&Coeffs::pass(Pass::High, rate, 300.0, 0.707), dry),
                );

                saturate(band * drive)
            }
            param::UNDERWATER => {
                let freq = lerp(150.0, 1200.0, sweep);
                let coeff = allpass_coeff(freq, rate);

                let mut out = dry + state.feedback * 0.6;

                for stage in &mut state.stages {
                    out = stage.process(out, coeff);
                }

                state.feedback = out;
                (dry + out) * 0.5
            }
            param::ALIEN => {
                let base = rate * 0.001;
                let depth = rate * (FLANGE_MS - 1.0) * 0.001;
                let delay = base + depth * sweep;

                let wet = state.flange.process(dry, delay, 0.5);
                (dry + wet) * 0.5
            }
            _ => dry,
        }
    }
}

/// **What one sample of one channel is worked against.** Six arguments through a
/// call made once per sample per channel is a signature nobody reads twice; this
/// is the same six named where they are set.
struct At {
    channel: usize,
    dry: f32,
    rate: f32,
    window: f32,
    carrier: f32,
    sweep: f32,
}

impl Plugin for Voice {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, _: &Ctx) {
        let get = |index| setting(PluginKind::Voice, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Voice, settings, index);

        let voice = get_i64(param::VOICE).clamp(0, param::VOICES.len() as i64 - 1) as usize;

        self.config = Config {
            voice,
            amount: (get(param::AMOUNT) * 0.01).clamp(0.0, 1.0),
            mix: (get(param::MIX) * 0.01).clamp(0.0, 1.0),
            gain: dsp::from_db(get(param::OUTPUT_GAIN)),
        };

        if voice != self.playing && self.swap == Swap::Settled {
            self.swap = Swap::Falling(voice);
        }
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
        let rate = ctx.rate;

        if channels == 0 || frames == 0 || rate <= 0.0 {
            return;
        }

        let window = (rate * (WINDOW_MS / 1000.0)).max(1.0);
        let step = 1.0 / (rate * (SWAP_MS / 1000.0)).max(1.0);

        let dry_start = self.applied_dry;
        let dry_end = 1.0 - self.config.mix;
        let wet_start = self.applied_wet;
        let wet_end = self.config.mix * self.config.gain;

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        // The oscillators and the swap are shared, so they are advanced once per
        // frame rather than once per channel.
        let carrier_step = lerp(40.0, 160.0, self.config.amount) / rate;
        let sweep_step = match self.playing {
            param::UNDERWATER => lerp(0.3, 3.0, self.config.amount) / rate,
            param::ALIEN => lerp(0.1, 2.0, self.config.amount) / rate,
            _ => 0.0,
        };

        for frame in 0..frames {
            let position = frame as f32 / frames as f32;
            let dry_gain = lerp(dry_start, dry_end, position);
            let wet_gain = lerp(wet_start, wet_end, position);

            self.carrier += carrier_step;

            if self.carrier >= 1.0 {
                self.carrier -= 1.0;
            }

            self.sweep += sweep_step;

            if self.sweep >= 1.0 {
                self.sweep -= 1.0;
            }

            match self.swap {
                Swap::Settled => {}
                Swap::Falling(voice) => {
                    self.fade -= step;

                    if self.fade <= 0.0 {
                        self.fade = 0.0;
                        self.playing = voice;
                        self.swap = Swap::Rising;

                        for channel in &mut self.channels {
                            channel.clear();
                        }
                    }
                }
                Swap::Rising => {
                    self.fade += step;

                    if self.fade >= 1.0 {
                        self.fade = 1.0;
                        self.swap = Swap::Settled;
                    }
                }
            }

            let carrier = (core::f32::consts::TAU * self.carrier).sin();
            let sweep = 0.5 - 0.5 * (core::f32::consts::TAU * self.sweep).cos();

            for channel in 0..channels {
                let dry = match audio.get(channel).and_then(|block| block.get(frame)) {
                    Some(sample) => *sample,
                    None => continue,
                };

                input_peak = input_peak.max(dry.abs());

                let wet = self.voice_sample(At {
                    channel,
                    dry,
                    rate,
                    window,
                    carrier,
                    sweep,
                });
                let out = dry * dry_gain + wet * wet_gain * self.fade;

                output_peak = output_peak.max(out.abs());

                if let Some(slot) = audio
                    .get_mut(channel)
                    .and_then(|block| block.get_mut(frame))
                {
                    *slot = out;
                }
            }
        }

        self.applied_dry = dry_end;
        self.applied_wet = wet_end;

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.clear();
        }

        self.carrier = 0.0;
        self.sweep = 0.0;
        self.fade = 1.0;
        self.swap = Swap::Settled;
        self.playing = self.config.voice;
        self.applied_dry = 0.0;
        self.applied_wet = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginKind, Value};
    use dsp::descriptor::voice as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, Voice};

    const RATE: f32 = 48_000.0;

    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, Value> {
        let descriptor = dsp::descriptor(PluginKind::Voice);
        let mut settings = BTreeMap::new();

        for (index, p) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(over, _)| *over == index)
                .map(|(_, value)| *value)
                .unwrap_or(p.default_f32());

            settings.insert(p.key.parse::<ConfigKey>().unwrap(), p.encode(value));
        }

        settings
    }

    fn control() -> Ctx {
        Ctx {
            rate: RATE,
            frames: 0,
        }
    }

    fn configured(overrides: &[(usize, f32)]) -> Voice {
        let mut voice = Voice::default();
        voice.reconfigure(&settings(overrides), &control());
        voice
    }

    fn run(voice: &mut Voice, mono: &mut [f32]) {
        let ctx = Ctx {
            rate: RATE,
            frames: mono.len(),
        };

        let mut blocks = Blocks::new([mono].into_iter());

        voice.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );
    }

    /// A tone at `hz`, one block long.
    fn tone(hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (i as f32 * core::f32::consts::TAU * hz / RATE).sin() * 0.5)
            .collect()
    }

    /// How often a block crosses zero going up, which is a frequency reading
    /// good enough to tell a shift from no shift.
    fn crossings(block: &[f32]) -> usize {
        block
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count()
    }

    /// **The shifter shifts.** Read by counting zero crossings rather than by
    /// eye: a voice an octave up crosses about twice as often, and one an octave
    /// down about half.
    #[test]
    fn a_pitched_voice_moves_the_pitch_it_was_given() {
        let settled = |voice: usize, amount: f32| {
            let mut plugin = configured(&[(param::VOICE, voice as f32), (param::AMOUNT, amount)]);

            // The first blocks are the shifter filling and the wet path fading
            // up; the reading is taken once it is running.
            for _ in 0..8 {
                let mut block = tone(200.0, 4096);
                run(&mut plugin, &mut block);
            }

            let mut block = tone(200.0, 4096);
            run(&mut plugin, &mut block);

            assert!(
                block.iter().all(|s| s.is_finite()),
                "a voice went non-finite"
            );
            crossings(&block)
        };

        let flat = crossings(&tone(200.0, 4096));
        let up = settled(param::CHIPMUNK, 100.0);
        let down = settled(param::GIANT, 100.0);

        assert!(
            up > flat * 3 / 2,
            "an octave up crossed {up} times against {flat} flat"
        );

        assert!(
            down < flat * 3 / 4,
            "an octave down crossed {down} times against {flat} flat"
        );
    }

    /// Every voice passes a signal without going non-finite or running away,
    /// which is the whole of what a preset has to promise.
    #[test]
    fn every_voice_stays_finite_and_bounded() {
        for voice in 0..param::VOICES.len() {
            let mut plugin = configured(&[(param::VOICE, voice as f32)]);
            let mut peak = 0.0f32;

            for _ in 0..16 {
                let mut block = tone(220.0, 1024);
                run(&mut plugin, &mut block);

                for sample in &block {
                    assert!(
                        sample.is_finite(),
                        "{} went non-finite",
                        param::VOICES[voice]
                    );

                    peak = peak.max(sample.abs());
                }
            }

            assert!(peak < 4.0, "{} ran away to {peak}", param::VOICES[voice]);
        }
    }

    /// **Changing the voice is a dip, not a splice.** The sample either side of
    /// a switch is close enough that nothing clicks, which a splice between two
    /// unrelated signal paths would not be.
    #[test]
    fn changing_the_voice_does_not_click() {
        let mut plugin = configured(&[(param::VOICE, param::CHIPMUNK as f32)]);

        for _ in 0..8 {
            let mut block = tone(220.0, 1024);
            run(&mut plugin, &mut block);
        }

        plugin.reconfigure(
            &settings(&[(param::VOICE, param::ROBOT as f32)]),
            &control(),
        );

        let mut worst = 0.0f32;

        for _ in 0..8 {
            let mut block = tone(220.0, 1024);
            run(&mut plugin, &mut block);

            for pair in block.windows(2) {
                worst = worst.max((pair[1] - pair[0]).abs());
            }
        }

        assert!(
            worst < 0.25,
            "the voice changed with a step of {worst} in it"
        );
    }

    /// The ring buffers are provisioned once, because `reconfigure` runs on the
    /// audio thread and a voice change must not allocate. See `reverb.rs`.
    #[test]
    fn voice_memory_is_provisioned_once_and_survives_every_voice() {
        let mut plugin = configured(&[]);

        let shifters: Vec<_> = plugin
            .channels
            .iter()
            .map(|c| (c.shifter.buffer.capacity(), c.shifter.buffer.as_ptr()))
            .collect();

        let flanges: Vec<_> = plugin
            .channels
            .iter()
            .map(|c| (c.flange.buffer.capacity(), c.flange.buffer.as_ptr()))
            .collect();

        for voice in 0..param::VOICES.len() {
            plugin.reconfigure(&settings(&[(param::VOICE, voice as f32)]), &control());

            for frames in [32, 511, crate::MAX_BLOCK_FRAMES, 7, 2048] {
                let mut block = vec![0.1f32; frames];
                run(&mut plugin, &mut block);
            }
        }

        for (index, channel) in plugin.channels.iter().enumerate() {
            assert_eq!(
                (
                    channel.shifter.buffer.capacity(),
                    channel.shifter.buffer.as_ptr()
                ),
                shifters[index],
                "a shifter reallocated"
            );
            assert_eq!(
                (
                    channel.flange.buffer.capacity(),
                    channel.flange.buffer.as_ptr()
                ),
                flanges[index],
                "a flanger reallocated"
            );
        }
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        let descriptor = dsp::descriptor(PluginKind::Voice);

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min_f32(), p.default_f32(), p.max_f32()] {
                let mut plugin = configured(&[(index, value)]);
                let mut block = vec![0.5f32; 128];
                run(&mut plugin, &mut block);

                assert!(
                    block.iter().all(|s| s.is_finite()),
                    "{} at {value} went non-finite",
                    p.key
                );
            }
        }
    }
}
