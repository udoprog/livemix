//! An ordered run of plugins at one insertion point of one host.

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{Insertion, PluginId, PluginKind, PluginValue};

use crate::shared::AtomicPluginLevels;

use super::{Aux, Blocks, ConfigKey, Ctx, Levels, Plugin};

/// One plugin in a chain, plus everything needed to keep it current.
struct Slot {
    /// Which plugin instance this is. Used to match a slot to its replacement
    /// when a chain is rebuilt, so state survives an unrelated edit.
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    plugin: Box<dyn Plugin>,
    /// Canonical persisted settings, adopted on the control-plane pass.
    settings: BTreeMap<ConfigKey, PluginValue>,
    /// Whether the plugin has been configured at least once.
    configured: bool,
    /// The rate the plugin was last configured for.
    rate: f32,
    /// Where the operating point is published for the UI.
    levels: Arc<AtomicPluginLevels>,
}

impl Slot {
    fn new(
        id: PluginId,
        kind: PluginKind,
        enabled: bool,
        settings: BTreeMap<ConfigKey, PluginValue>,
        levels: Arc<AtomicPluginLevels>,
    ) -> Self {
        Self {
            id,
            kind,
            enabled,
            plugin: super::instantiate(kind),
            settings,
            configured: false,
            rate: 0.0,
            levels,
        }
    }

    /// Reconfigure after adoption or a sample-rate change.
    fn advance(&mut self, ctx: &Ctx) {
        if self.configured && self.rate == ctx.rate {
            return;
        }

        self.plugin.reconfigure(&self.settings, ctx);
        self.rate = ctx.rate;
        self.configured = true;
    }

    /// Adopt one normalized setting without rebuilding this runtime slot.
    fn set_setting(&mut self, key: &ConfigKey, value: &PluginValue) -> bool {
        if self.settings.get(key) == Some(value) {
            return false;
        }

        self.settings.insert(key.clone(), value.clone());
        self.configured = false;
        true
    }
}

/// An ordered run of plugins at one insertion point.
pub(crate) struct Chain {
    slots: Vec<Slot>,
    /// Whether any slot is enabled, kept alongside so a host can skip
    /// materializing a signal it would only hand straight back.
    active: bool,
    /// Whether this chain's operating points reach the UI.
    ///
    /// A bus runs one copy of its chain per destination, all sharing the same
    /// cells; only one of them may publish, or the transfer curve would flicker
    /// between destinations and settle on neither.
    publish: bool,
}

impl Default for Chain {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            active: false,
            publish: true,
        }
    }
}

impl Chain {
    /// Reconfigure slots after adoption or a sample-rate change.
    ///
    /// Called once per cycle from the same pass that advances every fader, so
    /// all of a block's configuration is settled before any of it is processed.
    pub(crate) fn advance(&mut self, ctx: &Ctx) {
        for slot in &mut self.slots {
            slot.advance(ctx);
        }
    }

    /// Whether this chain would do anything to a block.
    #[inline]
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Run every engaged plugin over `audio`, in order.
    pub(crate) fn process(&mut self, audio: &mut Blocks<'_>, aux: &Aux<'_>, ctx: &Ctx) {
        for slot in &mut self.slots {
            if !slot.enabled {
                continue;
            }

            let mut levels = Levels::default();
            slot.plugin.process(audio, aux, ctx, &mut levels);

            if self.publish
                && let Some((input, output)) = levels.get()
            {
                slot.levels.store(input, output);
            }
        }
    }

    /// Apply one setting delta to the runtime slot it addresses.
    fn set_setting(&mut self, plugin_id: PluginId, key: &ConfigKey, value: &PluginValue) -> bool {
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
                    want.settings.clone(),
                    want.levels.clone(),
                ),
            };

            // Engaging a bypassed plugin starts it from silence: it has not seen
            // the signal for however long it was out of circuit, and resuming
            // from that memory would thump.
            if want.enabled && !slot.enabled {
                slot.plugin.reset();
            }

            slot.enabled = want.enabled;
            if slot.settings != want.settings {
                slot.settings = want.settings.clone();
                slot.configured = false;
            }
            slot.levels = want.levels.clone();

            self.slots.push(slot);
        }

        self.active = self.slots.iter().any(|s| s.enabled);
    }
}

/// One plugin as the control plane describes it, for [`Chain::rebuild`].
struct Wanted {
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    settings: BTreeMap<ConfigKey, PluginValue>,
    levels: Arc<AtomicPluginLevels>,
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
    pub(crate) fn advance(&mut self, ctx: &Ctx) {
        self.pre.advance(ctx);
        self.post.advance(ctx);
    }

    /// Whether these chains' operating points reach the UI. See
    /// [`Chain::publish`].
    #[inline]
    pub(crate) fn set_publish(&mut self, publish: bool) {
        self.pre.publish = publish;
        self.post.publish = publish;
    }

    /// Apply one setting delta to whichever insertion contains the plugin.
    pub(crate) fn set_setting(
        &mut self,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &PluginValue,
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
                    settings: p
                        .settings()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect(),
                    levels: p.levels.clone(),
                })
                .collect::<Vec<_>>()
        };

        self.pre.rebuild(&split(Insertion::PreFader));
        self.post.rebuild(&split(Insertion::PostFader));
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

    use api::{PluginId, PluginKind, PluginValue};

    use crate::shared::AtomicPluginLevels;

    use super::{Chain, Slot};
    use crate::plugins::ConfigKey;

    fn slot(id: PluginId) -> Slot {
        let mut slot = Slot::new(
            id,
            PluginKind::Eq,
            true,
            BTreeMap::new(),
            AtomicPluginLevels::shared(),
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
        let value = PluginValue::Float(6.0);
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
