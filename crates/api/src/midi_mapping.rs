//! One mapping: a message from a control port, and the control it moves.
//!
//! The controller is the namespace: a port may be joined to several controllers,
//! each reading what crosses it in its own protocol, so the port alone cannot say
//! how a mapping should be read. It is also what a message is by the time anything
//! acts on it — a port is where it arrived, and the controller is who read it.
//!
//! A stored setting rather than a table. A strip is a model object the audio
//! thread holds; a mapping is a row somebody wrote that nothing on the realtime
//! path ever sees. The closer precedent is [`crate::Controller`], which goes into
//! the keyed `config` table the same way, and using it puts both halves of what
//! this desk does with MIDI in one place.
//!
//! The address is stored as its text, which is not a preference: a config value is
//! written as JSON, and an externally tagged enum — `{"strip": {…}}` — nests its
//! payload into an inner object that does not decode back, so every mapping was
//! read as unparseable and dropped at every load. Measured across all three
//! shapes:
//!
//! | | through `musli::value` | through JSON |
//! |---|---|---|
//! | externally tagged, any payload | yes | **no** |
//! | internally tagged, **named** fields | yes | yes |
//! | internally tagged, **tuple** payload | **no** | no |
//!
//! The third row is a second bug the same fix closes:
//! [`crate::StripControl::Polarity`] is an internally tagged tuple variant, so its
//! payload goes under the numeric key `0` and does not read back through
//! `musli::value` at all. Both are held by the round-trip guard in
//! [`crate::stored`].
//!
//! Text rather than re-tagging the enum, though re-tagging is now known to work:
//! [`ControlAddress`] and [`crate::ControlStrip`] are constructed and matched in
//! about 163 places. Text is the house style here anyway — a stored surface cell
//! already holds an address as this exact text.

use crate::{
    ConfigField, ConfigKey, ConfigScope, ControlAddress, ControllerId, McuControl, MidiBindingId,
    MidiMode, MidiRange, Takeover, Value, ValueExt, is_default,
};
use musli::{Decode, Encode};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing: a mapping livemix has half-understood is a knob moving something
/// nobody pointed it at.
///
/// Adding an optional field is not incompatible and does not bump this. A row
/// written before `range` existed decodes with no range, which is the whole
/// travel - exactly what it meant when it was written. This desk has cost its
/// user their mappings three times, so a version is spent only where a row
/// genuinely cannot be read.
const VERSION: u32 = 3;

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
    /// **Read the raw half even though an MCU control is remembered.**
    ///
    /// A trigger is raw or it is MCU and the two describe different messages, so
    /// something has to say which is in force. That used to be `mcu.is_some()`
    /// alone, which meant switching a mapping from MCU to raw had to *throw the
    /// MCU control away* -- and there was no way to switch at all, so a mapping
    /// learned from an MCU surface was stuck in MCU for good.
    ///
    /// With this, both halves are kept and the switch only moves which one
    /// answers. Default `false`, so a row written before it existed means what
    /// it always meant: an MCU control present is an MCU trigger.
    #[musli(default, skip_encoding_if = is_default)]
    pub raw: bool,
}

impl Trigger {
    /// The MCU control this listens for, or `None` where it listens raw.
    ///
    /// **Not the same question as `mcu.is_some()`**, which asks only whether one
    /// is *remembered*; see [`Trigger::raw`].
    #[inline]
    pub fn mcu(&self) -> Option<McuControl> {
        self.mcu.filter(|_| !self.raw)
    }

    /// Whether one raw MIDI 1.0 message is the one this listens for, and what
    /// value it carries.
    pub fn matches(&self, data: &[u8]) -> Option<i32> {
        // The named control first and on its own, because it is not a
        // narrowing of the raw match below it: an MCU fader is a pitch bend,
        // which the raw arm does not read at all.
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
            // A controller message says which controller and then its value.
            (0xb0, false) if *a == self.controller => Some(i32::from(*b)),
            // A note-on says which note and how hard. A pad is a button, so its
            // velocity is the value — and a note-*off* is the release, which
            // reads as zero for the reason a controller's zero does.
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
    /// Stored inverted, so a row written before this existed reads as a mapping
    /// that works. The alternative is every mapping on every desk going silent
    /// on the build that added the switch.
    #[musli(default, skip_encoding_if = is_default)]
    muted: bool,
}

/// One mapping, as the model holds it.
///
/// `range` is how much of the control's travel this mapping reaches, and `None`
/// is the whole of it. It is an option rather than a range initialised to the
/// span because the span is not known where a mapping is *stored*: what a plugin
/// parameter's travel is comes off its descriptor, and the descriptor tables are
/// the browser's. So "no answer" has to survive a round trip, and it means the
/// same thing wherever it is read.
///
/// `enabled` is a mapping switched off without being forgotten. Mapping a
/// surface is a manual read and numbers typed, and the reason to stop one
/// answering is usually that it is fighting another one -- which is a thing to
/// try, not a thing to commit to by deleting the work.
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
            // An address this build cannot parse drops the mapping, which is the
            // same forgiveness the version above gives: a half-understood
            // mapping is a knob moving something nobody pointed it at.
            control: stored.control?.parse().ok()?,
            trigger: stored.trigger,
            mode: stored.mode,
            takeover: stored.takeover,
            range: stored.range,
            enabled: !stored.muted,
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
            muted: !self.enabled,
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
                muted: false,
            })
            .unwrap();

            assert_eq!(MidiMapping::decode(&value), None);
        }
    }

    /// **A controller message is matched on its channel and its number**, and
    /// nothing else is. A desk with a clock running sees twenty-four messages a
    /// **A trigger holds both halves and `raw` says which answers.**
    ///
    /// A mapping learned from an MCU surface used to be stuck in MCU: the only
    /// thing saying which vocabulary was in force was whether an MCU control was
    /// present, so putting one back to raw meant throwing that control away --
    /// and nothing offered to. Flipping it now moves which half answers and
    /// keeps the other, so flipping to look and flipping back loses nothing.
    #[test]
    fn a_trigger_keeps_the_half_it_is_not_listening_with() {
        // Both halves set: an MCU fader on strip three, and a raw controller 7
        // on channel 2. They name different messages on purpose.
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

        // As MCU it hears the fader and not the controller.
        assert_eq!(both.mcu(), both.mcu);
        assert!(both.matches(&[0xe3, 0x00, 0x40]).is_some(), "the fader");
        assert!(both.matches(&[0xb2, 7, 64]).is_none(), "not the controller");

        // Flipped, it hears the controller and not the fader -- and the MCU
        // control is still there to flip back to.
        let raw = Trigger { raw: true, ..both };

        assert_eq!(raw.mcu(), None, "raw does not listen with the MCU half");
        assert_eq!(raw.mcu, both.mcu, "but it still remembers it");
        assert!(raw.matches(&[0xb2, 7, 64]).is_some(), "the controller");
        assert!(raw.matches(&[0xe3, 0x00, 0x40]).is_none(), "not the fader");

        // And back again, unchanged.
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

        // The one it wants: channel 2, controller 7, value 64.
        assert_eq!(trigger.matches(&[0xb2, 7, 64]), Some(64));

        // Right controller, wrong channel.
        assert_eq!(trigger.matches(&[0xb3, 7, 64]), None);
        // Right channel, wrong controller.
        assert_eq!(trigger.matches(&[0xb2, 8, 64]), None);
        // A note on the same channel and number, which this is not listening for.
        assert_eq!(trigger.matches(&[0x92, 7, 64]), None);
        // A clock tick, which carries no channel at all.
        assert_eq!(trigger.matches(&[0xf8]), None);
        // And a message too short to be what its status claims.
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

        // A controller of the same number is not this.
        assert_eq!(trigger.matches(&[0xb0, 36, 100]), None);
        // Nor is a different pad.
        assert_eq!(trigger.matches(&[0x90, 37, 100]), None);
    }
}
