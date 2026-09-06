//! What the traffic window has been asked to listen to.

use musli::{Decode, Encode};

use crate::{BusId, ConfigField, ConfigKey, ConfigScope, MidiSubject, PortId, Value, ValueExt};

/// The shape a watch is stored in. Nothing but the version: what a watch *says*
/// is that it exists, and what it is about is in its key.
const VERSION: u32 = 1;

/// **A channel the traffic window can be asked to listen to.**
///
/// A controller is not one of these. Everything a controller says is written
/// down already, because livemix reads it in a vocabulary and acts on it; a
/// watch is what turns on the channels nothing else is listening to, and those
/// are the unclaimed ports and the buses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum MidiWatchTarget {
    #[musli(Text, name = "port")]
    Port { id: PortId },
    #[musli(Text, name = "bus")]
    Bus { id: BusId },
}

impl MidiWatchTarget {
    /// What traffic from this channel is filed under, which is the same channel
    /// seen from the side that keeps the log.
    #[inline]
    pub fn subject(self) -> MidiSubject {
        match self {
            MidiWatchTarget::Port { id } => MidiSubject::Port { id },
            MidiWatchTarget::Bus { id } => MidiSubject::Bus { id },
        }
    }
}

/// One channel the traffic window is listening to.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MidiWatch;

#[derive(Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
}

impl MidiWatch {
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one watch is stored under: `midi-watch[0x1f]` for a port and
    /// `midi-watch.bus[0x1f]` for a bus.
    ///
    /// **A port keeps the spelling it has always had.** Before a bus could be
    /// watched every watch was `midi-watch[<port>]`, and moving those rows to
    /// make the two kinds look alike would have bought symmetry that nothing
    /// reads at the price of a migration. What it would have cost if the
    /// migration ever failed to run is silence: a renamed key reads as a
    /// missing key, a missing key means the channel is not watched, and the
    /// traffic window would quietly have gone deaf on the ports a person had
    /// turned on. The bus takes the new segment instead and every row already
    /// on disk goes on meaning exactly what it meant.
    pub fn key(target: MidiWatchTarget) -> ConfigKey {
        let key = ConfigKey::field(ConfigField::MidiWatch);

        match target {
            MidiWatchTarget::Port { id } => key.with_id(id.into()),
            MidiWatchTarget::Bus { id } => key.with_field(ConfigField::Bus).with_id(id.into()),
        }
    }

    /// Which channel a key names, if it names one. The inverse of
    /// [`MidiWatch::key`].
    pub fn target_of(key: &ConfigKey) -> Option<MidiWatchTarget> {
        use crate::ConfigSegment::{Field, Id};

        match key.as_slice() {
            [Field(ConfigField::MidiWatch), Id(id)] => {
                Some(MidiWatchTarget::Port { id: (*id).into() })
            }
            [
                Field(ConfigField::MidiWatch),
                Field(ConfigField::Bus),
                Id(id),
            ] => Some(MidiWatchTarget::Bus { id: (*id).into() }),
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

#[cfg(test)]
mod tests {
    use crate::{BusId, ConfigKey, MidiWatch, MidiWatchTarget, PortId};

    /// **A watch stored before a bus could be watched still resolves.** The
    /// spelling below is what was on disk, written out by hand rather than
    /// through `MidiWatch::key` - a test that asked the current code for the
    /// key and then read it back would agree with itself whatever the key
    /// became, and what is being pinned is exactly that the shape did not move.
    #[test]
    fn a_watch_stored_under_the_old_shape_still_names_its_port() {
        let port = PortId::new(0x1f);

        let stored = "midi-watch[0x1f]"
            .parse::<ConfigKey>()
            .expect("the old spelling no longer parses");

        assert_eq!(
            MidiWatch::target_of(&stored),
            Some(MidiWatchTarget::Port { id: port })
        );

        assert_eq!(MidiWatch::key(MidiWatchTarget::Port { id: port }), stored);
    }

    /// A bus takes the segment a port does not, so the two cannot be read for
    /// one another however their identifiers fall.
    #[test]
    fn a_bus_and_a_port_of_the_same_number_are_different_watches() {
        let raw = 0x1f;

        let port = MidiWatchTarget::Port {
            id: PortId::new(raw),
        };

        let bus = MidiWatchTarget::Bus {
            id: BusId::new(raw),
        };

        assert_ne!(MidiWatch::key(port), MidiWatch::key(bus));

        assert_eq!(MidiWatch::target_of(&MidiWatch::key(port)), Some(port));
        assert_eq!(MidiWatch::target_of(&MidiWatch::key(bus)), Some(bus));
    }

    /// Anything else is not a watch, so a pass over the whole configuration
    /// does not take a neighbour of the same name for one.
    #[test]
    fn a_key_that_is_not_a_watch_names_nothing() {
        for key in ["midi-watch", "midi-watch.bus", "midi-log", "controller[7]"] {
            let key = key.parse::<ConfigKey>().expect(key);

            assert_eq!(MidiWatch::target_of(&key), None, "{key} read as a watch");
        }
    }
}
