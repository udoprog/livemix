//! What each device livemix opens is asked to run at, where a backend opens its
//! own.
//!
//! # Why this is not a field of [`GraphConfig`]
//!
//! **The cycle length is not per device and cannot be.** The mixer runs one
//! block per cycle, and its length is a setting of the desk's — one number,
//! however many devices are open, the one the toolbar shows and latency is
//! measured in, and what the endpoint the clock is taken from answers only
//! when the setting is `Auto`. That is [`GraphConfig::quantum`] and it stays
//! there.
//!
//! **Every other endpoint's period is separately real.** A capture endpoint
//! hands over packets of its own size into a FIFO that is drift-resampled
//! against the clock, and that packet size is what its share of the latency is
//! made of. Two devices genuinely differ — a machine's built-in microphone and
//! the interface somebody plugged in report different minimums, different
//! maximums and different fundamentals — and until this, livemix asked them all
//! for the same number and let each land where it landed.
//!
//! So: one desk buffer size, plus an optional override per device for the rest.
//! A map rather than a field, in a row of its own rather than in the desk's
//! envelope, because it is as long as the machine's device count and changing
//! one device's answer must not rewrite the desk's.
//!
//! # Meaningless where the quantum is negotiated
//!
//! Under [`QuantumControl::Negotiated`](crate::QuantumControl::Negotiated) there
//! is one graph quantum and every device on the machine runs to it: there is
//! nowhere to put a second answer, and a stored one would describe nothing. The
//! row is still read on such a machine rather than discarded — the same setting
//! made on one desk has to survive being read on another, which is the rule the
//! backend and the buffer size already follow.

use std::collections::BTreeMap;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, GraphConfig, Value, ValueExt};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// back as no overrides at all, which is livemix asking every device for the
/// same size — exactly what it did before this existed, and never a size
/// somebody did not choose.
const VERSION: u32 = 1;

/// JSON envelope for [`DevicePeriods`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    /// Keyed by the name the device is published under, which is `node.name` in
    /// the graph model and, on WASAPI, the endpoint's own stable Windows
    /// identifier. A loopback is published under a name of its own and so is a
    /// separate entry, which is right: it is a separate stream, opened
    /// separately, with a FIFO of its own.
    ///
    /// A map rather than a list of pairs so that one device's entry is written
    /// and read by name. Empty is the ordinary state and is left out entirely.
    #[musli(default, skip_encoding_if = BTreeMap::is_empty)]
    periods: BTreeMap<String, u32>,
}

/// A wanted period per device, for the devices anybody has said anything about.
///
/// Absent from the map is the ordinary case and means "whatever the desk is
/// asking for", which is the clock endpoint's period. See the module docs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DevicePeriods {
    periods: BTreeMap<String, u32>,
}

impl DevicePeriods {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Periods.key();

    /// A device belongs to the machine, not to one viewer.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// What `device` is asked to run at, or `None` for nobody having said.
    ///
    /// The name is the one the device is published under; see [`Stored`].
    pub fn get(&self, device: &str) -> Option<u32> {
        self.periods.get(device).copied()
    }

    /// Ask `device` for `period`, or take back the ask with `None`.
    ///
    /// **Taking it back removes the entry rather than storing a zero.** Absent
    /// is the state the map is mostly in, and it is the one that means "whatever
    /// the desk is asking for" — a sentinel would be a second spelling of it,
    /// and the map would grow an entry for every device anybody ever looked at.
    pub fn set(&mut self, device: &str, period: Option<u32>) {
        match period {
            Some(period) => {
                self.periods.insert(device.into(), clamp(period));
            }
            None => {
                self.periods.remove(device);
            }
        }
    }

    /// Whether anything has been said about any device.
    pub fn is_empty(&self) -> bool {
        self.periods.is_empty()
    }

    /// Every device that has been given a period, and what it was given.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, u32)> {
        self.periods.iter().map(|(k, &v)| (k.as_str(), v))
    }

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            periods: stored
                .periods
                .into_iter()
                .map(|(device, period)| (device, clamp(period)))
                .collect(),
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            periods: self.periods.clone(),
        })
    }
}

/// Hold a wanted period inside what livemix can actually process.
///
/// **The same bounds the desk's own buffer size is held to, and for the same
/// reason**: they are limits on what livemix can be asked, not on what a
/// particular device will take. What *that* device reports is a fact about this
/// minute — it may not be plugged in — so it is warned about and never
/// corrected, and a setting made on one machine still says what it meant on
/// another.
fn clamp(period: u32) -> u32 {
    period.clamp(GraphConfig::MIN_QUANTUM, GraphConfig::MAX_QUANTUM)
}

#[cfg(test)]
mod tests {
    use super::{DevicePeriods, VERSION};

    /// A stored payload, as the column holds it. Written out as JSON because
    /// that is what an older livemix would have left behind and what this has to
    /// go on reading.
    fn stored(json: &str) -> crate::Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    #[test]
    fn what_was_asked_of_each_device_survives_the_round_trip() {
        let mut periods = DevicePeriods::default();
        periods.set("{0.0.1.00000000}.{aaaa}", Some(480));
        // Spelled by the one function that spells it, rather than copied: a
        // copy here once said `-loopback`, and nothing caught it because
        // nothing outside the backend knew the spelling.
        periods.set(
            &crate::graph::loopback_name("{0.0.0.00000000}.{bbbb}"),
            Some(144),
        );

        let payload = periods.encode().expect("a payload");
        assert_eq!(DevicePeriods::decode(&payload), Some(periods));
    }

    /// **Absent is the answer, not a zero.** Taking an ask back has to leave the
    /// map in the state it was in before anybody looked at that device, or
    /// "whatever the desk is asking for" would have two spellings and the map
    /// would grow an entry per device on the machine.
    #[test]
    fn taking_an_ask_back_leaves_nothing_behind() {
        let mut periods = DevicePeriods::default();

        periods.set("mic", Some(256));
        assert_eq!(periods.get("mic"), Some(256));

        periods.set("mic", None);
        assert_eq!(periods.get("mic"), None);
        assert!(periods.is_empty());
    }

    /// Held inside what livemix can mix, exactly as the desk's own size is.
    #[test]
    fn a_period_is_held_to_what_livemix_can_mix() {
        let mut periods = DevicePeriods::default();

        periods.set("tiny", Some(1));
        periods.set("huge", Some(1_000_000));

        assert_eq!(periods.get("tiny"), Some(api_min()));
        assert_eq!(periods.get("huge"), Some(api_max()));

        // And on the way back in, so a row written by a build with wider bounds
        // is not taken at its word.
        let payload = stored(&format!(
            r#"{{"version":{VERSION},"periods":{{"tiny":1,"huge":1000000}}}}"#
        ));

        let read = DevicePeriods::decode(&payload).expect("a payload this build reads");

        assert_eq!(read.get("tiny"), Some(api_min()));
        assert_eq!(read.get("huge"), Some(api_max()));
    }

    /// A row from before anybody set anything, and the shape an empty map takes
    /// in the column: the field is left out entirely.
    #[test]
    fn a_row_with_nothing_in_it_reads_as_nothing() {
        let payload = stored(&format!(r#"{{"version":{VERSION}}}"#));

        let read = DevicePeriods::decode(&payload).expect("a payload this build reads");
        assert!(read.is_empty());

        // And the other way: nothing set writes the field out at all, so the
        // row an untouched livemix leaves behind is the one above rather than an
        // empty object somebody has to read past.
        let written = DevicePeriods::default()
            .encode()
            .and_then(|value| crate::ValueExt::to_json(&value))
            .expect("a payload is JSON");

        assert_eq!(written, format!(r#"{{"version":{VERSION}}}"#));
    }

    /// A version this build does not know is no overrides, which is what livemix
    /// did before this existed — never a size nobody chose.
    #[test]
    fn a_version_this_build_does_not_know_is_refused() {
        let payload = stored(r#"{"version":9999,"periods":{"mic":480}}"#);
        assert_eq!(DevicePeriods::decode(&payload), None);
    }

    fn api_min() -> u32 {
        crate::GraphConfig::MIN_QUANTUM
    }

    fn api_max() -> u32 {
        crate::GraphConfig::MAX_QUANTUM
    }
}
