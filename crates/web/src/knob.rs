//! Client-side ownership of a control's position.

/// A control position this client owns until the server has caught up with it.
///
/// Every change is echoed back, and the echo is coalesced: a drag returns a
/// stream of positions the pointer has already left behind. Adopting one of
/// those drags the control out from under the hand working it, so the position
/// sent last is held as authoritative and echoes are dropped until one matches
/// it. Only then does the control follow the server again, so a change made
/// anywhere else still lands.
///
/// Positions are held in the integer units the DOM range element works in
/// rather than as the value on the wire. Those units survive the round trip
/// exactly — including the server clamping a value at the end of its range —
/// so an echo of what was sent compares equal to it.
pub(crate) struct Knob<T> {
    /// What the control shows: the position sent last while the server has yet
    /// to acknowledge it, and the server's position otherwise.
    value: T,
    /// Whether [`Self::value`] is a position of ours the server has not echoed.
    pending: bool,
}

impl<T> Knob<T>
where
    T: Copy + PartialEq,
{
    #[inline]
    pub(crate) fn new(value: T) -> Self {
        Self {
            value,
            pending: false,
        }
    }

    /// The position the control should display.
    #[inline]
    pub(crate) fn get(&self) -> T {
        self.value
    }

    /// Take a position the user just set, reporting whether it needs sending.
    ///
    /// A position the control already shows is not sent, and so must not be
    /// waited on either: the server would find nothing to change and echo
    /// nothing back, leaving the knob owned forever.
    pub(crate) fn set(&mut self, value: T) -> bool {
        if self.value == value {
            return false;
        }

        self.value = value;
        self.pending = true;
        true
    }

    /// Offer the server's position, reporting whether the control should move.
    pub(crate) fn offer(&mut self, value: T) -> bool {
        if self.pending {
            // Our own position coming back means the server has caught up.
            // Anything else is an echo of somewhere the control has already
            // been, and is worth nothing to a knob that is still being turned.
            self.pending = self.value != value;
            return false;
        }

        if self.value == value {
            return false;
        }

        self.value = value;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Knob;

    #[test]
    fn test_outside_change_is_adopted() {
        let mut knob = Knob::new(0);
        assert!(knob.offer(10));
        assert_eq!(knob.get(), 10);
        assert!(!knob.offer(10));
    }

    #[test]
    fn test_stale_echoes_do_not_move_a_turning_knob() {
        let mut knob = Knob::new(0);

        assert!(knob.set(10));
        assert!(knob.set(20));
        assert!(knob.set(30));

        // The positions passed through on the way to 30 arrive after it.
        assert!(!knob.offer(10));
        assert!(!knob.offer(20));
        assert_eq!(knob.get(), 30);

        // Once the server has caught up the knob follows it again.
        assert!(!knob.offer(30));
        assert!(knob.offer(5));
        assert_eq!(knob.get(), 5);
    }

    #[test]
    fn test_setting_the_current_position_does_not_take_ownership() {
        let mut knob = Knob::new(7);

        // Nothing is sent, so nothing will be echoed; the knob must not be left
        // waiting on an acknowledgement that cannot arrive.
        assert!(!knob.set(7));
        assert!(knob.offer(9));
        assert_eq!(knob.get(), 9);
    }
}
