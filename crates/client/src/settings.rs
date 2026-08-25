//! The daemon's graph settings, as held in the `settings` metadata object.
//!
//! These are the numbers that decide how the whole graph runs, and they belong
//! to the daemon rather than to any node in it: a client may read them, and may
//! ask for a different quantum or rate by writing the `force-` keys, but it is
//! the daemon that then re-drives every driver. Reading and writing therefore
//! go through exactly one place, a property event on this object, whether the
//! change came from us or from `pw-metadata` in another terminal.

/// The subject under which the graph's own settings are stored. Any other
/// subject on this object annotates a specific global (a node's route, the
/// default sink) rather than the graph.
pub(crate) const GRAPH: u32 = 0;

/// The quantum every driver is forced to, overriding the negotiated one. Zero
/// means nothing is forced.
pub(crate) const CLOCK_FORCE_QUANTUM: &str = "clock.force-quantum";

/// The rate every driver is forced to, overriding the negotiated one. Zero means
/// nothing is forced, exactly as for the quantum.
pub(crate) const CLOCK_FORCE_RATE: &str = "clock.force-rate";

/// The daemon's graph settings.
///
/// Every field is `None` until the daemon has told us about it, which is not
/// the same as zero: a missing `clock.max-quantum` means we have not been told,
/// while a zero `clock.force-quantum` means the daemon is deliberately not
/// forcing one. See [`GraphSettings::forced_quantum`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct GraphSettings {
    /// `clock.rate`, the rate the graph runs at unless a rate is forced.
    pub rate: Option<u32>,
    /// `clock.force-rate`, the rate every driver is forced to.
    pub force_rate: Option<u32>,
    /// `clock.quantum`, the quantum drivers settle on when nothing else
    /// constrains them.
    pub quantum: Option<u32>,
    /// `clock.force-quantum`, the quantum every driver is forced to.
    pub force_quantum: Option<u32>,
    /// `clock.min-quantum`, the floor a negotiated quantum is clamped to.
    pub min_quantum: Option<u32>,
    /// `clock.max-quantum`, the ceiling a negotiated quantum is clamped to.
    pub max_quantum: Option<u32>,
    /// `clock.quantum-limit`, the largest quantum the daemon will run at all,
    /// forced or not. Buffers everywhere in the graph are sized against this.
    pub quantum_limit: Option<u32>,
}

impl GraphSettings {
    /// The quantum the graph is being forced to, if it is being forced at all.
    ///
    /// PipeWire spells "not forced" as a zero rather than as an absent key, so
    /// the two collapse here: a caller asking what the graph is pinned to wants
    /// one answer for "nothing", not two.
    #[inline]
    pub fn forced_quantum(&self) -> Option<u32> {
        self.force_quantum.filter(|&q| q != 0)
    }

    /// The rate the graph is being forced to, if any. See
    /// [`GraphSettings::forced_quantum`].
    #[inline]
    pub fn forced_rate(&self) -> Option<u32> {
        self.force_rate.filter(|&r| r != 0)
    }

    /// Take one property as the daemon reported it, reporting whether anything
    /// we track actually changed.
    ///
    /// Values arrive as text and are parsed here. One that will not parse is
    /// treated as an absent key rather than as a zero, because zero is a
    /// meaningful setting for half of these and a lie for the other half.
    pub(crate) fn set(&mut self, key: &str, value: Option<&str>) -> bool {
        let field = match key {
            "clock.rate" => &mut self.rate,
            CLOCK_FORCE_RATE => &mut self.force_rate,
            "clock.quantum" => &mut self.quantum,
            CLOCK_FORCE_QUANTUM => &mut self.force_quantum,
            "clock.min-quantum" => &mut self.min_quantum,
            "clock.max-quantum" => &mut self.max_quantum,
            "clock.quantum-limit" => &mut self.quantum_limit,
            _ => return false,
        };

        let value = value.and_then(|value| str::parse::<u32>(value.trim()).ok());

        if *field == value {
            return false;
        }

        *field = value;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::GraphSettings;

    #[test]
    fn not_forced_and_not_known_are_different_answers() {
        let mut settings = GraphSettings::default();
        assert_eq!(settings.forced_quantum(), None);

        assert!(settings.set("clock.force-quantum", Some("0")));
        assert_eq!(settings.force_quantum, Some(0));
        assert_eq!(settings.forced_quantum(), None);

        assert!(settings.set("clock.force-quantum", Some("256")));
        assert_eq!(settings.forced_quantum(), Some(256));

        // Re-reporting a value we already hold is not a change worth waking
        // anybody for.
        assert!(!settings.set("clock.force-quantum", Some("256")));

        // A removed key, and a key we do not track.
        assert!(settings.set("clock.force-quantum", None));
        assert_eq!(settings.force_quantum, None);
        assert!(!settings.set("log.level", Some("4")));
    }

    #[test]
    fn a_value_that_is_not_a_number_reads_as_absent() {
        let mut settings = GraphSettings::default();
        assert!(settings.set("clock.quantum", Some("1024")));
        assert!(settings.set("clock.quantum", Some("wat")));
        assert_eq!(settings.quantum, None);
    }
}
