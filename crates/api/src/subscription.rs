//! One device on another machine that this one listens to.
//!
//! # Why the subscriber stores it and the sharer does not
//!
//! Sharing a device says *whoever wants it may have it*. It names no machine, so
//! there is nothing for the sharing end to keep — and a machine that kept a list
//! of who had taken it up would have to notice them going away, keep that list
//! across restarts on both sides, and answer what a subscription means while the
//! subscriber is unreachable. None of those questions has a good answer, and none
//! of them has to be asked: what is stored is a flag over there and this over
//! here, and what is on the wire is the two ends restating both while a link is
//! up.
//!
//! # Only a control surface is shared
//!
//! A shared device arrives with its identity on it, which is the one form a
//! mapping can be learned against — and that is the whole reason sharing exists
//! beside wiring. An *instrument* crossing a link is what wiring is for: its
//! notes are a signal, and a signal has somewhere to arrive already. So there is
//! no role to choose here: what a shared device is here is what it is over
//! there, because the only kind that crosses this way is the kind that drives a
//! mixer.
//!
//! # A device that is not currently shared is still subscribed
//!
//! A subscription outlives the link, exactly as a [`Rule`](crate::Rule) naming an
//! unplugged interface outlives the cable. The row stays and the device is drawn
//! greyed — the same greyed row a named-but-absent local device already is, for
//! the same reason. Pruning it would be a desk forgetting a control surface
//! because somebody restarted the machine it is plugged into.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, ControllerId, MachineId, Value, ValueExt};

/// Bumped only if the shape changes incompatibly. An unrecognized row reads as
/// nothing rather than as a half-understood subscription, for the reason a
/// half-understood device row does: a control surface livemix has misread is one
/// sending the mixer messages nobody asked for.
///
/// **Three, because both halves of the key are controllers now** — and the bump is what
/// makes that safe rather than silent. A [`MidiDeviceId`](crate::MidiDeviceId)
/// and a [`ControllerId`] are both opaque numbers written to the column the same way,
/// so a row from before this would decode *perfectly* and name a port that was
/// never there: a subscription pointing at nothing, indistinguishable from one
/// pointing at a port somebody has since removed. The version is the only thing
/// that can tell those apart.
const VERSION: u32 = 3;

/// JSON envelope for [`Subscription`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    /// What *this* desk knows the device by; see [`Subscription::local`].
    #[musli(default, skip_encoding_if = crate::is_default)]
    local: Option<ControllerId>,
    #[musli(default, skip_encoding_if = crate::is_default)]
    driving: bool,
}

/// What this machine wants of one device on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Subscription {
    /// What *this* desk knows the surface as: **a controller of its own**.
    ///
    /// **A name of its own, drawn here when the subscription is made**, and it
    /// is what makes this item almost nothing to write. Everything downstream —
    /// a mapping, a binding, the message that arrives and moves a fader — names
    /// a control port, so a shared device given one is a device like any other
    /// from that point on and nothing below has to learn the word "peer".
    ///
    /// **The controller it names is joined to no local port**, and that is the
    /// one thing about it worth saying twice. A local surface is heard on ports
    /// of the desk; there is nothing local for this one to be joined to,
    /// because what feeds it arrives over a link. So a controller with no
    /// connections reads as *fed from elsewhere* rather than as one somebody
    /// forgot to finish, and anything drawing one has to say which it is.
    ///
    /// It cannot be the sharing machine's own number: two machines number theirs
    /// separately, so a mapping keyed by that would answer to whichever of them
    /// collided first.
    pub local: ControllerId,
    /// Whether this machine is asking to *drive* the device as well as hear it.
    ///
    /// **A separate thing to want, and only one machine may have it.** Hearing a
    /// surface and moving its faders are different: two mixers with different
    /// mixes both feeding one motorised surface is the monitor engineer's desk,
    /// which is the reason to want two subscribers in the first place, and the
    /// faders visibly fight.
    ///
    /// Asking is not having. Which machine actually holds it is the sharing
    /// end's to say, and it says so in what it shares — so every subscriber
    /// reads the same answer rather than each believing it won.
    pub driving: bool,
}

impl Subscription {
    /// Global, because which hardware the mixer listens to is a fact about the
    /// machine rather than about who is looking at it — whichever machine the
    /// hardware is plugged into.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one subscription is stored under: `shared[0x1f][0x2c]`.
    ///
    /// **Both identifiers, because neither is enough.** The port's number is the
    /// *sharing* machine's, and two machines number theirs separately — so a key
    /// naming only the port would have one machine's surface answering to
    /// another's row the first time two numbers collided.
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

        // A subscription with no local name is not one: everything downstream
        // names a port by it, so a row without it is a device nothing could
        // deliver to.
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
    /// by the port alone, one machine's control surface would answer to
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
