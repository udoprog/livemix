//! Nudging a control with the wheel.
//!
//! Every control that holds an integer position answers the wheel the same way,
//! and it is one shared notch that makes that true: up is more, shift is the fine
//! pass, and ctrl is left alone. A fader, the knobs beside it and a plugin's
//! parameters otherwise each end up with their own idea of what a notch is worth
//! and, worse, of which way shift goes, which is the one thing a modifier
//! cannot be inconsistent about. Shift already means *finer* on every drag here,
//! so it means finer on every wheel too.

use yew::prelude::*;

/// How much finer the shifted pass is than the plain one.
const FINE: i32 = 5;

/// What one notch of the wheel is worth to a control, in the integer steps that
/// control is positioned in.
///
/// A notch is deliberately expressed in a control's own steps rather than as a
/// fraction of its travel: two controls with the same travel should move the same
/// distance for the same gesture, and only the control knows what its steps mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Notch {
    coarse: i32,
    fine: i32,
}

impl Notch {
    /// A notch of `coarse` steps, whose fine pass is a fifth of that, but never
    /// less than the single step that is the smallest move a position can make.
    pub(crate) const fn new(coarse: i32) -> Self {
        let fine = coarse / FINE;

        Self {
            coarse,
            fine: if fine > 1 { fine } else { 1 },
        }
    }

    /// How far one ordinary notch goes, for a control that takes its step size
    /// as a number rather than taking the notch itself ([`Rotary`] builds its
    /// own from `step`). Asking here rather than restating the number is what
    /// keeps the wheel and the drag agreeing about one control's travel.
    ///
    /// [`Rotary`]: crate::components::Rotary
    #[inline]
    pub(crate) const fn coarse(self) -> i32 {
        self.coarse
    }

    /// How many steps a wheel event moves the control by, or `None` when there is
    /// nothing in it to act on.
    ///
    /// The event is consumed whenever it is answered, because a control that
    /// nudges and scrolls the panel under it at the same time can be aimed at
    /// neither.
    pub(crate) fn steps(self, event: &WheelEvent) -> Option<i32> {
        // Left to the browser: a page that cannot be zoomed is worse than a
        // control that cannot be nudged.
        if event.ctrl_key() {
            return None;
        }

        let step = if event.shift_key() {
            self.fine
        } else {
            self.coarse
        };

        // Up is more, which is the way every control on a console goes. A
        // trackpad reports a stream of fractional deltas, so anything short of a
        // notch is a scroll that happens to pass over the control.
        let steps = match event.delta_y() {
            delta if delta >= 1.0 => -step,
            delta if delta <= -1.0 => step,
            _ => return None,
        };

        event.prevent_default();
        Some(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::Notch;

    #[test]
    fn a_fine_pass_is_smaller_but_never_nothing() {
        assert_eq!(Notch::new(5), Notch { coarse: 5, fine: 1 });
        assert_eq!(
            Notch::new(10),
            Notch {
                coarse: 10,
                fine: 2
            }
        );

        // A control already stepping in its smallest unit has nothing finer to
        // offer, and must not be shifted into standing still.
        assert_eq!(Notch::new(1), Notch { coarse: 1, fine: 1 });
    }
}
