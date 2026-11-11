//! The builtin plugins and the chains they run in.

mod align;
mod amplifier;
#[cfg(feature = "bench")]
pub(crate) mod bench;
mod chain;
mod chorus;
mod compressor;
mod de_esser;
mod delay;
pub(crate) mod delay_line;
mod dynamics;
mod eq;
mod expander;
mod generator;
mod limiter;
mod phaser;
mod pitch;
mod position;
mod reverb;
mod saturation;
mod shift;
mod stereo_width;
mod synth;
mod transient;
mod voice;

use std::collections::BTreeMap;

pub(crate) use self::chain::{Inserts, Prepared, Staged, start_retiring};
pub(crate) use api::ConfigKey;

use api::{ChannelMap, MAX_CHANNELS, PluginKind, Value};

/// The stored value of one descriptor field, if anything has been stored.
#[inline]
fn stored(
    kind: PluginKind,
    settings: &BTreeMap<ConfigKey, Value>,
    index: usize,
) -> Option<(&'static dsp::ParamDesc, Option<&Value>)> {
    let param = dsp::descriptor(kind).param(index)?;

    let value = param
        .key
        .parse::<ConfigKey>()
        .ok()
        .and_then(|key| settings.get(&key));

    Some((param, value))
}

/// Decode one descriptor field from canonical persisted settings.
#[inline]
pub(crate) fn setting(
    kind: PluginKind,
    settings: &BTreeMap<ConfigKey, Value>,
    index: usize,
) -> f32 {
    let Some((param, value)) = stored(kind, settings, index) else {
        return 0.0;
    };

    match value {
        Some(value) => param.decode(value),
        None => param.default_f32(),
    }
}

/// The same, for a parameter that counts rather than measures.
#[inline]
pub(crate) fn setting_i64(
    kind: PluginKind,
    settings: &BTreeMap<ConfigKey, Value>,
    index: usize,
) -> i64 {
    let Some((param, value)) = stored(kind, settings, index) else {
        return 0;
    };

    match value {
        Some(value) => param.decode_i64(value),
        None => param.default_i64(),
    }
}

/// The same, for a switch.
#[inline]
pub(crate) fn setting_bool(
    kind: PluginKind,
    settings: &BTreeMap<ConfigKey, Value>,
    index: usize,
) -> bool {
    let Some((param, value)) = stored(kind, settings, index) else {
        return false;
    };

    match value {
        Some(value) => param.decode_bool(value),
        None => param.default_bool(),
    }
}

/// How far what a plugin is still holding has to fall before it counts as over,
/// as an amplitude rather than the 60 dB it is. This is the threshold every
/// measured tail on this side of the desk is budgeted against, so a plugin that
/// works out how many passes round a feedback loop it still owes counts them
/// down to here.
pub(crate) const SILENT: f32 = 0.001;

/// How many frames a plugin's tail is, from a duration in seconds. Saturating
/// rather than checked: both ends come off descriptors that bound them, and a
/// rate or a duration that is not a number is worth no tail rather than a
/// wrapped one.
#[inline]
pub(crate) fn tail_frames(seconds: f32, rate: f32) -> usize {
    let frames = seconds * rate;

    if !frames.is_finite() || frames <= 0.0 {
        return 0;
    }

    frames as usize
}

/// `a` at nothing, `b` at everything.
#[inline]
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// **A measurement switch, compiled only for `--features bench`.** The pitch
/// shifter and the voice changer keep the path they are not playing fed on
/// every sample, so that taking it up again reads the signal's own recent
/// history rather than a hole. That is a cost with no audible output, and the
/// only way to price it is to run the same block with and without it.
///
/// No shipped build compiles this: [`warm_unselected`] answers a constant
/// `true` without it, and the guards it feeds fold away.
#[cfg(feature = "bench")]
pub static WARM_UNSELECTED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(true);

/// Whether the path that is not being heard is kept warm. Always yes outside a
/// benchmark. See [`WARM_UNSELECTED`].
#[inline]
pub(crate) fn warm_unselected() -> bool {
    #[cfg(feature = "bench")]
    {
        WARM_UNSELECTED.load(core::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(not(feature = "bench"))]
    {
        true
    }
}

/// How long a wet path takes to fall to silence and come back when the thing
/// making it is swapped for another outright. Long enough not to click, short
/// enough to feel like a switch.
const SWAP_MS: f32 = 12.0;

/// How much of such a swap one sample covers.
#[inline]
pub(crate) fn swap_step(rate: f32) -> f32 {
    1.0 / (rate * (SWAP_MS / 1000.0)).max(1.0)
}

/// How long a continuous parameter takes to arrive where it has been put, in
/// milliseconds.
const GLIDE_MS: f32 = 30.0;

/// The most of the distance still to go that any one block may cover.
const MAX_GLIDE_ALPHA: f32 = 0.25;

/// How close to a target counts as arrived.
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
pub(crate) trait Glide {
    /// Move every field an `alpha` share of the way toward `target`.
    fn glide(&mut self, target: &Self, alpha: f32);
}

/// A plugin's continuous parameters: where they have been put, and where they
/// have so far got to.
#[derive(Default)]
pub(crate) struct Smoothed<T> {
    target: T,
    applied: T,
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
            self.applied = target;
            self.configured = true;
        }
    }

    /// Move one block's worth toward the target, answering where the parameters
    /// were *before* it moved.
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
    pub(crate) rate: f32,
    pub(crate) frames: usize,
}

/// The main audio of a plugin, processed in place.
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
    #[inline]
    pub(crate) fn pair_mut(&mut self) -> Option<(&mut [f32], &mut [f32])> {
        let [left, right] = &mut self.channels;
        Some((left.as_deref_mut()?, right.as_deref_mut()?))
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, channel: usize) -> Option<&mut [f32]> {
        self.channels.get_mut(channel)?.as_deref_mut()
    }

    /// Nothing at all, which is what an input the chain is not feeding reads
    /// until something is routed into it.
    #[inline]
    pub(crate) fn silence(&mut self) {
        for channel in 0..self.len {
            let Some(block) = self.get_mut(channel) else {
                continue;
            };

            block.fill(0.0);
        }
    }

    /// Take `source` as this signal through `map`, which is how the chain feeds
    /// a plugin that is not as wide as the strip it stands in.
    #[inline]
    pub(crate) fn copy_from(&mut self, source: &Blocks<'_>, map: ChannelMap) {
        self.mix_from(source, map, false);
    }

    /// Add `source` to this signal through `map`, which is how several of a
    /// plugin's outputs join one chain.
    #[inline]
    pub(crate) fn add_from(&mut self, source: &Blocks<'_>, map: ChannelMap) {
        self.mix_from(source, map, true);
    }

    fn mix_from(&mut self, source: &Blocks<'_>, map: ChannelMap, add: bool) {
        let from = source.channels();
        let map = map.resolve(from, self.len);

        for channel in 0..self.len {
            let Some(to) = self.get_mut(channel) else {
                continue;
            };

            if !add {
                to.fill(0.0);
            }

            for source_channel in 0..from {
                if !map.get(source_channel, channel) {
                    continue;
                }

                let Some(from) = source.get(source_channel) else {
                    continue;
                };

                let len = to.len().min(from.len());

                for (to, from) in to[..len].iter_mut().zip(&from[..len]) {
                    *to += *from;
                }
            }
        }
    }

    /// Take a signal this plugin only listens to as its own, which is how an
    /// input reads off a strip rather than off the chain. Folded naturally to
    /// this signal's width, since a key says which channels of its *source* it
    /// carries and nothing about how wide the plugin reading it is.
    #[inline]
    pub(crate) fn take_signal(&mut self, source: &Signal<'_>) {
        let from = source.channels();
        let map = ChannelMap::fold(from, self.len);

        for channel in 0..self.len {
            let Some(to) = self.get_mut(channel) else {
                continue;
            };

            to.fill(0.0);

            for source_channel in 0..from {
                if !map.get(source_channel, channel) {
                    continue;
                }

                let Some(from) = source.get(source_channel) else {
                    continue;
                };

                let len = to.len().min(from.len());

                for (to, from) in to[..len].iter_mut().zip(&from[..len]) {
                    *to += *from;
                }
            }
        }
    }
}

/// A signal a plugin only listens to.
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
    #[default]
    Internal,
    External(Signal<'a>),
}

/// **The messages reaching a chain this cycle, already placed in the block.**
/// Borrowed from whatever the host merged them into and never copied: this is a
/// window onto an accumulator that was filled before the audio pass ran, which
/// is what lets a synthesizer render a block from notes without a queue of its
/// own.
///
/// Only buses supply messages here; see `Processor::mix_buses`.
#[derive(Default, Clone, Copy)]
pub(crate) struct Messages<'a> {
    events: Option<&'a crate::mixer::Events>,
}

impl<'a> Messages<'a> {
    #[inline]
    pub(crate) fn new(events: &'a crate::mixer::Events) -> Self {
        Self {
            events: Some(events),
        }
    }

    /// Every message, in the order the host published them.
    #[inline]
    pub(crate) fn iter(&self) -> impl Iterator<Item = crate::mixer::Event<'a>> {
        self.events.into_iter().flat_map(|events| events.iter())
    }
}

/// **Everything feeding a plugin that is not the block it is working.** The
/// signals are indexed by its descriptor's input list.
///
/// **The messages are declared but not indexed.** A plugin that takes notes says
/// which input they arrive on ([`dsp::PluginDescriptor::notes_input`]), and that
/// is what decides whether any reach it at all -- but they are not carried per
/// input, because a plugin that reads them reads all of them. `Chain::process`
/// resolves the endpoint and hands over the host's messages or nothing.
#[derive(Default, Clone, Copy)]
pub(crate) struct Aux<'a> {
    inputs: [Control<'a>; dsp::MAX_INPUTS],
    notes: Messages<'a>,
}

impl<'a> Aux<'a> {
    /// A plugin's inputs with its detector keyed off `signal`.
    #[inline]
    pub(crate) fn keyed(signal: Signal<'a>) -> Self {
        let mut inputs = [const { Control::Internal }; dsp::MAX_INPUTS];
        inputs[dsp::INPUT_KEY] = Control::External(signal);
        Self {
            inputs,
            notes: Messages::default(),
        }
    }

    /// A plugin's inputs with nothing at all reaching its detector, which is a
    /// detector input taken off the chain and keyed off nowhere else. A signal
    /// carrying no channels reads as silence everywhere it is sampled, so this
    /// is the keyed case rather than a state of its own.
    #[inline]
    pub(crate) fn silent() -> Self {
        Self::keyed(Signal::default())
    }

    /// The same inputs, with the host's messages reaching them too.
    #[inline]
    pub(crate) fn with_notes(mut self, notes: Messages<'a>) -> Self {
        self.notes = notes;
        self
    }

    /// The messages reaching the plugin this cycle.
    #[inline]
    pub(crate) fn notes(&self) -> Messages<'a> {
        self.notes
    }

    /// What is feeding one of the plugin's inputs.
    #[inline]
    pub(crate) fn get(&self, input: usize) -> Control<'a> {
        self.inputs.get(input).copied().unwrap_or_default()
    }

    /// The signal feeding one input from somewhere other than the chain, where
    /// it is fed from somewhere else at all.
    #[inline]
    pub(crate) fn signal(&self, input: usize) -> Option<Signal<'a>> {
        match self.get(input) {
            Control::External(signal) => Some(signal),
            Control::Internal => None,
        }
    }
}

/// Where a plugin's outputs go this cycle, beyond the block it is processing.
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

/// What a plugin is doing to the signal, for its live plot.
///
/// **Taken only while somebody is drawing it.** A plugin asks
/// [`Levels::is_wanted`] before scanning for a reading, and a reading nobody
/// asked for is dropped, so a closed editor or a bypassed plugin costs no scan
/// at all. The default wants nothing.
#[derive(Default, Clone, Copy)]
pub(crate) struct Levels {
    wanted: bool,
    audio: Option<(f32, f32)>,
    operating: Option<(f32, f32)>,
}

impl Levels {
    /// A reading for one block, taken only where `wanted`.
    #[inline]
    pub(crate) fn wanted(wanted: bool) -> Self {
        Self {
            wanted,
            ..Self::default()
        }
    }

    /// Whether anything is drawing this reading.
    #[inline]
    pub(crate) fn is_wanted(&self) -> bool {
        self.wanted
    }

    /// Report the audio passing through: the peak entering the plugin and the
    /// peak leaving it, both in dBFS.
    #[inline]
    pub(crate) fn set(&mut self, input_db: f32, output_db: f32) {
        if self.wanted {
            self.audio = Some((input_db, output_db));
        }
    }

    /// Report where the plugin is sitting on its own transfer curve: the level
    /// the detector arrived at, and what the curve maps it to, both in dBFS.
    #[inline]
    pub(crate) fn set_operating(&mut self, detector_db: f32, curve_out_db: f32) {
        if self.wanted {
            self.operating = Some((detector_db, curve_out_db));
        }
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

pub(crate) trait Plugin: Send + core::any::Any {
    /// Emergency note stop, independent of MIDI buffer capacity or engagement.
    /// Audio effects keep their history; only instruments have voices to stop.
    fn panic(&mut self) {}

    /// Recompute derived state, filter coefficients, time constants, from the
    /// plugin's canonical settings.
    fn reconfigure(&mut self, settings: &BTreeMap<ConfigKey, Value>, ctx: &Ctx);

    /// Process one block in place, rendering any tap that is being listened to.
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
    fn reset(&mut self);

    /// **[`Plugin::reset`], taking the memory it would clear from `fresh`**: a
    /// silent instance of the same kind, never processed, left holding this
    /// one's old memory in exchange. What the audio thread calls on re-enabling
    /// a slot, so that it moves buffers rather than writing every sample of
    /// them. A plugin with nothing worth taking resets in place.
    fn reset_from(&mut self, fresh: &mut dyn Plugin) {
        let _ = fresh;
        self.reset();
    }

    /// How many frames this plugin can still put out after its input goes
    /// silent, at the settings it was last reconfigured with. A reverb answers
    /// its RT60, a delay line its length; everything that only shapes what it
    /// is handed answers nothing, which is why this defaults to zero rather
    /// than being asked of each one. What reads it is `Chain::tail`, which is
    /// what keeps a bus mixed after it has stopped carrying.
    fn tail(&self) -> usize {
        0
    }
}

/// The instance [`Plugin::reset_from`] was handed, as the plugin it is, where
/// it is one.
pub(crate) fn fresh_as<T: Plugin>(fresh: &mut dyn Plugin) -> Option<&mut T> {
    (fresh as &mut dyn core::any::Any).downcast_mut::<T>()
}

/// Instantiate a builtin plugin.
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
        PluginKind::Chorus => Box::new(chorus::Chorus::default()),
        PluginKind::Phaser => Box::new(phaser::Phaser::default()),
        PluginKind::Saturation => Box::new(saturation::Saturation::default()),
        PluginKind::StereoWidth => Box::new(stereo_width::StereoWidth::default()),
        PluginKind::Position => Box::new(position::Position::default()),
        PluginKind::Transient => Box::new(transient::Transient::default()),
        PluginKind::Amplifier => Box::new(amplifier::Amplifier::default()),
        PluginKind::DeEsser => Box::new(de_esser::DeEsser::default()),
        PluginKind::Voice => Box::new(voice::Voice::default()),
        PluginKind::Pitch => Box::new(pitch::Pitch::default()),
        PluginKind::Synth => Box::new(synth::Synth::default()),
    }
}
