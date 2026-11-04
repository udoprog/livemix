//! What a stored payload leaves out.

/// Whether a value is the one a payload that never mentioned it would read as.
pub fn is_default<T>(value: &T) -> bool
where
    T: Default + PartialEq,
{
    *value == T::default()
}

#[cfg(test)]
mod tests {
    use core::fmt::Debug;

    use crate::{Value, ValueExt, value_from_json};

    /// **One stored type, through the trip its column actually makes.**
    fn survives_a_column<T>(
        what: &str,
        original: T,
        encode: impl Fn(&T) -> Option<Value>,
        decode: impl Fn(&Value) -> Option<T>,
    ) where
        T: Debug + PartialEq,
    {
        let value = encode(&original).unwrap_or_else(|| panic!("{what} did not encode at all"));

        assert_eq!(
            decode(&value).as_ref(),
            Some(&original),
            "{what} does not survive `musli::value` — this is the easy half"
        );

        let json = value
            .to_json()
            .unwrap_or_else(|| panic!("{what} has no JSON, so its column cannot hold it"));

        let back = value_from_json(&json)
            .unwrap_or_else(|| panic!("{what} did not read back as a value at all: {json}"));

        assert_eq!(
            decode(&back).as_ref(),
            Some(&original),
            "{what} does not survive its own column, so every row of it is \
             dropped at load. JSON was: {json}"
        );
    }

    /// **Every persisted type survives the column it is stored in.**
    #[test]
    fn every_persisted_type_survives_its_column() {
        use crate::*;

        survives_a_column(
            "MidiMapping",
            MidiMapping {
                controller: ControllerId::new(0x1f),
                control: ControlAddress::Strip {
                    strip: ControlStrip::Port {
                        direction: Direction::Input,
                        port: PortId::new(12),
                    },
                    control: StripControl::Gain,
                },
                trigger: midi_mapping::Trigger {
                    channel: 2,
                    controller: 7,
                    note: false,
                    mcu: None,
                    raw: false,
                },
                mode: MidiMode::Absolute,
                takeover: Takeover::Pickup,
                range: None,
                enabled: true,
            },
            MidiMapping::encode,
            MidiMapping::decode,
        );

        survives_a_column(
            "MidiMapping (range)",
            MidiMapping {
                controller: ControllerId::new(0x1f),
                control: ControlAddress::Strip {
                    strip: ControlStrip::Port {
                        direction: Direction::Input,
                        port: PortId::new(12),
                    },
                    control: StripControl::Gain,
                },
                trigger: midi_mapping::Trigger::default(),
                mode: MidiMode::Absolute,
                takeover: Takeover::Pickup,
                range: Some(MidiRange {
                    low: 250,
                    high: 750,
                }),
                enabled: false,
            },
            MidiMapping::encode,
            MidiMapping::decode,
        );

        survives_a_column(
            "Node",
            Node {
                node: "alsa_input.pci-0000_00_1f.3.analog-stereo".to_owned(),
                name: Some("Focusrite".to_owned()),
                color: Color::new(0x4a, 0x7f, 0xb8, 0xff),
                text_color: Color::new(0x10, 0x14, 0x18, 0xff),
            },
            Node::encode,
            Node::decode,
        );

        survives_a_column(
            "Controller",
            Controller {
                name: Some("Minilab".to_owned()),
                color: Color::new(0x20, 0x80, 0xc0, 0xff),
                text_color: Color::new(0xff, 0xff, 0xff, 0xff),
                order: 3,
                advertise: true,
                protocol: MidiProtocol::Mcu,
                feedback: true,
            },
            Controller::encode,
            Controller::decode,
        );

        survives_a_column(
            "GraphConfig",
            GraphConfig {
                quantum: Some(256),
                rate: Some(48_000),
                enforce: true,
                realtime: Some(true),
                backend: Some(AudioBackendKind::PipeWire),
                latency_compensation: None,
                async_outputs: true,
            },
            GraphConfig::encode,
            GraphConfig::decode,
        );

        survives_a_column(
            "ServerConfig",
            ServerConfig {
                bind: Some(Bind {
                    host: "0.0.0.0".to_owned(),
                    port: 8140,
                }),
                satellite: true,
                level: Some(LogLevel::Debug),
                http_api: true,
            },
            ServerConfig::encode,
            ServerConfig::decode,
        );

        survives_a_column(
            "TracksConfig",
            TracksConfig {
                directory: Some("/takes".into()),
                peaks_directory: Some("/peaks".into()),
                zoom_focus: ZoomFocus::Pointer,
                snap: true,
                grid: Some(0.25),
                tempo: Some(tracks_config::Tempo {
                    bpm: 128.0,
                    beats: 7,
                    unit: 8,
                }),
                quantize_note: Some(tracks_config::NoteValue {
                    division: 16,
                    triplet: true,
                }),
                quantize_grid: Some(0.05),
                return_on_stop: true,
                head_width: Some(9),
                editor_split: Some(0.6),
                take_format: tracks_config::TakeFormat::FlacAfterStop,
            },
            TracksConfig::encode,
            TracksConfig::decode,
        );

        survives_a_column(
            "SoloConfig",
            SoloConfig {
                insertion: Insertion::PostFaderEffects,
                exclusive: true,
                level_db: -3.5,
                sum: true,
                duck_db: -9.0,
            },
            SoloConfig::encode,
            SoloConfig::decode,
        );

        survives_a_column(
            "Subscription",
            Subscription {
                local: ControllerId::new(0x2f),
                driving: true,
            },
            Subscription::encode,
            Subscription::decode,
        );

        survives_a_column(
            "Peer",
            Peer {
                address: Bind {
                    host: "desk.local".to_owned(),
                    port: 9000,
                },
                key: "a-key".to_owned(),
                name: Some("The other desk".to_owned()),
            },
            Peer::encode,
            Peer::decode,
        );

        survives_a_column(
            "PeerConfig",
            PeerConfig {
                key: Some("a-key".to_owned()),
                name: Some("This desk".to_owned()),
                datagrams: Some(3),
                datagram_host: Some("0.0.0.0".to_owned()),
                jitter: 12,
                machine: Some(MachineId::new(0x3f)),
            },
            PeerConfig::encode,
            PeerConfig::decode,
        );

        survives_a_column(
            "TutorialConfig",
            TutorialConfig::default(),
            TutorialConfig::encode,
            TutorialConfig::decode,
        );

        survives_a_column(
            "DevicePeriods",
            DevicePeriods::default(),
            DevicePeriods::encode,
            DevicePeriods::decode,
        );

        survives_a_column(
            "MidiMapping (polarity)",
            MidiMapping {
                controller: ControllerId::new(0x1f),
                control: ControlAddress::Strip {
                    strip: ControlStrip::Port {
                        direction: Direction::Input,
                        port: PortId::new(12),
                    },
                    control: StripControl::Polarity { channel: 1 },
                },
                trigger: midi_mapping::Trigger::default(),
                mode: MidiMode::Absolute,
                takeover: Takeover::Pickup,
                range: None,
                enabled: true,
            },
            MidiMapping::encode,
            MidiMapping::decode,
        );
    }

    /// **The shape a re-tagged `ControlAddress` would have, measured before
    /// anything is refactored into it.**
    #[test]
    fn an_internal_tag_survives_nesting_two_more_inside_it() {
        use crate::{BusId, Direction, GlobalControl, PortId};
        use musli::{Decode, Encode};

        #[derive(Debug, PartialEq, Encode, Decode)]
        #[musli(Text, tag = "type", name_all = "kebab-case")]
        enum Strip {
            Port { direction: Direction, id: PortId },
            Send { bus: BusId, port: PortId },
        }

        #[derive(Debug, PartialEq, Encode, Decode)]
        #[musli(Text, tag = "type", name_all = "kebab-case")]
        enum Control {
            Gain,
            Polarity { channel: usize },
        }

        #[derive(Debug, PartialEq, Encode, Decode)]
        #[musli(Text, tag = "type", name_all = "kebab-case")]
        enum Address {
            Strip { strip: Strip, control: Control },
            Global { control: GlobalControl },
        }

        fn survives(what: &str, original: Address) {
            survives_a_column(
                what,
                original,
                |value| crate::value_of(value),
                |value| value.decode(),
            );
        }

        survives(
            "Address::Strip with a unit control",
            Address::Strip {
                strip: Strip::Port {
                    direction: Direction::Input,
                    id: PortId::new(12),
                },
                control: Control::Gain,
            },
        );

        survives(
            "Address::Strip with a payload-carrying control",
            Address::Strip {
                strip: Strip::Send {
                    bus: BusId::new(3),
                    port: PortId::new(12),
                },
                control: Control::Polarity { channel: 1 },
            },
        );

        survives(
            "Address::Global",
            Address::Global {
                control: GlobalControl::MidiPanic,
            },
        );
    }

    /// **And the real ones, now that they carry named fields under an internal
    /// tag.**
    #[test]
    fn a_control_address_survives_a_column() {
        use crate::*;

        let cases = [
            (
                "Strip/Port/Gain",
                ControlAddress::Strip {
                    strip: ControlStrip::Port {
                        direction: Direction::Input,
                        port: PortId::new(12),
                    },
                    control: StripControl::Gain,
                },
            ),
            (
                "Strip/Send/Polarity",
                ControlAddress::Strip {
                    strip: ControlStrip::Send {
                        bus: BusId::new(3),
                        port: PortId::new(7),
                    },
                    control: StripControl::Polarity { channel: 1 },
                },
            ),
            (
                "Strip/Dca/Mute",
                ControlAddress::Strip {
                    strip: ControlStrip::Dca { dca: DcaId::new(5) },
                    control: StripControl::Mute,
                },
            ),
            (
                "Param",
                ControlAddress::Param {
                    host: ChainHost::Port { id: PortId::new(2) },
                    plugin: PluginId::new(7),
                    key: "band[0].gain".parse().unwrap(),
                },
            ),
            (
                "Global",
                ControlAddress::Global {
                    control: GlobalControl::MidiPanic,
                },
            ),
        ];

        for (what, address) in cases {
            survives_a_column(
                what,
                address,
                |value| crate::value_of(value),
                |value| value.decode(),
            );
        }
    }
}
