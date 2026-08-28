//! The daemon's graph settings, as held in the `settings` metadata object.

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
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct GraphSettings {
    pub rate: Option<u32>,
    pub force_rate: Option<u32>,
    pub quantum: Option<u32>,
    pub force_quantum: Option<u32>,
    pub min_quantum: Option<u32>,
    pub max_quantum: Option<u32>,
    pub quantum_limit: Option<u32>,
}

impl GraphSettings {
    /// The quantum the graph is being forced to, if it is being forced at all.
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
