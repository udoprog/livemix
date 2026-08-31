//! One device on another machine that this one listens to.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, ControllerId, MachineId, Value, ValueExt};

/// Bumped only if the shape changes incompatibly. An unrecognized row reads as
/// nothing rather than as a half-understood subscription: a controller
/// livemix has misread is one sending the mixer messages nobody asked for.
const VERSION: u32 = 3;

/// JSON envelope for [`Subscription`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(default, skip_encoding_if = crate::is_default)]
    local: Option<ControllerId>,
    #[musli(default, skip_encoding_if = crate::is_default)]
    driving: bool,
}

/// What this machine wants of one device on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subscription {
    pub local: ControllerId,
    pub driving: bool,
}

impl Subscription {
    /// Global, because which hardware the mixer listens to is a fact about the
    /// machine rather than about who is looking at it — whichever machine the
    /// hardware is plugged into.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one subscription is stored under: `shared[0x1f][0x2c]`.
    pub fn key(machine: MachineId, port: ControllerId) -> ConfigKey {
        ConfigKey::field(ConfigField::Shared)
            .with_id(machine.into())
            .with_id(port.into())
    }

    /// Which port a key names, if it names one at all. The inverse of
    /// [`Subscription::key`].
    pub fn id_of(key: &ConfigKey) -> Option<(MachineId, ControllerId)> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::Shared),
                crate::ConfigSegment::Id(machine),
                crate::ConfigSegment::Id(port),
            ] => Some(((*machine).into(), (*port).into())),
            _ => None,
        }
    }

    /// Read one back, or `None` for a row this build cannot understand.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            local: stored.local?,
            driving: stored.driving,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            local: Some(self.local),
            driving: self.driving,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A subscription round-trips, and its key names both halves of what it is
    /// about.
    #[test]
    fn a_subscription_round_trips_through_its_row() {
        let subscription = Subscription {
            local: ControllerId::new(0x2c),
            driving: true,
        };

        let value = subscription.encode().unwrap();
        assert_eq!(Subscription::decode(&value), Some(subscription));
    }

    /// **The key names the machine as well as the port.** A port's number is
    /// the sharing machine's own, so two machines number theirs separately: read
    /// by the port alone, one machine's controller would answer to
    /// another's row the first time two numbers happened to agree.
    #[test]
    fn a_key_names_the_machine_as_well() {
        let one = MachineId::new(1);
        let two = MachineId::new(2);
        let port = ControllerId::new(7);

        assert_ne!(Subscription::key(one, port), Subscription::key(two, port));

        assert_eq!(
            Subscription::id_of(&Subscription::key(one, port)),
            Some((one, port))
        );
    }

    /// A row from a build this one does not understand reads as nothing, for the
    /// reason a device row does.
    #[test]
    fn a_row_from_another_build_is_not_half_read() {
        let value = crate::value_of(&Stored {
            version: VERSION + 1,
            local: Some(ControllerId::new(1)),
            driving: true,
        })
        .unwrap();

        assert_eq!(Subscription::decode(&value), None);
    }

    /// **A row with no local name is not a subscription.** Everything
    /// downstream — a mapping, a binding, the message that moves a fader — names
    /// a device by that, so a row without one is a device nothing could deliver
    /// to and a list entry offering presses that would go nowhere.
    #[test]
    fn a_row_with_no_local_name_is_not_a_subscription() {
        let value = crate::value_of(&Stored {
            version: VERSION,
            local: None,
            driving: false,
        })
        .unwrap();

        assert_eq!(Subscription::decode(&value), None);
    }
}
