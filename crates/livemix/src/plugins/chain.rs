//! An ordered run of plugins at one insertion point of one host.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{
    ChainHost, ChainPorts, Direction, KeySource, PluginId, PluginKey, PluginKind, PluginTap,
    PluginWidth, Value,
};

use crate::audio_math as math;
use crate::meter::PeakMeter;
use crate::mixer::{Keys, Scratch, SpectrumTap, TapRoute, Taps};
use crate::plugins::Signal;
use crate::shared::{AtomicChainMeters, AtomicPluginLevels, AtomicPluginMeters, AtomicSpectrum};
use crate::spectrum::{SpectrumConfig, SpectrumEngine};

use crate::gain_smoother::GainSmoother;

use super::{Aux, Blocks, Bypass, ConfigKey, Ctx, Levels, MAX_CHANNELS, Messages, Outs, Plugin};

use self::retire::{Retired, retire};

pub(crate) use self::retire::start as start_retiring;
pub(crate) use self::staged::{Prepared, Staged};

mod retire;
mod staged;

/// One plugin in a chain, plus everything needed to keep it current.
struct Slot {
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    engaged: GainSmoother,
    plugin: Box<dyn Plugin>,
    keys: Vec<PluginKey>,
    ports: ChainPorts,
    width: PluginWidth,
    /// **Whether anything is looking at this plugin's ports.** A meter nobody
    /// can see is a peak scan per port per block for nothing, so the reading is
    /// taken only while an editor is open on it -- the same demand that decides
    /// which of its outputs are rendered at all.
    metered: bool,
    /// **Whether anything is drawing this plugin's live plot.** The plugin
    /// takes its reading for it, and the slot stores it, only while one is.
    plotted: bool,
    /// The block the plugin works when it is not working the strip's own: its
    /// own width, provisioned here on the control plane because the audio thread
    /// cannot allocate one.
    work: Scratch,
    taps: Vec<PluginTap>,
    /// **Whether a later plugin in this chain is keyed off this one.** Where it
    /// is, what leaves this slot is copied into `said` every cycle, provisioned
    /// on the control plane like `work`.
    heard: bool,
    said: Scratch,
    settings: BTreeMap<ConfigKey, Value>,
    configured: bool,
    rate: f32,
    levels: Arc<AtomicPluginLevels>,
    meters: Meters,
    meter_cells: Arc<AtomicPluginMeters>,
    spectrum_cell: Arc<AtomicSpectrum>,
    spectrum: Option<SpectrumTap>,
}

impl Slot {
    #[allow(clippy::too_many_arguments)]
    fn new(
        id: PluginId,
        kind: PluginKind,
        enabled: bool,
        keys: Vec<PluginKey>,
        ports: ChainPorts,
        width: PluginWidth,
        taps: Vec<PluginTap>,
        settings: BTreeMap<ConfigKey, Value>,
        levels: Arc<AtomicPluginLevels>,
        meter_cells: Arc<AtomicPluginMeters>,
        spectrum_cell: Arc<AtomicSpectrum>,
    ) -> Self {
        Self {
            id,
            kind,
            enabled,
            keys,
            ports,
            width,
            metered: false,
            plotted: false,
            work: Scratch::preallocated(),
            taps,
            heard: false,
            said: Scratch::default(),
            engaged: GainSmoother::new(if enabled { 1.0 } else { 0.0 }),
            plugin: super::instantiate(kind),
            settings,
            configured: false,
            rate: 0.0,
            levels,
            meters: Meters::default(),
            meter_cells,
            spectrum_cell,
            spectrum: None,
        }
    }

    /// A slot for `want` built here, on whichever thread adopts it.
    fn described(want: &crate::shared::Plugin) -> Self {
        Self::new(
            want.id,
            want.kind,
            want.enabled,
            want.keys.clone(),
            want.ports,
            want.width,
            want.taps.clone(),
            want.settings_map().clone(),
            want.levels.clone(),
            want.meters.clone(),
            want.spectrum.clone(),
        )
    }

    /// A slot for `want` around what the control plane prepared for it, which
    /// allocates nothing.
    fn adopt(want: &crate::shared::Plugin, prepared: Prepared) -> Self {
        let Prepared {
            plugin,
            settings,
            keys,
            taps,
            rate,
            work,
            ..
        } = prepared;

        Self {
            id: want.id,
            kind: want.kind,
            enabled: want.enabled,
            keys,
            ports: want.ports,
            width: want.width,
            metered: false,
            plotted: false,
            work,
            taps,
            heard: false,
            said: Scratch::default(),
            engaged: GainSmoother::new(if want.enabled { 1.0 } else { 0.0 }),
            plugin,
            settings,
            configured: rate > 0.0,
            rate,
            levels: want.levels.clone(),
            meters: Meters::default(),
            meter_cells: want.meters.clone(),
            spectrum_cell: want.spectrum.clone(),
            spectrum: None,
        }
    }

    /// What one of this slot's inputs reads off a strip, where it reads off one
    /// at all.
    #[inline]
    fn key(&self, input: usize) -> Option<KeySource> {
        let input = u8::try_from(input).ok()?;

        self.keys
            .iter()
            .find(|key| key.input == input)
            .map(|key| key.source())
    }

    /// Whether this slot is anywhere in circuit, including part-way through
    /// being taken out of it.
    #[inline]
    fn engaged(&self) -> bool {
        self.enabled || self.engaged.previous() > 0.0 || self.engaged.current() > 0.0
    }

    /// Reconfigure after adoption or a sample-rate change, and advance the
    /// engagement ramp by one cycle.
    fn advance(&mut self, ctx: &Ctx, cycle_nanos: u64, alpha: f32) {
        self.engaged.advance_with_default_alpha(cycle_nanos, alpha);

        if self.configured && self.rate == ctx.rate {
            return;
        }

        self.plugin.reconfigure(&self.settings, ctx);
        self.rate = ctx.rate;
        self.configured = true;
    }

    /// Adopt one normalized setting without rebuilding this runtime slot.
    fn set_setting(&mut self, key: &ConfigKey, value: &Value) -> bool {
        if self.settings.get(key) == Some(value) {
            return false;
        }

        self.settings.insert(*key, value.clone());
        self.configured = false;
        true
    }
}

/// **A peak meter per channel of every port a plugin has, both sides.** A port
/// is a port: an input reads what reaches it and an output reads what leaves,
/// and the editor draws both the same way.
struct Meters {
    inputs: [[PeakMeter; MAX_CHANNELS]; dsp::MAX_INPUTS],
    outputs: [[PeakMeter; MAX_CHANNELS]; dsp::MAX_OUTPUTS],
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            inputs: [[PeakMeter::default(); MAX_CHANNELS]; dsp::MAX_INPUTS],
            outputs: [[PeakMeter::default(); MAX_CHANNELS]; dsp::MAX_OUTPUTS],
        }
    }
}

impl Meters {
    /// Let every reading fall by one cycle's worth.
    fn decay_by(&mut self, decay: f32) {
        for port in self.inputs.iter_mut().chain(self.outputs.iter_mut()) {
            for meter in port {
                meter.decay_by(decay);
            }
        }
    }

    /// Take the peak of every channel of one port.
    fn read(&mut self, side: Direction, index: usize, blocks: &Blocks<'_>) {
        let Some(port) = self.port(side, index) else {
            return;
        };

        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for channel in 0..blocks.channels().min(MAX_CHANNELS) {
            let Some(block) = blocks.get(channel) else {
                continue;
            };

            port[channel].attack(math::peak_abs(block));
        }
    }

    /// The same, for a signal a plugin only listens to.
    fn read_signal(&mut self, side: Direction, index: usize, signal: &super::Signal<'_>) {
        let Some(port) = self.port(side, index) else {
            return;
        };

        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for channel in 0..signal.channels().min(MAX_CHANNELS) {
            let Some(block) = signal.get(channel) else {
                continue;
            };

            port[channel].attack(math::peak_abs(block));
        }
    }

    /// **What a detector input is carrying.** Its own signal where it is keyed
    /// off somewhere, and the block the chain is feeding the plugin where it is
    /// not -- which is what *its own input* has always meant.
    fn read_aux(&mut self, index: usize, aux: &Aux<'_>, chain: &Blocks<'_>) {
        match aux.signal(index) {
            Some(signal) => self.read_signal(Direction::Input, index, &signal),
            None => self.read(Direction::Input, index, chain),
        }
    }

    /// What one port's channels are reading now.
    fn levels(&self, side: Direction, index: usize) -> api::MeterLevels {
        let Some(port) = self.side(side).get(index) else {
            return api::MeterLevels::default();
        };

        api::MeterLevels {
            left: port[0].level(),
            right: port[1].level(),
            midi: 0.0,
            message: api::MeterMessage::default(),
        }
    }

    #[inline]
    fn side(&self, side: Direction) -> &[[PeakMeter; MAX_CHANNELS]] {
        match side {
            Direction::Input => &self.inputs,
            Direction::Output => &self.outputs,
        }
    }

    #[inline]
    fn port(&mut self, side: Direction, index: usize) -> Option<&mut [PeakMeter; MAX_CHANNELS]> {
        match side {
            Direction::Input => self.inputs.get_mut(index),
            Direction::Output => self.outputs.get_mut(index),
        }
    }
}

/// **What one slot does to the block it has been handed**, which is the same
/// whether that block is the strip's own or a scratch of the plugin's own width.
/// A free function rather than a method because the scratch is a field of the
/// slot, and the plugin working it is another.
#[allow(clippy::too_many_arguments)]
fn run(
    plugin: &mut dyn Plugin,
    meters: &mut Meters,
    tap: Option<&mut SpectrumTap>,
    work: &mut Blocks<'_>,
    aux: &Aux<'_>,
    outs: &mut Outs<'_>,
    ctx: &Ctx,
    spectrum: &SpectrumConfig,
    levels: &mut Levels,
) {
    plugin.process(work, aux, outs, ctx, levels);

    if let Some(main) = outs.get_mut(dsp::OUTPUT_MAIN) {
        main.copy_from(work, api::ChannelMap::AUTO);
    }

    // The analyzer and the main output's meter read what the *plugin* made,
    // which is not always what the strip goes on carrying: an effect with no
    // output joined leaves the strip alone entirely, and its own reading is
    // still the thing worth drawing.
    if let Some(tap) = tap {
        for channel in 0..work.channels() {
            let Some(block) = work.get(channel) else {
                continue;
            };

            tap.feed(channel, block, 1.0, spectrum);
        }
    }

    meters.read(Direction::Output, dsp::OUTPUT_MAIN, work);
}

/// **A peak meter per channel of each end of a chain.** What the strip hands
/// the run, and what the run hands on: the two boundaries the routing matrix's
/// single chain end stands for, one per axis. Everything between them is a
/// plugin port, and a plugin port already has a meter of its own.
#[derive(Default)]
struct ChainMeters {
    input: [PeakMeter; MAX_CHANNELS],
    output: [PeakMeter; MAX_CHANNELS],
}

impl ChainMeters {
    /// Let both ends fall by one cycle's worth.
    fn decay_by(&mut self, decay: f32) {
        for meter in self.input.iter_mut().chain(self.output.iter_mut()) {
            meter.decay_by(decay);
        }
    }

    /// Take the peak of every channel at one end.
    fn read(&mut self, side: Direction, blocks: &Blocks<'_>) {
        let end = match side {
            Direction::Input => &mut self.input,
            Direction::Output => &mut self.output,
        };

        #[allow(clippy::needless_range_loop)] // indexes several buffers in step
        for channel in 0..blocks.channels().min(MAX_CHANNELS) {
            let Some(block) = blocks.get(channel) else {
                continue;
            };

            end[channel].attack(math::peak_abs(block));
        }
    }

    /// What one end is reading now.
    fn levels(&self, side: Direction) -> api::MeterLevels {
        let end = match side {
            Direction::Input => &self.input,
            Direction::Output => &self.output,
        };

        api::MeterLevels {
            left: end[0].level(),
            right: end[1].level(),
            midi: 0.0,
            message: api::MeterMessage::default(),
        }
    }
}

/// **What leaves a slot, kept for a later plugin keyed off it.** The strip's
/// own block after the slot has had its say, which is the plugin's output while
/// it is engaged, what passed through it while it is bypassed, and the blend of
/// the two while it is being switched.
fn remember(said: &mut Scratch, audio: &Blocks<'_>, frames: usize) {
    said.begin_overwrite(audio.channels(), frames);

    for channel in 0..said.len {
        let (Some(to), Some(from)) = (said.channels.get_mut(channel), audio.get(channel)) else {
            continue;
        };

        let len = to.len().min(from.len());
        to[..len].copy_from_slice(&from[..len]);
    }
}

/// **What a key off an earlier plugin in the same chain hears this cycle**:
/// what left that plugin, through the key's channel map, copied into `into`.
/// Nothing where the plugin is not among `before`, which is a plugin removed or
/// moved to after the one listening -- never a feedback path and never what it
/// said on some earlier cycle.
fn hear<'a>(
    before: &[Slot],
    source: KeySource,
    into: &'a mut Scratch,
    frames: usize,
) -> Option<Signal<'a>> {
    let id = source.source_plugin()?;
    let said = &before.iter().find(|slot| slot.id == id && slot.heard)?.said;

    fold(said, source.channels, said.len, into, frames)
}

/// **What an input hears of a block made for it elsewhere this cycle**: one
/// declared output of an earlier plugin, or a strip's key copy. Read where it
/// was made when the fold is the natural one and folded through `into`
/// otherwise. Nothing where nothing was made, which is a source switched out.
///
/// A map that is set is read between the source's width and the listener's
/// `width`, as the routing matrix draws and writes it.
fn hear_block<'a>(
    rendered: Option<&'a Scratch>,
    source: KeySource,
    width: usize,
    into: &'a mut Scratch,
    frames: usize,
) -> Option<Signal<'a>> {
    let rendered = rendered?;

    if rendered.len == 0 {
        return None;
    }

    if source.channels.is_auto() {
        return Some(Signal::new(
            rendered.channels[..rendered.len]
                .iter()
                .map(|c| c.as_slice()),
        ));
    }

    fold(rendered, source.channels, width, into, frames)
}

/// `said` through `channels`, summed into `into` at `width` channels.
fn fold<'a>(
    said: &Scratch,
    channels: api::ChannelMap,
    width: usize,
    into: &'a mut Scratch,
    frames: usize,
) -> Option<Signal<'a>> {
    let count = said.len;

    if count == 0 {
        return None;
    }

    let width = width.min(MAX_CHANNELS);
    let delivery = channels.resolve(count, width);

    into.begin(width, frames);

    for from in 0..count {
        let Some(block) = said.get(from) else {
            continue;
        };

        for to in 0..width {
            if !delivery.get(from, to) {
                continue;
            }

            let Some(out) = into.channels.get_mut(to) else {
                continue;
            };

            let len = out.len().min(block.len());

            for (out, sample) in out[..len].iter_mut().zip(&block[..len]) {
                *out += *sample;
            }
        }
    }

    Some(Signal::new(
        into.channels[..into.len].iter().map(|c| c.as_slice()),
    ))
}

/// What one input of a slot reads where the chain is not feeding it: a strip
/// through the mixer's copies or one output an earlier plugin `rendered`, each
/// folded to the listener's `width`, or what leaves an earlier plugin through
/// `into`.
fn resolve<'a>(
    source: Option<KeySource>,
    keys: &'a Keys,
    before: &[Slot],
    rendered: Option<&'a Scratch>,
    width: usize,
    into: &'a mut Scratch,
    frames: usize,
) -> Option<Signal<'a>> {
    let source = source?;

    match (source.source_plugin(), source.output) {
        (Some(..), Some(..)) => hear_block(rendered, source, width, into, frames),
        (Some(..), None) => hear(before, source, into, frames),
        (None, _) => hear_block(keys.captured(source), source, width, into, frames),
    }
}

/// The earlier plugin and declared output one input hears through the taps,
/// where it names one.
fn fed_output(source: Option<KeySource>) -> Option<(PluginId, u8)> {
    let source = source?;
    Some((source.source_plugin()?, source.output?))
}

/// An ordered run of plugins at one insertion point.
pub(crate) struct Chain {
    slots: Vec<Slot>,
    active: bool,
    metered: bool,
    meters: ChainMeters,
    /// Where a key off an earlier plugin, or one with a map of its own, is
    /// folded for the slot reading it, one for the detector and one for a main
    /// input taken off the chain.
    listen: [Scratch; 2],
}

impl Default for Chain {
    fn default() -> Self {
        Self {
            slots: Vec::with_capacity(SLOTS),
            active: false,
            metered: false,
            meters: ChainMeters::default(),
            listen: Default::default(),
        }
    }
}

/// How many slots a chain holds before adopting another grows it on the
/// audio thread.
const SLOTS: usize = 8;

impl Chain {
    /// Reconfigure slots after adoption or a sample-rate change.
    pub(crate) fn advance(&mut self, ctx: &Ctx, cycle_nanos: u64, alpha: f32) {
        let mut active = false;
        let decay = PeakMeter::decay_multiplier(cycle_nanos);

        // Released whether or not anything is looking, so that a chain end that
        // stops being drawn falls away instead of freezing at its last reading.
        self.meters.decay_by(decay);

        for slot in &mut self.slots {
            slot.advance(ctx, cycle_nanos, alpha);
            active |= slot.engaged();

            slot.meters.decay_by(decay);

            if let Some(tap) = &mut slot.spectrum {
                tap.begin_cycle();
            }
        }

        self.active = active;
    }

    /// Establish which plugins in this chain anything is currently watching,
    /// allocating a bank for each and dropping the rest.
    pub(crate) fn set_taps(&mut self, wanted: impl Fn(PluginId) -> bool) {
        for slot in &mut self.slots {
            match (slot.spectrum.is_some(), wanted(slot.id)) {
                (false, true) => {
                    slot.spectrum = Some(SpectrumTap::new(Some(slot.spectrum_cell.clone())));
                }
                (true, false) => slot.spectrum = None,
                _ => {}
            }
        }
    }

    /// **Say which plugins anything is drawing the ports of.** A meter nobody
    /// can see is a peak scan per port per block for nothing, so the reading is
    /// taken only while an editor is open on the plugin -- the same demand that
    /// decides which of its outputs are rendered at all.
    pub(crate) fn set_metered(&mut self, wanted: impl Fn(PluginId) -> bool) {
        for slot in &mut self.slots {
            slot.metered = wanted(slot.id);
        }
    }

    /// **Say which plugins anything is drawing the live plot of.** Only those
    /// take a reading, and one that stops being drawn is put back at silence,
    /// so the next look does not open on a level from before.
    pub(crate) fn set_plotted(&mut self, wanted: impl Fn(PluginId) -> bool) {
        for slot in &mut self.slots {
            let plotted = wanted(slot.id);

            if slot.plotted && !plotted {
                slot.levels.clear();
            }

            slot.plotted = plotted;
        }
    }

    /// Advance every bank over a cycle that fed it nothing, so a plugin that
    /// stops being reached decays away rather than leaving its last frame on
    /// screen. See [`crate::mixer::Analysis::idle`].
    pub(crate) fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        for slot in &mut self.slots {
            if let Some(tap) = &mut slot.spectrum {
                tap.idle(duration, config);
            }
        }
    }

    /// Publish any bank whose filters have advanced by a full hop.
    pub(crate) fn compute(&mut self, engine: &mut SpectrumEngine) {
        for slot in &mut self.slots {
            if let Some(tap) = &mut slot.spectrum {
                tap.compute(engine);
            }
        }
    }

    /// Whether this chain would do anything to a block.
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// **Publish every slot's port meters to its shared cell.** Called every
    /// cycle regardless of whether this chain is active, the same guarantee
    /// [`Inserts::publish`] already gives the chain ends -- so a plugin whose
    /// chain stops being processed keeps decaying to silence instead of
    /// freezing at its last published reading. What decays is `advance`'s
    /// concern and what is published is this one; `process`, when it runs at
    /// all, only ever re-attacks the readings this hands on.
    pub(crate) fn publish(&self) {
        for slot in &self.slots {
            for (side, count) in [
                (Direction::Input, dsp::MAX_INPUTS),
                (Direction::Output, dsp::MAX_OUTPUTS),
            ] {
                for index in 0..count {
                    slot.meter_cells
                        .store(side, index, slot.meters.levels(side, index));
                }
            }
        }
    }

    /// Whether an enabled slot in this chain makes audio out of nothing, given
    /// whether `notes` reach the host this chain stands on. See [`dsp::Source`]:
    /// `enabled` rather than `engaged` because what is asked is a stored choice
    /// and not where a ramp has got to.
    ///
    /// **Notes reaching the host is not notes reaching the plugin.** A slot that
    /// declares a notes input answers for the endpoint it actually has: taken
    /// off the chain it is handed nothing by [`Chain::process`], so counting it
    /// as a source would keep a channel live on a route that delivers no events.
    #[inline]
    pub(crate) fn produces_audio(&self, notes: bool) -> bool {
        self.slots.iter().any(|slot| {
            let descriptor = dsp::descriptor(slot.kind);

            let reaching = notes
                && match descriptor.notes_input() {
                    Some(input) => slot.ports.joined(Direction::Input, input),
                    None => true,
                };

            slot.enabled && descriptor.produces_audio(reaching)
        })
    }

    /// How many frames this chain can still put out once nothing is reaching
    /// it: the tails of its enabled plugins, summed because a reverb feeding a
    /// delay is heard through both. Zero for a chain of things that only shape
    /// what they are handed, which is what stops the audio pass walking an
    /// equalizer for ever. `enabled` rather than `engaged` for the reason
    /// [`Chain::produces_audio`] gives.
    #[inline]
    pub(crate) fn tail(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.enabled)
            .fold(0, |total, slot| total.saturating_add(slot.plugin.tail()))
    }

    /// Every link this chain's plugins are keyed by.
    #[inline]
    pub(crate) fn key_sources(&self) -> impl Iterator<Item = KeySource> + '_ {
        self.slots
            .iter()
            .flat_map(|slot| slot.keys.iter().map(|key| key.source()))
    }

    /// Every output of this chain's plugins that has to be rendered for the
    /// chain's own sake, which is every one joined to it beyond the main
    /// output -- the main output is the block the plugin works in place, where a
    /// joined output beyond it is only ever read back out of a scratch -- and
    /// every one a later plugin is fed from, the main output included.
    #[inline]
    pub(crate) fn chain_outputs(
        &self,
        host: ChainHost,
    ) -> impl Iterator<Item = (ChainHost, PluginId, u8)> + '_ {
        let joined = self.slots.iter().flat_map(move |slot| {
            (dsp::OUTPUT_MAIN + 1..dsp::MAX_OUTPUTS)
                .filter(move |output| slot.ports.joined(Direction::Output, *output))
                .map(move |output| (host, slot.id, output as u8))
        });

        let fed = self
            .slots
            .iter()
            .flat_map(|slot| &slot.keys)
            .filter_map(move |key| Some((host, key.source_plugin()?, key.output?)));

        joined.chain(fed)
    }

    /// Every output of this chain's plugins that has to be rendered because a
    /// view is *reading* it: a meter beside an output's name reads only what is
    /// rendered, so a view showing a plugin's outputs asks for all of them --
    /// the main output included, since what the chain carries away is now a sum
    /// rather than any one output of the plugin that made it.
    #[inline]
    pub(crate) fn watched_outputs<'a>(
        &'a self,
        host: ChainHost,
        wanted: impl Fn(PluginId) -> bool + Copy + 'a,
    ) -> impl Iterator<Item = (ChainHost, PluginId, u8)> + 'a {
        self.slots
            .iter()
            .filter(move |slot| wanted(slot.id))
            .flat_map(move |slot| {
                (0..dsp::descriptor(slot.kind).outputs.len())
                    .map(move |output| (host, slot.id, output as u8))
            })
    }

    /// What one output of the first slot in this chain last published.
    #[cfg_attr(
        not(any(test, feature = "bench")),
        expect(dead_code, reason = "read by the mixer's test rig alone")
    )]
    pub(crate) fn plugin_meter(&self, side: Direction, index: u8) -> api::MeterLevels {
        let Some(slot) = self.slots.first() else {
            return api::MeterLevels::default();
        };

        slot.meters.levels(side, index as usize)
    }

    /// What the first slot in this chain last stored for its live plot.
    #[cfg_attr(
        not(any(test, feature = "bench")),
        expect(dead_code, reason = "read by the mixer's test rig alone")
    )]
    pub(crate) fn plugin_levels(&self) -> api::PluginLevels {
        let Some(slot) = self.slots.first() else {
            return api::PluginLevels::default();
        };

        slot.levels.load()
    }

    /// Every output of this chain's plugins that is delivered to a port.
    #[inline]
    pub(crate) fn tap_routes(&self, host: ChainHost) -> impl Iterator<Item = TapRoute> + '_ {
        self.slots.iter().flat_map(move |slot| {
            slot.taps
                .iter()
                .map(move |tap| TapRoute::new(host, slot.id, tap.output, tap.to, tap.channels))
        })
    }

    #[allow(clippy::too_many_arguments)]
    /// Run every engaged plugin over `audio`, in order.
    pub(crate) fn process(
        &mut self,
        host: ChainHost,
        audio: &mut Blocks<'_>,
        notes: Messages<'_>,
        keys: &Keys,
        taps: &mut Taps,
        ctx: &Ctx,
        bypass: &mut Bypass,
        spectrum: &SpectrumConfig,
    ) {
        let Chain {
            slots,
            metered: chain_metered,
            meters: chain_meters,
            listen,
            ..
        } = self;

        if *chain_metered {
            chain_meters.read(Direction::Input, audio);
        }

        for index in 0..slots.len() {
            let (before, rest) = slots.split_at_mut(index);

            let Some(slot) = rest.first_mut() else {
                continue;
            };

            let (start, end) = (slot.engaged.previous(), slot.engaged.current());

            if start == 0.0 && end == 0.0 {
                if slot.heard {
                    remember(&mut slot.said, audio, ctx.frames);
                }

                continue;
            }

            let [key_listen, audio_listen] = &mut *listen;

            let crossfading = start != 1.0 || end != 1.0;

            let strip = audio.channels();
            let width = slot.width.resolve(strip);

            let fed = slot.ports.joined(Direction::Input, dsp::INPUT_AUDIO);
            let carries = slot.ports.outputs != 0;

            // **Whether the strip's own block is the one the plugin works.** It
            // is, where nothing has to cross to get in or out: the same width,
            // fed by the chain and carrying it on with the main output alone,
            // and neither end wired away from its natural fold. That is almost
            // every plugin on almost every desk, and it is one block rather than
            // two and a copy each way.
            let straight = width == strip
                && fed
                && slot.ports.outputs == ChainPorts::DEFAULT.outputs
                && slot
                    .ports
                    .channels(Direction::Input, dsp::INPUT_AUDIO)
                    .is_auto()
                && slot
                    .ports
                    .channels(Direction::Output, dsp::OUTPUT_MAIN)
                    .is_auto();

            if crossfading && carries {
                bypass.capture(audio);
            }

            let key_source = match slot.ports.joined(Direction::Input, dsp::INPUT_KEY) {
                true => None,
                false => slot.key(dsp::INPUT_KEY),
            };

            let audio_source = slot.key(dsp::INPUT_AUDIO);

            let (mut outs, [key_heard, audio_heard]) = if taps.is_empty() {
                (Outs::default(), [None, None])
            } else {
                taps.outs_hearing(
                    host,
                    slot.id,
                    width,
                    ctx.frames,
                    [fed_output(key_source), fed_output(audio_source)],
                )
            };

            let descriptor = dsp::descriptor(slot.kind);

            // **Events reach a plugin through the endpoint it declares, and
            // through nothing else.** A plugin that declares no notes input is
            // handed none, and one whose notes input has been taken off the
            // chain is handed none either: what the matrix draws as unrouted has
            // to arrive as silence, or the route it offers means nothing.
            let reaching = match descriptor.notes_input() {
                Some(input) if slot.ports.joined(Direction::Input, input) => notes,
                _ => Messages::default(),
            };

            let aux = if slot.ports.joined(Direction::Input, dsp::INPUT_KEY) {
                Aux::default()
            } else {
                match resolve(
                    key_source, keys, before, key_heard, width, key_listen, ctx.frames,
                ) {
                    Some(signal) => Aux::keyed(signal),
                    None => Aux::silent(),
                }
            }
            .with_notes(reaching);

            let mut levels = Levels::wanted(slot.plotted && slot.enabled);
            let ports = slot.ports;
            let metered = slot.metered;

            if straight {
                if metered {
                    slot.meters.read(Direction::Input, dsp::INPUT_AUDIO, audio);

                    if descriptor.takes_key() {
                        slot.meters.read_aux(dsp::INPUT_KEY, &aux, audio);
                    }
                }

                let Slot {
                    plugin,
                    meters,
                    spectrum: tap,
                    ..
                } = &mut *slot;

                run(
                    &mut **plugin,
                    meters,
                    tap.as_mut(),
                    audio,
                    &aux,
                    &mut outs,
                    ctx,
                    spectrum,
                    &mut levels,
                );
            } else {
                let key = resolve(
                    audio_source,
                    keys,
                    before,
                    audio_heard,
                    width,
                    audio_listen,
                    ctx.frames,
                );

                let Slot {
                    plugin,
                    work,
                    meters,
                    spectrum: tap,
                    ..
                } = &mut *slot;

                work.begin_overwrite(width, ctx.frames);
                let mut scratch = work.blocks();

                match (fed, key) {
                    (true, _) => {
                        scratch.copy_from(audio, ports.channels(Direction::Input, dsp::INPUT_AUDIO))
                    }
                    (false, Some(signal)) => scratch.take_signal(&signal),
                    (false, None) => scratch.silence(),
                }

                if metered {
                    meters.read(Direction::Input, dsp::INPUT_AUDIO, &scratch);

                    if descriptor.takes_key() {
                        meters.read_aux(dsp::INPUT_KEY, &aux, &scratch);
                    }
                }

                run(
                    &mut **plugin,
                    meters,
                    tap.as_mut(),
                    &mut scratch,
                    &aux,
                    &mut outs,
                    ctx,
                    spectrum,
                    &mut levels,
                );

                let mut carried = false;

                for output in 0..dsp::MAX_OUTPUTS {
                    if !ports.joined(Direction::Output, output) {
                        continue;
                    }

                    // The main output is the block the plugin worked; the rest
                    // are only ever read back out of a scratch.
                    let source = match output {
                        dsp::OUTPUT_MAIN => Some(&scratch),
                        _ => outs.get(output),
                    };

                    let Some(source) = source else {
                        continue;
                    };

                    let map = ports.channels(Direction::Output, output);

                    match carried {
                        true => audio.add_from(source, map),
                        false => audio.copy_from(source, map),
                    }

                    carried = true;
                }
            }

            if crossfading {
                for output in 0..dsp::MAX_OUTPUTS {
                    let Some(blocks) = outs.get_mut(output) else {
                        continue;
                    };

                    for channel in 0..blocks.channels() {
                        let Some(block) = blocks.get_mut(channel) else {
                            continue;
                        };

                        math::scale_ramp(block, start, end);
                    }
                }

                if carries {
                    bypass.blend(audio, start, end);
                }
            }

            // An output that is rendered at all is rendered because something
            // asked, so reading it costs a scan over a block that already
            // exists. See `Taps::want`.
            for output in dsp::OUTPUT_MAIN + 1..dsp::MAX_OUTPUTS {
                if let Some(blocks) = outs.get(output) {
                    slot.meters.read(Direction::Output, output, blocks);
                }
            }

            if let Some((input, output)) = levels.audio() {
                let (detector, curve_out) = levels.operating().unwrap_or((input, input));

                slot.levels.store(input, output, detector, curve_out);
            }

            if slot.heard {
                remember(&mut slot.said, audio, ctx.frames);
            }
        }

        if *chain_metered {
            chain_meters.read(Direction::Output, audio);
        }
    }

    /// Apply one setting delta to the runtime slot it addresses.
    fn set_setting(&mut self, plugin_id: PluginId, key: &ConfigKey, value: &Value) -> bool {
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.id == plugin_id) else {
            return false;
        };

        slot.set_setting(key, value)
    }

    /// **Rebuild this chain from the control plane's description of it**,
    /// adopting what it prepared for each new slot and for each one re-enabled,
    /// and retiring every slot it no longer holds. Reorders in place, so it
    /// allocates only to grow past the most slots this chain has held, and
    /// where nothing was prepared.
    fn rebuild<'a, I>(&mut self, wanted: I)
    where
        I: Iterator<Item = &'a crate::shared::Plugin> + Clone,
    {
        let held = |slot: &Slot, want: &crate::shared::Plugin| {
            slot.id == want.id && slot.kind == want.kind
        };

        let mut index = 0;

        while let Some(slot) = self.slots.get(index) {
            if wanted.clone().any(|want| held(slot, want)) {
                index += 1;
            } else {
                retire(Retired::Slot(self.slots.swap_remove(index)));
            }
        }

        self.slots.reserve(wanted.clone().count());

        for (index, want) in wanted.enumerate() {
            let existing = self
                .slots
                .get(index..)
                .and_then(|rest| rest.iter().position(|slot| held(slot, want)))
                .map(|offset| index + offset);

            let staged = want.staged.take().filter(|p| p.kind == want.kind);

            match (existing, staged) {
                (Some(at), staged) => {
                    self.slots.swap(index, at);

                    let resetting = self
                        .slots
                        .get_mut(index)
                        .filter(|slot| want.enabled && !slot.engaged());

                    match (resetting, staged) {
                        (Some(slot), Some(mut fresh)) => {
                            slot.plugin.reset_from(&mut *fresh.plugin);
                            retire(Retired::Prepared(fresh));
                        }
                        (Some(slot), None) => slot.plugin.reset(),
                        (None, Some(unused)) => retire(Retired::Prepared(unused)),
                        (None, None) => {}
                    }
                }
                (None, Some(prepared)) => self.slots.insert(index, Slot::adopt(want, prepared)),
                (None, None) => self.slots.insert(index, Slot::described(want)),
            }

            let Some(slot) = self.slots.get_mut(index) else {
                continue;
            };

            slot.enabled = want.enabled;
            slot.keys.clear();
            slot.keys.extend_from_slice(&want.keys);
            slot.ports = want.ports;
            slot.width = want.width;
            slot.taps.clear();
            slot.taps.extend_from_slice(&want.taps);
            slot.engaged
                .set_target(if want.enabled { 1.0 } else { 0.0 });
            if slot.settings != *want.settings_map() {
                slot.settings = want.settings_map().clone();
                slot.configured = false;
            }
            slot.levels = want.levels.clone();
            slot.meter_cells = want.meters.clone();

            if !Arc::ptr_eq(&slot.spectrum_cell, &want.spectrum) {
                slot.spectrum_cell = want.spectrum.clone();

                if let Some(tap) = &mut slot.spectrum {
                    tap.cell = Some(want.spectrum.clone());
                }
            }
        }

        self.provision_keys();

        self.active = self.slots.iter().any(Slot::engaged);
    }

    /// **Say which slots a later one is keyed off, and provision what that
    /// takes**: a copy of what leaves each slot heard, and the folds a slot
    /// listening reads through. All on the control plane, so the audio thread
    /// only ever resizes within what is reserved here.
    fn provision_keys(&mut self) {
        let mut listening = false;

        for index in 0..self.slots.len() {
            let id = self.slots[index].id;

            let heard = self.slots[index + 1..]
                .iter()
                .flat_map(|slot| &slot.keys)
                .any(|key| key.source_plugin() == Some(id) && key.output.is_none());

            let slot = &mut self.slots[index];
            slot.heard = heard;

            if heard {
                slot.said.reserve_limit();
            }

            listening |= slot
                .keys
                .iter()
                .any(|key| key.source_plugin().is_some() || !key.channels.is_auto());
        }

        if listening {
            for scratch in &mut self.listen {
                scratch.reserve_limit();
            }
        }
    }
}

/// The pre-fader and post-fader chains of one host.
#[derive(Default)]
pub(crate) struct Inserts {
    pub(crate) pre: Chain,
    pub(crate) post: Chain,
    chain_meters: Option<Arc<AtomicChainMeters>>,
}

impl Inserts {
    pub(crate) fn panic(&mut self) {
        // A bypassed instrument can still hold voices and resume them later.
        for slot in self.pre.slots.iter_mut().chain(&mut self.post.slots) {
            slot.plugin.panic();
        }
    }

    /// Advance both chains.
    #[inline]
    pub(crate) fn advance(&mut self, ctx: &Ctx, cycle_nanos: u64, alpha: f32) {
        self.pre.advance(ctx, cycle_nanos, alpha);
        self.post.advance(ctx, cycle_nanos, alpha);
    }

    /// Adopt the cells this host's chain ends are published to.
    #[inline]
    pub(crate) fn attach_meters(&mut self, meters: &Arc<AtomicChainMeters>) {
        self.chain_meters = Some(meters.clone());
    }

    /// **Say whether anything is drawing this host's chain.** The reading is a
    /// peak scan over a block per end per cycle, so it is taken only while a
    /// view is looking at the strip's effects -- the same demand that decides
    /// whether their own ports are read. See `Chain::set_metered`.
    #[inline]
    pub(crate) fn set_chain_metered(&mut self, metered: bool) {
        self.pre.metered = metered;
        self.post.metered = metered;
    }

    /// **Publish both ends of this host's chain, and every plugin port
    /// between them.** A host has two insert points and the matrix gives it
    /// one chain end, so the pair carries the louder boundary of the two --
    /// which on the ordinary desk, with plugins at one insertion only, is
    /// exactly that chain's own.
    #[inline]
    pub(crate) fn publish(&self) {
        self.pre.publish();
        self.post.publish();

        let Some(cell) = &self.chain_meters else {
            return;
        };

        for side in [Direction::Input, Direction::Output] {
            let pre = self.pre.meters.levels(side);
            let post = self.post.meters.levels(side);

            cell.store(
                side,
                api::MeterLevels {
                    left: pre.left.max(post.left),
                    right: pre.right.max(post.right),
                    midi: 0.0,
                    message: api::MeterMessage::default(),
                },
            );
        }
    }

    /// Whether either chain makes audio out of nothing, which is what lets a
    /// channel with nothing routed into it still carry audio. See
    /// [`Chain::produces_audio`].
    ///
    /// **`notes` is a fact about the host and never about the chain.** A bus
    /// asks with what its merge carries; an input port asks with whether it has
    /// a MIDI endpoint, because that endpoint is what hands its chain messages.
    /// An output port asks with `false`: its event endpoint is a destination
    /// filled after the chain has run.
    ///
    /// Whether they then reach any particular *slot* is a fact about that slot's
    /// notes endpoint, which is [`Chain::produces_audio`]'s to answer.
    #[inline]
    pub(crate) fn produces_audio(&self, notes: bool) -> bool {
        self.pre.produces_audio(notes) || self.post.produces_audio(notes)
    }

    /// How many frames either chain can still put out once nothing is reaching
    /// the host. See [`Chain::tail`].
    #[inline]
    pub(crate) fn tail(&self) -> usize {
        self.pre.tail().saturating_add(self.post.tail())
    }

    /// Every link either chain's plugins are keyed by.
    #[inline]
    pub(crate) fn key_sources(&self) -> impl Iterator<Item = KeySource> + '_ {
        self.pre.key_sources().chain(self.post.key_sources())
    }

    /// Every output either chain has to have rendered for its own sake.
    #[inline]
    pub(crate) fn chain_outputs(
        &self,
        host: ChainHost,
    ) -> impl Iterator<Item = (ChainHost, PluginId, u8)> + '_ {
        self.pre
            .chain_outputs(host)
            .chain(self.post.chain_outputs(host))
    }

    /// Every output either chain delivers to a port.
    #[inline]
    pub(crate) fn tap_routes(&self, host: ChainHost) -> impl Iterator<Item = TapRoute> + '_ {
        self.pre.tap_routes(host).chain(self.post.tap_routes(host))
    }

    /// Every output either chain has to render because a view is reading it.
    #[inline]
    pub(crate) fn watched_outputs<'a>(
        &'a self,
        host: ChainHost,
        wanted: impl Fn(PluginId) -> bool + Copy + 'a,
    ) -> impl Iterator<Item = (ChainHost, PluginId, u8)> + 'a {
        self.pre
            .watched_outputs(host, wanted)
            .chain(self.post.watched_outputs(host, wanted))
    }

    /// Apply one setting delta to whichever insertion contains the plugin.
    pub(crate) fn set_setting(
        &mut self,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &Value,
    ) -> bool {
        let pre = self.pre.set_setting(plugin_id, key, value);
        let post = self.post.set_setting(plugin_id, key, value);
        pre || post
    }

    /// Adopt a host's chain as the control plane currently describes it.
    pub(crate) fn attach(&mut self, plugins: &[crate::shared::Plugin]) {
        let side = |post: bool| {
            plugins
                .iter()
                .filter(move |p| p.insertion.is_post_fader() == post)
        };

        self.pre.rebuild(side(false));
        self.post.rebuild(side(true));
    }

    /// Establish which plugins across both chains anything is watching.
    #[inline]
    pub(crate) fn set_taps(&mut self, wanted: impl Fn(PluginId) -> bool + Copy) {
        self.pre.set_taps(wanted);
        self.post.set_taps(wanted);
    }

    /// Say which plugins across both chains anything is drawing the ports of.
    #[inline]
    pub(crate) fn set_metered(&mut self, wanted: impl Fn(PluginId) -> bool + Copy) {
        self.pre.set_metered(wanted);
        self.post.set_metered(wanted);
    }

    /// Say which plugins across both chains anything is drawing the plot of.
    #[inline]
    pub(crate) fn set_plotted(&mut self, wanted: impl Fn(PluginId) -> bool + Copy) {
        self.pre.set_plotted(wanted);
        self.post.set_plotted(wanted);
    }

    /// Advance both chains' banks over a cycle that fed them nothing.
    #[inline]
    pub(crate) fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        self.pre.idle(duration, config);
        self.post.idle(duration, config);
    }

    /// Publish any bank in either chain that is due a frame.
    #[inline]
    pub(crate) fn compute(&mut self, engine: &mut SpectrumEngine) {
        self.pre.compute(engine);
        self.post.compute(engine);
    }

    /// Drop every plugin, leaving both chains empty.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.pre.rebuild(std::iter::empty());
        self.post.rebuild(std::iter::empty());
    }
}

#[cfg(test)]
mod measurement;

#[cfg(test)]
mod off_thread;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use api::{ChainHost, ChainPorts, Direction, PluginId, PluginKind, PluginWidth, Value};

    use crate::shared::{AtomicPluginLevels, AtomicPluginMeters, AtomicSpectrum};

    use super::{Blocks, Bypass, Chain, Ctx, Keys, Messages, Slot, Taps};
    use crate::plugins::ConfigKey;

    fn slot(id: PluginId) -> Slot {
        configured_slot(id, ChainPorts::DEFAULT, PluginWidth::FOLLOW)
    }

    /// An equalizer with no bands, which hands a block back exactly as it
    /// arrived -- so that what a test reads is the chain's own wiring and
    /// nothing the plugin did.
    fn configured_slot(id: PluginId, ports: ChainPorts, width: PluginWidth) -> Slot {
        let mut slot = Slot::new(
            id,
            PluginKind::Eq,
            true,
            Vec::new(),
            ports,
            width,
            Vec::new(),
            BTreeMap::new(),
            AtomicPluginLevels::shared(),
            AtomicPluginMeters::shared(),
            AtomicSpectrum::shared(),
        );
        slot.configured = true;
        slot
    }

    /// Run one slot over a two-channel block and answer what the strip carries
    /// away.
    fn carried(ports: ChainPorts, width: PluginWidth, left: f32, right: f32) -> (f32, f32) {
        let mut chain = Chain {
            slots: vec![configured_slot(PluginId::random(), ports, width)],
            active: true,
            ..Chain::default()
        };

        let mut channels = [vec![left; 8], vec![right; 8]];
        let (first, second) = channels.split_at_mut(1);

        let mut audio =
            Blocks::new([first[0].as_mut_slice(), second[0].as_mut_slice()].into_iter());

        let ctx = Ctx {
            rate: 48_000.0,
            frames: 8,
        };

        let mut bypass = Bypass::default();
        bypass.reserve_limit();

        let mut engine = crate::spectrum::SpectrumEngine::new();
        let spectrum = engine.config(48_000);

        chain.process(
            ChainHost::Port {
                id: api::PortId::new(1),
            },
            &mut audio,
            Messages::default(),
            &Keys::default(),
            &mut Taps::default(),
            &ctx,
            &mut bypass,
            &spectrum,
        );

        (channels[0][0], channels[1][0])
    }

    /// **A plugin narrower than the strip is fed by the fold and spread back by
    /// it.** Two channels into one is a sum, and one back into two is the same
    /// signal on both -- which is what an unset map on either side of the chain
    /// means, and the whole reason a width of its own is usable without wiring
    /// anything.
    #[test]
    fn a_mono_plugin_in_a_stereo_strip_sums_in_and_spreads_out() {
        let (left, right) = carried(ChainPorts::DEFAULT, PluginWidth::fixed(1), 1.0, 3.0);

        assert_eq!((left, right), (4.0, 4.0));
    }

    /// **A map on the chain is a map like any other.** Crossed over on the way
    /// in, the plugin's own channels hold the other side of the strip, and with
    /// the way out left alone the strip gets them back crossed.
    #[test]
    fn a_map_on_the_chain_wires_the_plugin_channel_by_channel() {
        let swapped = api::ChannelMap::AUTO
            .with(0, 1, true)
            .with(1, 0, true)
            .with(0, 0, false)
            .with(1, 1, false);

        let ports = ChainPorts::DEFAULT.with_channels(Direction::Input, dsp::INPUT_AUDIO, swapped);

        let (left, right) = carried(ports, PluginWidth::FOLLOW, 1.0, 3.0);

        assert_eq!((left, right), (3.0, 1.0));
    }

    /// **A plugin with no output joined leaves the strip alone.** It still runs,
    /// which is what an effect in a send is; what the strip carries away is what
    /// it carried in.
    #[test]
    fn an_effect_in_a_send_does_not_touch_the_strip() {
        let ports = ChainPorts {
            outputs: 0,
            ..ChainPorts::DEFAULT
        };

        let (left, right) = carried(ports, PluginWidth::FOLLOW, 1.0, 3.0);

        assert_eq!((left, right), (1.0, 3.0));
    }

    #[test]
    fn setting_delta_only_invalidates_the_addressed_slot() {
        let changed = PluginId::random();
        let untouched = PluginId::random();
        let mut chain = Chain {
            slots: vec![slot(changed), slot(untouched)],
            ..Chain::default()
        };

        let key = " band [ 0 ] . gain ".parse::<ConfigKey>().unwrap();
        let value = Value::f64(6.0);
        assert!(chain.set_setting(changed, &key, &value));

        assert_eq!(key.to_string(), "band[0].gain");
        assert_eq!(chain.slots[0].settings.get(&key), Some(&value));
        assert!(!chain.slots[0].configured);
        assert!(chain.slots[1].settings.is_empty());
        assert!(chain.slots[1].configured);

        chain.slots[0].configured = true;
        assert!(!chain.set_setting(changed, &key, &value));
        assert!(chain.slots[0].configured);
    }

    /// **A plugin's meter cells keep falling once its chain stops being
    /// processed.** `advance` decays `Meters` unconditionally, but nothing
    /// calls `Chain::process` for a chain nothing keeps engaged -- so if
    /// `publish` were not equally unconditional, the last reading `process`
    /// ever wrote would sit in the cell forever.
    #[test]
    fn a_plugins_meter_cells_keep_falling_once_its_chain_goes_idle() {
        let mut chain = Chain {
            slots: vec![configured_slot(
                PluginId::random(),
                ChainPorts::DEFAULT,
                PluginWidth::FOLLOW,
            )],
            active: true,
            ..Chain::default()
        };

        let cell = chain.slots[0].meter_cells.clone();

        let mut channels = [vec![1.0; 8], vec![1.0; 8]];
        let (first, second) = channels.split_at_mut(1);
        let mut audio =
            Blocks::new([first[0].as_mut_slice(), second[0].as_mut_slice()].into_iter());

        let ctx = Ctx {
            rate: 48_000.0,
            frames: 8,
        };

        let mut bypass = Bypass::default();
        bypass.reserve_limit();

        let mut engine = crate::spectrum::SpectrumEngine::new();
        let spectrum = engine.config(48_000);

        chain.process(
            ChainHost::Port {
                id: api::PortId::new(1),
            },
            &mut audio,
            Messages::default(),
            &Keys::default(),
            &mut Taps::default(),
            &ctx,
            &mut bypass,
            &spectrum,
        );

        chain.publish();

        let attacked = cell.load(Direction::Output, dsp::OUTPUT_MAIN).left;
        assert!(attacked > 0.0);

        // The chain goes idle -- process is never called again -- but advance
        // still runs every cycle, the same as it would once nothing keeps this
        // chain engaged.
        let alpha = crate::gain_smoother::GainSmoother::default_alpha(crate::meter::RELEASE_NANOS);

        for _ in 0..30 {
            chain.advance(&ctx, crate::meter::RELEASE_NANOS, alpha);
        }

        chain.publish();

        let decayed = cell.load(Direction::Output, dsp::OUTPUT_MAIN).left;
        assert_eq!(
            decayed, 0.0,
            "meter cell should fall to silence without `process` running"
        );
    }

    /// Scales what it is handed, which is a signal a key can tell from the one
    /// that reached it.
    struct Scale(f32);

    impl crate::plugins::Plugin for Scale {
        fn reconfigure(&mut self, _: &BTreeMap<ConfigKey, Value>, _: &Ctx) {}

        fn process(
            &mut self,
            audio: &mut Blocks<'_>,
            _: &crate::plugins::Aux<'_>,
            _: &mut crate::plugins::Outs<'_>,
            _: &Ctx,
            _: &mut crate::plugins::Levels,
        ) {
            for channel in 0..audio.channels() {
                if let Some(block) = audio.get_mut(channel) {
                    block.iter_mut().for_each(|sample| *sample *= self.0);
                }
            }
        }

        fn reset(&mut self) {}
    }

    /// Hands on exactly what its detector hears, and nothing of the chain.
    struct Listen;

    impl crate::plugins::Plugin for Listen {
        fn reconfigure(&mut self, _: &BTreeMap<ConfigKey, Value>, _: &Ctx) {}

        fn process(
            &mut self,
            audio: &mut Blocks<'_>,
            aux: &crate::plugins::Aux<'_>,
            _: &mut crate::plugins::Outs<'_>,
            _: &Ctx,
            _: &mut crate::plugins::Levels,
        ) {
            let signal = aux.signal(dsp::INPUT_KEY).unwrap_or_default();

            for channel in 0..audio.channels() {
                let Some(block) = audio.get_mut(channel) else {
                    continue;
                };

                match signal.get(channel) {
                    Some(heard) => block.copy_from_slice(&heard[..block.len()]),
                    None => block.fill(0.0),
                }
            }
        }

        fn reset(&mut self) {}
    }

    /// A slot running `plugin`, engaged or not, with its detector keyed off
    /// `source` where there is one.
    fn test_slot(
        id: PluginId,
        plugin: Box<dyn crate::plugins::Plugin>,
        enabled: bool,
        source: Option<PluginId>,
    ) -> Slot {
        let keys = source
            .map(|source| {
                api::PluginKey::from_plugin(dsp::INPUT_KEY as u8, source, api::ChannelMap::AUTO)
            })
            .into_iter()
            .collect::<Vec<_>>();

        let ports = ChainPorts::DEFAULT.join(Direction::Input, dsp::INPUT_KEY, false);

        let mut slot = Slot::new(
            id,
            PluginKind::Compressor,
            enabled,
            keys,
            ports,
            PluginWidth::FOLLOW,
            Vec::new(),
            BTreeMap::new(),
            AtomicPluginLevels::shared(),
            AtomicPluginMeters::shared(),
            AtomicSpectrum::shared(),
        );

        slot.plugin = plugin;
        slot.configured = true;
        slot
    }

    /// Run `slots` as one chain, provisioned as a rebuild provisions it, over
    /// two channels of a ramp that differs sample by sample, and answer what
    /// the chain carries away and what went in.
    fn run_chain(slots: Vec<Slot>) -> ([Vec<f32>; 2], [Vec<f32>; 2]) {
        let mut chain = Chain {
            slots,
            active: true,
            ..Chain::default()
        };

        chain.provision_keys();

        let input: [Vec<f32>; 2] = [
            (0..16).map(|n| n as f32 * 0.01).collect(),
            (0..16).map(|n| -(n as f32) * 0.02).collect(),
        ];

        let mut channels = input.clone();
        let (first, second) = channels.split_at_mut(1);

        let mut audio =
            Blocks::new([first[0].as_mut_slice(), second[0].as_mut_slice()].into_iter());

        let ctx = Ctx {
            rate: 48_000.0,
            frames: 16,
        };

        let mut bypass = Bypass::default();
        bypass.reserve_limit();

        let mut engine = crate::spectrum::SpectrumEngine::new();
        let spectrum = engine.config(48_000);

        chain.process(
            ChainHost::Port {
                id: api::PortId::new(1),
            },
            &mut audio,
            Messages::default(),
            &Keys::default(),
            &mut Taps::default(),
            &ctx,
            &mut bypass,
            &spectrum,
        );

        (channels, input)
    }

    /// **A later plugin keyed off an earlier one hears what left it, sample for
    /// sample, in the same cycle.**
    #[test]
    fn a_key_off_an_earlier_plugin_hears_its_output_sample_for_sample() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));

        let (out, input) = run_chain(vec![
            test_slot(source, Box::new(Scale(0.5)), true, None),
            test_slot(listener, Box::new(Listen), true, Some(source)),
        ]);

        for channel in 0..2 {
            let expected = input[channel].iter().map(|s| s * 0.5).collect::<Vec<_>>();
            assert_eq!(out[channel], expected, "channel {channel}");
        }
    }

    /// **A bypassed source passes what reached it, and that is what the key
    /// hears.**
    #[test]
    fn a_key_off_a_bypassed_plugin_hears_what_passes_through_it() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));

        let (out, input) = run_chain(vec![
            test_slot(source, Box::new(Scale(0.5)), false, None),
            test_slot(listener, Box::new(Listen), true, Some(source)),
        ]);

        assert_eq!(out, input);
    }

    /// **A source moved after the plugin listening is never heard**: that would
    /// be a feedback path, or last cycle's block. The key hears nothing.
    #[test]
    fn a_key_off_a_later_plugin_hears_nothing() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));

        let (out, _) = run_chain(vec![
            test_slot(listener, Box::new(Listen), true, Some(source)),
            test_slot(source, Box::new(Scale(0.5)), true, None),
        ]);

        assert!(out.iter().flatten().all(|sample| *sample == 0.0));
    }

    /// **A source removed from the chain leaves the key hearing nothing.**
    #[test]
    fn a_key_off_a_removed_plugin_hears_nothing() {
        let (out, _) = run_chain(vec![test_slot(
            PluginId::new(2),
            Box::new(Listen),
            true,
            Some(PluginId::new(1)),
        )]);

        assert!(out.iter().flatten().all(|sample| *sample == 0.0));
    }

    /// **Only what is heard is provisioned.** A slot nothing listens to keeps
    /// no copy, and one keyed off a later slot does not make it heard.
    #[test]
    fn only_a_heard_slot_keeps_a_copy() {
        let (a, b, c) = (PluginId::new(1), PluginId::new(2), PluginId::new(3));

        let mut chain = Chain {
            slots: vec![
                test_slot(a, Box::new(Scale(1.0)), true, None),
                test_slot(b, Box::new(Listen), true, Some(c)),
                test_slot(c, Box::new(Listen), true, Some(a)),
            ],
            ..Chain::default()
        };

        chain.provision_keys();

        let heard = chain
            .slots
            .iter()
            .map(|slot| slot.heard)
            .collect::<Vec<_>>();
        assert_eq!(heard, vec![true, false, false]);
        assert!(chain.slots[1].said.channels[0].capacity() == 0);
        assert!(chain.slots[0].said.channels[0].capacity() >= crate::MAX_BLOCK_FRAMES);
    }

    /// Hands on half of what it is given and renders two more outputs of its
    /// own: a quarter of it on the first and its inverse on the second, so a
    /// listener can tell which one it was fed.
    struct Split;

    impl crate::plugins::Plugin for Split {
        fn reconfigure(&mut self, _: &BTreeMap<ConfigKey, Value>, _: &Ctx) {}

        fn process(
            &mut self,
            audio: &mut Blocks<'_>,
            _: &crate::plugins::Aux<'_>,
            outs: &mut crate::plugins::Outs<'_>,
            _: &Ctx,
            _: &mut crate::plugins::Levels,
        ) {
            for (output, gain) in [(1, 0.25), (2, -1.0)] {
                let Some(out) = outs.get_mut(output) else {
                    continue;
                };

                for channel in 0..audio.channels() {
                    let (Some(from), Some(to)) = (audio.get(channel), out.get_mut(channel)) else {
                        continue;
                    };

                    for (to, from) in to.iter_mut().zip(from) {
                        *to = from * gain;
                    }
                }
            }

            for channel in 0..audio.channels() {
                if let Some(block) = audio.get_mut(channel) {
                    block.iter_mut().for_each(|sample| *sample *= 0.5);
                }
            }
        }

        fn reset(&mut self) {}
    }

    /// A slot whose detector is fed from one declared `output` of `source`.
    fn fed_slot(
        id: PluginId,
        plugin: Box<dyn crate::plugins::Plugin>,
        source: PluginId,
        output: u8,
    ) -> Slot {
        let mut slot = test_slot(id, plugin, true, None);
        slot.keys = vec![api::PluginKey::from_output(
            dsp::INPUT_KEY as u8,
            source,
            output,
            api::ChannelMap::AUTO,
        )];
        slot
    }

    /// The same as [`run_chain`], with the taps asked for every output the
    /// chain's own feeds read, as the mixer asks for them.
    fn run_fed_chain(slots: Vec<Slot>) -> ([Vec<f32>; 2], [Vec<f32>; 2]) {
        let host = ChainHost::Port {
            id: api::PortId::new(1),
        };

        let mut chain = Chain {
            slots,
            active: true,
            ..Chain::default()
        };

        chain.provision_keys();

        let mut taps = Taps::default();
        let rendered = chain.chain_outputs(host).collect::<Vec<_>>();
        taps.want(rendered, Vec::new());

        let input: [Vec<f32>; 2] = [
            (0..16).map(|n| n as f32 * 0.01).collect(),
            (0..16).map(|n| -(n as f32) * 0.02).collect(),
        ];

        let mut channels = input.clone();
        let (first, second) = channels.split_at_mut(1);

        let mut audio =
            Blocks::new([first[0].as_mut_slice(), second[0].as_mut_slice()].into_iter());

        let ctx = Ctx {
            rate: 48_000.0,
            frames: 16,
        };

        let mut bypass = Bypass::default();
        bypass.reserve_limit();

        let mut engine = crate::spectrum::SpectrumEngine::new();
        let spectrum = engine.config(48_000);

        chain.process(
            host,
            &mut audio,
            Messages::default(),
            &Keys::default(),
            &mut taps,
            &ctx,
            &mut bypass,
            &spectrum,
        );

        (channels, input)
    }

    /// **A later plugin fed one declared output of an earlier one hears that
    /// output, sample for sample, and not another.**
    #[test]
    fn a_feed_off_an_earlier_plugins_output_hears_that_output() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));

        for (output, gain) in [(1u8, 0.25f32), (2, -1.0), (0, 0.5)] {
            let (out, input) = run_fed_chain(vec![
                test_slot(source, Box::new(Split), true, None),
                fed_slot(listener, Box::new(Listen), source, output),
            ]);

            for channel in 0..2 {
                let expected = input[channel].iter().map(|s| s * gain).collect::<Vec<_>>();
                assert_eq!(out[channel], expected, "output {output}, channel {channel}");
            }
        }
    }

    /// **A feed off a bypassed plugin's output hears nothing**: an output is
    /// what the plugin makes, and a plugin switched out makes nothing.
    #[test]
    fn a_feed_off_a_bypassed_plugins_output_hears_nothing() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));

        let (out, _) = run_fed_chain(vec![
            test_slot(source, Box::new(Split), false, None),
            fed_slot(listener, Box::new(Listen), source, 2),
        ]);

        assert!(out.iter().flatten().all(|sample| *sample == 0.0));
    }

    /// **A feed off a later plugin's output hears nothing**, never last cycle's
    /// block.
    #[test]
    fn a_feed_off_a_later_plugins_output_hears_nothing() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));

        let (out, _) = run_fed_chain(vec![
            fed_slot(listener, Box::new(Listen), source, 2),
            test_slot(source, Box::new(Split), true, None),
        ]);

        assert!(out.iter().flatten().all(|sample| *sample == 0.0));
    }

    /// **A feed off a declared output keeps no copy of its own**: the output is
    /// read where the source rendered it, so its source is not marked heard.
    #[test]
    fn a_feed_off_a_declared_output_keeps_no_copy() {
        let (a, b) = (PluginId::new(1), PluginId::new(2));

        let mut chain = Chain {
            slots: vec![
                test_slot(a, Box::new(Split), true, None),
                fed_slot(b, Box::new(Listen), a, 2),
            ],
            ..Chain::default()
        };

        chain.provision_keys();

        assert!(!chain.slots[0].heard);
        assert!(chain.slots[0].said.channels[0].capacity() == 0);

        let host = ChainHost::Port {
            id: api::PortId::new(1),
        };

        let rendered = chain.chain_outputs(host).collect::<Vec<_>>();
        assert_eq!(rendered, vec![(host, a, 2)]);
    }

    /// Renders `channel + 1` on every channel of its first declared output
    /// beyond the main one, so a listener can tell which channels reached it.
    struct Tone;

    impl crate::plugins::Plugin for Tone {
        fn reconfigure(&mut self, _: &BTreeMap<ConfigKey, Value>, _: &Ctx) {}

        fn process(
            &mut self,
            _: &mut Blocks<'_>,
            _: &crate::plugins::Aux<'_>,
            outs: &mut crate::plugins::Outs<'_>,
            _: &Ctx,
            _: &mut crate::plugins::Levels,
        ) {
            let Some(out) = outs.get_mut(1) else {
                return;
            };

            for channel in 0..out.channels() {
                if let Some(block) = out.get_mut(channel) {
                    block.fill((channel + 1) as f32);
                }
            }
        }

        fn reset(&mut self) {}
    }

    /// The first sample of each channel one of a plugin's inputs received.
    type Heard = Arc<Mutex<Vec<f32>>>;

    /// Keeps what reached its audio input and its detector.
    struct Record {
        audio: Heard,
        key: Heard,
    }

    impl crate::plugins::Plugin for Record {
        fn reconfigure(&mut self, _: &BTreeMap<ConfigKey, Value>, _: &Ctx) {}

        fn process(
            &mut self,
            audio: &mut Blocks<'_>,
            aux: &crate::plugins::Aux<'_>,
            _: &mut crate::plugins::Outs<'_>,
            _: &Ctx,
            _: &mut crate::plugins::Levels,
        ) {
            let first = |block: Option<&[f32]>| block.and_then(|b| b.first().copied());

            if let Ok(mut heard) = self.audio.lock() {
                *heard = (0..audio.channels())
                    .filter_map(|c| first(audio.get(c)))
                    .collect();
            }

            let signal = aux.signal(dsp::INPUT_KEY).unwrap_or_default();

            if let Ok(mut heard) = self.key.lock() {
                *heard = (0..signal.channels())
                    .filter_map(|c| first(signal.get(c)))
                    .collect();
            }
        }

        fn reset(&mut self) {}
    }

    /// **A feed between effects of different widths renders exactly the
    /// channels the routing matrix draws for it**: the map read between the
    /// source's width and the listener's, on the audio input and the detector
    /// alike, written crosspoint by crosspoint as the matrix writes it.
    #[test]
    fn a_feed_between_widths_renders_the_drawn_channels() {
        let (source, listener) = (PluginId::new(1), PluginId::new(2));
        let feed = 1u8;

        type Case<'a> = ((usize, usize), &'a [(usize, usize)]);

        let cases: &[Case] = &[
            ((1, 2), &[(0, 1)]),
            ((1, 2), &[(0, 0)]),
            ((1, 2), &[(0, 0), (0, 1)]),
            ((2, 1), &[(1, 0)]),
            ((2, 1), &[(0, 0)]),
            ((2, 1), &[(0, 0), (1, 0)]),
        ];

        for &((from, to), ticks) in cases {
            let map = ticks.iter().fold(api::ChannelMap::NONE, |map, &(f, t)| {
                map.crossed(Some(f), Some(t), (from, to), true)
            });

            let drawn = map.resolve(from, to);

            let expected = (0..to)
                .map(|t| {
                    (0..from)
                        .filter(|&f| drawn.get(f, t))
                        .map(|f| (f + 1) as f32)
                        .sum::<f32>()
                })
                .collect::<Vec<_>>();

            for input in [dsp::INPUT_AUDIO, dsp::INPUT_KEY] {
                let mut tone = test_slot(source, Box::new(Tone), true, None);
                tone.width = PluginWidth::fixed(from);

                let (audio, key) = (Heard::default(), Heard::default());

                let mut record = test_slot(
                    listener,
                    Box::new(Record {
                        audio: audio.clone(),
                        key: key.clone(),
                    }),
                    true,
                    None,
                );

                record.width = PluginWidth::fixed(to);
                record.ports = record.ports.join(Direction::Input, input, false);
                record.keys = vec![api::PluginKey::from_output(input as u8, source, feed, map)];

                run_fed_chain(vec![tone, record]);

                let heard = match input {
                    dsp::INPUT_AUDIO => audio,
                    _ => key,
                };

                let heard = heard.lock().map(|h| h.clone()).unwrap_or_default();

                assert_eq!(
                    heard, expected,
                    "{from} into {to}, ticks {ticks:?}, input {input}"
                );
            }
        }
    }
}
