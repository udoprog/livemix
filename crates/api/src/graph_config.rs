//! What livemix wants of the PipeWire graph clock.
//!
//! Unlike the other application-level settings, this one is not a preference
//! about how something is drawn: the server acts on it, so it is defined here
//! rather than in the web crate. Both ends read the same envelope out of the
//! `graph` config row, and the server is the one that turns it into a write on
//! the daemon's `settings` metadata.

use serde::{Deserialize, Serialize};

use crate::{ConfigField, ConfigKey, ConfigScope};

/// Bumped only if the shape changes incompatibly; an unrecognized version falls
/// back to the defaults rather than to a half-read setting, which for this
/// setting means "no opinion about the quantum", not "force something we
/// guessed".
const VERSION: u32 = 1;

/// JSON envelope for [`GraphConfig`].
///
/// Kebab-case like every other key livemix stores. Nothing here is spelled with
/// two words, and saying it on the type is what keeps the first one that is from
/// being a decision.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Stored {
    version: u32,
    /// Absent is livemix having no opinion about the quantum, which is what a
    /// payload written before anybody picked one says by saying nothing. A
    /// field at its default is left out for that reason wherever livemix stores
    /// one: what is in the row is then what somebody actually set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quantum: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    enforce: bool,
}

/// The quantum livemix wants the graph to run at, and whether it insists.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GraphConfig {
    /// The wanted quantum in frames, or `None` for no opinion, which leaves the
    /// graph to negotiate its own, as it does with livemix absent.
    pub quantum: Option<u32>,
    /// Whether the wanted quantum is held for as long as livemix runs: applied
    /// on startup, and re-applied whenever anything else moves the graph off it.
    ///
    /// With this off, the quantum is only written when explicitly applied, and
    /// whatever changes it afterwards is left alone.
    pub enforce: bool,
}

impl GraphConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Graph.key();

    /// The graph is the machine's, not one viewer's: a client that moves the
    /// quantum moves it for everyone, whichever session it is in.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The smallest quantum worth asking for. Below this the cycle is shorter
    /// than the wakeup jitter of a general-purpose kernel, so the only thing that
    /// grows is the xrun count.
    pub const MIN_QUANTUM: u32 = 16;

    /// The largest quantum livemix can mix in one cycle.
    ///
    /// Its realtime buffers are provisioned to exactly this on the control plane
    /// (see `livemix::MAX_BLOCK_FRAMES`, which is checked against it), and it is
    /// also PipeWire's own default `clock.quantum-limit`. A graph forced past it
    /// is one livemix would have to drop cycles from, so the value is clamped
    /// here rather than refused there.
    pub const MAX_QUANTUM: u32 = 8192;

    /// The sizes offered as ready-made choices. Powers of two, because every
    /// device and every other client is thinking in them.
    pub const CHOICES: [u32; 9] = [16, 32, 64, 128, 256, 512, 1024, 2048, 4096];

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(payload: &str) -> Option<Self> {
        let stored: Stored = serde_json::from_str(payload).ok()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            quantum: stored.quantum.map(clamp),
            enforce: stored.enforce,
        })
    }

    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&Stored {
            version: VERSION,
            quantum: self.quantum.map(clamp),
            enforce: self.enforce,
        })
    }
}

/// Hold a wanted quantum inside what livemix can actually process.
fn clamp(quantum: u32) -> u32 {
    quantum.clamp(GraphConfig::MIN_QUANTUM, GraphConfig::MAX_QUANTUM)
}

#[cfg(test)]
mod tests {
    use super::{GraphConfig, VERSION};

    #[test]
    fn a_wanted_quantum_survives_the_round_trip() {
        let config = GraphConfig {
            quantum: Some(256),
            enforce: true,
        };

        let payload = config.encode().unwrap();
        assert_eq!(GraphConfig::decode(&payload), Some(config));
    }

    #[test]
    fn an_unreadable_setting_becomes_no_opinion() {
        // A future version, and a payload that is not this setting at all. Both
        // have to read as "no quantum wanted" rather than as a quantum of zero.
        let ahead = format!(r#"{{"version":{},"quantum":256}}"#, VERSION + 1);
        assert_eq!(GraphConfig::decode(&ahead), None);
        assert_eq!(GraphConfig::decode("{}"), None);
        assert_eq!(GraphConfig::decode("null"), None);
        assert_eq!(GraphConfig::default().quantum, None);
    }

    #[test]
    fn a_quantum_livemix_could_not_mix_is_brought_back_in_range() {
        let payload = r#"{"version":1,"quantum":65536,"enforce":true}"#;

        assert_eq!(
            GraphConfig::decode(payload),
            Some(GraphConfig {
                quantum: Some(GraphConfig::MAX_QUANTUM),
                enforce: true,
            })
        );

        let payload = r#"{"version":1,"quantum":1}"#;

        assert_eq!(
            GraphConfig::decode(payload),
            Some(GraphConfig {
                quantum: Some(GraphConfig::MIN_QUANTUM),
                enforce: false,
            })
        );
    }
}
