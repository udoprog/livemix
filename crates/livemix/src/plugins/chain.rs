//! An ordered run of plugins at one insertion point of one host.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{ConfigValue, Insertion, PluginId, PluginKind, Sidechain};

use crate::mixer::{Sidechains, SpectrumTap};
use crate::shared::{AtomicPluginLevels, AtomicSpectrum};
use crate::spectrum::{SpectrumConfig, SpectrumEngine};

use crate::gain_smoother::GainSmoother;

use super::{Aux, Blocks, Bypass, ConfigKey, Ctx, Levels, Outs, Plugin};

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
    /// Canonical persisted settings, adopted on the control-plane pass.
    settings: BTreeMap<ConfigKey, ConfigValue>,
    /// Whether the plugin has been configured at least once.
    configured: bool,
    /// The rate the plugin was last configured for.
    rate: f32,
    /// Where the operating point is published for the UI.
    levels: Arc<AtomicPluginLevels>,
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
    fn new(
        id: PluginId,
        kind: PluginKind,
        enabled: bool,
        sidechain: Sidechain,
        settings: BTreeMap<ConfigKey, ConfigValue>,
        levels: Arc<AtomicPluginLevels>,
        spectrum_cell: Arc<AtomicSpectrum>,
    ) -> Self {
        Self {
            id,
            kind,
            enabled,
            sidechain,
            // A slot that arrives engaged has no previous signal to be
            // continuous with, so it starts fully in rather than fading up.
            engaged: GainSmoother::new(if enabled { 1.0 } else { 0.0 }),
            plugin: super::instantiate(kind),
            settings,
            configured: false,
            rate: 0.0,
            levels,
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
    fn set_setting(&mut self, key: &ConfigKey, value: &ConfigValue) -> bool {
        if self.settings.get(key) == Some(value) {
            return false;
        }

        self.settings.insert(key.clone(), value.clone());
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

        for slot in &mut self.slots {
            slot.advance(ctx, cycle_nanos, alpha);
            active |= slot.engaged();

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

    /// Run every engaged plugin over `audio`, in order.
    pub(crate) fn process(
        &mut self,
        audio: &mut Blocks<'_>,
        sidechains: &Sidechains,
        ctx: &Ctx,
        bypass: &mut Bypass,
        spectrum: &SpectrumConfig,
    ) {
        for slot in &mut self.slots {
            let (start, end) = (slot.engaged.previous(), slot.engaged.current());

            // Fully out of circuit and staying there: the plugin is not run at
            // all, which is what makes a bypassed slot free. Its own analyzer is
            // fed nothing, and runs down to silence like any other bank that
            // stopped being given a signal — a bypassed plugin is not shaping
            // anything, so there is nothing to draw over its curve.
            if start == 0.0 && end == 0.0 {
                continue;
            }

            // Anything short of fully in, at either edge of the block, is a slot
            // on its way in or out. Keep what it was handed so the two can be
            // crossed rather than switched between.
            let crossfading = start != 1.0 || end != 1.0;

            if crossfading {
                bypass.capture(audio);
            }

            // Where a slot's taps go is a property of the slot rather than of
            // the host, so it is resolved here, the one place that knows which
            // plugin this is. Nothing patches one yet, so every slot currently
            // renders its main output and nothing else.
            let mut outs = Outs::default();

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

            if crossfading {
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
            if let Some(tap) = &mut slot.spectrum {
                for channel in 0..audio.channels() {
                    let Some(block) = audio.get(channel) else {
                        continue;
                    };

                    tap.feed(channel, block, 1.0, spectrum);
                }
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
    fn set_setting(&mut self, plugin_id: PluginId, key: &ConfigKey, value: &ConfigValue) -> bool {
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
                    want.settings.clone(),
                    want.levels.clone(),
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
            slot.engaged
                .set_target(if want.enabled { 1.0 } else { 0.0 });
            if slot.settings != want.settings {
                slot.settings = want.settings.clone();
                slot.configured = false;
            }
            slot.levels = want.levels.clone();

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
    settings: BTreeMap<ConfigKey, ConfigValue>,
    levels: Arc<AtomicPluginLevels>,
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

    /// Apply one setting delta to whichever insertion contains the plugin.
    pub(crate) fn set_setting(
        &mut self,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &ConfigValue,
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
                    settings: p
                        .settings()
                        .map(|(key, value)| (key.clone(), value.clone()))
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

    use api::{ConfigValue, PluginId, PluginKind, Sidechain};

    use crate::shared::{AtomicPluginLevels, AtomicSpectrum};

    use super::{Chain, Slot};
    use crate::plugins::ConfigKey;

    fn slot(id: PluginId) -> Slot {
        let mut slot = Slot::new(
            id,
            PluginKind::Eq,
            true,
            Sidechain::NONE,
            BTreeMap::new(),
            AtomicPluginLevels::shared(),
            AtomicSpectrum::shared(),
        );
        slot.configured = true;
        slot
    }

    #[test]
    fn setting_delta_only_invalidates_the_addressed_slot() {
        let changed = PluginId::random();
        let untouched = PluginId::random();
        let mut chain = Chain::default();
        chain.slots = vec![slot(changed), slot(untouched)];

        let key = " band [ 0 ] . gain ".parse::<ConfigKey>().unwrap();
        let value = ConfigValue::Float(6.0);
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
