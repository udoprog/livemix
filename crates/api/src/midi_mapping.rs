//! One mapping: a message from a control port, and the control it moves.

use crate::{
    ConfigField, ConfigKey, ConfigScope, ControlAddress, ControllerId, McuControl, MidiBindingId,
    MidiMode, MidiRange, Takeover, Value, ValueExt, is_default,
};
use musli::{Decode, Encode};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing: a mapping livemix has half-understood is a knob moving something
/// nobody pointed it at.
const VERSION: u32 = 5;

/// Which message a mapping listens for.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub struct Trigger {
    #[musli(default, skip_encoding_if = is_default)]
    pub channel: u8,
    #[musli(default, skip_encoding_if = is_default)]
    pub controller: u8,
    #[musli(default, skip_encoding_if = is_default)]
    pub note: bool,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub mcu: Option<McuControl>,
    #[musli(default, skip_encoding_if = is_default)]
    pub raw: bool,
}

impl Trigger {
    /// The MCU control this listens for, or `None` where it listens raw.
    #[inline]
    pub fn mcu(&self) -> Option<McuControl> {
        self.mcu.filter(|_| !self.raw)
    }

    /// Whether one raw MIDI 1.0 message is the one this listens for, and what
    /// value it carries.
    pub fn matches(&self, data: &[u8]) -> Option<i32> {
        if let Some(mcu) = self.mcu() {
            return mcu.matches(data);
        }

        let [status, a, b, ..] = data else {
            return None;
        };

        if status & 0x0f != self.channel {
            return None;
        }

        match (status & 0xf0, self.note) {
            (0xb0, false) if *a == self.controller => Some(i32::from(*b)),
            (0x90, true) if *a == self.controller => Some(i32::from(*b)),
            (0x80, true) if *a == self.controller => Some(0),
            _ => None,
        }
    }
}

/// JSON envelope for [`MidiMapping`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored<'de> {
    version: u32,
    controller: Option<&'de str>,
    control: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    trigger: Trigger,
    #[musli(default, skip_encoding_if = is_default)]
    mode: MidiMode,
    #[musli(default, skip_encoding_if = is_default)]
    takeover: Takeover,
    #[musli(default, skip_encoding_if = Option::is_none)]
    range: Option<MidiRange>,
    enabled: bool,
}

/// One mapping, as the model holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiMapping {
    pub controller: ControllerId,
    pub control: ControlAddress,
    pub trigger: Trigger,
    pub mode: MidiMode,
    pub takeover: Takeover,
    pub range: Option<MidiRange>,
    pub enabled: bool,
}

impl MidiMapping {
    /// The span this mapping sweeps of a control whose whole travel is `span`.
    #[inline]
    pub fn span_within(&self, span: (i32, i32)) -> (i32, i32) {
        match self.range {
            Some(range) => range.within(span),
            None => span,
        }
    }

    /// Global, for the reason a device is: which knob moves which fader is a
    /// fact about the desk rather than about who is looking at it.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one mapping is stored under: `midi-binding[0x1f]`.
    pub fn key(id: MidiBindingId) -> ConfigKey {
        ConfigKey::field(ConfigField::MidiBinding).with_id(id.into())
    }

    /// Which mapping a key names, if it names one.
    pub fn id_of(key: &ConfigKey) -> Option<MidiBindingId> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::MidiBinding),
                crate::ConfigSegment::Id(id),
            ] => Some((*id).into()),
            _ => None,
        }
    }

    /// Read one back.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            controller: stored.controller?.parse().ok()?,
            control: stored.control?.parse().ok()?,
            trigger: stored.trigger,
            mode: stored.mode,
            takeover: stored.takeover,
            range: stored.range,
            enabled: stored.enabled,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        let controller = self.controller.to_string();
        let control = self.control.to_string();

        crate::value_of(&Stored {
            version: VERSION,
            controller: Some(controller.as_str()),
            control: Some(control.as_str()),
            trigger: self.trigger,
            mode: self.mode,
            takeover: self.takeover,
            range: self.range,
            enabled: self.enabled,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ControlStrip, Direction, PortId, StripControl};

    fn mapping() -> MidiMapping {
        MidiMapping {
            controller: ControllerId::new(0x1f),
            control: ControlAddress::Strip {
                strip: ControlStrip::Port {
                    direction: Direction::Input,
                    port: PortId::new(12),
                },
                control: StripControl::Gain,
            },
            trigger: Trigger {
                channel: 2,
                controller: 7,
                note: false,
                mcu: None,
                raw: false,
            },
            mode: MidiMode::Absolute,
            takeover: Takeover::Pickup,
            range: Some(MidiRange {
                low: 200,
                high: 800,
            }),
            enabled: false,
        }
    }

    /// A mapping survives being written down and read back, address and all.
    #[test]
    fn a_mapping_round_trips_through_its_row() {
        let value = mapping().encode().unwrap();
        assert_eq!(MidiMapping::decode(&value), Some(mapping()));
    }

    #[test]
    fn mappings_from_before_solo_safe_removal_are_dropped_whole() {
        let value = mapping().encode().unwrap();
        assert_eq!(MidiMapping::decode(&value), Some(mapping()));
        let mut stored: Stored<'_> = value.decode().unwrap();
        stored.version = 4;
        assert_eq!(
            MidiMapping::decode(&crate::value_of(&stored).unwrap()),
            None
        );
    }

    /// **A mapping that has lost either half is not a mapping.** One with no
    /// controller would listen to every knob on the machine; one with no
    /// control would move nothing. Both read as nothing rather than as half a
    /// row.
    #[test]
    fn a_mapping_missing_either_half_is_dropped() {
        let address = ControlAddress::Strip {
            strip: ControlStrip::Port {
                direction: Direction::Input,
                port: PortId::new(12),
            },
            control: StripControl::Gain,
        }
        .to_string();

        for (controller, control) in [(None, Some(address.as_str())), (Some("31"), None)] {
            let value = crate::value_of(&Stored {
                version: VERSION,
                controller,
                control,
                trigger: Trigger::default(),
                mode: MidiMode::default(),
                takeover: Takeover::default(),
                range: None,
                enabled: true,
            })
            .unwrap();

            assert_eq!(MidiMapping::decode(&value), None);
        }
    }

    /// **A controller message is matched on its channel and its number**, and
    /// nothing else is. A desk with a clock running sees twenty-four messages a
    /// **A trigger holds both halves and `raw` says which answers.**
    #[test]
    fn a_trigger_keeps_the_half_it_is_not_listening_with() {
        let both = Trigger {
            channel: 2,
            controller: 7,
            note: false,
            mcu: Some(McuControl {
                kind: crate::McuKind::Fader,
                strip: 3,
            }),
            raw: false,
        };

        assert_eq!(both.mcu(), both.mcu);
        assert!(both.matches(&[0xe3, 0x00, 0x40]).is_some(), "the fader");
        assert!(both.matches(&[0xb2, 7, 64]).is_none(), "not the controller");

        let raw = Trigger { raw: true, ..both };

        assert_eq!(raw.mcu(), None, "raw does not listen with the MCU half");
        assert_eq!(raw.mcu, both.mcu, "but it still remembers it");
        assert!(raw.matches(&[0xb2, 7, 64]).is_some(), "the controller");
        assert!(raw.matches(&[0xe3, 0x00, 0x40]).is_none(), "not the fader");

        assert_eq!(Trigger { raw: false, ..raw }, both);
    }

    /// **A mapping written before `raw` existed still means what it meant.**
    /// An MCU control present and nothing said about `raw` is an MCU trigger,
    /// which is what `mcu.is_some()` alone used to decide.
    #[test]
    fn a_trigger_stored_without_the_flag_reads_as_it_did() {
        let stored = Trigger {
            mcu: Some(McuControl {
                kind: crate::McuKind::Fader,
                strip: 3,
            }),
            ..Trigger::default()
        };

        assert!(!stored.raw, "the flag defaults to what it always meant");
        assert_eq!(stored.mcu(), stored.mcu);
    }

    /// beat, and a mapping that answered one of those would be a fader that
    /// moves in time with the music.
    #[test]
    fn only_the_message_it_listens_for_matches() {
        let trigger = Trigger {
            channel: 2,
            controller: 7,
            note: false,
            mcu: None,
            raw: false,
        };

        assert_eq!(trigger.matches(&[0xb2, 7, 64]), Some(64));

        assert_eq!(trigger.matches(&[0xb3, 7, 64]), None);
        assert_eq!(trigger.matches(&[0xb2, 8, 64]), None);
        assert_eq!(trigger.matches(&[0x92, 7, 64]), None);
        assert_eq!(trigger.matches(&[0xf8]), None);
        assert_eq!(trigger.matches(&[0xb2, 7]), None);
    }

    /// **A pad is a button.** It sends a note rather than a controller, so a
    /// mapping listening for one takes the velocity as its value and reads the
    /// note-off as the release — which is exactly what a controller's zero is.
    #[test]
    fn a_pad_sends_a_note_and_is_still_a_button() {
        let trigger = Trigger {
            channel: 0,
            controller: 36,
            note: true,
            mcu: None,
            raw: false,
        };

        assert_eq!(trigger.matches(&[0x90, 36, 100]), Some(100));
        assert_eq!(trigger.matches(&[0x80, 36, 64]), Some(0), "the release");

        assert_eq!(trigger.matches(&[0xb0, 36, 100]), None);
        assert_eq!(trigger.matches(&[0x90, 37, 100]), None);
    }
}
