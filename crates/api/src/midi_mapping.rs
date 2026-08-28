//! One mapping: a message from a control port, and the control it moves.
//!
//! # The controller is the namespace, and that is the point of it
//!
//! A mapping named a port for a while, and before that a device. Neither is the
//! unit: a port may be joined to several **controllers** and each reads what
//! crosses it in its own protocol, so the port alone cannot say how a mapping
//! should be read. Naming the controller can — and it is what makes a controller
//! that is part raw and part MCU unambiguous, since the two are different
//! controllers over the same hardware.
//!
//! It is also what a message *is* by the time anything acts on it: a port is
//! where it arrived, and the controller is who read it.
//!
//! # Why this is a stored setting and not a table
//!
//! The plan for this said a table of its own with a keyed table beside it, by
//! analogy with the strips. That analogy is the wrong one. A strip is a model
//! object the audio thread holds, with a lifecycle and routes into it; a mapping
//! is a *setting* — a row somebody wrote, that the server reads and acts on, and
//! that nothing on the realtime path ever sees.
//!
//! The closer precedent is [`crate::Controller`], which is the other half of
//! this feature and goes into the keyed `config` table the same way. Using
//! that same mechanism costs no migration, no `Op`, no endpoints and no
//! `ClientEvent` variants, rides the config broadcast every browser already
//! watches, and — the real argument — puts both halves of "what this desk does
//! with MIDI" in one place rather than two.
//!
//! # The address is stored as its text, and that is not a preference
//!
//! The row held a [`ControlAddress`] directly for a while, "encoded the way
//! everything else in a config row is". **It does not survive being one.** A
//! config value is written to its column as JSON, and an externally tagged enum
//! — `{"strip": {…}}` — nests its payload into an inner object that does not
//! decode back. So every mapping ever written was read as unparseable and
//! dropped, silently, at every load. That is the whole of the report *"MIDI
//! mappings disappear when livemix is restarted"*: not the device identifier,
//! which was the guess, and not a lost row. The row was there and unreadable.
//!
//! Measured rather than reasoned, across all three shapes:
//!
//! | | through `musli::value` | through JSON |
//! |---|---|---|
//! | externally tagged, any payload | yes | **no** |
//! | internally tagged, **named** fields | yes | yes |
//! | internally tagged, **tuple** payload | **no** | no |
//!
//! **The third row is a second, separate bug that this same fix closes.**
//! [`crate::StripControl::Polarity`] is an internally tagged tuple variant, so
//! its payload goes under the numeric key `0` beside the tag and does not read
//! back through `musli::value` at all. A polarity mapping never survived even
//! in memory — learning one appeared to work, encoded fine, decoded to nothing
//! and was dropped on the spot, with no restart involved. Text fixes it for the
//! same reason it fixes the restart, and both are held by the round-trip guard
//! in [`crate::stored`].
//!
//! **Text rather than re-tagging the enum**, though re-tagging is now known to
//! work: [`ControlAddress`] and [`crate::ControlStrip`] are constructed and
//! matched in about 163 places, and that is a wide mechanical change to make
//! under a bug somebody is hitting today. It is worth doing on its own.
//!
//! Text is also the house style here rather than a retreat from one: a stored
//! surface cell already holds an address as this exact text, and
//! [`crate::SoloConfig`]'s row beside this one already stores its enums as
//! strings. What was abandoned earlier was not text — it was *two* hand-written
//! parsers, which drifted. There is one now, and the DOM and the clipboard
//! already rely on it.
//!
//! A mapping this build cannot read is still dropped on load rather than taking
//! the rest of them with it, which is the reading every stored setting here
//! gets.

use crate::{
    ConfigField, ConfigKey, ConfigScope, ControlAddress, ControllerId, McuControl, MidiBindingId,
    MidiMode, Takeover, Value, ValueExt, is_default,
};
use musli::{Decode, Encode};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing: a mapping livemix has half-understood is a knob moving something
/// nobody pointed it at.
///
/// **Three, because a mapping names a controller now rather than a port.** A
/// port may be joined to several controllers and each reads it its own way, so the
/// port alone no longer says how a mapping should be read — and there is
/// nothing to turn an old row into, since the controller a port belongs to is a
/// thing somebody makes. The rows read as nothing and the mappings are made
/// again, which is the reading an unrecognized row already gets everywhere else
/// here.
const VERSION: u32 = 3;

/// Which message a mapping listens for.
///
/// A controller message is a channel, a controller number and a value. The first
/// two are what identifies it and the third is what it says, so those are what a
/// mapping matches on.
///
/// **Note messages are matched here too**, with the note number standing where a
/// controller number would: a pad on a controller sends a note, and it is a
/// button as much as any button is. What tells them apart is [`Trigger::note`].
///
/// **A named MCU control is the other kind of trigger**, and it is a field
/// rather than a second type because everything downstream of a match is the
/// same either way: a value arrives and a control moves. What it cannot be is a
/// channel and a number — see [`McuControl`], where the fader that is fourteen
/// bits of pitch bend is the argument.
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
    /// The named MCU control this listens for, where it listens for one.
    ///
    /// **Set, it is the whole of the trigger** and the three fields above are
    /// not read: what identifies an MCU control is its name in the protocol,
    /// and the channel and number it happens to arrive on are that name spelled
    /// out. A row carrying one was learned over a connection somebody said was
    /// MCU; see `SharedState::on_controller_message`.
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub mcu: Option<McuControl>,
}

impl Trigger {
    /// Whether one raw MIDI 1.0 message is the one this listens for, and what
    /// value it carries.
    ///
    /// `None` for anything else, which is nearly everything: a desk with a
    /// clock running sees twenty-four messages a beat that no mapping wants.
    pub fn matches(&self, data: &[u8]) -> Option<i32> {
        // The named control first and on its own, because it is not a
        // narrowing of the raw match below it: an MCU fader is a pitch bend,
        // which the raw arm does not read at all.
        if let Some(mcu) = self.mcu {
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
    /// Which controller this listens to. A mapping naming one that has been
    /// removed is dropped at load: what it listened to is gone, and a mapping
    /// that listened to *anything* would be every knob on the machine moving
    /// the mix.
    controller: Option<&'de str>,
    /// The control it moves, as the text [`ControlAddress`] prints as.
    ///
    /// **Text because the address itself does not survive this column, and that
    /// is measured rather than assumed.** A config value is stored as JSON, and
    /// an *externally* tagged enum — `{"strip": {…}}`, which is what
    /// [`ControlAddress`] and [`crate::ControlStrip`] are — nests its payload
    /// into an inner object that does not read back. Every mapping written
    /// before this was silently dropped at load, which is the whole of "MIDI
    /// mappings disappear when livemix is restarted".
    ///
    /// The earlier note here said text had been tried and abandoned because the
    /// word "was hand-parsed in two places, which did drift". That was true of
    /// the arrangement it described and is not true of this one: there is now
    /// exactly one implementation, [`ControlAddress`]'s own [`core::fmt::Display`]
    /// and [`core::str::FromStr`], and the DOM's `data-control`, the clipboard
    /// and every stored surface cell already depend on it.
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
    /// The controller this listens to, which is the mapping's namespace; see
    /// [`Stored::controller`].
    pub controller: ControllerId,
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
            },
            mode: MidiMode::Absolute,
            takeover: Takeover::Pickup,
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
            })
            .unwrap();

            assert_eq!(MidiMapping::decode(&value), None);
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
            mcu: None,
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
        };

        assert_eq!(trigger.matches(&[0x90, 36, 100]), Some(100));
        assert_eq!(trigger.matches(&[0x80, 36, 64]), Some(0), "the release");

        // A controller of the same number is not this.
        assert_eq!(trigger.matches(&[0xb0, 36, 100]), None);
        // Nor is a different pad.
        assert_eq!(trigger.matches(&[0x90, 37, 100]), None);
    }
}
