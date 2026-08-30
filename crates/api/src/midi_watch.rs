//! What the traffic window has been asked to listen to.
//!
//! # A watch is what opens an ear
//!
//! The desk hears a MIDI port only where something is listening on it. A
//! controller is one such thing and was the only one: the mixer's ears are made
//! to match the ports controllers own, so an ordinary MIDI channel is mixed on
//! the audio thread and its traffic passes nothing that could write it down.
//! A watch is the other thing, and it is the same answer given twice for one
//! reason - a port with either an ear on it is a port the traffic window can
//! show.
//!
//! # It is a row and not a flag on the port
//!
//! For the reason a connection is not a flag either: what is watched is a
//! question about the traffic window, and a port that has been watched, unwatched
//! and watched again is the same port throughout. A row that exists or does not
//! cannot disagree with itself the way a switch and an association can.
//!
//! # Whose it is, and how long it lasts
//!
//! Global scope, like a controller: a watch opens an ear on the desk, which is
//! not something one browser holds on its own. It outlives the window that made
//! it, which is deliberate - the traffic somebody is chasing is usually the
//! traffic that arrived while they were not looking.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, PortId, Value, ValueExt};

/// The shape a watch is stored in. Nothing but the version: what a watch *says*
/// is that it exists, and which port it is about is in its key.
const VERSION: u32 = 1;

/// One port the traffic window is listening to.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MidiWatch;

#[derive(Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
}

impl MidiWatch {
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one watch is stored under: `midi-watch[0x1f]`.
    pub fn key(port: PortId) -> ConfigKey {
        ConfigKey::field(ConfigField::MidiWatch).with_id(port.into())
    }

    /// Which port a key names, if it names one. The inverse of
    /// [`MidiWatch::key`].
    pub fn port_of(key: &ConfigKey) -> Option<PortId> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::MidiWatch),
                crate::ConfigSegment::Id(id),
            ] => Some((*id).into()),
            _ => None,
        }
    }

    /// Read one back, or nothing where the row is of a vintage this build does
    /// not know: a watch nobody can read is an ear nobody asked for.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;
        (stored.version == VERSION).then_some(Self)
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored { version: VERSION })
    }
}
