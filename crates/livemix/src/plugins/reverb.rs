//! An algorithmic reverb, and the two halves of the mix it hands back.
//!
//! The reverberator is a feedback delay network: eight delay lines recirculated
//! through a unitary mixing matrix, so every echo becomes eight and the density
//! climbs until repeats stop being countable. The input is diffused through a
//! run of allpasses first, which is what keeps the first few milliseconds from
//! sounding like discrete taps.
//!
//! Two things are worth knowing before changing anything here:
//!
//! - Delay memory is provisioned once, when the plugin is instantiated, for the
//!   longest anything may be asked to hold at [`MAX_RATE`], a little under a
//!   megabyte. [`Plugin::reconfigure`] runs on the audio thread, so it may only
//!   ever compute *indices* into that memory, never resize it.
//! - Feeding the network is scaled by how much it is already recirculating, so
//!   `decay` changes how long the tail lasts rather than how loud it is.
//!   Without that, the reverb time doubles as a volume control and `mix` stops
//!   meaning anything.

use std::collections::BTreeMap;

use api::{ConfigValue, MAX_CHANNELS, PluginKind};
use dsp::descriptor::reverb as param;

use crate::audio_math as math;

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, setting};

// The network produces a stereo pair, and the block it renders into is where
// that pair goes. A wider block would need an answer for where the channels
// beyond the second come from, and there is no good one that is not a decision.
const _: () = assert!(
    MAX_CHANNELS == 2,
    "the reverberator's output is a stereo pair"
);

/// How many delay lines the network recirculates.
const LINES: usize = param::LINES;

/// How many allpass stages diffuse the input before it reaches the network.
const DIFFUSERS: usize = param::DIFFUSERS;

/// The highest sample rate the delay memory is provisioned for.
///
/// Above it the delays are clamped to the memory that exists, so a graph
/// running faster than this reverberates in a smaller room rather than reading
/// past the end of a buffer or asking the audio thread for more.
const MAX_RATE: f32 = 192_000.0;

/// The length of each delay line, in milliseconds, at full size.
///
/// Mutually indivisible so their echoes never line up: two lines whose lengths
/// share a factor repeat together, and what should be a wash becomes a pitch.
const LINE_MS: [f32; LINES] = [42.1, 47.3, 53.9, 59.3, 67.1, 73.7, 79.3, 87.1];

/// The length of each input diffuser, per channel, at full size. The two
/// channels differ so the pair arriving at the network is already decorrelated.
const DIFFUSER_MS: [[f32; DIFFUSERS]; MAX_CHANNELS] =
    [[4.77, 6.91, 10.13, 14.29], [5.31, 7.73, 11.21, 15.73]];

/// The shortest the room gets. Size scales every delay in the network, and a
/// network scaled all the way to nothing is a comb filter rather than a room.
const MIN_SIZE: f32 = 0.25;

/// The strongest an allpass may be driven.
///
/// A Schroeder allpass is only unconditionally stable below one, and the last
/// stretch before it buys ringing rather than diffusion.
const MAX_DIFFUSION: f32 = 0.7;

/// How far the recirculation gain may be pushed. Strictly below one, because at
/// one the network stops decaying and starts accumulating.
const MAX_FEEDBACK: f32 = 0.9995;

/// The mixing matrix, as the one coefficient a Householder reflection needs.
///
/// `y = x - HOUSEHOLDER * sum(x)` reflects the whole vector about a plane,
/// which is unitary at any size: the network redistributes energy between its
/// lines without creating or destroying any, so the only thing setting the
/// decay is the per-line gain.
const HOUSEHOLDER: f32 = 2.0 / LINES as f32;

/// What each side's output tap is scaled by.
///
/// Half the lines land on each side and they are mutually uncorrelated, so
/// their sum grows as the square root of how many there are.
const TAP_SCALE: f32 = 0.5;

/// How much delay memory a line of `ms` needs, in samples.
fn memory_for(ms: f32) -> usize {
    (ms * 0.001 * MAX_RATE).ceil() as usize + 1
}

/// A time in milliseconds as a number of samples, bounded by what exists.
fn delay_samples(ms: f32, rate: f32, longest: usize) -> usize {
    let samples = (ms * 0.001 * rate).round();

    if !samples.is_finite() || samples <= 0.0 {
        return 0;
    }

    (samples as usize).min(longest)
}

/// The coefficient of a one-pole filter turning over at `hz`.
fn pole(hz: f32, rate: f32) -> f32 {
    if rate <= 0.0 {
        return 1.0;
    }

    let coeff = 1.0 - (-std::f32::consts::TAU * hz / rate).exp();

    if !coeff.is_finite() {
        return 1.0;
    }

    coeff.clamp(0.0, 1.0)
}

/// A fixed-capacity delay line.
///
/// The buffer is the plugin's whole memory footprint and is never resized: a
/// shorter delay is a nearer read, not a smaller buffer.
struct Delay {
    buffer: Vec<f32>,
    write: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self {
            buffer: vec![0.0; len.max(1)],
            write: 0,
        }
    }

    /// The longest delay this line can be asked for.
    #[inline]
    fn longest(&self) -> usize {
        self.buffer.len()
    }

    /// The sample written `delay` steps ago.
    ///
    /// The clamp is deliberately kept here rather than hoisted to the caller.
    /// It is the second line of defence behind [`delay_samples`], and dropping
    /// it turns a total function into one whose misuse panics on the audio
    /// thread, worth more than the few percent it costs the feedback network.
    #[inline]
    fn peek(&self, delay: usize) -> f32 {
        let len = self.buffer.len();
        let delay = delay.clamp(1, len);

        let read = if self.write >= delay {
            self.write - delay
        } else {
            self.write + len - delay
        };

        self.buffer[read]
    }

    #[inline]
    fn push(&mut self, sample: f32) {
        self.buffer[self.write] = sample;
        self.write += 1;

        if self.write == self.buffer.len() {
            self.write = 0;
        }
    }

    /// Push a sample and take the one `delay` steps behind it.
    ///
    /// A delay of nothing is the sample itself rather than the nearest one the
    /// buffer holds, so a pre-delay turned all the way down is transparent
    /// instead of costing a sample.
    #[inline]
    fn step(&mut self, input: f32, delay: usize) -> f32 {
        if delay == 0 {
            self.push(input);
            return input;
        }

        let out = self.peek(delay);
        self.push(input);
        out
    }

    /// One stage of allpass diffusion through this line.
    #[inline]
    fn allpass(&mut self, input: f32, delay: usize, g: f32) -> f32 {
        let delayed = self.peek(delay);
        let stored = input + g * delayed;
        self.push(stored);
        delayed - g * stored
    }

    #[inline]
    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
    }
}

/// Everything the per-sample loop needs, derived once per parameter change.
#[derive(Clone, Copy)]
struct Config {
    predelay: usize,
    line: [usize; LINES],
    diffuser: [[usize; DIFFUSERS]; MAX_CHANNELS],
    diffusion: f32,
    feedback: [f32; LINES],
    /// How hard the input is fed into each line, given how much of it the
    /// network is already holding on to.
    inject: f32,
    damping: f32,
    low_cut: f32,
    width: f32,
    /// The share of the main output that is reverberation, from none to all.
    mix: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            predelay: 0,
            line: [0; LINES],
            diffuser: [[0; DIFFUSERS]; MAX_CHANNELS],
            diffusion: 0.0,
            feedback: [0.0; LINES],
            inject: 0.0,
            damping: 1.0,
            low_cut: 0.0,
            width: 1.0,
            // Until the plugin has been configured the network holds nothing,
            // so a block that somehow reached it is handed straight back.
            mix: 0.0,
        }
    }
}

pub(super) struct Reverb {
    config: Config,
    predelay: [Delay; MAX_CHANNELS],
    diffusers: [[Delay; DIFFUSERS]; MAX_CHANNELS],
    lines: [Delay; LINES],
    /// The damping filter's memory, one per line.
    damped: [f32; LINES],
    /// The low-cut filter's memory, one per line.
    cut: [f32; LINES],
    /// The balance the previous block ended on, so a moved control crossfades
    /// across a block rather than stepping at its edge.
    applied_mix: f32,
    /// The signal as it arrived. The main output is a mix *of* it and
    /// processing is in place, so by the time the mix happens the block no
    /// longer holds what went into it.
    dry: [Vec<f32>; MAX_CHANNELS],
    /// The reverberation alone, with none of the signal that caused it.
    wet: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Reverb {
    fn default() -> Self {
        Self {
            config: Config::default(),
            predelay: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_PREDELAY_MS))),
            diffusers: std::array::from_fn(|channel| {
                std::array::from_fn(|stage| Delay::new(memory_for(DIFFUSER_MS[channel][stage])))
            }),
            lines: std::array::from_fn(|line| Delay::new(memory_for(LINE_MS[line]))),
            damped: [0.0; LINES],
            cut: [0.0; LINES],
            applied_mix: 0.0,
            // A graph quantum cannot exceed this size. Reserving here keeps a
            // first block, and every later block-size change within the graph's
            // contract, from asking the allocator for memory on the audio
            // thread.
            dry: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            wet: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Reverb {
    /// Run the network over one sample pair, returning the reverberation of it.
    #[inline]
    fn step(&mut self, left: f32, right: f32) -> (f32, f32) {
        let Self {
            config,
            predelay,
            diffusers,
            lines,
            damped,
            cut,
            ..
        } = self;

        let mut fed = [
            predelay[0].step(left, config.predelay),
            predelay[1].step(right, config.predelay),
        ];

        for (channel, signal) in fed.iter_mut().enumerate() {
            for (stage, diffuser) in diffusers[channel].iter_mut().enumerate() {
                *signal =
                    diffuser.allpass(*signal, config.diffuser[channel][stage], config.diffusion);
            }
        }

        let mut read = [0.0f32; LINES];

        for (index, line) in lines.iter().enumerate() {
            read[index] = line.peek(config.line[index]);
        }

        // The output is taken from the lines before the feedback path touches
        // them, so damping shapes how the tail decays without also dulling the
        // reverberation on its way out.
        let mut wet_left = 0.0;
        let mut wet_right = 0.0;

        for (index, sample) in read.iter().enumerate() {
            if index % 2 == 0 {
                wet_left += *sample;
            } else {
                wet_right += *sample;
            }
        }

        let mut feedback = read;

        for (index, sample) in feedback.iter_mut().enumerate() {
            let mut value = *sample * config.feedback[index];

            // Damping first: it is what decides how long each part of the
            // spectrum survives being recirculated.
            damped[index] += config.damping * (value - damped[index]);
            value = damped[index];

            // A one-pole low-pass subtracted from its own input is the
            // high-pass of it, and at the bottom of its range it is a DC
            // blocker, which a network this recirculant needs whether or not
            // anyone asks for one.
            cut[index] += config.low_cut * (value - cut[index]);
            *sample = value - cut[index];
        }

        let reflected = feedback.iter().sum::<f32>() * HOUSEHOLDER;

        for (index, line) in lines.iter_mut().enumerate() {
            let injected = if index % 2 == 0 { fed[0] } else { fed[1] };
            line.push(feedback[index] - reflected + injected * config.inject);
        }

        (wet_left * TAP_SCALE, wet_right * TAP_SCALE)
    }

    /// Render one of the halves of the mix into whatever is listening to it.
    fn tap(source: &[Vec<f32>; MAX_CHANNELS], channels: usize, into: &mut Blocks<'_>) {
        for channel in 0..channels.min(into.channels()) {
            let Some(block) = into.get_mut(channel) else {
                continue;
            };

            let len = block.len().min(source[channel].len());
            block[..len].copy_from_slice(&source[channel][..len]);
        }
    }
}

impl Plugin for Reverb {
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, ConfigValue>, ctx: &Ctx) {
        let get = |index| setting(PluginKind::Reverb, settings, index);

        let rate = ctx.rate;
        let size = MIN_SIZE + (1.0 - MIN_SIZE) * (get(param::SIZE) * 0.01);
        let decay = get(param::DECAY) * 0.001;

        // At least one step: a line that recirculates instantly is not a delay
        // line, and [`Delay::peek`] takes the floor as a precondition.
        let line: [usize; LINES] = std::array::from_fn(|index| {
            delay_samples(LINE_MS[index] * size, rate, self.lines[index].longest()).max(1)
        });

        // A line's share of the decay is how many times it goes round in the
        // time the tail is meant to take to fall 60 dB, which is what makes
        // `decay` mean the same thing however long the lines are.
        let feedback: [f32; LINES] = std::array::from_fn(|index| {
            let seconds = line[index] as f32 / rate.max(1.0);

            if decay <= 0.0 || seconds <= 0.0 {
                return 0.0;
            }

            10f32.powf(-3.0 * seconds / decay).min(MAX_FEEDBACK)
        });

        // How much of every sample the network keeps, averaged over its lines.
        // Feeding it the complement of that is what stops a long decay from
        // being a loud one as well as a long one.
        let held = feedback.iter().sum::<f32>() / LINES as f32;
        let inject = (1.0 - held * held).max(0.0).sqrt().max(f32::EPSILON);

        self.config = Config {
            predelay: delay_samples(get(param::PREDELAY), rate, self.predelay[0].longest()),
            line,
            // As with the lines above, an allpass stage peeks directly and so
            // takes the same floor.
            diffuser: std::array::from_fn(|channel| {
                std::array::from_fn(|stage| {
                    delay_samples(
                        DIFFUSER_MS[channel][stage] * size,
                        rate,
                        self.diffusers[channel][stage].longest(),
                    )
                    .max(1)
                })
            }),
            diffusion: get(param::DIFFUSION) * 0.01 * MAX_DIFFUSION,
            feedback,
            inject,
            damping: pole(get(param::DAMPING), rate),
            low_cut: pole(get(param::LOW_CUT), rate),
            width: get(param::WIDTH) * 0.01,
            mix: get(param::MIX) * 0.01,
        };
    }

    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        _: &Aux<'_>,
        outs: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);
        let frames = ctx.frames;

        if channels == 0 || frames == 0 {
            return;
        }

        for buffer in self.dry.iter_mut().chain(&mut self.wet) {
            // Every element below the block length is overwritten. In
            // particular, do not clear first: only a change in block size ever
            // touches the allocation.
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

        // A mono block still gets the whole network: the pair it is fed is the
        // same signal twice, and what comes back is folded down again below.
        let stereo = channels > 1;
        let width = self.config.width;

        for frame in 0..frames {
            let left = self.dry[0][frame];
            let right = if stereo { self.dry[1][frame] } else { left };

            let (wet_left, wet_right) = self.step(left, right);

            // Width trims the side signal rather than the sides, so a reverb
            // narrowed all the way is still the whole network in the middle
            // rather than half of it on one side.
            let mid = (wet_left + wet_right) * 0.5;

            if stereo {
                let side = (wet_left - wet_right) * 0.5 * width;
                self.wet[0][frame] = mid + side;
                self.wet[1][frame] = mid - side;
            } else {
                self.wet[0][frame] = mid;
            }
        }

        // Both halves ramp to where the control now is, so moving it during a
        // block is a crossfade rather than a step at the block's edge.
        let start = self.applied_mix;
        let end = self.config.mix;
        let mut output_peak = 0.0f32;

        for channel in 0..channels {
            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            math::copy_ramp(block, &self.dry[channel], 1.0 - start, 1.0 - end);
            math::add_ramp(block, &self.wet[channel], start, end);

            for sample in block.iter() {
                output_peak = output_peak.max(sample.abs());
            }
        }

        self.applied_mix = end;

        // The two halves the main output was mixed from, for whatever is
        // listening to them. Usually nothing is, and then rendering them costs
        // the block that is being processed nothing at all.
        if let Some(tap) = outs.get_mut(dsp::OUTPUT_DRY) {
            Self::tap(&self.dry, channels, tap);
        }

        if let Some(tap) = outs.get_mut(dsp::OUTPUT_WET) {
            Self::tap(&self.wet, channels, tap);
        }

        levels.set(dsp::to_db(input_peak), dsp::to_db(output_peak));
    }

    fn reset(&mut self) {
        for delay in self
            .predelay
            .iter_mut()
            .chain(self.diffusers.iter_mut().flatten())
            .chain(&mut self.lines)
        {
            delay.clear();
        }

        self.damped = [0.0; LINES];
        self.cut = [0.0; LINES];
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{ConfigValue, PluginKind};
    use dsp::descriptor::reverb as param;

    use super::{Aux, Blocks, ConfigKey, Ctx, Delay, Levels, Outs, Plugin, Reverb};

    const RATE: f32 = 48_000.0;

    /// The plugin as the chain would hand it to the audio thread: every
    /// descriptor default, decoded through the descriptor.
    fn configured(overrides: &[(usize, f32)]) -> Reverb {
        let descriptor = dsp::descriptor(PluginKind::Reverb);
        let mut settings = BTreeMap::new();

        for (index, p) in descriptor.params.iter().enumerate() {
            let value = overrides
                .iter()
                .find(|(over, _)| *over == index)
                .map(|(_, value)| *value)
                .unwrap_or(p.default);

            settings.insert(p.key.parse::<ConfigKey>().unwrap(), p.encode(value));
        }

        let mut reverb = Reverb::default();

        reverb.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );

        reverb
    }

    fn run(reverb: &mut Reverb, left: &mut [f32], right: &mut [f32]) {
        let ctx = Ctx {
            rate: RATE,
            frames: left.len(),
        };

        let mut blocks = Blocks::new([left, right].into_iter());

        reverb.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );
    }

    fn peak(block: &[f32]) -> f32 {
        block.iter().fold(0.0f32, |peak, s| peak.max(s.abs()))
    }

    #[test]
    fn a_dry_reverb_hands_the_block_straight_back() {
        // The mix is the only level: at none of it, what comes out is what went
        // in, sample for sample, however loud the tail behind it has become.
        let mut reverb = configured(&[(param::MIX, 0.0)]);

        let mut left = vec![0.0f32; 256];
        let mut right = vec![0.0f32; 256];
        left[0] = 1.0;
        right[0] = 1.0;

        let expected = left.clone();
        run(&mut reverb, &mut left, &mut right);
        assert_eq!(left, expected);

        let mut left = vec![0.25f32; 256];
        let mut right = vec![0.25f32; 256];
        let expected = left.clone();
        run(&mut reverb, &mut left, &mut right);
        assert_eq!(left, expected);
    }

    #[test]
    fn an_impulse_leaves_a_tail_that_decays() {
        let mut reverb = configured(&[(param::MIX, 100.0), (param::DECAY, 1000.0)]);

        let mut left = vec![0.0f32; 4096];
        let mut right = vec![0.0f32; 4096];
        left[0] = 1.0;
        right[0] = 1.0;
        run(&mut reverb, &mut left, &mut right);

        // Silence from here on, so everything that follows is reverberation and
        // nothing else.
        let mut tail = Vec::new();

        for _ in 0..16 {
            let mut left = vec![0.0f32; 4096];
            let mut right = vec![0.0f32; 4096];
            run(&mut reverb, &mut left, &mut right);
            tail.push(peak(&left));
        }

        assert!(tail.iter().all(|p| p.is_finite()), "{tail:?}");
        assert!(tail[0] > 0.0, "an impulse left no tail behind it");

        // Past the first couple of blocks the echo density has stopped climbing
        // and the envelope is only decaying. A second of decay over the roughly
        // one the setting asks for has to leave far less than half of it.
        assert!(
            tail[15] < tail[2] * 0.5,
            "the tail is not decaying: {tail:?}"
        );
    }

    #[test]
    fn the_longest_tail_at_the_smallest_room_stays_bounded() {
        // The worst case for a recirculating network: every line as short as it
        // goes, so each sample goes round as many times as possible, and the
        // decay as long as it goes, so it loses as little as possible each
        // time.
        let mut reverb = configured(&[
            (param::MIX, 100.0),
            (param::DECAY, 10_000.0),
            (param::SIZE, 0.0),
            (param::DIFFUSION, 100.0),
        ]);

        let mut peak_seen = 0.0f32;

        for block in 0..64 {
            let mut left = vec![if block < 8 { 1.0 } else { 0.0 }; 1024];
            let mut right = left.clone();
            run(&mut reverb, &mut left, &mut right);
            peak_seen = peak_seen.max(peak(&left));
        }

        assert!(
            peak_seen.is_finite() && peak_seen < 8.0,
            "the network ran away to {peak_seen}"
        );
    }

    #[test]
    fn resetting_forgets_the_tail() {
        let mut reverb = configured(&[(param::MIX, 100.0)]);

        let mut left = vec![1.0f32; 512];
        let mut right = vec![1.0f32; 512];
        run(&mut reverb, &mut left, &mut right);

        reverb.reset();

        let mut left = vec![0.0f32; 512];
        let mut right = vec![0.0f32; 512];
        run(&mut reverb, &mut left, &mut right);

        // Silence in, and nothing of what came before it left over.
        assert_eq!(peak(&left), 0.0);
        assert_eq!(peak(&right), 0.0);
    }

    #[test]
    fn a_mono_block_reverberates_without_reading_a_channel_it_does_not_have() {
        let mut reverb = configured(&[(param::MIX, 100.0)]);

        let ctx = Ctx {
            rate: RATE,
            frames: 512,
        };

        let mut mono = vec![0.0f32; 512];
        mono[0] = 1.0;

        let mut blocks = Blocks::new([mono.as_mut_slice()].into_iter());

        reverb.process(
            &mut blocks,
            &Aux::default(),
            &mut Outs::default(),
            &ctx,
            &mut Levels::default(),
        );

        assert!(peak(&mono) > 0.0);
        assert!(mono.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn delay_memory_is_provisioned_once_and_reused_across_varying_block_lengths() {
        let mut reverb = configured(&[]);

        let capacities: Vec<_> = reverb.lines.iter().map(|l| l.buffer.capacity()).collect();
        let addresses: Vec<_> = reverb.lines.iter().map(|l| l.buffer.as_ptr()).collect();

        for frames in [32, 511, crate::MAX_BLOCK_FRAMES, 7, 2048] {
            let mut left = vec![0.1f32; frames];
            let mut right = vec![0.1f32; frames];
            run(&mut reverb, &mut left, &mut right);
        }

        // A block-size change may grow the dry and wet scratch, exactly as the
        // mixer's own accumulators do, but nothing may ever move the delay
        // memory: that is what makes reconfiguring safe on the audio thread.
        for (index, line) in reverb.lines.iter().enumerate() {
            assert_eq!(line.buffer.capacity(), capacities[index]);
            assert_eq!(line.buffer.as_ptr(), addresses[index]);
        }

        for buffer in reverb.dry.iter().chain(&reverb.wet) {
            assert!(buffer.capacity() >= crate::MAX_BLOCK_FRAMES);
        }
    }

    #[test]
    fn a_pre_delay_of_nothing_costs_no_samples() {
        // A delay line asked for nothing hands back what it was given, rather
        // than the nearest thing it holds, which would be a sample of latency
        // that a control turned all the way down did not ask for.
        let mut delay = Delay::new(16);
        assert_eq!(delay.step(1.0, 0), 1.0);
        assert_eq!(delay.step(2.0, 1), 1.0);
        assert_eq!(delay.step(3.0, 2), 1.0);
    }

    #[test]
    fn a_delay_longer_than_its_memory_is_clamped_rather_than_wrapped() {
        // Above the provisioned rate the room gets smaller; it does not
        // silently become a much shorter one by wrapping around the buffer.
        let mut delay = Delay::new(4);

        for sample in 1..=4 {
            delay.push(sample as f32);
        }

        assert_eq!(delay.peek(4), 1.0);
        assert_eq!(delay.peek(400), 1.0);
    }

    #[test]
    fn every_stored_value_survives_being_configured_from() {
        // Whatever the descriptor allows has to produce a network that runs: a
        // stored extreme reaches the audio thread as-is.
        let descriptor = dsp::descriptor(PluginKind::Reverb);

        for (index, p) in descriptor.params.iter().enumerate() {
            for value in [p.min, p.default, p.max] {
                let mut reverb = configured(&[(index, value)]);

                let mut left = vec![0.5f32; 128];
                let mut right = vec![0.5f32; 128];
                run(&mut reverb, &mut left, &mut right);

                assert!(
                    left.iter().chain(&right).all(|s| s.is_finite()),
                    "{} at {value} produced a signal that is not a number",
                    p.key
                );
            }
        }

        // And a corrupt row degrades to the defaults rather than to a network
        // that cannot run.
        let mut settings = BTreeMap::new();
        settings.insert(
            "mix".parse::<ConfigKey>().unwrap(),
            ConfigValue::Text("nonsense".to_owned()),
        );

        let mut reverb = Reverb::default();
        reverb.reconfigure(
            &settings,
            &Ctx {
                rate: RATE,
                frames: 0,
            },
        );

        let mix = &descriptor.params[param::MIX];
        assert_eq!(reverb.config.mix, mix.default * 0.01);
    }
}
