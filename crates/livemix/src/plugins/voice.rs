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

/// The window a pitch shifter aims for. Long enough that a voice keeps its
/// body, short enough that the doubling it makes reads as character rather than
/// as an echo -- and only ever *aimed* for, because what the window is actually
/// set to is the nearest whole number of periods to it. See [`Pitch`].
const WINDOW_MS: f32 = 40.0;

/// The longest delay the flanger sweeps to.
const FLANGE_MS: f32 = 12.0;

/// How long the wet path takes to fall to silence and come back when the voice
/// is changed. Long enough not to click, short enough to feel like a switch.
const SWAP_MS: f32 = 12.0;

/// How many all-pass stages the phaser sweeps. Four is the usual number: enough
/// notches to be heard as movement rather than as a filter.
const PHASER_STAGES: usize = 4;

/// How fast the shifter's window glides to a new lock, per sample. The reference
/// uses the same figure; it covers most of a move in about ten milliseconds,
/// which is quick enough to follow a voice and slow enough not to splice.
const WINDOW_GLIDE: f32 = 0.002;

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
    cents: f32,
    amount: f32,
    mix: f32,
    gain: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            voice: param::CHIPMUNK,
            cents: 0.0,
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

/// How far the pitch search is decimated before it correlates. A period is
/// hundreds of samples where a lag search is quadratic in the range, and no
/// voice has a fundamental anywhere near the eighth of the rate this leaves.
const DECIMATE: usize = 8;

/// The decimated history the search runs over, which has to hold two of the
/// longest period it looks for.
const HISTORY: usize = 256;

/// The slowest and fastest a voice is looked for.
const MIN_HZ: f32 = 70.0;
const MAX_HZ: f32 = 1000.0;

/// Below this the input is taken as silence and the last period kept, because a
/// window that falls back to a fixed length is the artefact this exists to
/// avoid.
const QUIET: f32 = 1e-4;

/// The full-rate history the refinement reads, which has to hold the longest
/// period it looks for and the support it correlates over on top.
const FULL: usize = 2048;

/// How many samples each full-rate correlation runs over. Fixed for every lag,
/// because a support that shrank with the lag would tilt the parabola drawn
/// through the answer -- which is the whole point of the refinement.
const SUPPORT: usize = 512;

/// **The period the shifter locks its window to.**
///
/// A two-tap shifter crossfades between reads half a window apart, and those two
/// reads only line up where the window is a whole number of periods of what is
/// going through it. Anywhere else they comb, and the comb sweeps -- which is
/// heard as the shift being dirty rather than as a filter. Measured on a 234 Hz
/// tone shifted by 1.6: a fixed 40 ms window buries the answer under five times
/// its own energy in sidebands, and a window of whole periods leaves none at
/// all.
///
/// **It does not need to find the fundamental**, only *a* period: twice the
/// period is still a whole number of them, so the octave errors autocorrelation
/// is prone to cost nothing here. What it does need is to be right to about half
/// a percent, which is what the parabola through the peak buys.
struct Pitch {
    history: [f32; HISTORY],
    write: usize,
    full: [f32; FULL],
    full_write: usize,
    low: f32,
    countdown: usize,
    /// The period in samples at the full rate, or zero until one is found.
    period: f32,
}

impl Pitch {
    fn new() -> Self {
        Self {
            history: [0.0; HISTORY],
            write: 0,
            full: [0.0; FULL],
            full_write: 0,
            low: 0.0,
            countdown: 0,
            period: 0.0,
        }
    }

    fn clear(&mut self) {
        self.history = [0.0; HISTORY];
        self.write = 0;
        self.full = [0.0; FULL];
        self.full_write = 0;
        self.low = 0.0;
        self.countdown = 0;
        self.period = 0.0;
    }

    /// Take one sample in at the full rate, keeping every `DECIMATE`th under a
    /// one-pole that stands in for the anti-alias filter a decimation wants.
    #[inline]
    fn feed(&mut self, sample: f32) {
        self.full[self.full_write] = sample;
        self.full_write = (self.full_write + 1) % FULL;

        self.low += (sample - self.low) * 0.35;

        if self.countdown > 0 {
            self.countdown -= 1;
            return;
        }

        self.countdown = DECIMATE - 1;
        self.history[self.write] = self.low;
        self.write = (self.write + 1) % HISTORY;
    }

    /// Search the history for the period, and keep it where nothing is found.
    /// Run once a block rather than once a sample: a voice does not change pitch
    /// within a buffer, and the search is the expensive part of this plugin.
    fn search(&mut self, rate: f32) {
        if rate <= 0.0 {
            return;
        }

        // Oldest first, so that a lag is a plain offset.
        let mut window = [0.0f32; HISTORY];

        for (index, slot) in window.iter_mut().enumerate() {
            *slot = self.history[(self.write + index) % HISTORY];
        }

        let energy: f32 = window.iter().map(|s| s * s).sum();

        if energy < QUIET {
            return;
        }

        let decimated = rate / DECIMATE as f32;
        let min_lag = ((decimated / MAX_HZ).ceil() as usize).max(2);
        let max_lag = ((decimated / MIN_HZ).floor() as usize).min(HISTORY / 2 - 2);

        if min_lag >= max_lag {
            return;
        }

        let correlate = |lag: usize| -> f32 {
            let len = HISTORY - lag;
            let mut sum = 0.0;
            let mut here = 0.0;
            let mut there = 0.0;

            for index in 0..len {
                let a = window[index];
                let b = window[index + lag];
                sum += a * b;
                here += a * a;
                there += b * b;
            }

            let norm = (here * there).sqrt();

            if norm > 0.0 { sum / norm } else { 0.0 }
        };

        let mut best = min_lag;
        let mut best_score = f32::MIN;

        for lag in min_lag..=max_lag {
            let score = correlate(lag);

            if score > best_score {
                best_score = score;
                best = lag;
            }
        }

        // Nothing periodic enough to lock to; what is there is kept.
        if best_score < 0.5 {
            return;
        }

        self.refine(best * DECIMATE);
    }

    /// **Turn a coarse lag into one worth locking a window to.** The decimated
    /// search says roughly where the period is; a whole-lag answer there is
    /// eight samples wide, which on a voice is several percent and well past
    /// what the window can absorb. So the neighbourhood is walked again at the
    /// full rate, over a support that does not change with the lag, and a
    /// parabola drawn through the best three.
    fn refine(&mut self, coarse: usize) {
        let base = FULL - SUPPORT;

        let correlate = |lag: usize| -> f32 {
            if lag == 0 || lag > base {
                return 0.0;
            }

            let mut sum = 0.0;
            let mut here = 0.0;
            let mut there = 0.0;

            for index in 0..SUPPORT {
                // Oldest first, so a lag is a plain offset back from the write
                // head rather than a wrap to reason about twice.
                let a = self.full[(self.full_write + base + index) % FULL];
                let b = self.full[(self.full_write + base + index - lag) % FULL];
                sum += a * b;
                here += a * a;
                there += b * b;
            }

            let norm = (here * there).sqrt();

            if norm > 0.0 { sum / norm } else { 0.0 }
        };

        let low = coarse.saturating_sub(DECIMATE).max(1);
        let high = (coarse + DECIMATE).min(base - 1);

        if low >= high {
            return;
        }

        let mut best = low;
        let mut best_score = f32::MIN;

        for lag in low..=high {
            let score = correlate(lag);

            if score > best_score {
                best_score = score;
                best = lag;
            }
        }

        if best <= 1 || best + 1 > base {
            return;
        }

        let (before, after) = (correlate(best - 1), correlate(best + 1));
        let divisor = before - 2.0 * best_score + after;

        let offset = if divisor.abs() > 1e-9 {
            (0.5 * (before - after) / divisor).clamp(-0.5, 0.5)
        } else {
            0.0
        };

        self.period = best as f32 + offset;
    }
}

/// **A pitch shifter, as a delay line read at a phase that moves.** Two taps a
/// half-window apart, each under a triangle envelope, so that the read wrapping
/// past the write is crossfaded rather than heard. The artefacts are the
/// well-known ones for this construction and are part of the character.
struct Shifter {
    buffer: Vec<f32>,
    write: usize,
    phase: f32,
    /// The window in use, which glides toward what the lock asks for rather
    /// than stepping to it: a window that jumped would splice the two reads.
    window: f32,
}

impl Shifter {
    fn new() -> Self {
        Self {
            buffer: vec![0.0; memory_for(WINDOW_MS) * 2],
            write: 0,
            phase: 0.0,
            window: 0.0,
        }
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
        self.window = 0.0;
    }

    /// One sample in, one out, at `ratio` times the pitch. `wanted` is the
    /// window the lock asks for, in samples; it never exceeds half the buffer,
    /// which is what keeps the read behind the write.
    fn process(&mut self, input: f32, ratio: f32, wanted: f32) -> f32 {
        let len = self.buffer.len();

        if len == 0 || wanted < 1.0 {
            return input;
        }

        if self.window <= 0.0 {
            self.window = wanted;
        } else {
            self.window += (wanted - self.window) * WINDOW_GLIDE;
        }

        let window = self.window;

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
    /// One period for the whole plugin: what is going through is one voice, and
    /// the side it arrives on does not change its pitch.
    pitch: Pitch,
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
            pitch: Pitch::new(),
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
            // A hundred cents is a semitone and twelve hundred an octave, which
            // is what makes this the one voice you dial rather than pick.
            param::PITCH => (self.config.cents / 1200.0).exp2(),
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
            param::CHIPMUNK | param::GIANT | param::PITCH => {
                state.shifter.process(dry, ratio, window)
            }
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
            cents: get(param::CENTS),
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

        let aim = (rate * (WINDOW_MS / 1000.0)).max(1.0);
        let shifting = param::shifts(self.playing);

        // The search is the expensive part, so it runs once a block rather than
        // once a sample: a voice does not change pitch inside one buffer.
        if shifting {
            self.pitch.search(rate);
        }

        let longest = self
            .channels
            .first()
            .map_or(aim, |c| (c.shifter.buffer.len() as f32 * 0.5) - 1.0)
            .max(1.0);

        // **An even number of periods, never an odd one.** The two reads sit
        // half a window apart, so the half has to be a whole number of periods
        // too or they land antiphase and cancel. Measured on a 234 Hz tone
        // shifted by 1.6: two, four, eight and ten periods leave no sidebands
        // at all, where three, five, nine and eleven bury the answer under
        // between nine and sixty thousand times its own energy.
        //
        // It also makes the octave errors autocorrelation is prone to harmless:
        // an even count of a period that is really three of them is still even.
        let window = match self.pitch.period {
            period if period >= 1.0 => {
                let pairs = (aim / (period * 2.0)).round().max(1.0);
                (period * 2.0 * pairs).min(longest)
            }
            _ => aim,
        };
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

                if channel == 0 {
                    self.pitch.feed(dry);
                }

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

        self.pitch.clear();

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

    /// **Cents are cents.** Twelve hundred of them is an octave and seven
    /// hundred a fifth, and the partial has to land on the bin that says so
    /// rather than merely somewhere higher.
    #[test]
    fn a_shift_in_cents_lands_where_the_cents_say() {
        const N: usize = 8192;

        // Bin 24 at 48 kHz over 8192 samples. An octave up is bin 48 and a
        // fifth up is bin 36, both whole bins, so neither leaks.
        let hz = RATE * 24.0 / N as f32;

        for (cents, expected) in [(1200.0f32, 48usize), (701.955, 36), (-1200.0, 12)] {
            let mut plugin =
                configured(&[(param::VOICE, param::PITCH as f32), (param::CENTS, cents)]);

            let source = tone(hz, N * 14);
            let mut blocks = source.chunks(N);

            for chunk in blocks.by_ref().take(12) {
                let mut warm = chunk.to_vec();
                run(&mut plugin, &mut warm);
            }

            let mut block = blocks.next().unwrap().to_vec();
            run(&mut plugin, &mut block);

            let peak = (1..300)
                .max_by(|a, b| bin(&block, *a).partial_cmp(&bin(&block, *b)).unwrap())
                .unwrap();

            assert_eq!(
                peak, expected,
                "{cents:+} cents put the tone on bin {peak}, not {expected}"
            );
        }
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
    /// `Voice::process` that keeps the count even.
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

        for chunk in blocks.by_ref().take(8) {
            let mut block = chunk.to_vec();
            run(&mut plugin, &mut block);
        }

        plugin.reconfigure(
            &settings(&[(param::VOICE, param::ROBOT as f32)]),
            &control(),
        );

        let mut worst = 0.0f32;
        let mut last = 0.0f32;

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
