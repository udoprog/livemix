use std::collections::BTreeSet;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Value, ValueExt};

#[derive(Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default)]
    excluded: BTreeSet<String>,
    #[musli(default)]
    highest: bool,
}

/// Device selection affects latency reporting, independently of audio routing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LatencyConfig {
    excluded: BTreeSet<String>,
    pub highest: bool,
}

impl LatencyConfig {
    pub const KEY: ConfigKey = ConfigField::Latency.key();
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    pub fn includes(&self, device: &str) -> bool {
        !self.excluded.contains(device)
    }

    pub fn set_included(&mut self, device: &str, included: bool) {
        if included {
            self.excluded.remove(device);
        } else {
            self.excluded.insert(device.to_owned());
        }
    }

    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;
        (stored.version == 1).then_some(Self {
            excluded: stored.excluded,
            highest: stored.highest,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: 1,
            excluded: self.excluded.clone(),
            highest: self.highest,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_and_highest_survive_storage() {
        let mut config = LatencyConfig::default();
        assert!(config.includes("bluetooth-headset"));
        config.set_included("usb-speakers", false);
        config.highest = true;
        let read = LatencyConfig::decode(&config.encode().unwrap()).unwrap();
        assert_eq!(read, config);
        assert!(!read.includes("usb-speakers"));
        config.set_included("usb-speakers", true);
        assert!(config.includes("usb-speakers"));
        assert!(
            LatencyConfig::decode(&crate::value_from_json(r#"{"version":2}"#).unwrap()).is_none()
        );
    }
}
