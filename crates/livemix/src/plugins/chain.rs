//! An ordered run of plugins at one insertion point of one host.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{ChainHost, Insertion, PluginId, PluginKind, PluginTap, Sidechain, Value};

use crate::audio_math as math;
use crate::meter::PeakMeter;
use crate::mixer::{Sidechains, SpectrumTap, TapRoute, Taps};
use crate::shared::{AtomicPluginLevels, AtomicPluginMeters, AtomicSpectrum};
use crate::spectrum::{SpectrumConfig, SpectrumEngine};

use crate::gain_smoother::GainSmoother;

use super::{Aux, Blocks, Bypass, ConfigKey, Ctx, Levels, MAX_CHANNELS, Outs, Plugin};

/// One plugin in a chain, plus everything needed to keep it current.
struct Slot {
    /// Which plugin instance this is. Used to match a slot to its replacement
    /// when a chain is rebuilt, so state survives an unrelated edit.
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    /// How far this slot is into circuit, `0.0` to `1.0`.
    ///
    /// Engagement is a target that is ramped rather than a switch, so putting a
    /// plugin in or taking it out is a crossfade instead of a step. See
    /// [`Bypass`].
    engaged: GainSmoother,
    plugin: Box<dyn Plugin>,
    /// Where this slot's detector reads instead of its own input, or
    /// [`Sidechain::NONE`]. Resolved to a signal per cycle rather than being
    /// held as one: a source may go away between one block and the next.
    sidechain: Sidechain,
    /// Which of the plugin's outputs carries on down the chain.
    ///
    /// [`dsp::OUTPUT_MAIN`] is what every plugin does, and is the block it
    /// processed in place. Anything else is rendered into scratch by
    /// [`Taps`] and copied over that block once the plugin has run, which is
    /// what turns a reverb in an insert into a reverb in a send.
    output: u8,
    /// Whether the chain carries on with what this slot produced.
    ///
    /// **Not a bypass.** The plugin runs either way — its detector reads, its
    /// taps are rendered and delivered, its analyzer draws — and what this
    /// decides is only whether the block it produced is what the next slot, the
    /// fader and everything after them read. False is an effect in a send: it
    /// works on the signal and hands the result somewhere else, and the strip
    /// carries on with what it was carrying.
    in_chain: bool,
    /// Every output of this plugin that is delivered to a port.
    ///
    /// Held here so that the set of them can be rebuilt from the chains
    /// themselves, exactly as the sidechain sources are. Read on the control
    /// plane only; the audio path reads [`Taps`], which is where these end up.
    taps: Vec<PluginTap>,
    /// Canonical persisted settings, adopted on the control-plane pass.
    settings: BTreeMap<ConfigKey, Value>,
    /// Whether the plugin has been configured at least once.
    configured: bool,
    /// The rate the plugin was last configured for.
    rate: f32,
    /// Where the operating point is published for the UI.
    levels: Arc<AtomicPluginLevels>,
    /// What each of this plugin's outputs is producing, and where that is
    /// published. An output is a channel somebody routes, so it carries a level
    /// beside its name in the matrix exactly as a port's channel does.
    ///
    /// **Only what is rendered.** An output nothing carries on with and nothing
    /// taps is not computed at all (see `Taps`), and running a stage to draw a
    /// bar nobody is listening to would be the picture deciding what the DSP
    /// does — so it reads silence, which is what it is producing.
    meters: [[PeakMeter; MAX_CHANNELS]; dsp::MAX_OUTPUTS],
    meter_cells: Arc<AtomicPluginMeters>,
    /// Where this slot's own spectrum is published for the UI.
    spectrum_cell: Arc<AtomicSpectrum>,
    /// The bank analysing what leaves this plugin, allocated only while
    /// something is actually watching it.
    ///
    /// A bank is stateful and its filters cost something every block, so a
    /// plugin nobody has open holds none. See [`Chain::set_taps`].
    spectrum: Option<SpectrumTap>,
}

impl Slot {
    // Every argument is a column of the row this is built from, so the width
    // here is the width of what is stored. Bundling them into a struct would
    // be the same list under another name, one more type to keep in step with
    // the schema.
    #[allow(clippy::too_many_arguments)]
    fn new(
        id: PluginId,
        kind: PluginKind,
        enabled: bool,
        sidechain: Sidechain,
        output: u8,
        in_chain: bool,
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
            sidechain,
            output,
            in_chain,
            taps,
            // A slot that arrives engaged has no previous signal to be
            // continuous with, so it starts fully in rather than fading up.
            engaged: GainSmoother::new(if enabled { 1.0 } else { 0.0 }),
            plugin: super::instantiate(kind),
            settings,
            configured: false,
            rate: 0.0,
            levels,
            meters: [[PeakMeter::default(); MAX_CHANNELS]; dsp::MAX_OUTPUTS],
            meter_cells,
            spectrum_cell,
            spectrum: None,
        }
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

/// An ordered run of plugins at one insertion point.
#[derive(Default)]
pub(crate) struct Chain {
    slots: Vec<Slot>,
    /// Whether any slot is enabled, kept alongside so a host can skip
    /// materializing a signal it would only hand straight back.
    active: bool,
}

impl Chain {
    /// Reconfigure slots after adoption or a sample-rate change.
    ///
    /// Called once per cycle from the same pass that advances every fader, so
    /// all of a block's configuration is settled before any of it is processed.
    pub(crate) fn advance(&mut self, ctx: &Ctx, cycle_nanos: u64, alpha: f32) {
        let mut active = false;
        let decay = PeakMeter::decay_multiplier(cycle_nanos);

        for slot in &mut self.slots {
            slot.advance(ctx, cycle_nanos, alpha);
            active |= slot.engaged();

            // Every output meter falls over the cycle before this cycle's peak
            // is folded in, exactly as a strip's do in `Analysis::decay` — and
            // here rather than where they are fed for that method's reason: a
            // bypassed slot never reaches the feed, and a bar frozen where it
            // was when the plugin was switched off is a reading of a signal
            // that stopped.
            for output in &mut slot.meters {
                for meter in output {
                    meter.decay_by(decay);
                }
            }

            // Cleared here rather than where a bank is fed, for the same reason
            // a strip's are cleared in `Analysis::decay`: what a bank was given
            // this cycle has to start empty, and a slot that is skipped outright
            // never reaches the feed at all.
            if let Some(tap) = &mut slot.spectrum {
                tap.begin_cycle();
            }
        }

        // A slot still fading out is still in circuit, so the host has to keep
        // presenting it a signal until the fade has landed.
        self.active = active;
    }

    /// Establish which plugins in this chain anything is currently watching,
    /// allocating a bank for each and dropping the rest.
    ///
    /// Control plane only: this allocates. A bank that survives keeps its filter
    /// memory, so opening a second view on the same plugin does not restart the
    /// analyzer the first one was already running.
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

    /// Every link this chain's plugins are keyed by.
    #[inline]
    pub(crate) fn sidechain_sources(&self) -> impl Iterator<Item = Sidechain> + '_ {
        self.slots.iter().map(|slot| slot.sidechain)
    }

    /// Every output of this chain's plugins that has to be rendered for the
    /// chain's own sake, which is one a slot is pointed at.
    ///
    /// The main output is not among them: a plugin renders that into the block
    /// it was handed, so a chain reading it needs nowhere to put it.
    #[inline]
    pub(crate) fn chain_outputs(
        &self,
        host: ChainHost,
    ) -> impl Iterator<Item = (ChainHost, PluginId, u8)> + '_ {
        self.slots
            .iter()
            .filter(|slot| slot.output as usize != dsp::OUTPUT_MAIN)
            .map(move |slot| (host, slot.id, slot.output))
    }

    /// Every output of this chain's plugins that has to be rendered because a
    /// view is *reading* it: a meter beside an output's name reads only what is
    /// rendered, so a view showing a plugin's outputs asks for all of them.
    ///
    /// The main output is not among them for [`Chain::chain_outputs`]' reason:
    /// it is the block the plugin processed in place, and its meter reads that
    /// block whether or not anything else asked for it.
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
                (dsp::OUTPUT_MAIN + 1..dsp::descriptor(slot.kind).outputs.len())
                    .map(move |output| (host, slot.id, output as u8))
            })
    }

    /// What one output of the first slot in this chain last published.
    ///
    /// For the rig only (`mixer::testing`, itself `cfg(any(test, feature =
    /// "bench"))`): the audio path publishes into the shared cells, and a test
    /// asserting on those would be asserting on the sampler's clock as much as
    /// on the DSP. So it is dead in an ordinary build by construction, which the
    /// `expect` says rather than leaving a warning that is always there.
    #[cfg_attr(
        not(any(test, feature = "bench")),
        expect(dead_code, reason = "read by the mixer's test rig alone")
    )]
    pub(crate) fn plugin_meter(&self, output: u8) -> api::MeterLevels {
        let Some(slot) = self.slots.first() else {
            return api::MeterLevels::default();
        };

        let Some(meters) = slot.meters.get(output as usize) else {
            return api::MeterLevels::default();
        };

        api::MeterLevels {
            left: meters[0].level(),
            right: meters[1].level(),
            // An effect's output is samples and nothing else: there is no
            // sequence leaving a plugin for a band to read.
            midi: 0.0,
        }
    }

    /// Every output of this chain's plugins that is delivered to a port.
    #[inline]
    pub(crate) fn tap_routes(&self, host: ChainHost) -> impl Iterator<Item = TapRoute> + '_ {
        self.slots.iter().flat_map(move |slot| {
            slot.taps
                .iter()
                .map(move |tap| TapRoute::new(host, slot.id, tap.output, tap.port, tap.channels))
        })
    }

    // Every argument is something this cycle is being handed: the ports either
    // side, the analysis, and the three shared scratch areas a chain may reach.
    // A context struct would be the same list with a level of indirection over
    // it, on the one path where that costs something.
    #[allow(clippy::too_many_arguments)]
    /// Run every engaged plugin over `audio`, in order.
    pub(crate) fn process(
        &mut self,
        host: ChainHost,
        audio: &mut Blocks<'_>,
        sidechains: &Sidechains,
        taps: &mut Taps,
        ctx: &Ctx,
        bypass: &mut Bypass,
        spectrum: &SpectrumConfig,
    ) {
        for slot in &mut self.slots {
            let (start, end) = (slot.engaged.previous(), slot.engaged.current());

            // Fully out of circuit and staying there: the plugin is not run at
            // all, which is what makes a bypassed slot free. Its own analyzer is
            // fed nothing, and runs down to silence like any other bank that
            // stopped being given a signal: a bypassed plugin is not shaping
            // anything, so there is nothing to draw over its curve.
            if start == 0.0 && end == 0.0 {
                continue;
            }

            // Anything short of fully in, at either edge of the block, is a slot
            // on its way in or out. Keep what it was handed so the two can be
            // crossed rather than switched between.
            let crossfading = start != 1.0 || end != 1.0;

            // The block as it arrived, kept where it is going to be wanted
            // again: crossed with what the plugin produced while a slot is
            // fading in or out, and put back whole where the chain does not
            // carry on with this slot at all.
            if crossfading || !slot.in_chain {
                bypass.capture(audio);
            }

            // Where a slot's outputs go is a property of the slot rather than of
            // the host, so it is resolved here, the one place that knows which
            // plugin this is. A mixer with nothing tapped and no chain pointed
            // anywhere but at a main output never looks.
            let mut outs = if taps.is_empty() {
                Outs::default()
            } else {
                taps.outs(host, slot.id, audio.channels(), ctx.frames)
            };

            // Where a slot's detector reads is likewise the slot's own, and is
            // resolved per cycle. `None` here means the slot is not keyed at
            // all; a link that names a source which has gone away still answers,
            // with silence. See [`Sidechains`].
            let aux = match sidechains.signal(slot.sidechain) {
                Some(signal) => Aux::keyed(signal),
                None => Aux::default(),
            };

            let mut levels = Levels::default();
            slot.plugin
                .process(audio, &aux, &mut outs, ctx, &mut levels);

            // A direct out of the main output is the one tap the plugin does not
            // render: it produced that signal into the block it was handed,
            // because that is what processing in place means. Copied out here
            // rather than every plugin learning to write it twice, and taken
            // before the chain is repointed below, so that "output 0" means the
            // plugin's main output whatever the chain happens to carry.
            if let Some(main) = outs.get_mut(dsp::OUTPUT_MAIN) {
                for channel in 0..main.channels() {
                    let Some(from) = audio.get(channel) else {
                        continue;
                    };

                    let Some(to) = main.get_mut(channel) else {
                        continue;
                    };

                    let len = to.len().min(from.len());
                    to[..len].copy_from_slice(&from[..len]);
                }
            }

            // The chain carries on with whichever output this slot is pointed
            // at. Copied over the block rather than swapped for it, because the
            // block is the host's own storage (a port's channel accumulators, a
            // bus's scratch), and the next slot, the fader and everything after
            // them read it there.
            //
            // Taken before the ramp below, so that a slot on its way out of
            // circuit crossfades from what it was handed to what it produced,
            // exactly as one carrying its main output does.
            if slot.output as usize != dsp::OUTPUT_MAIN
                && let Some(source) = outs.get(slot.output as usize)
            {
                for channel in 0..audio.channels() {
                    let Some(from) = source.get(channel) else {
                        continue;
                    };

                    let Some(to) = audio.get_mut(channel) else {
                        continue;
                    };

                    let len = to.len().min(from.len());
                    to[..len].copy_from_slice(&from[..len]);
                }
            }

            // A tap follows the plugin into and out of circuit. A bypassed slot
            // is not run at all, so its taps are simply not rendered and deliver
            // nothing; one part-way out is producing part of a signal, and a
            // send that stayed at full level while the plugin feeding it faded
            // away would be the step the crossfade exists to avoid.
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

                bypass.blend(audio, start, end);
            }

            // The signal as it leaves *this* plugin, which is the only point its
            // own analyzer can honestly be drawn over its curve: a spectrum
            // taken ahead of the chain shows what an equalizer was handed rather
            // than what it did, and one taken after the chain shows every plugin
            // downstream of it as well.
            //
            // Read after the crossfade rather than before, so a plugin on its way
            // out is analysed at the level it is actually contributing. Its bank
            // is fed the finished block in place, so nothing is copied.
            //
            // A plugin with several outputs is analysed at the one the chain is
            // carrying on with, for the same reason: what a slot's analyzer says
            // is what that slot handed the rest of the strip. A reverb switched
            // to its wet output shows the reverberation, because that is now what
            // it is contributing: the picture follows the routing rather than
            // reporting a signal the strip no longer sees.
            if let Some(tap) = &mut slot.spectrum {
                for channel in 0..audio.channels() {
                    let Some(block) = audio.get(channel) else {
                        continue;
                    };

                    tap.feed(channel, block, 1.0, spectrum);
                }
            }

            // What each output is producing, read where the analyzer reads and
            // for the same reason: after the crossfade, so a plugin on its way
            // out meters at the level it is actually contributing. The main
            // output is the block itself, which is what processing in place
            // means; the rest are the scratch `Taps` rendered them into.
            for output in 0..dsp::MAX_OUTPUTS {
                let levels = if output == dsp::OUTPUT_MAIN {
                    Some(&*audio)
                } else {
                    None
                };

                if let Some(blocks) = levels {
                    for channel in 0..blocks.channels().min(MAX_CHANNELS) {
                        let Some(block) = blocks.get(channel) else {
                            continue;
                        };

                        slot.meters[output][channel].attack(math::peak_abs(block));
                    }
                } else if let Some(blocks) = outs.get(output) {
                    for channel in 0..blocks.channels().min(MAX_CHANNELS) {
                        let Some(block) = blocks.get(channel) else {
                            continue;
                        };

                        slot.meters[output][channel].attack(math::peak_abs(block));
                    }
                }

                slot.meter_cells.store(
                    output,
                    api::MeterLevels {
                        left: slot.meters[output][0].level(),
                        right: slot.meters[output][1].level(),
                        // See `Chain::levels`: samples and nothing else.
                        midi: 0.0,
                    },
                );
            }

            // **And the strip goes on with what it was carrying**, where the
            // chain does not carry on with this slot. Last, so that everything
            // reading what the plugin produced has already read it: the taps
            // were rendered above, the analyzer is fed from the block it made,
            // and this is only the run continuing past a slot whose result
            // leaves somewhere else. See `Slot::in_chain`.
            if !slot.in_chain {
                bypass.restore(audio);
            }

            // A plugin that reports neither leaves its cell alone rather than
            // publishing silence over what was last read: an equalizer draws its
            // curve from its parameters and has no operating point to show.
            if let Some((input, output)) = levels.audio() {
                // The operating point is a dynamics plugin's alone. Anything
                // else sits at unity on a curve it does not draw, which is what
                // reporting the audio unchanged says.
                let (detector, curve_out) = levels.operating().unwrap_or((input, input));

                slot.levels.store(input, output, detector, curve_out);
            }
        }
    }

    /// Apply one setting delta to the runtime slot it addresses.
    fn set_setting(&mut self, plugin_id: PluginId, key: &ConfigKey, value: &Value) -> bool {
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.id == plugin_id) else {
            return false;
        };

        slot.set_setting(key, value)
    }

    /// Rebuild this chain from the control plane's description of it.
    ///
    /// Slots are matched to their replacements by identifier, so a plugin that
    /// is merely moved, or that sits beside one being added or removed, keeps
    /// its filter memory and its envelopes. Rebuilding it from scratch would
    /// mean an audible discontinuity every time an unrelated slot is touched.
    ///
    /// Runs on the control-plane pass between cycles, where allocating is
    /// already the norm.
    fn rebuild(&mut self, wanted: &[Wanted]) {
        let mut previous = std::mem::take(&mut self.slots);

        self.slots.reserve(wanted.len());

        for want in wanted {
            let existing = previous
                .iter()
                .position(|s| s.id == want.id && s.kind == want.kind)
                .map(|index| previous.remove(index));

            let mut slot = match existing {
                Some(slot) => slot,
                None => Slot::new(
                    want.id,
                    want.kind,
                    want.enabled,
                    want.sidechain,
                    want.output,
                    want.in_chain,
                    want.taps.clone(),
                    want.settings.clone(),
                    want.levels.clone(),
                    want.meters.clone(),
                    want.spectrum.clone(),
                ),
            };

            // Engaging a plugin that had fallen all the way out starts it from
            // silence: it has not seen the signal for however long it was out of
            // circuit, and resuming from that memory would thump. One that is
            // still fading out keeps its state, so a toggle reversed mid-fade
            // simply turns around.
            if want.enabled && !slot.engaged() {
                slot.plugin.reset();
            }

            slot.enabled = want.enabled;
            slot.sidechain = want.sidechain;
            slot.output = want.output;
            slot.in_chain = want.in_chain;
            slot.taps.clear();
            slot.taps.extend_from_slice(&want.taps);
            slot.engaged
                .set_target(if want.enabled { 1.0 } else { 0.0 });
            if slot.settings != want.settings {
                slot.settings = want.settings.clone();
                slot.configured = false;
            }
            slot.levels = want.levels.clone();
            slot.meter_cells = want.meters.clone();

            // A surviving slot re-adopts the cell as well, and hands it to the
            // bank it already has: a plugin whose host was re-attached would
            // otherwise go on publishing into a cell nothing reads any more.
            if !Arc::ptr_eq(&slot.spectrum_cell, &want.spectrum) {
                slot.spectrum_cell = want.spectrum.clone();

                if let Some(tap) = &mut slot.spectrum {
                    tap.cell = Some(want.spectrum.clone());
                }
            }

            self.slots.push(slot);
        }

        self.active = self.slots.iter().any(Slot::engaged);
    }
}

/// One plugin as the control plane describes it, for [`Chain::rebuild`].
struct Wanted {
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    sidechain: Sidechain,
    output: u8,
    in_chain: bool,
    taps: Vec<PluginTap>,
    settings: BTreeMap<ConfigKey, Value>,
    levels: Arc<AtomicPluginLevels>,
    meters: Arc<AtomicPluginMeters>,
    spectrum: Arc<AtomicSpectrum>,
}

/// The pre-fader and post-fader chains of one host.
#[derive(Default)]
pub(crate) struct Inserts {
    pub(crate) pre: Chain,
    pub(crate) post: Chain,
}

impl Inserts {
    /// Advance both chains.
    #[inline]
    pub(crate) fn advance(&mut self, ctx: &Ctx, cycle_nanos: u64, alpha: f32) {
        self.pre.advance(ctx, cycle_nanos, alpha);
        self.post.advance(ctx, cycle_nanos, alpha);
    }

    /// Every link either chain's plugins are keyed by.
    #[inline]
    pub(crate) fn sidechain_sources(&self) -> impl Iterator<Item = Sidechain> + '_ {
        self.pre
            .sidechain_sources()
            .chain(self.post.sidechain_sources())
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
        // A valid chain contains an id exactly once. Updating both halves keeps
        // this robust while a structural event is moving a slot between them.
        let pre = self.pre.set_setting(plugin_id, key, value);
        let post = self.post.set_setting(plugin_id, key, value);
        pre || post
    }

    /// Adopt a host's chain as the control plane currently describes it.
    pub(crate) fn attach(&mut self, plugins: &[crate::shared::Plugin]) {
        let split = |insertion: Insertion| {
            plugins
                .iter()
                .filter(|p| p.insertion.is_post_fader() == insertion.is_post_fader())
                .map(|p| Wanted {
                    id: p.id,
                    kind: p.kind,
                    enabled: p.enabled,
                    sidechain: p.sidechain,
                    output: p.output,
                    in_chain: p.in_chain,
                    meters: p.meters.clone(),
                    taps: p.taps.clone(),
                    settings: p
                        .settings()
                        .map(|(key, value)| (*key, value.clone()))
                        .collect(),
                    levels: p.levels.clone(),
                    spectrum: p.spectrum.clone(),
                })
                .collect::<Vec<_>>()
        };

        self.pre.rebuild(&split(Insertion::PreFader));
        self.post.rebuild(&split(Insertion::PostFader));
    }

    /// Establish which plugins across both chains anything is watching.
    #[inline]
    pub(crate) fn set_taps(&mut self, wanted: impl Fn(PluginId) -> bool + Copy) {
        self.pre.set_taps(wanted);
        self.post.set_taps(wanted);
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
        self.pre.rebuild(&[]);
        self.post.rebuild(&[]);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{PluginId, PluginKind, Sidechain, Value};

    use crate::shared::{AtomicPluginLevels, AtomicPluginMeters, AtomicSpectrum};

    use super::{Chain, Slot};
    use crate::plugins::ConfigKey;

    fn slot(id: PluginId) -> Slot {
        let mut slot = Slot::new(
            id,
            PluginKind::Eq,
            true,
            Sidechain::NONE,
            dsp::OUTPUT_MAIN as u8,
            true,
            Vec::new(),
            BTreeMap::new(),
            AtomicPluginLevels::shared(),
            AtomicPluginMeters::shared(),
            AtomicSpectrum::shared(),
        );
        slot.configured = true;
        slot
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
}
