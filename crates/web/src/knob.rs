//! Client-side ownership of a control's position.

/// A control position this client owns until the server has caught up with it.
pub(crate) struct Knob<T> {
    value: T,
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

        assert!(!knob.offer(10));
        assert!(!knob.offer(20));
        assert_eq!(knob.get(), 30);

        assert!(!knob.offer(30));
        assert!(knob.offer(5));
        assert_eq!(knob.get(), 5);
    }

    #[test]
    fn test_setting_the_current_position_does_not_take_ownership() {
        let mut knob = Knob::new(7);

        assert!(!knob.set(7));
        assert!(knob.offer(9));
        assert_eq!(knob.get(), 9);
    }
}
