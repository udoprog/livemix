//! An algorithmic reverb, and the two halves of the mix it hands back.
//!
//! The reverberator is a feedback delay network: eight delay lines recirculated
//! through a unitary mixing matrix, so every echo becomes eight and the density
//! climbs until repeats stop being countable. The input is diffused through a
//! run of allpasses first, which is what keeps the first few milliseconds from
//! sounding like discrete taps.
//!
//! Three things are worth knowing before changing anything here:
//!
//! - Delay memory is provisioned once, when the plugin is instantiated, for the
//!   longest anything may be asked to hold at [`super::delay_line::MAX_RATE`],
//!   a little under a
//!   megabyte. [`Plugin::reconfigure`] runs on the audio thread, so it may only
//!   ever compute *indices* into that memory, never resize it.
//! - Feeding the network is scaled by how much it is already recirculating, so
//!   `decay` changes how long the tail lasts rather than how loud it is.
//!   Without that, the reverb time doubles as a volume control and `mix` stops
//!   meaning anything.
//! - **Nothing here is set outright.** `size` scales every delay in the network,
//!   which is a *structural* change and the one thing no interpolation can
//!   express, so it is handed to the lines and crossfaded by them
//!   ([`Delay::retarget`]); everything else is a [`Config`] that is glided to
//!   ([`Glide`]). Installing either between one block and the next splices the
//!   signal the network is holding, and a splice inside a recirculating network
//!   is not a click that passes — it goes round with everything else and is
//!   heard as the tail tearing.

use std::collections::BTreeMap;

use api::{ConfigValue, MAX_CHANNELS, PluginKind};
use dsp::descriptor::reverb as param;

use crate::audio_math as math;

use super::delay_line::{Delay, delay_samples, memory_for, pole};
use super::{
    Aux, Blocks, ConfigKey, Ctx, Glide, Levels, Outs, Plugin, Smoothed, approach, setting,
};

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

/// Everything the per-sample loop needs, derived once per parameter change.
///
/// Every field is continuous, and deliberately so: the read offsets of the
/// network are not here at all, they belong to the lines that crossfade them.
#[derive(Clone, Copy)]
struct Config {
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

impl Glide for Config {
    fn glide(&mut self, target: &Config, alpha: f32) {
        // Exhaustive, with no `..`: a parameter added to the reverb has to be
        // given a way to move here, or be one of the offsets the lines
        // crossfade, and until it is one of those this does not compile.
        let Config {
            diffusion,
            feedback,
            inject,
            damping,
            low_cut,
            width,
            mix,
        } = self;

        let Config {
            diffusion: to_diffusion,
            feedback: to_feedback,
            inject: to_inject,
            damping: to_damping,
            low_cut: to_low_cut,
            width: to_width,
            mix: to_mix,
        } = target;

        approach(diffusion, *to_diffusion, alpha);

        for (gain, to) in feedback.iter_mut().zip(to_feedback) {
            approach(gain, *to, alpha);
        }

        approach(inject, *to_inject, alpha);
        approach(damping, *to_damping, alpha);
        approach(low_cut, *to_low_cut, alpha);
        approach(width, *to_width, alpha);
        approach(mix, *to_mix, alpha);
    }
}

pub(super) struct Reverb {
    config: Smoothed<Config>,
    predelay: [Delay; MAX_CHANNELS],
    diffusers: [[Delay; DIFFUSERS]; MAX_CHANNELS],
    lines: [Delay; LINES],
    /// The damping filter's memory, one per line.
    damped: [f32; LINES],
    /// The low-cut filter's memory, one per line.
    cut: [f32; LINES],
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
            config: Smoothed::default(),
            predelay: std::array::from_fn(|_| Delay::new(memory_for(param::MAX_PREDELAY_MS))),
            diffusers: std::array::from_fn(|channel| {
                std::array::from_fn(|stage| Delay::new(memory_for(DIFFUSER_MS[channel][stage])))
            }),
            lines: std::array::from_fn(|line| Delay::new(memory_for(LINE_MS[line]))),
            damped: [0.0; LINES],
            cut: [0.0; LINES],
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
    ///
    /// `config` is handed in rather than read off `self` because it is one
    /// block's worth of glided parameters, held still for the whole of it.
    #[inline]
    fn step(&mut self, config: &Config, left: f32, right: f32) -> (f32, f32) {
        let Self {
            predelay,
            diffusers,
            lines,
            damped,
            cut,
            ..
        } = self;

        let mut fed = [predelay[0].step(left), predelay[1].step(right)];

        for (channel, signal) in fed.iter_mut().enumerate() {
            for diffuser in diffusers[channel].iter_mut() {
                *signal = diffuser.allpass(*signal, config.diffusion);
            }
        }

        let mut read = [0.0f32; LINES];

        for (index, line) in lines.iter().enumerate() {
            read[index] = line.peek();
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
        for (channel, source) in source
            .iter()
            .enumerate()
            .take(channels.min(into.channels()))
        {
            let Some(block) = into.get_mut(channel) else {
                continue;
            };

            let len = block.len().min(source.len());
            block[..len].copy_from_slice(&source[..len]);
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

        for (index, delay) in self.lines.iter_mut().enumerate() {
            delay.retarget(line[index], rate);
        }

        for delay in &mut self.predelay {
            let samples = delay_samples(get(param::PREDELAY), rate, delay.longest());

            delay.retarget(samples, rate);
        }

        // As with the lines above, an allpass stage peeks directly and so takes
        // the same floor. Size scales these too: the first milliseconds of a
        // small room are as close together as the rest of it.
        for (channel, stages) in self.diffusers.iter_mut().enumerate() {
            for (stage, delay) in stages.iter_mut().enumerate() {
                let ms = DIFFUSER_MS[channel][stage] * size;
                let samples = delay_samples(ms, rate, delay.longest()).max(1);

                delay.retarget(samples, rate);
            }
        }

        // A line's share of the decay is how many times it goes round in the
        // time the tail is meant to take to fall 60 dB, which is what makes
        // `decay` mean the same thing however long the lines are. It is worked
        // out from the length asked for rather than the one the line is
        // currently crossfading through, so for the length of that fade the tail
        // is decaying at very slightly the wrong rate — the glide below and the
        // fade are the same 30 ms, so they arrive together.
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

        self.config.set(Config {
            diffusion: get(param::DIFFUSION) * 0.01 * MAX_DIFFUSION,
            feedback,
            inject,
            damping: pole(get(param::DAMPING), rate),
            low_cut: pole(get(param::LOW_CUT), rate),
            width: get(param::WIDTH) * 0.01,
            mix: get(param::MIX) * 0.01,
        });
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

        // One block's worth of movement toward wherever the controls have been
        // put, taken once and then held still: the network is recursive, so a
        // coefficient that moved under it part way through a block would be a
        // different network either side of the move.
        let was = self.config.advance(ctx);
        let config = self.config.applied();

        // A mono block still gets the whole network: the pair it is fed is the
        // same signal twice, and what comes back is folded down again below.
        let stereo = channels > 1;

        // Width scales the signal on its way out rather than inside the loop, so
        // unlike everything in `config` it can move *across* the block. The
        // endpoint convention is `audio_math`'s: `end` belongs to the next one.
        let width = was.width;
        let width_step = (config.width - was.width) / frames as f32;

        for frame in 0..frames {
            let left = self.dry[0][frame];
            let right = if stereo { self.dry[1][frame] } else { left };

            let (wet_left, wet_right) = self.step(&config, left, right);

            // Width trims the side signal rather than the sides, so a reverb
            // narrowed all the way is still the whole network in the middle
            // rather than half of it on one side.
            let mid = (wet_left + wet_right) * 0.5;

            if stereo {
                let side = (wet_left - wet_right) * 0.5 * (width + width_step * frame as f32);
                self.wet[0][frame] = mid + side;
                self.wet[1][frame] = mid - side;
            } else {
                self.wet[0][frame] = mid;
            }
        }

        // Both halves ramp to where the control now is, so moving it during a
        // block is a crossfade rather than a step at the block's edge.
        let start = was.mix;
        let end = config.mix;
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

    use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Outs, Plugin, Reverb};

    const RATE: f32 = 48_000.0;

    /// Canonical persisted settings, as the chain would hold them: every
    /// descriptor default, encoded through the descriptor.
    fn settings(overrides: &[(usize, f32)]) -> BTreeMap<ConfigKey, ConfigValue> {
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

        settings
    }

    /// The plugin as the chain would hand it to the audio thread.
    fn configured(overrides: &[(usize, f32)]) -> Reverb {
        let mut reverb = Reverb::default();
        reverb.reconfigure(&settings(overrides), &control());
        reverb
    }

    /// A context for a reconfigure, which reads the rate and nothing else.
    fn control() -> Ctx {
        Ctx {
            rate: RATE,
            frames: 0,
        }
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

    /// The same as [`run`], with the one channel a mono strip has.
    fn run_mono(reverb: &mut Reverb, mono: &mut [f32]) {
        let ctx = Ctx {
            rate: RATE,
            frames: mono.len(),
        };

        let mut blocks = Blocks::new([mono].into_iter());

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

    fn rms(block: &[f32]) -> f32 {
        let sum: f32 = block.iter().map(|s| s * s).sum();
        (sum / block.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_size_being_dragged_leaves_the_tail_decaying() {
        // The bug all of this was for. `size` scales every delay in the network,
        // so installing a new one outright reads the recirculation from
        // somewhere it was never written — and a feedback network does not
        // merely click at that, it feeds the splice back round. A drag arrives
        // as one setting per cycle, so it is a run of them.
        //
        // Asserted as energy rather than as a discontinuity, because a dense
        // tail is noise: a splice in it is the same size as the signal around
        // it, and no threshold tells the two apart. What a splice cannot hide is
        // that it *adds* — the crossfade itself is asserted exactly, on the line
        // that does it, in `delay_line`.
        let at_size = |size: f32| {
            settings(&[
                (param::MIX, 100.0),
                (param::DECAY, 2000.0),
                (param::SIZE, size),
            ])
        };

        let mut reverb = Reverb::default();
        reverb.reconfigure(&at_size(50.0), &control());

        // Something that survives both the damping and the low cut, so there is
        // actually a tail to tear. Phase carries across blocks.
        let mut phase = 0usize;

        let mut excite = |frames: usize| {
            let block: Vec<f32> = (0..frames)
                .map(|frame| (((phase + frame) as f32) * 0.13).sin() * 0.5)
                .collect();

            phase += frames;
            block
        };

        for _ in 0..16 {
            let mut left = excite(2048);
            let mut right = left.clone();
            run(&mut reverb, &mut left, &mut right);
        }

        // Then drag size across most of its range and back, a setting per block,
        // on silence: what is left is the tail alone, and a room that is only
        // ever being emptied can only get quieter.
        let mut first = 0.0f32;
        let mut last = 0.0f32;

        for step in 0..32u32 {
            let rung = if step < 16 { step } else { 31 - step };
            let size = rung as f32 * 6.0;

            reverb.reconfigure(&at_size(size), &control());

            let mut left = vec![0.0f32; 2048];
            let mut right = vec![0.0f32; 2048];
            run(&mut reverb, &mut left, &mut right);

            assert!(
                left.iter().chain(&right).all(|s| s.is_finite()),
                "the network stopped producing numbers at size {size}"
            );

            last = rms(&left);

            if step == 0 {
                first = last;
            }
        }

        assert!(first > 0.0, "the network was never excited");

        // A little over a second of a two second decay, so what is left is a
        // fraction of what there was. Spliced, the drag pumps energy back in and
        // the tail is still there — which is exactly what it sounds like.
        assert!(
            last < first * 0.5,
            "the drag held the tail up: {first} then {last}"
        );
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

    /// One channel in, one channel out, and nothing read from a second one that
    /// is not there.
    ///
    /// Driven for as long as the stereo tail test is, and for the same reason:
    /// fully wet there is no dry signal left to come straight back, and the
    /// shortest line in the network is `LINE_MS[0]`, 42.1 ms — a little over
    /// 2000 samples at this rate, four times a 512-frame block. Asserting that
    /// one such block already carried the tail was asserting that the room has
    /// no depth, and the reverb was answering correctly with the silence that
    /// precedes an echo.
    #[test]
    fn a_mono_block_reverberates_without_reading_a_channel_it_does_not_have() {
        let mut reverb = configured(&[(param::MIX, 100.0)]);

        let mut mono = vec![0.0f32; 4096];
        mono[0] = 1.0;
        run_mono(&mut reverb, &mut mono);

        assert!(mono.iter().all(|s| s.is_finite()), "the first block");

        // Silence from here on, so anything that arrives is the room answering.
        let mut tail = Vec::new();

        for _ in 0..4 {
            let mut mono = vec![0.0f32; 4096];
            run_mono(&mut reverb, &mut mono);

            assert!(mono.iter().all(|s| s.is_finite()), "a tail block");
            tail.push(peak(&mono));
        }

        assert!(
            tail.iter().any(|peak| *peak > 0.0),
            "an impulse left no tail behind it: {tail:?}"
        );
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
        let mut corrupt = BTreeMap::new();
        corrupt.insert(
            "mix".parse::<ConfigKey>().unwrap(),
            ConfigValue::Text("nonsense".to_owned()),
        );

        let mut reverb = Reverb::default();
        reverb.reconfigure(&corrupt, &control());

        let mix = &descriptor.params[param::MIX];
        assert_eq!(reverb.config.applied().mix, mix.default * 0.01);
    }
}
