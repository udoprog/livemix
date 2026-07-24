//! An ordered run of plugins at one insertion point of one host.

use std::sync::Arc;

use api::{Insertion, PluginId, PluginKind};

use crate::shared::{AtomicParams, AtomicPluginLevels};

use super::{Aux, Blocks, Ctx, Levels, Plugin};

/// One plugin in a chain, plus everything needed to keep it current.
struct Slot {
    /// Which plugin instance this is. Used to match a slot to its replacement
    /// when a chain is rebuilt, so state survives an unrelated edit.
    id: PluginId,
    kind: PluginKind,
    enabled: bool,
    plugin: Box<dyn Plugin>,
    /// The lock-free block the control plane writes parameters into.
    params: Arc<AtomicParams>,
    /// A copy of that block, so the plugin is handed a plain slice.
    cached: Box<[f32]>,
    /// The epoch `cached` was taken at. A slot that still sees this epoch knows
    /// its configuration — and every coefficient derived from it — is current.
    epoch: u64,
    /// Whether `cached` has ever been loaded.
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
        params: Arc<AtomicParams>,
        levels: Arc<AtomicPluginLevels>,
    ) -> Self {
        Self {
            id,
            kind,
            enabled,
            plugin: super::instantiate(kind),
            cached: vec![0.0; params.len()].into_boxed_slice(),
            params,
            epoch: 0,
            configured: false,
            rate: 0.0,
            levels,
        }
    }

    /// Reload and reconfigure, but only if something actually moved.
    fn advance(&mut self, ctx: &Ctx) {
        // Sampled before the values are read: a write that lands in between is
        // seen a cycle early rather than missed, because the epoch is bumped
        // after the value it describes.
        let epoch = self.params.epoch();

        if self.configured && epoch == self.epoch && self.rate == ctx.rate {
            return;
        }

        self.params.load_into(&mut self.cached);
        self.plugin.reconfigure(&self.cached, ctx);
        self.epoch = epoch;
        self.rate = ctx.rate;
        self.configured = true;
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
    /// Poll every slot's parameters, reconfiguring the ones that changed.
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
                    want.params.clone(),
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
            // The cells are re-adopted every rebuild, so a slot always points at
            // the control plane's current instance rather than one that has been
            // replaced underneath it.
            slot.params = want.params.clone();
            slot.levels = want.levels.clone();

            if slot.cached.len() != slot.params.len() {
                slot.cached = vec![0.0; slot.params.len()].into_boxed_slice();
                slot.configured = false;
            }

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
    params: Arc<AtomicParams>,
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
                    params: p.params.clone(),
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
