//! The builtin plugins and the chains they run in.
//!
//! A chain is the only thing the audio path knows about: a host, an input port,
//! an output port, a bus's contribution to one destination, hands its blocks to
//! [`Chain::process`] and gets them back processed. What is in the chain, and
//! what each slot does with the block, is entirely behind the [`Plugin`] trait.
//!
//! Canonical settings are adopted between processing cycles and decoded while a
//! plugin is reconfigured (see [`Chain::advance`]). Nothing hashes a key,
//! allocates, or takes a lock while audio is being processed; the one exception
//! is a block-size change, which grows a scratch buffer exactly as
//! [`crate::audio_backend`]'s own accumulators do.

mod align;
mod chain;
mod compressor;
mod delay;
mod delay_line;
mod dynamics;
mod eq;
mod expander;
mod generator;
mod limiter;
mod reverb;

use std::collections::BTreeMap;

pub(crate) use self::chain::Inserts;
pub(crate) use api::ConfigKey;

use api::{MAX_CHANNELS, PluginKind, Value};

/// Decode one descriptor field from canonical persisted settings.
#[inline]
pub(crate) fn setting(
    kind: PluginKind,
    settings: &BTreeMap<ConfigKey, Value>,
    index: usize,
) -> f32 {
    let Some(param) = dsp::descriptor(kind).param(index) else {
        return 0.0;
    };
    settings
        .iter()
        .find(|(key, _)| key.matches(param.key))
        .map(|(_, value)| param.decode(value))
        .unwrap_or(param.default)
}

/// How long a continuous parameter takes to arrive where it has been put, in
/// milliseconds.
const GLIDE_MS: f32 = 30.0;

/// The most of the distance still to go that any one block may cover.
///
/// A block is however long the graph's quantum is, so a plain time constant at
/// a large one would be a single step: the very thing being smoothed away.
/// Capping it spends settling time, which nobody can hear, on keeping every
/// block's movement small, which everybody can.
const MAX_GLIDE_ALPHA: f32 = 0.25;

/// How close to a target counts as arrived.
///
/// A glide that only ever approaches never lands, which leaves a denormal
/// trickling through the audio thread for as long as the plugin exists.
const GLIDE_EPSILON: f32 = 1e-6;

/// Move `value` an `alpha` share of the way toward `target`.
#[inline]
pub(crate) fn approach(value: &mut f32, target: f32, alpha: f32) {
    let distance = target - *value;

    if distance.abs() <= GLIDE_EPSILON {
        *value = target;
        return;
    }

    *value += distance * alpha;
}

/// How a plugin's continuous parameters move toward where they have been put.
///
/// **Every parameter is either this or structural, and there is no third
/// thing.** A parameter that scales, mixes or filters the signal is continuous
/// and is interpolated; a parameter that changes *where* a delay line reads
/// cannot be interpolated at all and is crossfaded by the line itself (see
/// [`delay_line::Delay::retarget`]). Setting either one outright, between one
/// block and the next, is a step discontinuity in the signal, which is a click
/// at best, and inside a feedback network is a click that is then recirculated.
pub(crate) trait Glide {
    /// Move every field an `alpha` share of the way toward `target`.
    ///
    /// Write this as an exhaustive destructure with no `..`, so that a field
    /// added later fails to compile until it has been given a way to move.
    /// A list of the parameters worth smoothing cannot be kept correct, and the
    /// one left off it is indistinguishable from this never having been done.
    fn glide(&mut self, target: &Self, alpha: f32);
}

/// A plugin's continuous parameters: where they have been put, and where they
/// have so far got to.
///
/// [`Plugin::reconfigure`] decides the first and only the first, which is what
/// lets it stay the place expensive derivations live; [`Self::advance`], once
/// per block, is the only thing that moves the second.
#[derive(Default)]
pub(crate) struct Smoothed<T> {
    target: T,
    applied: T,
    /// Whether anything has been asked for yet.
    configured: bool,
}

impl<T> Smoothed<T>
where
    T: Glide + Copy,
{
    /// Put the parameters where a reconfigure has decided they belong.
    pub(crate) fn set(&mut self, target: T) {
        self.target = target;

        if !self.configured {
            // A plugin that has processed nothing has no signal for its
            // parameters to be continuous with, so the first ask is taken
            // rather than glided to. Gliding from whatever `Default` left
            // behind would put a fade on the front of the first block.
            self.applied = target;
            self.configured = true;
        }
    }

    /// Move one block's worth toward the target, answering where the parameters
    /// were *before* it moved.
    ///
    /// That earlier value is what anything scaling the signal has to ramp
    /// **from**: read at its new value alone, a gain steps at the block's edge
    /// by however far this just moved it. Handing it back from here rather than
    /// leaving each caller to remember to save it first is what makes forgetting
    /// difficult.
    pub(crate) fn advance(&mut self, ctx: &Ctx) -> T {
        let was = self.applied;
        self.applied.glide(&self.target, glide_alpha(ctx));
        was
    }

    /// The parameters as they now stand, which is what a block is processed
    /// with.
    #[inline]
    pub(crate) fn applied(&self) -> T {
        self.applied
    }
}

/// How far toward its target one block of `ctx` moves a continuous parameter.
fn glide_alpha(ctx: &Ctx) -> f32 {
    if ctx.rate <= 0.0 || ctx.frames == 0 {
        return 1.0;
    }

    let alpha = ctx.frames as f32 / (GLIDE_MS * 0.001 * ctx.rate);

    if !alpha.is_finite() {
        return 1.0;
    }

    alpha.clamp(0.0, MAX_GLIDE_ALPHA)
}

/// Everything a plugin needs to know about the block it has been handed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ctx {
    /// The graph's sample rate in Hz.
    pub(crate) rate: f32,
    /// How many samples each block holds.
    pub(crate) frames: usize,
}

/// The main audio of a plugin, processed in place.
///
/// At most [`MAX_CHANNELS`] blocks, each exactly [`Ctx::frames`] long. Built
/// from whatever the host has, a port's channel accumulators, a bus's scratch,
/// without moving any samples.
pub(crate) struct Blocks<'a> {
    channels: [Option<&'a mut [f32]>; MAX_CHANNELS],
    len: usize,
}

impl<'a> Blocks<'a> {
    /// Collect up to [`MAX_CHANNELS`] blocks. Anything beyond that is dropped:
    /// the mixer cannot produce it, and silently processing a prefix is better
    /// than a panic on the audio thread.
    pub(crate) fn new(blocks: impl Iterator<Item = &'a mut [f32]>) -> Self {
        let mut channels: [Option<&'a mut [f32]>; MAX_CHANNELS] = [const { None }; MAX_CHANNELS];
        let mut len = 0;

        for (slot, block) in channels.iter_mut().zip(blocks) {
            *slot = Some(block);
            len += 1;
        }

        Self { channels, len }
    }

    /// How many channels this signal carries.
    #[inline]
    pub(crate) fn channels(&self) -> usize {
        self.len
    }

    /// One channel, for reading.
    #[inline]
    pub(crate) fn get(&self, channel: usize) -> Option<&[f32]> {
        self.channels.get(channel)?.as_deref()
    }

    /// One channel, for writing. Both channels at once, when there are two.
    ///
    /// Lets a stereo plugin present its two channels to a kernel that can
    /// overlap them, rather than walking one and then the other.
    #[inline]
    pub(crate) fn pair_mut(&mut self) -> Option<(&mut [f32], &mut [f32])> {
        let [left, right] = &mut self.channels;
        Some((left.as_deref_mut()?, right.as_deref_mut()?))
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, channel: usize) -> Option<&mut [f32]> {
        self.channels.get_mut(channel)?.as_deref_mut()
    }
}

/// A signal a plugin only listens to.
///
/// Read-only by construction, which is what keeps a control input from ever
/// being mistaken for audio to process and pass on.
#[derive(Default, Clone, Copy)]
pub(crate) struct Signal<'a> {
    channels: [Option<&'a [f32]>; MAX_CHANNELS],
    len: usize,
}

impl<'a> Signal<'a> {
    /// Collect up to [`MAX_CHANNELS`] blocks to listen to. Anything beyond that
    /// is dropped, exactly as [`Blocks::new`] drops it: a detector reading a
    /// prefix is better than a panic on the audio thread.
    pub(crate) fn new(blocks: impl Iterator<Item = &'a [f32]>) -> Self {
        let mut channels: [Option<&'a [f32]>; MAX_CHANNELS] = [const { None }; MAX_CHANNELS];
        let mut len = 0;

        for (slot, block) in channels.iter_mut().zip(blocks) {
            *slot = Some(block);
            len += 1;
        }

        Self { channels, len }
    }
}

impl Signal<'_> {
    /// How many channels this signal carries.
    #[inline]
    pub(crate) fn channels(&self) -> usize {
        self.len
    }

    /// One channel of it.
    #[inline]
    pub(crate) fn get(&self, channel: usize) -> Option<&[f32]> {
        Some(self.channels.get(channel)?.as_ref()?)
    }
}

/// Where a plugin's control input comes from this cycle.
#[derive(Default, Clone, Copy)]
pub(crate) enum Control<'a> {
    /// Detect off the plugin's own audio input.
    #[default]
    Internal,
    /// Detect off another port, copied for this cycle by
    /// [`crate::mixer::Sidechains`].
    ///
    /// A plugin keyed off a port that is gone, or that is being fed nothing,
    /// gets `Internal` instead: falling back to its own input is what an unkeyed
    /// plugin does anyway, and is quieter to live with than a gate latched shut
    /// by a source that was unplugged.
    External(Signal<'a>),
}

/// The auxiliary inputs of a plugin, indexed by its descriptor's input list.
///
/// Input `0` is always the main audio and is never in here, it arrives as
/// [`Blocks`], because it is the thing being processed rather than something
/// being listened to.
#[derive(Default, Clone, Copy)]
pub(crate) struct Aux<'a> {
    inputs: [Control<'a>; dsp::MAX_INPUTS],
}

impl<'a> Aux<'a> {
    /// A plugin's inputs with its detector keyed off `signal`.
    #[inline]
    pub(crate) fn keyed(signal: Signal<'a>) -> Self {
        let mut inputs = [const { Control::Internal }; dsp::MAX_INPUTS];
        inputs[dsp::INPUT_SIDECHAIN] = Control::External(signal);
        Self { inputs }
    }

    /// What is feeding one of the plugin's inputs.
    #[inline]
    pub(crate) fn get(&self, input: usize) -> Control<'a> {
        self.inputs.get(input).copied().unwrap_or_default()
    }
}

/// Where a plugin's outputs go this cycle, beyond the block it is processing.
///
/// Output `0` is the main audio, and a plugin renders that into [`Blocks`] in
/// place whatever else it is asked for: it is the thing being processed rather
/// than something additionally produced. An entry here for output `0` is a
/// *direct out* (a second copy of the same signal for something else to carry
/// away), and it is filled by [`chain::Chain::process`] rather than by the plugin, which
/// has already produced that signal by the time anything can ask for a copy of
/// it. No plugin writes it twice.
///
/// Every entry is empty unless something is listening, which is the usual case,
/// and a plugin asks before it renders a tap. That is what keeps producing one
/// free while nothing wants it, which for the main output's sake has to stay the
/// cheap path rather than the exceptional one.
pub(crate) struct Outs<'a> {
    outputs: [Option<Blocks<'a>>; dsp::MAX_OUTPUTS],
}

impl Default for Outs<'_> {
    #[inline]
    fn default() -> Self {
        Self {
            outputs: [const { None }; dsp::MAX_OUTPUTS],
        }
    }
}

impl<'a> Outs<'a> {
    /// Offer somewhere for one of the plugin's outputs to be rendered.
    ///
    /// An index the plugin does not declare is simply never asked for, so
    /// offering one costs nothing beyond the slot it sits in; one beyond
    /// [`dsp::MAX_OUTPUTS`] is dropped, exactly as [`Blocks::new`] drops a
    /// channel the mixer cannot produce.
    #[inline]
    pub(crate) fn set(&mut self, output: usize, blocks: Blocks<'a>) {
        if let Some(slot) = self.outputs.get_mut(output) {
            *slot = Some(blocks);
        }
    }

    /// Where one of the plugin's outputs goes, if anywhere.
    #[inline]
    pub(crate) fn get_mut(&mut self, output: usize) -> Option<&mut Blocks<'a>> {
        self.outputs.get_mut(output)?.as_mut()
    }

    /// What was rendered into one of the plugin's outputs, for the chain to read
    /// back: the one thing the plugin itself never does.
    #[inline]
    pub(crate) fn get(&self, output: usize) -> Option<&Blocks<'a>> {
        self.outputs.get(output)?.as_ref()
    }
}

/// What a plugin is doing to the signal, for its visualization.
///
/// A plugin that has nothing to show, an equalizer, whose curve the browser
/// draws from its parameters alone, simply never sets it.
///
/// The audio and the detector are reported **separately**, and that separation
/// is the whole point of this type having two setters. They are the same signal
/// for a plugin detecting off its own input, which is why one pair did for as
/// long as nothing could be keyed from elsewhere. The moment a sidechain is
/// routed they part company, and a meter labelled `in` that is quietly showing
/// the key is a meter that lies exactly when the routing gets interesting.
#[derive(Default, Clone, Copy)]
pub(crate) struct Levels {
    audio: Option<(f32, f32)>,
    operating: Option<(f32, f32)>,
}

impl Levels {
    /// Report the audio passing through: the peak entering the plugin and the
    /// peak leaving it, both in dBFS.
    ///
    /// This is what the `in` and `out` meters read, so it is the signal on the
    /// way past, never the detector, however the detector is fed.
    #[inline]
    pub(crate) fn set(&mut self, input_db: f32, output_db: f32) {
        self.audio = Some((input_db, output_db));
    }

    /// Report where the plugin is sitting on its own transfer curve: the level
    /// the detector arrived at, and what the curve maps it to, both in dBFS.
    ///
    /// The detector's level and not the audio's, because the curve is a function
    /// of exactly that: plotting the operating point anywhere else would draw a
    /// dot that is not on the curve it is drawn against.
    #[inline]
    pub(crate) fn set_operating(&mut self, detector_db: f32, curve_out_db: f32) {
        self.operating = Some((detector_db, curve_out_db));
    }

    /// The audio peaks, if they were reported.
    #[inline]
    pub(crate) fn audio(self) -> Option<(f32, f32)> {
        self.audio
    }

    /// The operating point, if there was one.
    #[inline]
    pub(crate) fn operating(self) -> Option<(f32, f32)> {
        self.operating
    }
}

/// One builtin plugin. Scratch for crossfading a plugin into or out of circuit.
///
/// Engaging a plugin is not a switch. A compressor pulling six decibels off a
/// signal is six decibels away from the signal beside it, and dropping it out
/// between one sample and the next is exactly the discontinuity that a fader
/// stepping at a block boundary would be, it clicks for the same reason.
///
/// So bypass ramps, the way mute does: the chain keeps the signal as it
/// arrived, runs the plugin over it, and crosses from one to the other. Only a
/// slot actually mid-transition pays for this; once engagement has settled at
/// either end, the fast paths take over and nothing is copied.
pub(crate) struct Bypass {
    channels: [Vec<f32>; MAX_CHANNELS],
    len: usize,
}

impl Default for Bypass {
    fn default() -> Self {
        Self {
            channels: std::array::from_fn(|_| Vec::new()),
            len: 0,
        }
    }
}

impl Bypass {
    /// Provision on the control plane, so a transition cannot allocate.
    pub(crate) fn reserve_limit(&mut self) {
        for channel in &mut self.channels {
            if channel.capacity() < crate::MAX_BLOCK_FRAMES {
                channel.reserve_exact(crate::MAX_BLOCK_FRAMES.saturating_sub(channel.len()));
            }
        }
    }

    /// Keep the signal as it stands, before the plugin runs over it.
    fn capture(&mut self, audio: &Blocks<'_>) {
        self.len = audio.channels().min(MAX_CHANNELS);

        for channel in 0..self.len {
            let Some(block) = audio.get(channel) else {
                continue;
            };

            let into = &mut self.channels[channel];
            into.clear();
            into.extend_from_slice(block);
        }
    }

    /// Put the captured signal back, whole.
    ///
    /// What a slot the chain does not carry on with leaves behind: the plugin
    /// ran and everything it produced has already been rendered and delivered,
    /// and this is the strip going on with what it was carrying.
    fn restore(&self, audio: &mut Blocks<'_>) {
        for channel in 0..self.len {
            let Some(dry) = self.channels.get(channel) else {
                continue;
            };

            let Some(wet) = audio.get_mut(channel) else {
                continue;
            };

            let len = wet.len().min(dry.len());
            wet[..len].copy_from_slice(&dry[..len]);
        }
    }

    /// Cross from the captured signal to the processed one, `start` to `end`.
    fn blend(&self, audio: &mut Blocks<'_>, start: f32, end: f32) {
        for channel in 0..self.len {
            let Some(dry) = self.channels.get(channel) else {
                continue;
            };

            let Some(wet) = audio.get_mut(channel) else {
                continue;
            };

            crate::audio_math::scale_ramp(wet, start, end);
            crate::audio_math::add_ramp(wet, dry, 1.0 - start, 1.0 - end);
        }
    }
}

pub(crate) trait Plugin: Send {
    /// Recompute derived state, filter coefficients, time constants, from the
    /// plugin's canonical settings.
    ///
    /// Called only when a parameter or the sample rate actually changed, never
    /// per block and never per sample, which is what keeps the expensive parts
    /// of a filter design off the hot path.
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx);

    /// Process one block in place, rendering any tap that is being listened to.
    ///
    /// `audio` is the plugin's main output as well as its input: what is left
    /// in it is what carries on down the chain. `outs` is where the plugin's
    /// other outputs go, and is usually empty.
    fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        aux: &Aux<'_>,
        outs: &mut Outs<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    );

    /// Forget history, filter memory, envelopes, so the plugin starts from
    /// silence.
    ///
    /// Called when a bypassed plugin is engaged again: resuming with the memory
    /// of a signal from minutes ago would be an audible thump.
    fn reset(&mut self);
}

/// Instantiate a builtin plugin.
///
/// The returned plugin has no configuration yet; the chain calls
/// [`Plugin::reconfigure`] before it processes anything.
pub(crate) fn instantiate(kind: PluginKind) -> Box<dyn Plugin> {
    match kind {
        PluginKind::Eq => Box::new(eq::Eq::default()),
        PluginKind::Compressor => Box::new(compressor::Compressor::default()),
        PluginKind::Expander => Box::new(expander::Expander::default()),
        PluginKind::Reverb => Box::new(reverb::Reverb::default()),
        PluginKind::Generator => Box::new(generator::Generator::default()),
        PluginKind::Limiter => Box::new(limiter::Limiter::default()),
        PluginKind::Align => Box::new(align::Align::default()),
        PluginKind::Delay => Box::new(delay::Echo::default()),
    }
}
