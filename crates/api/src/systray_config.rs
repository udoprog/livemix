//! Which controls the system tray offers beside its own lines.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, ControlAddress, Value, ValueExt, is_default};

const VERSION: u32 = 1;

#[derive(Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    pinned: Vec<String>,
}

/// The controls pinned to the tray, in the order its menu lists them. Each
/// address is held once.
///
/// Addresses are stored in their text spelling, the one Copy address gives, so
/// the stored value reads the same as what a person types. One that no longer
/// parses is dropped on load.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SystrayConfig {
    pinned: Vec<ControlAddress>,
}

impl SystrayConfig {
    pub const KEY: ConfigKey = ConfigField::Systray.key();
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The pinned controls, in menu order.
    pub fn pinned(&self) -> &[ControlAddress] {
        &self.pinned
    }

    pub fn contains(&self, address: ControlAddress) -> bool {
        self.pinned.contains(&address)
    }

    /// Pin a control at the end, answering whether it was not already pinned.
    pub fn pin(&mut self, address: ControlAddress) -> bool {
        if self.contains(address) {
            return false;
        }

        self.pinned.push(address);
        true
    }

    /// Take a control back off the tray, answering whether it was there.
    pub fn unpin(&mut self, address: ControlAddress) -> bool {
        let before = self.pinned.len();
        self.pinned.retain(|pinned| *pinned != address);
        before != self.pinned.len()
    }

    /// Move a pinned control `by` places, negative toward the top, stopping at
    /// either end. Answers whether it moved.
    pub fn shift(&mut self, address: ControlAddress, by: isize) -> bool {
        let Some(from) = self.pinned.iter().position(|pinned| *pinned == address) else {
            return false;
        };

        let to = from
            .saturating_add_signed(by)
            .min(self.pinned.len().saturating_sub(1));

        if to == from {
            return false;
        }

        let moved = self.pinned.remove(from);
        self.pinned.insert(to, moved);
        true
    }

    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        let mut config = Self::default();

        for text in &stored.pinned {
            if let Ok(address) = text.parse() {
                config.pin(address);
            }
        }

        Some(config)
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            pinned: self.pinned.iter().map(ToString::to_string).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::SystrayConfig;
    use crate::{ControlAddress, GlobalControl, TrackControl, TrackId, ValueExt};

    fn play() -> ControlAddress {
        ControlAddress::Global {
            control: GlobalControl::Play,
        }
    }

    fn stop() -> ControlAddress {
        ControlAddress::Global {
            control: GlobalControl::Stop,
        }
    }

    fn arm() -> ControlAddress {
        ControlAddress::Track {
            track: TrackId::new(3),
            control: TrackControl::Arm,
        }
    }

    #[test]
    fn pinning_twice_keeps_one() {
        let mut config = SystrayConfig::default();

        assert!(config.pin(play()));
        assert!(!config.pin(play()));
        assert_eq!(config.pinned(), [play()]);

        assert!(config.unpin(play()));
        assert!(!config.unpin(play()));
        assert!(config.pinned().is_empty());
    }

    #[test]
    fn shifting_stops_at_either_end() {
        let mut config = SystrayConfig::default();
        config.pin(play());
        config.pin(stop());
        config.pin(arm());

        assert!(config.shift(arm(), -1));
        assert_eq!(config.pinned(), [play(), arm(), stop()]);

        assert!(!config.shift(play(), -1));
        assert!(config.shift(play(), 5));
        assert_eq!(config.pinned(), [arm(), stop(), play()]);
        assert!(!config.shift(play(), 1));
    }

    #[test]
    fn round_trips_in_order_as_address_text() {
        let mut config = SystrayConfig::default();
        config.pin(arm());
        config.pin(play());

        let value = config.encode().unwrap();
        let json = value.to_json().unwrap();

        assert_eq!(
            json,
            format!(r#"{{"version":1,"pinned":["{}","global/play"]}}"#, arm())
        );
        assert_eq!(SystrayConfig::decode(&value), Some(config));
    }

    #[test]
    fn another_version_is_refused_and_a_stale_address_dropped() {
        let value = crate::value_from_json(r#"{"version":2,"pinned":["global/play"]}"#).unwrap();
        assert_eq!(SystrayConfig::decode(&value), None);

        let value =
            crate::value_from_json(r#"{"version":1,"pinned":["nothing","global/play"]}"#).unwrap();

        assert_eq!(
            SystrayConfig::decode(&value).map(|config| config.pinned().to_vec()),
            Some(vec![play()])
        );
    }
}
