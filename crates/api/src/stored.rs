//! What a stored payload leaves out.

/// Whether a value is the one a payload that never mentioned it would read as.
///
/// Every application-level setting is a JSON envelope read with
/// `#[musli(default)]` on each field, so a key that is not there reads as the
/// value livemix would have used anyway. That makes the other half free: a field
/// that *is* the default has nothing to say, and writing it says it anyway — a
/// stored arrangement full of `"name": ""`, `"hidden": []` and
/// `"maximized": false`, one row per window, where the handful of things
/// somebody actually changed is what the row is for.
///
/// **A skipped field must be defaulted on the way back in, and to the same
/// value.** `#[musli(skip_encoding_if = is_default)]` and `#[musli(default)]`
/// are the two halves of that, which is why they are written together on the one
/// field. Where a field's default is not
/// `Default::default()` (a flag that ships on rather than off), the predicate
/// has to say so itself, beside the `#[musli(default = …)]` that answers it.
///
/// One predicate rather than `Option::is_none`, `Vec::is_empty`,
/// `std::ops::Not::not` and a closure per enum: those are four ways of asking
/// the same question, and a field spelled with the wrong one of them is a field
/// that quietly goes on being written. It lives here rather than beside the
/// envelopes in the web crate because three of them are here — the settings the
/// server acts on as well as draws — and two copies of the one predicate is the
/// very thing having one is for.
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
    ///
    /// The trip is the point. A value goes to its column as JSON
    /// ([`ValueExt::to_json`]) and comes back through [`value_from_json`], and
    /// **that leg is not lossless**: an externally tagged enum — `{"strip": {…}}`
    /// — nests its payload into an inner object that does not decode back.
    ///
    /// Stopping at [`crate::value_of`] hides it completely, because a `Value`
    /// round-trip succeeds for shapes the column destroys. That is not
    /// hypothetical and it is why this exists: `MidiMapping` had a test called
    /// `a_mapping_round_trips_through_its_row` which passed through `Value` for
    /// the entire period during which **every mapping anybody made was silently
    /// dropped on restart**. The test proved the half that was never in doubt.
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
    ///
    /// One case per type with a `decode(&Value)`/`encode()` pair in this crate.
    /// **A new persisted type belongs here**, and the cost of forgetting is not
    /// a failing test — it is a setting that silently never comes back, which
    /// looks exactly like a setting nobody set.
    ///
    /// Each sample deliberately sets the fields that carry an *enum or a nested
    /// type*, since those are the shapes that break; a sample left at its
    /// default encodes to an empty envelope and would pass no matter what.
    #[test]
    fn every_persisted_type_survives_its_column() {
        use crate::*;

        survives_a_column(
            "MidiMapping",
            MidiMapping {
                device: MidiDeviceId::new(0x1f),
                control: ControlAddress::Strip(
                    ControlStrip::Port(Direction::Input, PortId::new(12)),
                    StripControl::Gain,
                ),
                trigger: midi_mapping::Trigger {
                    channel: 2,
                    controller: 7,
                    note: false,
                },
                mode: MidiMode::Absolute,
                takeover: Takeover::Pickup,
            },
            MidiMapping::encode,
            MidiMapping::decode,
        );

        survives_a_column(
            "MidiDevice",
            MidiDevice {
                rule: Rule::parse("node.name = \"Launchkey\"").unwrap(),
                name: Some("Keys".to_owned()),
                role: MidiRole::Surface,
                feedback: true,
                advertise: true,
                // Set, because `skip_encoding_if` means a `false` is not
                // written at all — a sample left at the default would round-trip
                // an absent field and prove nothing about this one.
                gone: true,
            },
            MidiDevice::encode,
            MidiDevice::decode,
        );

        survives_a_column(
            "GraphConfig",
            GraphConfig {
                quantum: Some(256),
                rate: Some(48_000),
                enforce: true,
                realtime: Some(true),
                backend: Some(AudioBackendKind::PipeWire),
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
            },
            ServerConfig::encode,
            ServerConfig::decode,
        );

        survives_a_column(
            "TracksConfig",
            TracksConfig {
                directory: Some("/takes".into()),
                zoom_focus: ZoomFocus::Pointer,
                snap: true,
                grid: Some(0.25),
                tempo: Some(tracks_config::Tempo {
                    bpm: 128.0,
                    beats: 7,
                    unit: 8,
                }),
                return_on_stop: true,
                head_width: Some(9),
            },
            TracksConfig::encode,
            TracksConfig::decode,
        );

        survives_a_column(
            "SoloConfig",
            SoloConfig {
                insertion: Insertion::default(),
                mode: SoloMode::default(),
                ignores_mute: true,
                dim_db: -13.5,
                exclusive: true,
                level_db: -3.5,
            },
            SoloConfig::encode,
            SoloConfig::decode,
        );

        survives_a_column(
            "Subscription",
            Subscription {
                local: MidiDeviceId::new(0x2f),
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

        // **A polarity mapping, which was broken a whole level deeper than the
        // rest.** `StripControl` is internally tagged and `Polarity(u8)` is a
        // *tuple* variant, so its payload is written under the numeric key `0`
        // beside the `"type"` tag — `{"type":"polarity",0:0}` — and that does
        // not read back through `musli::value` **at all**, with no JSON in the
        // picture. A polarity mapping therefore never existed even in memory:
        // learning one appeared to work, `encode` succeeded, `decode` returned
        // nothing and the row was dropped on the spot.
        //
        // Storing the address as text fixes that for the same reason it fixes
        // the restart bug, and this case is what holds it fixed.
        survives_a_column(
            "MidiMapping (polarity)",
            MidiMapping {
                device: MidiDeviceId::new(0x1f),
                control: ControlAddress::Strip(
                    ControlStrip::Port(Direction::Input, PortId::new(12)),
                    StripControl::Polarity(1),
                ),
                trigger: midi_mapping::Trigger::default(),
                mode: MidiMode::Absolute,
                takeover: Takeover::Pickup,
            },
            MidiMapping::encode,
            MidiMapping::decode,
        );
    }
}
