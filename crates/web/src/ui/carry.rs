//! What a plugin drag is carrying, for as long as it is carrying it.

use std::rc::Rc;

use api::{ChainHost, Insertion, PluginId, Transfer};
use yew::prelude::*;

/// A gap a carried effect is over, and what releasing there would do to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Over {
    pub(crate) insertion: Insertion,
    pub(crate) position: u32,
    pub(crate) transfer: Transfer,
}

impl Over {
    /// The gap under a drag, reading shift off the event rather than tracking
    /// it: pressed or released mid-drag, every further `dragover` says so, and
    /// the drop reads it again at the moment it lands.
    pub(crate) fn of(event: &DragEvent, insertion: Insertion, position: u32) -> Self {
        Self {
            insertion,
            position,
            transfer: if event.shift_key() {
                Transfer::Copy
            } else {
                Transfer::Move
            },
        }
    }

    /// Whether this is the gap addressed by `insertion` and `position`, however
    /// that side of the fader happens to be named.
    pub(crate) fn is_at(&self, insertion: Insertion, position: u32) -> bool {
        self.insertion.to_chain() == insertion.to_chain() && self.position == position
    }

    /// Which of the two drag cursors the browser should draw, which is the only
    /// notice the pointer itself gives that shift is doing something.
    pub(crate) fn drop_effect(&self) -> &'static str {
        match self.transfer {
            Transfer::Copy => "copy",
            Transfer::Move => "move",
        }
    }
}

/// The effect a drag is carrying, and the chain it came out of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Carried {
    pub(crate) from: ChainHost,
    pub(crate) plugin_id: PluginId,
}

/// The carry, as a surface sees it: what is being carried, and the two ways to
/// change that.
#[derive(Clone)]
pub(crate) struct Carry {
    carried: Option<Carried>,
    set: Rc<Callback<Option<Carried>>>,
}

impl Carry {
    pub(crate) fn new(carried: Option<Carried>, set: Callback<Option<Carried>>) -> Self {
        Self {
            carried,
            set: Rc::new(set),
        }
    }

    /// What is being carried, if anything.
    #[inline]
    pub(crate) fn get(&self) -> Option<Carried> {
        self.carried
    }

    /// Whether a drag is under way at all, which is what decides whether a rail
    /// shows its gaps.
    #[inline]
    pub(crate) fn is_carrying(&self) -> bool {
        self.carried.is_some()
    }

    /// Pick an effect up.
    pub(crate) fn take_up(&self, from: ChainHost, plugin_id: PluginId) {
        self.set.emit(Some(Carried { from, plugin_id }));
    }

    /// Put it down, dropped or abandoned. Called from `dragend`, which fires
    /// either way: a drag released over nothing still has to clear the rails
    /// it opened.
    pub(crate) fn put_down(&self) {
        self.set.emit(None);
    }
}

impl PartialEq for Carry {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.carried == other.carried && Rc::ptr_eq(&self.set, &other.set)
    }
}
