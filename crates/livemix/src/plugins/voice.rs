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

use super::delay_line::memory_for;
use super::shift::{Shift, sounding};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, SILENT, lerp, setting, setting_i64,
    swap_step, tail_frames,
};

/// The longest delay the flanger sweeps to.
///
/// It is the same number as [`super::SWAP_MS`] by coincidence, and nothing
/// reads the two as one. Worth saying only because the equality used to put the
/// flanger's longest lap exactly where a swap's fade finished rising, which is
/// what made a hole in the line audible at full gain rather than under the dip.
const FLANGE_MS: f32 = 12.0;

/// How much of the flanger's own output goes back into it.
const FLANGE_FEEDBACK: f32 = 0.5;

/// How many all-pass stages the phaser sweeps. Four is the usual number: enough
/// notches to be heard as movement rather than as a filter.
const PHASER_STAGES: usize = 4;

/// The lowest corner the phaser is swept to, which is where its stages turn
/// slowest and so where one pass round its loop takes longest.
const PHASER_MIN_HZ: f32 = 150.0;

/// The highest corner the phaser is swept to.
const PHASER_MAX_HZ: f32 = 1200.0;

/// How much of the phaser's own output goes back into it.
const PHASER_FEEDBACK: f32 = 0.6;

/// **How long a voice's feedback takes to fall to [`SILENT`], in seconds.**
///
/// Each pass round a loop multiplies by its gain, so what is still to come out
/// is how many passes it takes to become inaudible times how long one pass is,
/// with a pass counted for the input's own trip before the first repeat as the
/// echo next door does. The alien's pass is the flanger's longest delay. The
/// underwater's is the group delay of [`PHASER_STAGES`] first-order all-passes,
/// which is `1 / (pi * corner)` a stage at the bottom of the band and shorter
/// everywhere above it, so [`PHASER_MIN_HZ`] is the slowest the loop can come
/// round.
///
/// Both work out to the same number of milliseconds whatever the sample rate,
/// which is why this answers in seconds and the caller converts.
///
/// **The same number is also how long the loop takes to fill**, which is the
/// use [`Voice::voice_sample`] puts it to. A loop that has been running for
/// less than this holds less of itself than a settled one, so a line filled at
/// a swap is not a warm line however long the swap is given: the alien wants
/// 132 ms, against the 12 ms of the single lap [`FLANGE_MS`] describes.
///
/// **Measured** against a full-scale tone, worst over sweep position, sweep
/// speed and rate: the underwater falls 60 dB in 92 ms and the alien in 120 ms,
/// inside the 123 ms and 132 ms this bounds them at. Neither moved by more than
/// a millisecond between 8 kHz and 192 kHz.
fn feedback_seconds(voice: usize) -> f32 {
    let (gain, pass) = match voice {
        param::UNDERWATER => (
            PHASER_FEEDBACK,
            PHASER_STAGES as f32 / (core::f32::consts::PI * PHASER_MIN_HZ),
        ),
        param::ALIEN => (FLANGE_FEEDBACK, FLANGE_MS * 0.001),
        _ => return 0.0,
    };

    (1.0 + SILENT.ln() / gain.ln()) * pass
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

/// A soft clip that costs a divide rather than a transcendental, which is what a
/// drive on the audio thread is worth.
#[inline]
fn saturate(sample: f32) -> f32 {
    sample / (1.0 + sample.abs())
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

/// **How fast a voice walks the shared sweep, in Hz.** Only the two voices
/// that sweep answer anything; the rest leave it wherever the last one that
/// swept it stopped, which is what decides how far behind the write head the
/// flanger's tap sits when the alien is taken up.
#[inline]
fn sweep_hz(voice: usize, amount: f32) -> f32 {
    match voice {
        param::UNDERWATER => lerp(0.3, 3.0, amount),
        param::ALIEN => lerp(0.1, 2.0, amount),
        _ => 0.0,
    }
}

/// Where the flanger's read tap sits this frame, in samples: a millisecond of
/// fixed delay that the sweep walks the rest of [`FLANGE_MS`] out from.
#[inline]
fn flange_delay(rate: f32, sweep: f32) -> f32 {
    rate * 0.001 + rate * (FLANGE_MS - 1.0) * 0.001 * sweep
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
    flange: Flange,
    stages: [AllPass; PHASER_STAGES],
    feedback: f32,
    high: Biquad,
    low: Biquad,
}

impl Channel {
    fn new() -> Self {
        Self {
            flange: Flange::new(),
            stages: [AllPass::default(); PHASER_STAGES],
            feedback: 0.0,
            high: Biquad::default(),
            low: Biquad::default(),
        }
    }

    /// Forget everything this channel is carrying, which is what a plugin
    /// handed a different signal wants. A plugin that only took up a different
    /// voice over the same signal wants [`Channel::land`] instead.
    fn clear(&mut self) {
        self.flange.clear();
        self.land();
    }

    /// **Forget the paths a voice makes, but not the flanger's line.** The line
    /// is fed under every voice rather than only under the alien, so there is
    /// never anything stale in it to throw away -- and throwing it away leaves
    /// a hole that the read tap sits in until the write head laps it, which is
    /// up to [`FLANGE_MS`] later and so out from under the dip.
    ///
    /// The line cannot be filled at the landing instead: it holds what the loop
    /// made of the signal, not the signal, and a loop takes
    /// [`feedback_seconds`] to hold itself.
    fn land(&mut self) {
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
    /// The shifter three of the voices are built on, which finds one period for
    /// the whole plugin: what is going through is one voice, and the side it
    /// arrives on does not change its pitch.
    shift: Shift,
    channels: [Channel; MAX_CHANNELS],
    carrier: f32,
    sweep: f32,
    applied_dry: f32,
    applied_wet: f32,
    tail: usize,
    /// How many frames the input has been under [`sounding`] for, saturating.
    /// What the flanger's loop is kept running by; see [`Voice::flanging`].
    quiet_for: usize,
    /// Whether the flanger's lines have been zeroed for the quiet stretch they
    /// are in, so that stopping the loop costs one pass over them rather than
    /// one a block.
    flange_zeroed: bool,
}

impl Default for Voice {
    fn default() -> Self {
        let config = Config::default();

        Self {
            config,
            playing: config.voice,
            swap: Swap::Settled,
            fade: 1.0,
            shift: Shift::default(),
            channels: std::array::from_fn(|_| Channel::new()),
            carrier: 0.0,
            sweep: 0.0,
            applied_dry: 0.0,
            applied_wet: 0.0,
            tail: 0,
            quiet_for: 0,
            flange_zeroed: false,
        }
    }
}

impl Voice {
    /// **Follow the latest request, mid-dip or not.** A reconfiguration during
    /// either half of a swap is not queued behind it: what is actually
    /// audible right now is [`Voice::playing`], and a request for that same
    /// voice cancels a dip already under way toward somewhere else, recovering
    /// along however far the fade got rather than finishing a trip nothing
    /// still wants and starting a fresh one straight back. A request for a
    /// third voice simply redirects wherever the dip is already headed.
    fn follow_config(&mut self) {
        let voice = self.config.voice;

        if voice == self.playing {
            if matches!(self.swap, Swap::Falling(target) if target != voice) {
                self.swap = Swap::Rising;
            }

            return;
        }

        match self.swap {
            Swap::Settled | Swap::Rising => self.swap = Swap::Falling(voice),
            Swap::Falling(target) if target != voice => self.swap = Swap::Falling(voice),
            Swap::Falling(_) => {}
        }
    }

    /// **What one voice can still put out once its input goes silent.** A
    /// voice that only shapes what it is handed holds nothing; a shifting one
    /// holds its widest window, and the two with feedback hold theirs until it
    /// has decayed. Asked per voice rather than for the plugin, because a swap
    /// under way has two of them to cover.
    fn voice_tail(&self, voice: usize, rate: f32) -> usize {
        if param::shifts(voice) {
            return self.shift.tail(rate);
        }

        tail_frames(feedback_seconds(voice), rate)
    }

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

    /// **Whether the flanger's loop is worth running on a block nothing is
    /// going through.**
    ///
    /// The loop is kept running under every voice because taking up the alien
    /// reads a line that has to have been running for [`feedback_seconds`] to
    /// hold itself. None of that applies once the input has gone: what a
    /// flanger fed silence holds is silence, so the work has an answer that is
    /// known without doing it.
    ///
    /// **What it cannot do is stop on the first quiet block**, the way
    /// `Shift::search` is gated. That leaves the line holding the last loud
    /// thing that went through, frozen rather than decaying, for the alien to
    /// read as a ghost of it. **Measured** against this gate, on a 220 Hz tone
    /// at `amount` 50: stopping on the first quiet block differs by 0.082, or
    /// -21.8 dBFS, at both 48 and 192 kHz.
    ///
    /// It is a narrow window -- the alien has to be taken up within
    /// [`FLANGE_MS`] of the signal stopping, since its own arm runs the loop
    /// whatever this says and flushes the line within one lap. Asked with the
    /// signal returning to a strip that had been quiet for longer than that,
    /// the two agree to -121 dBFS. Narrow is not none, and the sound it makes
    /// is the one keeping the line warm exists to avoid, arriving from the
    /// other side.
    ///
    /// So this counts the input out rather than the block: the loop runs until
    /// the signal has been gone for as long as the loop takes to fall to
    /// [`SILENT`], the line is zeroed once at that point, and only then does
    /// the work stop. A zeroed line and a frozen write head read as silence at
    /// every delay, which is what belongs there.
    ///
    /// **The count is read as it stood when the block began, not as it will
    /// stand when the block ends.** A block can be longer than the decay --
    /// `a_feedback_voice_rings_out_inside_the_tail_it_declares` hands the
    /// plugin the whole of one -- and reading it the other way round wipes a
    /// ring-out that this same block has still to render. Late by up to a block
    /// is free; early by any amount is the artefact.
    ///
    /// Returns whether the loop should run, and zeroes the lines once when it
    /// stops.
    fn flanging(&mut self, sounding: bool, frames: usize, rate: f32) -> bool {
        if sounding {
            self.quiet_for = 0;
            self.flange_zeroed = false;
            return true;
        }

        let was = self.quiet_for;
        self.quiet_for = was.saturating_add(frames);

        if was <= tail_frames(feedback_seconds(param::ALIEN), rate) {
            return true;
        }

        if !self.flange_zeroed {
            for channel in &mut self.channels {
                channel.flange.clear();
            }

            self.flange_zeroed = true;
        }

        false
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
            holding,
            flanging,
        } = at;

        let voice = self.playing;
        let amount = self.config.amount;
        let ratio = self.ratio();

        // Taken before the channel's own state, because the shifter is the one
        // thing here that is not per channel: it finds a single period for the
        // whole plugin, and the two borrows cannot be held at once.
        let shifted = if param::shifts(voice) {
            self.shift.process(channel, dry, ratio, window)
        } else {
            if holding {
                self.shift.hold(channel, dry);
            }

            dry
        };

        let Some(state) = self.channels.get_mut(channel) else {
            return dry;
        };

        // The flanger's line wants more than the shifter's does. A delay line
        // holds the signal that arrived, so one write a sample keeps it current;
        // this one holds what the loop made of the signal, and a loop that has
        // only just started running holds a fraction of itself. So the whole
        // loop runs whether or not the alien is the voice being heard, for as
        // long as there is a signal whose history is worth holding -- which is
        // what `Voice::flanging` answers.
        if voice != param::ALIEN && flanging {
            state
                .flange
                .process(dry, flange_delay(rate, sweep), FLANGE_FEEDBACK);
        }

        match voice {
            param::CHIPMUNK | param::GIANT => shifted,
            // The growl is the beating between the shifted voice and the one
            // that made it, which is why this blends where the others replace.
            param::DEMON => shifted * 0.65 + dry * 0.35,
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
                let freq = lerp(PHASER_MIN_HZ, PHASER_MAX_HZ, sweep);
                let coeff = allpass_coeff(freq, rate);

                let mut out = dry + state.feedback * PHASER_FEEDBACK;

                for stage in &mut state.stages {
                    out = stage.process(out, coeff);
                }

                state.feedback = out;
                (dry + out) * 0.5
            }
            param::ALIEN => {
                let wet = state
                    .flange
                    .process(dry, flange_delay(rate, sweep), FLANGE_FEEDBACK);

                (dry + wet) * 0.5
            }
            _ => dry,
        }
    }
}

/// **What one sample of one channel is worked against.** This many arguments
/// through a call made once per sample per channel is a signature nobody reads
/// twice; this is the same ones named where they are set.
struct At {
    channel: usize,
    dry: f32,
    rate: f32,
    window: f32,
    carrier: f32,
    sweep: f32,
    /// Whether the shifter's delay line is kept current behind a voice that is
    /// not reading it. `plugins::warm_unselected`, and a signal whose history
    /// is worth holding; see [`Shift::holding`].
    holding: bool,
    /// Whether the flanger's loop is kept running behind a voice that is not
    /// reading it. `warm` and something to keep warm for; see
    /// [`Voice::flanging`].
    flanging: bool,
}

impl Plugin for Voice {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Voice, settings, index);
        let get_i64 = |index| setting_i64(PluginKind::Voice, settings, index);

        let voice = get_i64(param::VOICE).clamp(0, param::VOICES.len() as i64 - 1) as usize;

        self.config = Config {
            voice,
            amount: (get(param::AMOUNT) * 0.01).clamp(0.0, 1.0),
            mix: (get(param::MIX) * 0.01).clamp(0.0, 1.0),
            gain: dsp::from_db(get(param::OUTPUT_GAIN)),
        };

        self.follow_config();

        let pending = match self.swap {
            Swap::Falling(next) => next,
            Swap::Settled | Swap::Rising => self.playing,
        };

        self.tail = self
            .voice_tail(self.playing, ctx.rate)
            .max(self.voice_tail(voice, ctx.rate))
            .max(self.voice_tail(pending, ctx.rate));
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

        // The search is the expensive part, so it runs once a block rather than
        // once a sample, and only for a voice that reads it, and only on a
        // block with something in it: the channel the search is fed is the
        // first, and one under the noise floor there can only tell it what the
        // last block already did. See [`sounding`]. The window is answered
        // whatever the voice is, because a swap can take up a shifting voice
        // part-way through this block.
        let shifting = param::shifts(self.playing)
            || param::shifts(self.config.voice)
            || matches!(self.swap, Swap::Falling(next) if param::shifts(next));

        let carrying = audio.get(0).is_some_and(sounding);

        if shifting && carrying {
            self.shift.search(rate);
        }

        let window = self.shift.window(rate);
        let step = swap_step(rate);

        // Read once a block; a constant `true` outside a benchmark.
        let warm = super::warm_unselected();

        // Also once a block: what a path that is not being heard is worth
        // keeping is a property of the block, not of the sample. Both are asked
        // before `warm` is applied, because the counts they keep have to advance
        // whatever the benchmark switch is set to.
        // The search reads channel zero, but every channel has shifter and
        // flanger delay lines that must retain its signal.
        let holding_signal =
            carrying || (1..channels).any(|ch| audio.get(ch).is_some_and(sounding));
        let flanging = self.flanging(holding_signal, frames, rate) && warm;
        let holding = self.shift.holding(holding_signal, frames, rate) && warm;

        let dry_start = self.applied_dry;
        let dry_end = 1.0 - self.config.mix;
        let wet_start = self.applied_wet;
        let wet_end = self.config.mix * self.config.gain;

        let mut input_peak = 0.0f32;
        let mut output_peak = 0.0f32;

        // The oscillators and the swap are shared, so they are advanced once per
        // frame rather than once per channel.
        let carrier_step = lerp(40.0, 160.0, self.config.amount) / rate;
        let sweep_step = sweep_hz(self.playing, self.config.amount) / rate;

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

            self.follow_config();
            match self.swap {
                Swap::Settled => {}
                Swap::Falling(voice) => {
                    self.fade -= step;

                    if self.fade <= 0.0 {
                        self.fade = 0.0;
                        self.playing = voice;
                        self.swap = Swap::Rising;

                        for channel in &mut self.channels {
                            channel.land();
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

                if channel == 0 && (warm || param::shifts(self.playing)) {
                    self.shift.feed(dry);
                }

                let wet = self.voice_sample(At {
                    channel,
                    dry,
                    rate,
                    window,
                    carrier,
                    sweep,
                    holding,
                    flanging,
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

    fn tail(&self) -> usize {
        self.tail
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.clear();
        }

        self.shift.clear();

        self.carrier = 0.0;
        self.sweep = 0.0;
        self.fade = 1.0;
        self.swap = Swap::Settled;
        self.playing = self.config.voice;
        self.applied_dry = 0.0;
        self.applied_wet = 0.0;
        self.quiet_for = 0;
        self.flange_zeroed = false;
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
        run_at(voice, mono, RATE);
    }

    fn run_at(voice: &mut Voice, mono: &mut [f32], rate: f32) {
        let ctx = Ctx {
            rate,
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

    #[test]
    fn a_shifting_voice_declares_its_audible_tail_at_each_sample_rate() {
        for voice in [param::CHIPMUNK, param::GIANT, param::DEMON] {
            let mut plugin = Voice::default();
            let settings = settings(&[(param::VOICE, voice as f32), (param::AMOUNT, 100.0)]);
            let mut previous = 0;

            for rate in [44_100.0, 96_000.0] {
                plugin.reconfigure(&settings, &Ctx { rate, frames: 0 });
                plugin.reset();
                let declared = plugin.tail();
                assert!(
                    declared > previous,
                    "the delay-line tail must follow the sample rate"
                );
                previous = declared;

                let mut source = (0..declared * 8)
                    .map(|frame| (frame as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                    .collect::<Vec<_>>();
                for block in source.chunks_mut(256) {
                    run_at(&mut plugin, block, rate);
                }
                assert!(source.iter().any(|sample| sample.abs() > 0.1));

                let mut silence = vec![0.0; declared * 2];
                run_at(&mut plugin, &mut silence, rate);
                let heard = silence
                    .iter()
                    .rposition(|sample| sample.abs() > 1e-4)
                    .map_or(0, |at| at + 1);
                assert!(
                    heard > 0,
                    "the voice must still hold audio after its input stops"
                );
                assert!(
                    heard <= declared,
                    "voice {voice} at {rate} rang for {heard} frames, beyond its {declared}-frame tail"
                );
            }
        }
    }

    #[test]
    fn a_voice_swap_keeps_the_tail_of_the_shifter_it_is_leaving() {
        let mut plugin = configured(&[]);
        let mut tone = tone(220.0, 4096);
        run(&mut plugin, &mut tone);
        let robot = settings(&[(param::VOICE, param::ROBOT as f32)]);
        plugin.reconfigure(&robot, &control());
        assert!(plugin.tail() > 0, "the falling shifter still holds audio");
        run(&mut plugin, &mut vec![0.0; 4096]);
        plugin.reconfigure(&robot, &control());
        assert_eq!(
            plugin.tail(),
            0,
            "the settled ring modulator holds no delay line"
        );
    }

    /// **The two voices with feedback ring out inside the budget they
    /// declare, and the budget is not enormous.** Neither holds a delay line
    /// whose length is the answer -- the alien is a flanger reading itself
    /// back and the underwater four all-passes in a loop -- so what they still
    /// owe is a decay, and the number that settles it has to be measured
    /// rather than assumed. The threshold is [`super::SILENT`], the same 60 dB
    /// down the echo counts a repeat over at; the input is a full-scale tone,
    /// which is the loudest a budget has to cover.
    ///
    /// **The sweep is parked at eight positions round its cycle**, because
    /// where it stands is what sets how long one pass round the loop takes: the
    /// flanger's longest delay and the phaser's lowest corner are its slowest,
    /// and neither is at an end of the travel. `amount` at zero is the slowest
    /// sweep there is, so setting the position once holds it there through the
    /// tone and the silence after it. Two tones, because how far a flanger has
    /// to fall depends on what is in the line when the input stops.
    ///
    /// **What the tone does on the way through is not read.** Four all-passes
    /// summed back against the input notch it, and a pure tone sitting in a
    /// notch comes out at nothing at all -- which says the phaser is working,
    /// not that the loop is empty. So the tone is checked for full scale at the
    /// input, and the decay is read after the input stops, where there is
    /// nothing left for the loop's own content to cancel against.
    ///
    /// The reading is asserted to be within a tenth of what was measured as
    /// well as inside the budget. **Measured**: the underwater falls 60 dB in
    /// 92 ms and the alien in 118 ms, and neither moves with the sample rate,
    /// which is the claim `feedback_seconds` answering in seconds rests on.
    /// The worst reading is also asserted to be more than half the budget, so a
    /// budget that covered the decay by being enormous fails here rather than
    /// passing quietly.
    #[test]
    fn a_feedback_voice_rings_out_inside_the_tail_it_declares() {
        for (voice, measured) in [(param::UNDERWATER, 92.0f32), (param::ALIEN, 118.0)] {
            for rate in [8_000.0f32, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
                let control = Ctx { rate, frames: 0 };
                let picked = settings(&[(param::VOICE, voice as f32), (param::AMOUNT, 0.0)]);
                let mut worst = 0;
                let mut budget = 0;

                for step in 0..8 {
                    for hz in [55.0f32, 1000.0] {
                        let mut plugin = Voice::default();
                        plugin.reconfigure(&picked, &control);
                        plugin.sweep = step as f32 / 8.0;

                        let mut source = (0..(rate * 0.3) as usize)
                            .map(|frame| (frame as f32 * core::f32::consts::TAU * hz / rate).sin())
                            .collect::<Vec<_>>();

                        assert!(
                            source.iter().any(|sample| sample.abs() > 0.99),
                            "the {hz} Hz tone at {rate} Hz never reached full scale"
                        );

                        for block in source.chunks_mut(256) {
                            run_at(&mut plugin, block, rate);
                        }

                        plugin.reconfigure(&picked, &control);

                        assert_eq!(plugin.playing, voice);
                        assert_eq!(plugin.swap, super::Swap::Settled);

                        budget = plugin.tail();

                        assert!(
                            budget > 0,
                            "{} at {rate} Hz declared nothing for its feedback",
                            param::VOICES[voice]
                        );

                        let mut silence = vec![0.0; budget + (rate * 0.05) as usize];
                        run_at(&mut plugin, &mut silence, rate);

                        let heard = silence
                            .iter()
                            .rposition(|sample| sample.abs() > super::SILENT)
                            .map_or(0, |at| at + 1);

                        assert!(
                            heard > 0,
                            "{} at {rate} Hz held nothing once its input stopped",
                            param::VOICES[voice]
                        );

                        assert!(
                            heard <= budget,
                            "{} at {rate} Hz rang {heard} frames from sweep {step}/8 on a \
                             {hz} Hz tone, past its {budget}-frame tail",
                            param::VOICES[voice]
                        );

                        worst = worst.max(heard);
                    }
                }

                let ms = worst as f32 * 1000.0 / rate;

                assert!(
                    (ms - measured).abs() < measured * 0.1,
                    "{} at {rate} Hz fell 60 dB in {ms} ms against the {measured} ms measured",
                    param::VOICES[voice]
                );

                assert!(
                    worst * 2 > budget,
                    "{} at {rate} Hz declared {budget} frames for a decay over in {worst}",
                    param::VOICES[voice]
                );
            }
        }
    }

    /// **A swap covers the feedback loop at both ends of it**, the same way one
    /// covers a shifter: the voice being left is still ringing out what it was
    /// given, and the voice being taken up will start holding audio the moment
    /// the fall lands, which can be after the last reconfiguration this plugin
    /// ever sees.
    #[test]
    fn a_voice_swap_covers_the_feedback_loop_at_either_end_of_it() {
        for voice in [param::UNDERWATER, param::ALIEN] {
            let robot = settings(&[(param::VOICE, param::ROBOT as f32)]);
            let picked = settings(&[(param::VOICE, voice as f32)]);
            let mut plugin = configured(&[(param::VOICE, voice as f32)]);

            run(&mut plugin, &mut tone(220.0, 8192));
            plugin.reconfigure(&picked, &control());
            let held = plugin.tail();

            assert!(
                held > 0,
                "a settled {} holds its loop",
                param::VOICES[voice]
            );

            plugin.reconfigure(&robot, &control());

            assert_eq!(plugin.tail(), held, "the falling voice is still ringing");

            run(&mut plugin, &mut vec![0.0; 8192]);
            plugin.reconfigure(&robot, &control());

            assert_eq!(
                plugin.tail(),
                0,
                "the settled ring modulator holds no feedback"
            );

            plugin.reconfigure(&picked, &control());

            assert_eq!(
                plugin.tail(),
                held,
                "a fall toward {} declares what it is about to hold",
                param::VOICES[voice]
            );
        }
    }

    /// **A request that arrives before the one ahead of it ever ran is not
    /// queued behind it.** `chipmunk` never plays a single sample here before
    /// `radio` supersedes it, so the fall in progress is redirected straight
    /// at `radio` rather than finishing a trip to a voice nothing will ever
    /// hear - and a voice that never ran has no delay line to declare a tail
    /// for.
    #[test]
    fn a_swap_redirected_before_it_ran_drops_the_tail_of_the_voice_it_never_reached() {
        let robot = settings(&[(param::VOICE, param::ROBOT as f32)]);
        let mut plugin = configured(&[(param::VOICE, param::ROBOT as f32)]);
        run(&mut plugin, &mut tone(220.0, 4096));
        plugin.reconfigure(&robot, &control());
        assert_eq!(plugin.tail(), 0);

        plugin.reconfigure(
            &settings(&[(param::VOICE, param::CHIPMUNK as f32)]),
            &control(),
        );
        plugin.reconfigure(
            &settings(&[(param::VOICE, param::RADIO as f32)]),
            &control(),
        );
        assert_eq!(plugin.swap, super::Swap::Falling(param::RADIO));
        assert_eq!(
            plugin.tail(),
            0,
            "a voice superseded before it ever ran holds nothing to declare"
        );
        run(&mut plugin, &mut tone(220.0, 4096));
        assert_eq!(plugin.playing, param::RADIO);
        assert_eq!(plugin.swap, super::Swap::Settled);
        plugin.reconfigure(
            &settings(&[(param::VOICE, param::RADIO as f32)]),
            &control(),
        );
        assert_eq!(
            plugin.tail(),
            0,
            "the superseded shifter no longer holds audio"
        );
    }

    /// **A dip aimed at a third voice while it is still falling**, which is the
    /// voice reading of the pitch shifter's redirect next door and the mirror
    /// of the swap test below: that one leaves a shifting voice for another
    /// shifting one and lands on a voice that shifts nothing, this one falls
    /// toward the voice that shifts nothing and is pulled back onto the
    /// shifting path before it arrives.
    ///
    /// Which direction it goes matters, because `shifts` gates the pitch search
    /// and the window in both [`Voice::reconfigure`] and `process`: a redirect
    /// that put the shifting path back has to have the search running for it by
    /// the time the fall lands, and there is nowhere to read that from but a
    /// cycle that actually ran.
    ///
    /// **A voice has no side to be on**, so unlike a mode this cannot reverse:
    /// every voice is a crossing, and the fall already under way is simply
    /// re-aimed. What that costs is nothing at all - measured, the run is
    /// sample-for-sample what a plugin asked for the third voice at the top of
    /// the same fall puts out, because a destination is not read until `fade`
    /// reaches zero and this one never was.
    ///
    /// **Four plugins take the same tone in step**: the one under test, one
    /// aimed at [`param::GIANT`] from the top of the same fall rather than
    /// part-way down it, and one settled on each of [`param::GIANT`] and
    /// [`param::CHIPMUNK`] throughout. The second says the redirect cost
    /// nothing, and the last two are the sound it has to arrive at and the
    /// sound it has to stop making.
    ///
    /// Where it landed is read off the zero crossings of those last two rather
    /// than off their samples: a shifted tone is still a tone, so how often it
    /// crosses zero going up is its pitch, and the pitch is the whole of what
    /// separates one shifting voice from another. The samples themselves cannot
    /// answer it, because where a delay line is read from depends on how it was
    /// got to and two plugins on the same voice settle a phase apart.
    ///
    /// The blocks are 512 frames rather than the whole stretch at once: the
    /// pitch search runs once a block, so a swap driven by one enormous block
    /// reads a window found before it started and measures an artefact of the
    /// test rather than the plugin.
    #[test]
    fn a_voice_swap_redirected_to_a_third_voice_costs_nothing() {
        const BLOCK: usize = 512;

        for rate in [48_000.0f32, 96_000.0, 192_000.0] {
            let control = Ctx { rate, frames: 0 };
            let pick = |voice: usize| settings(&[(param::VOICE, voice as f32)]);

            let mut plugins = [
                Voice::default(),
                Voice::default(),
                Voice::default(),
                Voice::default(),
            ];

            for (plugin, voice) in plugins.iter_mut().zip([
                param::CHIPMUNK,
                param::CHIPMUNK,
                param::GIANT,
                param::CHIPMUNK,
            ]) {
                plugin.reconfigure(&pick(voice), &control);
            }

            let mut heard = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            let mut at = 0usize;

            let cycles = |plugins: &mut [Voice; 4],
                          heard: &mut [Vec<f32>; 4],
                          at: &mut usize,
                          blocks: usize| {
                for _ in 0..blocks {
                    let source: Vec<_> = (*at..*at + BLOCK)
                        .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                        .collect();

                    *at += BLOCK;

                    for (plugin, heard) in plugins.iter_mut().zip(heard.iter_mut()) {
                        let mut block = source.clone();
                        run_at(plugin, &mut block, rate);

                        assert!(
                            block.iter().all(|sample| sample.is_finite()),
                            "a swap at {rate} Hz left the numbers behind"
                        );

                        heard.extend_from_slice(&block);
                    }
                }
            };

            cycles(
                &mut plugins,
                &mut heard,
                &mut at,
                (rate * 0.06 / BLOCK as f32) as usize,
            );

            plugins[0].reconfigure(&pick(param::ROBOT), &control);
            plugins[1].reconfigure(&pick(param::GIANT), &control);

            assert_eq!(
                plugins[0].swap,
                super::Swap::Falling(param::ROBOT),
                "at {rate} Hz asking for a robot did not start a swap"
            );

            cycles(&mut plugins, &mut heard, &mut at, 1);

            let fade = plugins[0].fade;

            assert!(
                matches!(plugins[0].swap, super::Swap::Falling(param::ROBOT))
                    && fade > 0.0
                    && fade < 1.0,
                "at {rate} Hz the swap was not still falling toward a robot at {fade}"
            );

            plugins[0].reconfigure(&pick(param::GIANT), &control);

            assert_eq!(
                plugins[0].swap,
                super::Swap::Falling(param::GIANT),
                "at {rate} Hz the third voice did not take over the fall"
            );

            assert_eq!(
                plugins[0].playing,
                param::CHIPMUNK,
                "at {rate} Hz a fall still running had already changed the sound"
            );

            assert_eq!(
                plugins[0].fade, fade,
                "at {rate} Hz the dip restarted rather than carrying on from \
                 where it stood"
            );

            assert!(
                plugins[0].tail() > 0,
                "at {rate} Hz a redirect back onto the shifting path declared \
                 no window for it"
            );

            cycles(
                &mut plugins,
                &mut heard,
                &mut at,
                (rate * 0.30 / BLOCK as f32) as usize,
            );

            assert_eq!(plugins[0].playing, param::GIANT);
            assert_eq!(plugins[0].swap, super::Swap::Settled);

            let drift = heard[0]
                .iter()
                .zip(&heard[1])
                .fold(0.0f32, |worst, (a, b)| worst.max((a - b).abs()));

            assert!(
                drift < 1e-6,
                "at {rate} Hz the redirected swap is {drift} away from one \
                 aimed at the same voice from the top of the fall"
            );

            let tail = heard[0].len() - 4096;
            let landed = crossings(&heard[0][tail..]);
            let wanted = crossings(&heard[2][tail..]);
            let left = crossings(&heard[3][tail..]);

            assert!(
                landed.abs_diff(wanted) <= 1,
                "at {rate} Hz the redirect settled on {landed} crossings against \
                 the {wanted} a giant makes"
            );

            assert!(
                landed.abs_diff(left) > 1,
                "at {rate} Hz a giant and a chipmunk both read {landed} \
                 crossings, so the tail says nothing about where it landed"
            );
        }
    }
    #[test]
    fn requests_during_either_half_of_a_voice_swap_reach_the_requested_sound() {
        for rate in [48_000.0, 96_000.0, 192_000.0] {
            for elapsed in [0.003, 0.015] {
                let control = Ctx { rate, frames: 0 };
                let mut plugin = Voice::default();
                plugin.reconfigure(&settings(&[]), &control);
                let robot = settings(&[(param::VOICE, param::ROBOT as f32)]);
                let mut reference = Voice::default();
                reference.reconfigure(&robot, &control);
                let mut at = 0;
                let mut process = |plugin: &mut Voice, reference: &mut Voice, frames| {
                    let source: Vec<_> = (at..at + frames)
                        .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                        .collect();
                    at += frames;
                    let mut actual = source.clone();
                    let mut expected = source;
                    run_at(plugin, &mut actual, rate);
                    run_at(reference, &mut expected, rate);
                    assert!(actual.iter().all(|sample| sample.is_finite()));
                    (actual, expected)
                };
                process(&mut plugin, &mut reference, (rate * 0.06) as usize);
                plugin.reconfigure(&settings(&[(param::VOICE, param::GIANT as f32)]), &control);
                process(&mut plugin, &mut reference, (rate * elapsed) as usize);
                assert_eq!(
                    matches!(plugin.swap, super::Swap::Falling(_)),
                    elapsed < 0.012
                );
                plugin.reconfigure(&robot, &control);
                let (actual, expected) =
                    process(&mut plugin, &mut reference, (rate * 0.06) as usize);
                assert_eq!(plugin.playing, param::ROBOT);
                assert_eq!(plugin.swap, super::Swap::Settled);
                let tail = actual.len() - 1024;
                assert!(expected[tail..].iter().any(|sample| sample.abs() > 0.1));
                for (&actual, &expected) in actual[tail..].iter().zip(&expected[tail..]) {
                    assert!(
                        (actual - expected).abs() < 1e-6,
                        "latest voice differs from the running robot at {rate} Hz after {elapsed}s"
                    );
                }
            }
        }
    }

    /// **A tone at `hz`, long enough to slice into blocks.** Sliced rather than
    /// regenerated per block, because a tone that restarts at phase zero every
    /// buffer steps at every boundary -- which a plugin then carries through its
    /// delay lines, and which reads as the plugin clicking when it is the signal
    /// that did.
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

    /// The magnitude of one bin of `block`, over a whole number of cycles so
    /// that a partial landing on a bin does not leak into its neighbours.
    fn bin(block: &[f32], k: usize) -> f32 {
        let n = block.len();
        let (mut re, mut im) = (0.0f64, 0.0f64);

        for (index, sample) in block.iter().enumerate() {
            let angle = core::f64::consts::TAU * k as f64 * index as f64 / n as f64;
            re += *sample as f64 * angle.cos();
            im -= *sample as f64 * angle.sin();
        }

        ((re * re + im * im).sqrt() / n as f64) as f32
    }

    /// **A shifted tone is a tone, not a smear.**
    ///
    /// The two reads of a two-tap shifter sit half a window apart, and line up
    /// only where that half is a whole number of periods of what is going
    /// through. Anywhere else they comb, and the comb sweeps -- heard as the
    /// shift being dirty, and measured here as energy landing anywhere but the
    /// partial the shift asks for. Before the window was locked to the pitch
    /// that was 4.8 times the partial's own energy; an *odd* number of periods
    /// is worse than no lock at all. So this guards the arithmetic in
    /// `Shift::window` that keeps the count even.
    #[test]
    fn a_shifted_tone_puts_its_energy_where_the_shift_says() {
        const N: usize = 8192;

        // Bin 40 at 48 kHz over 8192 samples, so that doubling and halving both
        // land on a bin of their own rather than between two.
        let hz = RATE * 40.0 / N as f32;

        for (voice, expected) in [(param::CHIPMUNK, 80usize), (param::GIANT, 20usize)] {
            // The end of the travel, where the ratio is exactly 2 or exactly a
            // half rather than something that lands between bins.
            let mut plugin = configured(&[(param::VOICE, voice as f32), (param::AMOUNT, 100.0)]);

            for _ in 0..12 {
                let mut warm = tone(hz, N);
                run(&mut plugin, &mut warm);
            }

            let mut block = tone(hz, N);
            run(&mut plugin, &mut block);

            let partial = bin(&block, expected);
            let total: f32 = (1..300).map(|k| bin(&block, k).powi(2)).sum::<f32>().sqrt();
            let junk = (total * total - partial * partial).max(0.0).sqrt() / partial;

            assert!(
                junk < 0.05,
                "{} put {junk:.3} of its partial's own energy somewhere else",
                param::VOICES[voice]
            );
        }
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
        let source = tone(220.0, 1024 * 17);
        let mut blocks = source.chunks(1024);

        // The sample the switch happens *after*, so that the first step measured
        // is the one across the switch rather than one against silence. Seeded
        // at zero this read whatever the ninth block happened to open on, which
        // is a full-scale step on a tone and says nothing about a splice.
        let mut last = 0.0f32;

        for chunk in blocks.by_ref().take(8) {
            let mut block = chunk.to_vec();
            run(&mut plugin, &mut block);
            last = block.last().copied().unwrap_or(0.0);
        }

        plugin.reconfigure(
            &settings(&[(param::VOICE, param::ROBOT as f32)]),
            &control(),
        );

        let mut worst = 0.0f32;

        for chunk in blocks.take(8) {
            let mut block = chunk.to_vec();
            run(&mut plugin, &mut block);

            for sample in &block {
                worst = worst.max((sample - last).abs());
                last = *sample;
            }
        }

        // A 220 Hz tone shifted up slopes about 0.023 a sample at this level, so
        // anything an order past that is a splice rather than a signal.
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
            .shift
            .channels
            .iter()
            .map(|c| (c.buffer.capacity(), c.buffer.as_ptr()))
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

        for (index, channel) in plugin.shift.channels.iter().enumerate() {
            assert_eq!(
                (channel.buffer.capacity(), channel.buffer.as_ptr()),
                shifters[index],
                "a shifter reallocated"
            );
        }

        for (index, channel) in plugin.channels.iter().enumerate() {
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

    /// **A swap onto a shifting voice does not step once the dip is over.**
    ///
    /// The dip is 12 ms down and 12 ms back, so anything the swap does after
    /// about 25 ms is out in the open with nothing fading over it. A voice
    /// swap used to put a step there: the landing wiped the shifter's delay
    /// lines, and the second of the two taps sits half a window behind the
    /// write head, so it read the hole that left until the write head lapped
    /// it -- and crossed from silence to full-scale audio in one sample.
    ///
    /// **Measured before the lines were kept warm**, on a 220 Hz tone at
    /// `amount` 50: every swap landing on a chipmunk stepped 0.219 at 34.73 ms,
    /// on a giant 0.164 at 36.25 ms, and on a demon 0.103 at 35.46 ms -- the
    /// same to five decimals from all six other voices, because what the lap
    /// depends on is the window and the destination's ratio and neither is a
    /// property of where the swap came from. The arrival time held to 0.01 ms
    /// from 44.1 kHz to 192 kHz; only the size moved, with where the tone
    /// happened to be when the tap crossed. Against the 0.023 the settled
    /// chipmunk slews on its own that is sixteen times over.
    ///
    /// The reading is against a plugin left on the destination throughout
    /// rather than against a fixed number, because what a voice slews on its
    /// own is the only thing a step has to be judged by, and a sweeping voice
    /// does not slew the same at every point of its sweep.
    #[test]
    fn a_voice_swap_onto_a_shifting_voice_does_not_step_once_the_dip_is_over() {
        const BLOCK: usize = 512;
        const SETTLE: f32 = 0.20;
        const AFTER_DIP: f32 = 0.030;

        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            for (from, to) in [
                (param::ROBOT, param::CHIPMUNK),
                (param::CHIPMUNK, param::GIANT),
                (param::GIANT, param::DEMON),
                (param::RADIO, param::CHIPMUNK),
            ] {
                let control = Ctx { rate, frames: 0 };
                let pick = |voice: usize| settings(&[(param::VOICE, voice as f32)]);

                let mut plugin = Voice::default();
                let mut reference = Voice::default();
                plugin.reconfigure(&pick(from), &control);
                reference.reconfigure(&pick(to), &control);

                let mut at = 0usize;
                let mut heard = Vec::new();
                let mut settled = Vec::new();

                let cycles = |plugin: &mut Voice,
                              reference: &mut Voice,
                              heard: &mut Vec<f32>,
                              settled: &mut Vec<f32>,
                              at: &mut usize,
                              blocks: usize| {
                    for _ in 0..blocks {
                        let source: Vec<_> = (*at..*at + BLOCK)
                            .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                            .collect();

                        *at += BLOCK;

                        let mut swapped = source.clone();
                        let mut reference_block = source;
                        run_at(plugin, &mut swapped, rate);
                        run_at(reference, &mut reference_block, rate);

                        assert!(
                            swapped.iter().all(|sample| sample.is_finite()),
                            "a swap from {from} to {to} at {rate} Hz left the numbers behind"
                        );

                        heard.extend_from_slice(&swapped);
                        settled.extend_from_slice(&reference_block);
                    }
                };

                let blocks = (rate * SETTLE / BLOCK as f32) as usize;
                cycles(
                    &mut plugin,
                    &mut reference,
                    &mut heard,
                    &mut settled,
                    &mut at,
                    blocks,
                );

                let requested = heard.len();
                plugin.reconfigure(&pick(to), &control);
                cycles(
                    &mut plugin,
                    &mut reference,
                    &mut heard,
                    &mut settled,
                    &mut at,
                    blocks,
                );

                assert_eq!(
                    plugin.playing, to,
                    "at {rate} Hz the swap from {from} never arrived"
                );
                assert_eq!(plugin.swap, super::Swap::Settled);

                let open = requested + (rate * AFTER_DIP) as usize;

                let step = |block: &[f32]| {
                    block
                        .windows(2)
                        .fold(0.0f32, |worst, pair| worst.max((pair[1] - pair[0]).abs()))
                };

                let across = step(&heard[open..]);
                let alone = step(&settled[open..]);

                assert!(
                    alone > 0.0,
                    "at {rate} Hz a settled {to} slews nothing, so there is \
                     nothing to judge the swap against"
                );

                assert!(
                    across < alone * 1.5,
                    "at {rate} Hz the swap from {from} to {to} stepped {across} \
                     with the dip long over, against the {alone} that voice \
                     slews on its own"
                );
            }
        }
    }

    /// **A swap onto the alien does not step once the fall is over.**
    ///
    /// The alien is a flanger reading its own output back, and the read tap
    /// sits up to [`super::FLANGE_MS`] behind the write head. A landing that
    /// left the line empty put a hole there for the tap to sit in until the
    /// write head lapped it, and crossing out of that hole is a step from
    /// silence into full-scale audio in one sample.
    ///
    /// **The landing phase is swept, and that is the point of this test.** How
    /// far behind the write head the tap sits is where the shared sweep happens
    /// to be when the voice lands, and the underwater is the voice that leaves
    /// it mid-travel. At the bottom of the sweep the delay is a millisecond and
    /// the lap is over before the fade has risen a tenth; near the top it is
    /// twelve, and the lap arrives at 23 to 24 ms with the fade at 0.92 to
    /// 1.00 -- out from under the dip entirely, because [`super::FLANGE_MS`]
    /// and `SWAP_MS` happen to be the same number.
    ///
    /// **A test that lands once misses it, and this one is exactly that test
    /// with the phase swept.** Run against a line left cold, the worst landing
    /// steps 0.193 at 44.1 kHz, 0.229 at 48, 0.219 at 96 and 0.197 at 192 --
    /// eight to thirty-seven times what a settled alien slews. But only 37 of
    /// the 64 phases fail at 44.1 kHz, 42 at 48, 53 at 96 and 61 at 192: a
    /// single landing would let this through two times in five at the rate
    /// most desks run at.
    ///
    /// The reading is from the end of the fall rather than from the request,
    /// because that is where the voice being left stops contributing anything:
    /// the fade is zero there, and everything after it is the alien alone.
    /// `alone` is what a plugin left on the alien throughout slews at its own
    /// worst over a whole turn of its sweep, because a fixed number cannot say
    /// what a sweeping voice is allowed to do.
    #[test]
    fn a_voice_swap_onto_the_alien_does_not_step_once_the_fall_is_over() {
        const BLOCK: usize = 256;
        const SETTLE: f32 = 0.20;
        const AFTER: f32 = 0.060;
        const PHASES: usize = 64;
        const AMOUNT: f32 = 50.0;

        // The fall is `SWAP_MS`, and the lap this is looking for arrives during
        // the rise after it.
        const AFTER_FALL: f32 = 0.012;

        let step = |block: &[f32]| {
            block
                .windows(2)
                .fold(0.0f32, |worst, pair| worst.max((pair[1] - pair[0]).abs()))
        };

        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            let control = Ctx { rate, frames: 0 };
            let pick =
                |voice: usize| settings(&[(param::VOICE, voice as f32), (param::AMOUNT, AMOUNT)]);

            let tone = |at: usize, frames: usize| -> Vec<f32> {
                (at..at + frames)
                    .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                    .collect()
            };

            let run = |plugin: &mut Voice, at: &mut usize, heard: &mut Vec<f32>, frames: usize| {
                let mut left = frames;

                while left > 0 {
                    let take = left.min(BLOCK);
                    let mut block = tone(*at, take);

                    *at += take;
                    left -= take;
                    run_at(plugin, &mut block, rate);
                    heard.extend_from_slice(&block);
                }
            };

            let settle = (rate * SETTLE) as usize;
            let after = (rate * AFTER) as usize;
            let turn = (rate / super::sweep_hz(param::UNDERWATER, AMOUNT * 0.01)) as usize;

            // One turn of the alien's own sweep is the widest a settled alien
            // gets to slew, and it is what every landing below is judged by.
            let mut reference = Voice::default();
            reference.reconfigure(&pick(param::ALIEN), &control);

            let mut at = 0usize;
            let mut settled = Vec::new();
            run(&mut reference, &mut at, &mut settled, settle + turn + after);
            let alone = step(&settled[settle..]);

            assert!(
                alone > 0.0,
                "at {rate} Hz a settled alien slews nothing, so there is nothing \
                 to judge a landing against"
            );

            for phase in 0..PHASES {
                let mut plugin = Voice::default();
                plugin.reconfigure(&pick(param::UNDERWATER), &control);

                let mut at = 0usize;
                let mut heard = Vec::new();
                run(
                    &mut plugin,
                    &mut at,
                    &mut heard,
                    settle + turn * phase / PHASES,
                );

                let requested = heard.len();
                plugin.reconfigure(&pick(param::ALIEN), &control);
                run(&mut plugin, &mut at, &mut heard, after);

                assert_eq!(
                    plugin.playing,
                    param::ALIEN,
                    "at {rate} Hz the landing at phase {phase} never arrived"
                );
                assert_eq!(plugin.swap, super::Swap::Settled);

                assert!(
                    heard.iter().all(|sample| sample.is_finite()),
                    "at {rate} Hz the landing at phase {phase} left the numbers behind"
                );

                let open = requested + (rate * AFTER_FALL) as usize;
                let across = step(&heard[open..]);

                assert!(
                    across < alone * 1.5,
                    "at {rate} Hz the landing at phase {phase} of {PHASES} stepped \
                     {across} with the fall over, against the {alone} a settled \
                     alien slews at its own worst"
                );
            }
        }
    }

    /// **The flanger's loop stops being run once what it holds has decayed, and
    /// not before.**
    ///
    /// Both halves matter. Stopping early leaves the line holding the last loud
    /// thing that went through, to be spliced in when the strip comes back;
    /// never stopping pays a feedback loop on every idle strip on a desk, which
    /// is what `benches/idle.rs` reads as the gap between `quiet_paths` and
    /// `quiet_cold_paths` -- 27.8 us a cycle over eight stereo strips, about
    /// half of what an idle voice changer costs at all.
    #[test]
    fn the_flanger_loop_stops_once_what_it_holds_has_decayed() {
        const BLOCK: usize = 256;

        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            let control = Ctx { rate, frames: 0 };
            let mut plugin = Voice::default();
            plugin.reconfigure(
                &settings(&[
                    (param::VOICE, param::UNDERWATER as f32),
                    (param::AMOUNT, 50.0),
                ]),
                &control,
            );

            let held = |plugin: &Voice| {
                plugin
                    .channels
                    .iter()
                    .flat_map(|channel| channel.flange.buffer.iter())
                    .fold(0.0f32, |worst, sample| worst.max(sample.abs()))
            };

            let mut at = 0usize;
            let tone = |plugin: &mut Voice, at: &mut usize, frames: usize| {
                let mut left = frames;

                while left > 0 {
                    let take = left.min(BLOCK);
                    let mut block: Vec<_> = (*at..*at + take)
                        .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                        .collect();

                    *at += take;
                    left -= take;
                    run_at(plugin, &mut block, rate);
                }
            };

            let hush = |plugin: &mut Voice, frames: usize| {
                let mut left = frames;

                while left > 0 {
                    let take = left.min(BLOCK);
                    let mut block = vec![0.0; take];

                    left -= take;
                    run_at(plugin, &mut block, rate);
                }
            };

            tone(&mut plugin, &mut at, (rate * 0.20) as usize);

            assert!(
                held(&plugin) > 0.0,
                "at {rate} Hz the loop held nothing after a fifth of a second of \
                 tone, so there is nothing for the gate to be judged on"
            );

            // The loop is worth running for as long as what is in it takes to
            // fall to `SILENT`, which is what `feedback_seconds` answers.
            let decayed = super::tail_frames(super::feedback_seconds(param::ALIEN), rate);

            hush(&mut plugin, decayed / 2);

            assert!(
                held(&plugin) > 0.0,
                "at {rate} Hz the loop was dropped half way through its own decay, \
                 which leaves the line holding what was going through to be spliced \
                 in when the strip comes back"
            );

            hush(&mut plugin, decayed / 2 + BLOCK * 2);

            assert_eq!(
                held(&plugin),
                0.0,
                "at {rate} Hz the loop was still being run with the signal gone \
                 longer than the loop takes to fall to silence"
            );

            // And it stays stopped rather than filling again on the next block.
            hush(&mut plugin, decayed);

            assert_eq!(
                held(&plugin),
                0.0,
                "at {rate} Hz the loop started again on a strip that is still quiet"
            );

            // The signal coming back takes it up again.
            tone(&mut plugin, &mut at, (rate * 0.05) as usize);

            assert!(
                held(&plugin) > 0.0,
                "at {rate} Hz the loop did not come back with the signal"
            );
        }
    }

    #[test]
    fn a_right_only_signal_keeps_the_unselected_flanger_fed() {
        const BLOCK: usize = 128;

        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for voice in [
                param::CHIPMUNK,
                param::GIANT,
                param::DEMON,
                param::ROBOT,
                param::RADIO,
                param::UNDERWATER,
            ] {
                let mut plugin = Voice::default();
                let ctx = Ctx {
                    rate,
                    frames: BLOCK,
                };
                plugin.reconfigure(
                    &settings(&[(param::VOICE, voice as f32), (param::AMOUNT, 50.0)]),
                    &ctx,
                );

                // Outlast the gate's entire decay with channel zero silent.
                // Every non-alien voice must keep the right flanger ready for
                // a later switch to the alien.
                let frames =
                    super::tail_frames(super::feedback_seconds(param::ALIEN), rate) + BLOCK * 4;

                for at in (0..frames).step_by(BLOCK) {
                    let mut left = [0.0; BLOCK];
                    let mut right = std::array::from_fn::<_, BLOCK, _>(|i| {
                        ((at + i) as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5
                    });
                    plugin.process(
                        &mut Blocks::new([left.as_mut_slice(), right.as_mut_slice()].into_iter()),
                        &Aux::default(),
                        &mut Outs::default(),
                        &ctx,
                        &mut Levels::default(),
                    );
                }

                assert!(
                    plugin.channels[1]
                        .flange
                        .buffer
                        .iter()
                        .any(|sample| sample.abs() > 0.1),
                    "voice {voice} at {rate} Hz lost the right-only flanger history"
                );
            }
        }
    }

    /// **A strip that goes quiet and comes back lands on the alien without a
    /// step.**
    ///
    /// The gate zeroes the flanger's line and stops running it once the signal
    /// has been gone long enough for what it held to have decayed. That is the
    /// one thing that could put back the splice keeping the line warm exists to
    /// avoid, so it is landed on from the far side of an idle stretch here:
    /// tone, silence for longer than the loop's own decay, tone again, and then
    /// the swap.
    ///
    /// The signal is given the loop's decay to come back in before the landing,
    /// because a line that has only just started running holds a fraction of
    /// itself whether or not a gate stopped it -- a strip that has been playing
    /// for ten milliseconds has a cold loop either way, and that is the plugin's
    /// own warm-up rather than anything this gate does.
    ///
    /// `amount` is 100 rather than 50 so a whole turn of the sweep is a third of
    /// a second rather than six tenths, which is what makes sweeping the landing
    /// phase across all of it affordable twice over.
    #[test]
    fn a_strip_that_goes_quiet_and_comes_back_lands_on_the_alien_without_a_step() {
        const BLOCK: usize = 256;
        const WARM: f32 = 0.15;
        const AFTER: f32 = 0.060;
        const PHASES: usize = 64;
        const AMOUNT: f32 = 100.0;
        const AFTER_FALL: f32 = 0.012;

        let step = |block: &[f32]| {
            block
                .windows(2)
                .fold(0.0f32, |worst, pair| worst.max((pair[1] - pair[0]).abs()))
        };

        for rate in [48_000.0f32, 192_000.0] {
            let control = Ctx { rate, frames: 0 };
            let pick =
                |voice: usize| settings(&[(param::VOICE, voice as f32), (param::AMOUNT, AMOUNT)]);

            let run = |plugin: &mut Voice,
                       at: &mut usize,
                       heard: &mut Vec<f32>,
                       frames: usize,
                       playing: bool| {
                let mut left = frames;

                while left > 0 {
                    let take = left.min(BLOCK);
                    let mut block: Vec<_> = match playing {
                        true => (*at..*at + take)
                            .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                            .collect(),
                        false => vec![0.0; take],
                    };

                    *at += take;
                    left -= take;
                    run_at(plugin, &mut block, rate);
                    heard.extend_from_slice(&block);
                }
            };

            let warm = (rate * WARM) as usize;
            let after = (rate * AFTER) as usize;
            let turn = (rate / super::sweep_hz(param::UNDERWATER, AMOUNT * 0.01)) as usize;

            // Longer than the loop takes to fall to silence, so the gate has
            // certainly fired by the time the signal comes back.
            let idle = super::tail_frames(super::feedback_seconds(param::ALIEN), rate) + warm;

            let mut reference = Voice::default();
            reference.reconfigure(&pick(param::ALIEN), &control);

            let mut at = 0usize;
            let mut settled = Vec::new();
            run(
                &mut reference,
                &mut at,
                &mut settled,
                warm + turn + after,
                true,
            );
            let alone = step(&settled[warm..]);

            assert!(alone > 0.0, "at {rate} Hz a settled alien slews nothing");

            for phase in 0..PHASES {
                let mut plugin = Voice::default();
                plugin.reconfigure(&pick(param::UNDERWATER), &control);

                let mut at = 0usize;
                let mut heard = Vec::new();

                run(&mut plugin, &mut at, &mut heard, warm, true);
                run(&mut plugin, &mut at, &mut heard, idle, false);

                assert_eq!(
                    plugin
                        .channels
                        .iter()
                        .flat_map(|channel| channel.flange.buffer.iter())
                        .fold(0.0f32, |worst, sample| worst.max(sample.abs())),
                    0.0,
                    "at {rate} Hz the gate never fired, so this is not landing from \
                     the far side of anything"
                );

                // The phase of the sweep at the landing is walked by giving the
                // signal a different stretch of the turn to come back in.
                run(
                    &mut plugin,
                    &mut at,
                    &mut heard,
                    warm + turn * phase / PHASES,
                    true,
                );

                let requested = heard.len();
                plugin.reconfigure(&pick(param::ALIEN), &control);
                run(&mut plugin, &mut at, &mut heard, after, true);

                assert_eq!(plugin.playing, param::ALIEN);
                assert_eq!(plugin.swap, super::Swap::Settled);

                let open = requested + (rate * AFTER_FALL) as usize;
                let across = step(&heard[open..]);

                assert!(
                    across < alone * 1.5,
                    "at {rate} Hz the landing at phase {phase} of {PHASES}, from the \
                     far side of an idle stretch, stepped {across} against the \
                     {alone} a settled alien slews at its own worst"
                );
            }
        }
    }

    /// **The shifter's lines stop being kept once the signal they hold has
    /// gone, and not before.**
    ///
    /// The mirror of `the_flanger_loop_stops_once_what_it_holds_has_decayed`
    /// for the other path a voice keeps warm behind itself, and simpler for the
    /// reason [`Shift::holding`] gives: the line holds the signal rather than
    /// what a loop made of it, so what has to elapse is the length of the read
    /// rather than the life of a feedback path.
    ///
    /// The line is much longer than it is ever read over -- it is provisioned
    /// for [`super::super::delay_line::MAX_RATE`] -- so "still holds something"
    /// is asked of the whole of it. That is enough to catch a gate that zeroed
    /// early, which is the failure that matters, because zeroing is all at once.
    #[test]
    fn the_shifters_lines_stop_being_kept_once_the_signal_has_gone() {
        const BLOCK: usize = 256;

        for rate in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
            let control = Ctx { rate, frames: 0 };
            let mut plugin = Voice::default();

            // A voice that does not shift, so the line behind it is held rather
            // than read: what this gate is about.
            plugin.reconfigure(
                &settings(&[(param::VOICE, param::ROBOT as f32), (param::AMOUNT, 50.0)]),
                &control,
            );

            let held = |plugin: &Voice| {
                plugin
                    .shift
                    .channels
                    .iter()
                    .flat_map(|shifter| shifter.buffer.iter())
                    .fold(0.0f32, |worst, sample| worst.max(sample.abs()))
            };

            let mut at = 0usize;
            let tone = |plugin: &mut Voice, at: &mut usize, frames: usize| {
                let mut left = frames;

                while left > 0 {
                    let take = left.min(BLOCK);
                    let mut block: Vec<_> = (*at..*at + take)
                        .map(|i| (i as f32 * core::f32::consts::TAU * 220.0 / rate).sin() * 0.5)
                        .collect();

                    *at += take;
                    left -= take;
                    run_at(plugin, &mut block, rate);
                }
            };

            let hush = |plugin: &mut Voice, frames: usize| {
                let mut left = frames;

                while left > 0 {
                    let take = left.min(BLOCK);
                    let mut block = vec![0.0; take];

                    left -= take;
                    run_at(plugin, &mut block, rate);
                }
            };

            tone(&mut plugin, &mut at, (rate * 0.20) as usize);

            assert!(
                held(&plugin) > 0.0,
                "at {rate} Hz the line held nothing after a fifth of a second of \
                 tone, so there is nothing for the gate to be judged on"
            );

            // How far behind the write head the line can still be read, which
            // is how long what is in it stays worth keeping.
            let read = plugin.shift.tail(rate);

            hush(&mut plugin, read / 2);

            assert!(
                held(&plugin) > 0.0,
                "at {rate} Hz the line was dropped half way through the stretch it \
                 can still be read over, which leaves what was going through in it \
                 to be spliced in when a shifting voice is taken up"
            );

            hush(&mut plugin, read / 2 + BLOCK * 2);

            assert_eq!(
                held(&plugin),
                0.0,
                "at {rate} Hz the line was still being kept with the signal gone \
                 longer than the line is ever read over"
            );

            hush(&mut plugin, read);

            assert_eq!(
                held(&plugin),
                0.0,
                "at {rate} Hz the line started being kept again on a strip that is \
                 still quiet"
            );

            tone(&mut plugin, &mut at, (rate * 0.05) as usize);

            assert!(
                held(&plugin) > 0.0,
                "at {rate} Hz the line did not come back with the signal"
            );
        }
    }

    #[test]
    fn a_right_only_signal_keeps_the_unselected_voice_shifter_fed() {
        let mut plugin = configured(&[(param::VOICE, param::ROBOT as f32)]);
        let ctx = Ctx {
            rate: RATE,
            frames: 128,
        };

        for at in (0..RATE as usize / 4).step_by(ctx.frames) {
            let mut left = [0.0; 128];
            let mut right = std::array::from_fn::<_, 128, _>(|i| {
                ((at + i) as f32 * core::f32::consts::TAU * 220.0 / RATE).sin() * 0.5
            });
            plugin.process(
                &mut Blocks::new([left.as_mut_slice(), right.as_mut_slice()].into_iter()),
                &Aux::default(),
                &mut Outs::default(),
                &ctx,
                &mut Levels::default(),
            );
        }

        assert!(
            plugin.shift.channels[1]
                .buffer
                .iter()
                .any(|sample| sample.abs() > 0.1)
        );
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
