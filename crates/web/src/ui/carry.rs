//! What a plugin drag is carrying, for as long as it is carrying it.
//!
//! A drag that stays inside one chain is that chain's own business, and was
//! held there — but a drop lands on the *destination*, and the destination is a
//! different component: another strip, another mixer, an effects window docked
//! beside it. Nothing it holds says what is being dropped on it, so it refused
//! the drop and the gesture did nothing.
//!
//! So the carry lives above all of them, at the root, and every surface with a
//! chain reads the same one. That is also what decides the reach of the
//! gesture: it is not "across strips" so much as *anywhere a chain is drawn*,
//! and it costs nothing extra to be — a drag that works between two strips and
//! silently fails between two windows would be the harder thing to explain.
//!
//! Only what is being carried lives here, never what it is *over*: that changes
//! with the pointer, and it belongs to the one rail under it, which is the only
//! one that has to redraw for it.

use std::rc::Rc;

use api::{ChainHost, Insertion, PluginId, Transfer};
use yew::prelude::*;

/// A gap a carried effect is over, and what releasing there would do to it.
///
/// The transfer is part of *where it is over* rather than of what is being
/// carried, because it is answered by the keyboard at the moment of the drop:
/// the same drag over the same gap means two different things depending on
/// whether shift is down, and the gap has to say which while the hand is still
/// deciding.
///
/// Here beside [`Carried`] rather than in either surface, because both draw the
/// same gaps and a drop has to mean the same thing in a strip's rail as in an
/// effects window.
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
///
/// The source host is the half a drop cannot work out for itself: it knows
/// where the plugin is going because it is what it landed on, and nothing on it
/// says where the plugin has been.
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
    /// either way — a drag released over nothing still has to clear the rails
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
