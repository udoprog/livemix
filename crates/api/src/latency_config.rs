use std::collections::{BTreeMap, BTreeSet};

use musli::{Decode, Encode};

use crate::{
    ConfigField, ConfigKey, ConfigScope, LatencySpan, PortLatency, Value, ValueExt, is_default,
};

/// Version 1 predates enabling and disabling devices and is not read.
const VERSION: u32 = 2;

#[derive(Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    inactive: BTreeSet<String>,
    #[musli(default, skip_encoding_if = is_default)]
    disabled: BTreeSet<String>,
    #[musli(default, skip_encoding_if = is_default)]
    highest: bool,
}

/// Device selection affects latency reporting, independently of audio routing.
///
/// Devices are remembered by name. A device never seen before is enabled and
/// active. Only an enabled device appears in quick lists, and only a device
/// that is both enabled and active counts toward compensation.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LatencyConfig {
    inactive: BTreeSet<String>,
    disabled: BTreeSet<String>,
    pub highest: bool,
}

/// One device the desk's outputs are linked to, and what the desk does with
/// it.
#[derive(Debug, Clone, PartialEq)]
pub struct LatencySwitch {
    /// Persistent PipeWire node name, which the configuration is keyed by.
    pub name: String,
    pub description: String,
    pub latency: Option<LatencySpan>,
    pub enabled: bool,
    /// The compensation selection, kept while the device is disabled.
    pub active: bool,
}

impl LatencyConfig {
    pub const KEY: ConfigKey = ConfigField::Latency.key();
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Whether the device is selected for compensation, whether or not it is
    /// enabled.
    pub fn active(&self, device: &str) -> bool {
        !self.inactive.contains(device)
    }

    pub fn set_active(&mut self, device: &str, active: bool) {
        if active {
            self.inactive.remove(device);
        } else {
            self.inactive.insert(device.to_owned());
        }
    }

    pub fn enabled(&self, device: &str) -> bool {
        !self.disabled.contains(device)
    }

    pub fn set_enabled(&mut self, device: &str, enabled: bool) {
        if enabled {
            self.disabled.remove(device);
        } else {
            self.disabled.insert(device.to_owned());
        }
    }

    /// Whether the device's latency counts toward compensation.
    pub fn counts(&self, device: &str) -> bool {
        self.enabled(device) && self.active(device)
    }

    /// Every device the given ports are linked to, once each and ordered by
    /// name. Quick lists keep only the enabled ones.
    pub fn devices<'a>(
        &self,
        ports: impl IntoIterator<Item = &'a PortLatency>,
    ) -> Vec<LatencySwitch> {
        let mut devices = BTreeMap::new();

        for device in ports.into_iter().flat_map(|port| &port.devices) {
            devices
                .entry(device.name.as_str())
                .or_insert_with(|| LatencySwitch {
                    name: device.name.clone(),
                    description: device.description.clone(),
                    latency: device.latency,
                    enabled: self.enabled(&device.name),
                    active: self.active(&device.name),
                });
        }

        devices.into_values().collect()
    }

    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;
        (stored.version == VERSION).then_some(Self {
            inactive: stored.inactive,
            disabled: stored.disabled,
            highest: stored.highest,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            inactive: self.inactive.clone(),
            disabled: self.disabled.clone(),
            highest: self.highest,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LatencyDevice, PortId};

    fn json(config: &LatencyConfig) -> String {
        config.encode().unwrap().to_json().unwrap()
    }

    #[test]
    fn selection_enabled_and_highest_survive_storage() {
        let mut config = LatencyConfig::default();
        assert!(config.active("bluetooth-headset"));
        assert!(config.enabled("bluetooth-headset"));
        config.set_active("usb-speakers", false);
        config.set_enabled("hdmi", false);
        config.highest = true;
        let read = LatencyConfig::decode(&config.encode().unwrap()).unwrap();
        assert_eq!(read, config);
        assert!(!read.active("usb-speakers"));
        assert!(read.enabled("usb-speakers"));
        assert!(!read.enabled("hdmi"));
        assert!(read.active("hdmi"));
        config.set_active("usb-speakers", true);
        config.set_enabled("hdmi", true);
        assert_eq!(
            config,
            LatencyConfig {
                highest: true,
                ..LatencyConfig::default()
            }
        );
    }

    #[test]
    fn storage_omits_empty_sets_and_rejects_other_versions() {
        assert_eq!(json(&LatencyConfig::default()), r#"{"version":2}"#);
        let mut config = LatencyConfig::default();
        config.set_enabled("hdmi", false);
        assert_eq!(json(&config), r#"{"version":2,"disabled":["hdmi"]}"#);
        for old in [r#"{"version":1}"#, r#"{"version":3}"#] {
            assert!(LatencyConfig::decode(&crate::value_from_json(old).unwrap()).is_none());
        }
    }

    #[test]
    fn a_disabled_device_does_not_count_even_while_selected() {
        let mut config = LatencyConfig::default();
        assert!(config.counts("hdmi"));
        config.set_enabled("hdmi", false);
        assert!(config.active("hdmi"));
        assert!(!config.counts("hdmi"));
        config.set_enabled("hdmi", true);
        config.set_active("hdmi", false);
        assert!(!config.counts("hdmi"));
    }

    #[test]
    fn devices_are_listed_once_with_their_state() {
        let device = |name: &str| LatencyDevice {
            name: name.to_owned(),
            description: name.to_uppercase(),
            latency: None,
        };
        let port = |id, devices| PortLatency {
            automatic_delay_ms: 0.0,
            automatic_delay_available: false,
            devices,
            port_id: PortId::new(id),
            device: None,
            reported: true,
            stated: None,
        };
        let ports = [
            port(1, vec![device("usb"), device("hdmi")]),
            port(2, vec![device("hdmi")]),
        ];
        let mut config = LatencyConfig::default();
        config.set_enabled("hdmi", false);
        config.set_active("usb", false);
        let listed = config
            .devices(&ports)
            .into_iter()
            .map(|device| {
                (
                    device.name,
                    device.description,
                    device.enabled,
                    device.active,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            listed,
            [
                ("hdmi".to_owned(), "HDMI".to_owned(), false, true),
                ("usb".to_owned(), "USB".to_owned(), true, false),
            ]
        );
    }
}
