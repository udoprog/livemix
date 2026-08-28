//! One MIDI instrument this desk has been told about.
//!
//! # What this is *not*, since it used to be both
//!
//! A row here was a device in one of two roles: an **instrument**, which is a
//! source patched to a channel like any other node, or a **control surface**,
//! which drove the mappings. The second is gone — a surface is a *control port*
//! on the desk now, with its own rule, its own strip and its own mapping
//! namespace, and everything that was on this row for a surface's sake is on
//! that port instead. See `ConfigField::Control`.
//!
//! So what is left is naming an instrument, and nothing here decides anything
//! about the mix.
//!
//! # Named by a rule, not by an identifier
//!
//! A control surface lives on a cable. Unplug it and plug it back in and the
//! graph gives it a new node with new identifiers — so anything that named it by
//! one of those would have to be set up again every time somebody moved a desk.
//! What survives is what the object *says about itself*, which is exactly what
//! [`Rule`] was written for, and which the rules window already edits.
//!
//! So a device here is a rule and what to do with what it sends. It has an
//! identifier of its own, but that names *the naming* rather than the hardware:
//! it is what a stored row is keyed by, and it is drawn at random for the reason
//! every other stored identifier is.
//!
//! # A device that is not there is still a device
//!
//! Nothing here is a live object. A row whose rule currently matches nothing is
//! a device that is unplugged, and it stays in the list — greyed on the surface
//! — because that is the whole point of naming one by rule. Pruning it would be
//! the mixer forgetting a control surface because somebody coiled the cable.
//!
//! # So there are three states, and two of them are absences
//!
//! | | what it means | mappings |
//! |---|---|---|
//! | **present** | the rule matches something right now | live |
//! | **unplugged** | the rule matches nothing *at the moment* | kept, and work again when it comes back |
//! | **gone** ([`MidiDevice::gone`]) | somebody retired it | kept, and do nothing until it is restored |
//!
//! **The two absences mean opposite things and must not be drawn the same.** An
//! unplugged device is expected back and nobody chose it; a gone device was
//! deliberately retired and is not coming back on its own. Reusing the greyed
//! treatment for *gone* would make pressing remove indistinguishable from
//! switching a keyboard off, which is the confusion this paragraph exists to
//! prevent — and the easy mistake to make, because the greyed style already
//! exists and looks like the obvious answer.
//!
//! **Removing a device does not delete its row**, which is what makes the
//! identifier survive: every mapping names a device by id, and dropping the row
//! orphaned all of them against an id nothing would ever match again. The rule
//! is only how a device is *found*, so the id survives a rule edit as well as a
//! replug.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, MidiDeviceId, Rule, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing rather than as a half-understood device: a control surface livemix
/// has misread is one sending a mixer messages nobody asked for.
///
/// **Two, because a row here used to be able to be a control surface.** Reading
/// an old one now would quietly turn somebody's surface into an instrument —
/// which is not what they said, and is indistinguishable afterwards from a row
/// they wrote that way. The rows read as nothing instead, which is the reading
/// an unrecognized one already gets.
const VERSION: u32 = 2;

/// The two properties a device is named by, where it was named from the graph.
const PORT_ALIAS: &str = "port.alias";
const NODE_NAME: &str = "node.name";

/// The half of a `port.alias` before the colon, which is what a bridged device
/// is called.
///
/// PipeWire's ALSA sequencer bridge writes `<client>:<port>` — so `Minilab3` out
/// of `Minilab3:Minilab3 MIDI` — and on a machine where every MIDI device hangs
/// off one bridge node that client half is the only place a device's own name is
/// written down at all.
///
/// `None` for an alias not in that form, rather than a guess: the caller has
/// something else to fall back to, and half of a name that was never two halves
/// is worse than the whole of one.
pub fn client_of(alias: &str) -> Option<&str> {
    let (client, _) = alias.split_once(':')?;
    (!client.is_empty()).then_some(client)
}

/// JSON envelope for [`MidiDevice`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored<'de> {
    version: u32,
    /// What names the device, in the language [`Rule`] is written in — the same
    /// text the rules window edits, so a device named here and a link named
    /// there are one vocabulary.
    #[musli(default, skip_encoding_if = is_default)]
    rule: Option<&'de str>,
    /// What it is called on the settings page. Absent is a device nobody has
    /// renamed, which is drawn by what the graph calls it instead.
    #[musli(default, skip_encoding_if = is_default)]
    name: Option<&'de str>,
    /// Whether it was retired; see [`MidiDevice::gone`].
    ///
    /// Absent reads as present, which is what every row written before this
    /// existed should mean: a device nobody retired is a device that is there.
    #[musli(default, skip_encoding_if = is_default)]
    gone: bool,
}

/// One instrument this desk has been told about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiDevice {
    /// What names it. A rule that matches nothing is a device that is not
    /// plugged in, which is a state rather than an error.
    pub rule: Rule,
    /// What to call it, or `None` to use whatever the graph calls it.
    pub name: Option<String>,
    /// Whether somebody retired this device.
    ///
    /// **Remove marks rather than deletes**, and the row stays. A mapping names
    /// its device by identifier, and that identifier lives only in this row's
    /// key — so dropping the row left every mapping pointing at something
    /// nothing would ever match again, with no way to work out what it had
    /// been. Marking keeps the identity, so restoring a device brings its
    /// mappings back with it.
    ///
    /// **Not the same absence as a rule that matches nothing**; see this
    /// module's own note. Unplugged is a fact about the graph this second and
    /// nobody chose it. This is a choice, and it persists.
    ///
    /// A gone device is not a surface: it is not listened to and no ear is made
    /// for it, which is what `midi_surfaces` enforces.
    pub gone: bool,
}

impl MidiDevice {
    /// Where devices are stored: globally, because which hardware the mixer
    /// listens to is a fact about the machine rather than about who is looking
    /// at it. Two browsers on two screens are one desk with one control surface.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one device is stored under: `midi-device[0x1f]`.
    ///
    /// Beside the type it belongs to rather than among the key builders in
    /// `config_field`, because unlike those this one has a payload type to sit
    /// with: a window key is a key and nothing else, and this is one of a pair
    /// with [`MidiDevice::decode`].
    pub fn key(id: MidiDeviceId) -> ConfigKey {
        ConfigKey::field(ConfigField::MidiDevice).with_id(id.into())
    }

    /// Which device a key names, if it names one at all. The inverse of
    /// [`MidiDevice::key`].
    pub fn id_of(key: &ConfigKey) -> Option<MidiDeviceId> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::MidiDevice),
                crate::ConfigSegment::Id(id),
            ] => Some((*id).into()),
            _ => None,
        }
    }

    /// Read one back, or `None` for a row this build cannot understand.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        // A device with no rule names nothing, which is not a device: it would
        // sit in the list matching everything or nothing depending on how the
        // matcher happened to read an empty expression, and neither is a thing
        // anybody asked for.
        let rule = Rule::parse(stored.rule?).ok()?;

        Some(Self {
            rule,
            name: stored.name.map(str::to_owned),
            gone: stored.gone,
        })
    }

    /// What to call this device, wherever one is named without the graph in
    /// hand.
    ///
    /// **Three answers, in the order they are worth having.** What somebody
    /// called it, else what the rule that names it says it is, else the
    /// identifier — which is not a name at all and reads like what it is, but a
    /// row with nothing in it is worse.
    ///
    /// The middle one is the whole reason this exists. A device added from the
    /// settings page is stored *unnamed*: the page draws what the graph is
    /// calling it, so a copy in the row would be a second name to keep in step
    /// with the first. Every other window is elsewhere — the mapping list, the
    /// monitor — and reading the rule is what lets them say *Minilab3* instead
    /// of an identifier nobody can look up.
    ///
    /// [`PORT_ALIAS`] first, because it is the more specific of the two: on a
    /// machine where a node is a bridge carrying every MIDI device on it (see
    /// `web`'s `midi_offers`), the node's name is the *bridge's* and naming
    /// three keyboards after it is three rows called `Midi-Bridge`.
    pub fn label(&self, id: MidiDeviceId) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }

        if let Some(alias) = self.rule.equals_of(PORT_ALIAS) {
            return client_of(alias).unwrap_or(alias).to_owned();
        }

        if let Some(name) = self.rule.equals_of(NODE_NAME) {
            return name.to_owned();
        }

        id.to_string()
    }

    pub fn encode(&self) -> Option<Value> {
        let rule = self.rule.to_string();

        crate::value_of(&Stored {
            version: VERSION,
            rule: Some(rule.as_str()),
            name: self.name.as_deref(),
            gone: self.gone,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> MidiDevice {
        MidiDevice {
            rule: Rule::parse("node.name ~ \"^Launchkey\"").unwrap(),
            name: Some("Keys".to_owned()),
            gone: false,
        }
    }

    /// **A device survives being written down and read back**, rule and all.
    /// The rule is the part that matters: it is what makes unplugging the cable
    /// and plugging it back in the same device, and a rule that did not
    /// round-trip would be a control surface that forgets itself on a restart.
    #[test]
    fn a_device_round_trips_through_its_row() {
        let value = device().encode().unwrap();
        assert_eq!(MidiDevice::decode(&value), Some(device()));
    }

    /// A row with no rule in it is not a device.
    ///
    /// It would match everything or nothing depending on how an empty expression
    /// were read, and a control surface that matched everything is every MIDI
    /// message on the machine driving the mixer.
    #[test]
    fn a_row_naming_nothing_is_not_a_device() {
        let value = crate::value_of(&Stored {
            version: VERSION,
            rule: None,
            name: Some("Keys"),
            gone: false,
        })
        .unwrap();

        assert_eq!(MidiDevice::decode(&value), None);
    }

    /// A row from a build this one does not understand reads as nothing rather
    /// than as a half-understood device: a surface livemix has misread is one
    /// sending the mixer messages nobody asked for.
    #[test]
    fn a_row_from_another_build_is_not_half_read() {
        let value = crate::value_of(&Stored {
            version: VERSION + 1,
            rule: Some("node.name = \"x\""),
            name: None,
            gone: false,
        })
        .unwrap();

        assert_eq!(MidiDevice::decode(&value), None);
    }

    /// **What a device is called where the graph is not in hand**, which is the
    /// mapping list, the traffic monitor and — since it is what the desk's own
    /// MIDI ports are named after — every patchbay on the machine.
    ///
    /// The middle answer is the one that matters and the one that was missing:
    /// a device added from the settings page is stored *unnamed*, because the
    /// page draws what the graph calls it and a copy would be a second name to
    /// keep in step. So a reader with only the row in hand had nothing but the
    /// identifier until the rule was read.
    #[test]
    fn a_device_is_called_what_it_was_named_else_what_its_rule_says() {
        let id = MidiDeviceId::new(0x1f);

        let of = |rule: &str, name: Option<&str>| {
            MidiDevice {
                rule: Rule::parse(rule).unwrap(),
                name: name.map(str::to_owned),
                gone: false,
            }
            .label(id)
        };

        // What somebody called it wins over anything the rule says.
        assert_eq!(of("node.name = \"Midi-Bridge\"", Some("Keys")), "Keys");

        // The client half of a port alias, which on a machine where one bridge
        // node carries every MIDI device is the only place the device's own
        // name appears at all — so it is read before the node's.
        assert_eq!(
            of(
                "node.name = \"Midi-Bridge\" and port.alias = \"Minilab3:Minilab3 MIDI\"",
                None
            ),
            "Minilab3"
        );

        // A node that is a device rather than a bridge.
        assert_eq!(of("node.name = \"Launchkey\"", None), "Launchkey");

        // **And the identifier where the rule names nothing exactly**, which a
        // hand-written pattern does not. Not a failure: it is unique, which a
        // literal standing in for every unnameable device would not be, and two
        // ports called the same thing in a patchbay is worse than one called
        // something opaque.
        assert_eq!(of("node.name ~ \"^Launchkey\"", None), id.to_string());
    }
}
