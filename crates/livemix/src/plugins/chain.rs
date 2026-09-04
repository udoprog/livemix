//! An ordered run of plugins at one insertion point of one host.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{
    ChainHost, ChainPorts, Direction, Insertion, PluginId, PluginKey, PluginKind, PluginTap,
    Sidechain, Value,
};

use crate::audio_math as math;
use crate::meter::PeakMeter;
use crate::mixer::{Sidechains, SpectrumTap, TapRoute, Taps};
use crate::shared::{AtomicPluginLevels, AtomicPluginMeters, AtomicSpectrum};
use crate::spectrum::{SpectrumConfig, SpectrumEngine};

use crate::gain_smoother::GainSmoother;

use super::{Aux, Blocks, Bypass, ConfigKey, Ctx, Levels, MAX_CHANNELS, Outs, Plugin};

/// One plugin in a chain, plus everything needed to keep it current.
struct Slot {
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    engaged: GainSmoother,
    plugin: Box<dyn Plugin>,
    keys: Vec<PluginKey>,
    ports: ChainPorts,
    taps: Vec<PluginTap>,
    settings: BTreeMap<ConfigKey, Value>,
    configured: bool,
    rate: f32,
    levels: Arc<AtomicPluginLevels>,
    meters: [[PeakMeter; MAX_CHANNELS]; dsp::MAX_OUTPUTS],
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
            taps,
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

    /// What one of this slot's inputs reads off a strip, where it reads off one
    /// at all.
    #[inline]
    fn key(&self, input: usize) -> Option<Sidechain> {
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

/// An ordered run of plugins at one insertion point.
#[derive(Default)]
pub(crate) struct Chain {
    slots: Vec<Slot>,
    active: bool,
}

impl Chain {
    /// Reconfigure slots after adoption or a sample-rate change.
    pub(crate) fn advance(&mut self, ctx: &Ctx, cycle_nanos: u64, alpha: f32) {
        let mut active = false;
        let decay = PeakMeter::decay_multiplier(cycle_nanos);

        for slot in &mut self.slots {
            slot.advance(ctx, cycle_nanos, alpha);
            active |= slot.engaged();

            for output in &mut slot.meters {
                for meter in output {
                    meter.decay_by(decay);
                }
            }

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
        self.slots
            .iter()
            .flat_map(|slot| slot.keys.iter().map(|key| key.source()))
    }

    /// Every output of this chain's plugins that has to be rendered for the
    /// chain's own sake, which is every one joined to it beyond the main
    /// output: the main output is the block the plugin works in place, where a
    /// joined output beyond it is only ever read back out of a scratch.
    #[inline]
    pub(crate) fn chain_outputs(
        &self,
        host: ChainHost,
    ) -> impl Iterator<Item = (ChainHost, PluginId, u8)> + '_ {
        self.slots.iter().flat_map(move |slot| {
            (dsp::OUTPUT_MAIN + 1..dsp::MAX_OUTPUTS)
                .filter(move |output| slot.ports.joined(Direction::Output, *output))
                .map(move |output| (host, slot.id, output as u8))
        })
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

            if start == 0.0 && end == 0.0 {
                continue;
            }

            let crossfading = start != 1.0 || end != 1.0;

            let straight = slot.ports.joined(Direction::Input, dsp::INPUT_AUDIO)
                && slot.ports.outputs == ChainPorts::DEFAULT.outputs;

            if crossfading || !straight {
                bypass.capture(audio);
            }

            let mut outs = if taps.is_empty() {
                Outs::default()
            } else {
                taps.outs(host, slot.id, audio.channels(), ctx.frames)
            };

            if !slot.ports.joined(Direction::Input, dsp::INPUT_AUDIO) {
                match slot
                    .key(dsp::INPUT_AUDIO)
                    .and_then(|k| sidechains.signal(k))
                {
                    Some(signal) => audio.take_signal(&signal),
                    None => audio.silence(),
                }
            }

            let aux = if slot.ports.joined(Direction::Input, dsp::INPUT_SIDECHAIN) {
                Aux::default()
            } else {
                match slot
                    .key(dsp::INPUT_SIDECHAIN)
                    .and_then(|k| sidechains.signal(k))
                {
                    Some(signal) => Aux::keyed(signal),
                    None => Aux::silent(),
                }
            };

            let mut levels = Levels::default();
            slot.plugin
                .process(audio, &aux, &mut outs, ctx, &mut levels);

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

            let mut carried = slot.ports.joined(Direction::Output, dsp::OUTPUT_MAIN);

            for output in dsp::OUTPUT_MAIN + 1..dsp::MAX_OUTPUTS {
                if !slot.ports.joined(Direction::Output, output) {
                    continue;
                }

                let Some(source) = outs.get(output) else {
                    continue;
                };

                match carried {
                    true => audio.add_from(source),
                    false => audio.copy_from(source),
                }

                carried = true;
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

                bypass.blend(audio, start, end);
            }

            if let Some(tap) = &mut slot.spectrum {
                for channel in 0..audio.channels() {
                    let Some(block) = audio.get(channel) else {
                        continue;
                    };

                    tap.feed(channel, block, 1.0, spectrum);
                }
            }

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
                        midi: 0.0,
                    },
                );
            }

            if !carried {
                bypass.restore(audio);
            }

            if let Some((input, output)) = levels.audio() {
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
                    want.keys.clone(),
                    want.ports,
                    want.taps.clone(),
                    want.settings.clone(),
                    want.levels.clone(),
                    want.meters.clone(),
                    want.spectrum.clone(),
                ),
            };

            if want.enabled && !slot.engaged() {
                slot.plugin.reset();
            }

            slot.enabled = want.enabled;
            slot.keys.clear();
            slot.keys.extend_from_slice(&want.keys);
            slot.ports = want.ports;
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
    keys: Vec<PluginKey>,
    ports: ChainPorts,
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
                    keys: p.keys.clone(),
                    ports: p.ports,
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

    use api::{ChainPorts, PluginId, PluginKind, Value};

    use crate::shared::{AtomicPluginLevels, AtomicPluginMeters, AtomicSpectrum};

    use super::{Chain, Slot};
    use crate::plugins::ConfigKey;

    fn slot(id: PluginId) -> Slot {
        let mut slot = Slot::new(
            id,
            PluginKind::Eq,
            true,
            Vec::new(),
            ChainPorts::DEFAULT,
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
