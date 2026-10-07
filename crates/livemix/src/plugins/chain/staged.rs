use std::collections::BTreeMap;
use std::sync::Arc;

use api::{PluginKey, PluginKind, PluginTap, Value};
use parking_lot::Mutex;

use crate::mixer::Scratch;

use super::super::{ConfigKey, Ctx, Plugin, instantiate};

/// **A plugin built for a chain slot before the audio thread needs it**:
/// instantiated, every buffer page written once, and configured at the graph's
/// rate, with copies of what a slot keeps of its description. Adopting one
/// moves memory rather than allocating it or faulting it in.
///
/// The plugin is never processed while it is here, so its buffers are silent:
/// [`Plugin::reset_from`] relies on that when it takes them.
pub(crate) struct Prepared {
    pub(super) kind: PluginKind,
    pub(super) plugin: Box<dyn Plugin>,
    pub(super) settings: BTreeMap<ConfigKey, Value>,
    pub(super) keys: Vec<PluginKey>,
    pub(super) taps: Vec<PluginTap>,
    pub(super) rate: f32,
    pub(super) work: Scratch,
}

impl Prepared {
    pub(crate) fn new(
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        keys: Vec<PluginKey>,
        taps: Vec<PluginTap>,
        ctx: &Ctx,
    ) -> Self {
        let mut plugin = instantiate(kind);
        // Silent already; the reset writes every page of its buffers here
        // rather than in the cycles that would first touch them.
        plugin.reset();
        plugin.reconfigure(&settings, ctx);

        Self {
            kind,
            plugin,
            settings,
            keys,
            taps,
            rate: ctx.rate,
            work: Scratch::preallocated(),
        }
    }
}

/// **Where the control plane leaves a [`Prepared`] for the audio thread**, one
/// per plugin and shared by every copy of its description.
#[derive(Default)]
pub(crate) struct Staged {
    cell: Mutex<Option<Prepared>>,
}

impl Staged {
    pub(crate) fn shared() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Leave `prepared` for the audio thread, dropping anything it never took.
    pub(crate) fn put(&self, prepared: Prepared) {
        let unused = self.cell.lock().replace(prepared);
        drop(unused);
    }

    /// Take what is waiting, if anything, never waiting on a control plane
    /// that is putting something there at the same moment.
    pub(crate) fn take(&self) -> Option<Prepared> {
        self.cell.try_lock()?.take()
    }
}

impl core::fmt::Debug for Staged {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Staged")
    }
}
