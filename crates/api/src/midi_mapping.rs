//! One mapping: a message from a device, and the control it moves.
//!
//! # Why this is a stored setting and not a table
//!
//! The plan for this said a table of its own with a keyed table beside it, by
//! analogy with the strips. That analogy is the wrong one. A strip is a model
//! object the audio thread holds, with a lifecycle and routes into it; a mapping
//! is a *setting* — a row somebody wrote, that the server reads and acts on, and
//! that nothing on the realtime path ever sees.
//!
//! The closer precedent is [`crate::MidiDevice`], which is the other half of
//! this feature and went into the keyed `config` table one item earlier. Using
//! that same mechanism costs no migration, no `Op`, no endpoints and no
//! `ClientEvent` variants, rides the config broadcast every browser already
//! watches, and — the real argument — puts both halves of "what this desk does
//! with MIDI" in one place rather than two.
//!
//! # The address is a token
//!
//! Not columns, and not a second encoding. It is one string that round-trips, it
//! is the same string the context menu copies and the DOM carries, and a mapping
//! whose token this build cannot read is dropped on load rather than taking the
//! rest of them with it — the reading [`ControlAddress::from_token`] already
//! documents.

use crate::{
    ConfigField, ConfigKey, ConfigScope, ControlAddress, MidiBindingId, MidiDeviceId, MidiMode,
    Takeover, Value, ValueExt, is_default,
};
use musli::{Decode, Encode};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing: a mapping livemix has half-understood is a knob moving something
/// nobody pointed it at.
const VERSION: u32 = 1;

/// Which message a mapping listens for.
///
/// A controller message is a channel, a controller number and a value. The first
/// two are what identifies it and the third is what it says, so those are what a
/// mapping matches on.
///
/// **Note messages are matched here too**, with the note number standing where a
/// controller number would: a pad on a control surface sends a note, and it is a
/// button as much as any button is. What tells them apart is [`Trigger::note`].
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[musli(Text, name_all = "kebab-case")]
pub struct Trigger {
    /// The MIDI channel, 0-15.
    #[musli(default, skip_encoding_if = is_default)]
    pub channel: u8,
    /// The controller number, or the note number where [`Trigger::note`] is set.
    #[musli(default, skip_encoding_if = is_default)]
    pub controller: u8,
    /// Whether this listens for a note rather than a controller.
    #[musli(default, skip_encoding_if = is_default)]
    pub note: bool,
}

impl Trigger {
    /// Whether one raw MIDI 1.0 message is the one this listens for, and what
    /// value it carries.
    ///
    /// `None` for anything else, which is nearly everything: a desk with a
    /// clock running sees twenty-four messages a beat that no mapping wants.
    pub fn matches(&self, data: &[u8]) -> Option<i32> {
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
    /// Which named device this listens to. A mapping naming a device that has
    /// been removed is dropped at load: what it listened to is gone, and a
    /// mapping that listened to *anything* would be every knob on the machine
    /// moving the mix.
    device: Option<&'de str>,
    /// The control it moves, as its token.
    control: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    trigger: Trigger,
    #[musli(default, skip_encoding_if = is_default)]
    mode: MidiMode,
    #[musli(default, skip_encoding_if = is_default)]
    takeover: Takeover,
}

/// One mapping, as the model holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiMapping {
    pub device: MidiDeviceId,
    pub control: ControlAddress,
    pub trigger: Trigger,
    pub mode: MidiMode,
    pub takeover: Takeover,
}

impl MidiMapping {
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
    ///
    /// `keys` interns a plugin parameter name; see
    /// [`ControlAddress::from_token`]. The server has no descriptor tables and
    /// passes one that answers `None`, so a mapping onto a plugin parameter does
    /// not load there — which is honest, since it could not act on one either.
    pub fn decode(value: &Value, keys: impl Fn(&str) -> Option<&'static str>) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        let device = stored.device?.parse().ok()?;
        let control = ControlAddress::from_token(stored.control?, keys)?;

        Some(Self {
            device,
            control,
            trigger: stored.trigger,
            mode: stored.mode,
            takeover: stored.takeover,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        let device = self.device.to_string();
        let control = self.control.to_token();

        crate::value_of(&Stored {
            version: VERSION,
            device: Some(device.as_str()),
            control: Some(control.as_str()),
            trigger: self.trigger,
            mode: self.mode,
            takeover: self.takeover,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ControlTarget, PortId, StripControl};

    fn no_keys(_: &str) -> Option<&'static str> {
        None
    }

    fn mapping() -> MidiMapping {
        MidiMapping {
            device: MidiDeviceId::new(0x1f),
            control: ControlAddress::Strip(
                ControlTarget::Port {
                    id: PortId::new(12),
                },
                StripControl::Gain,
            ),
            trigger: Trigger {
                channel: 2,
                controller: 7,
                note: false,
            },
            mode: MidiMode::Absolute,
            takeover: Takeover::Pickup,
        }
    }

    /// A mapping survives being written down and read back, address and all.
    #[test]
    fn a_mapping_round_trips_through_its_row() {
        let value = mapping().encode().unwrap();
        assert_eq!(MidiMapping::decode(&value, no_keys), Some(mapping()));
    }

    /// **A mapping that has lost either half is not a mapping.** One with no
    /// device would listen to every knob on the machine; one with no control
    /// would move nothing. Both read as nothing rather than as half a row.
    #[test]
    fn a_mapping_missing_either_half_is_dropped() {
        for (device, control) in [(None, Some("p:12/gain")), (Some("31"), None)] {
            let value = crate::value_of(&Stored {
                version: VERSION,
                device,
                control,
                trigger: Trigger::default(),
                mode: MidiMode::default(),
                takeover: Takeover::default(),
            })
            .unwrap();

            assert_eq!(MidiMapping::decode(&value, no_keys), None);
        }
    }

    /// **A controller message is matched on its channel and its number**, and
    /// nothing else is. A desk with a clock running sees twenty-four messages a
    /// beat, and a mapping that answered one of those would be a fader that
    /// moves in time with the music.
    #[test]
    fn only_the_message_it_listens_for_matches() {
        let trigger = Trigger {
            channel: 2,
            controller: 7,
            note: false,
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
        };

        assert_eq!(trigger.matches(&[0x90, 36, 100]), Some(100));
        assert_eq!(trigger.matches(&[0x80, 36, 64]), Some(0), "the release");

        // A controller of the same number is not this.
        assert_eq!(trigger.matches(&[0xb0, 36, 100]), None);
        // Nor is a different pad.
        assert_eq!(trigger.matches(&[0x90, 37, 100]), None);
    }
}
