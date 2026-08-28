//! One livemix instance this one is joined to.
//!
//! # A link is one link, not two
//!
//! A peer is configured on *one* side. The side that typed the address and the
//! side that answered have the same rights over the link once it is up, and only
//! reconnection tells them apart: the dialling side retries, the answering side
//! waits. Which end was configured is deliberately not a fact anything
//! downstream reads, or everything below it grows a direction it does not have.
//!
//! So a row here is not "a peer" in the sense of a relationship — it is *this
//! machine's instruction to go and knock on that door*. The far end has no row
//! for this one and does not need one.
//!
//! # What is stored, and what is not
//!
//! The address and the key, because those are what dialling takes. **Not**
//! whether it is up: that is a fact about right now, held in shared state and
//! broadcast, and a stored copy would be a desk that came back up claiming a
//! link it has not made yet.

use musli::{Decode, Encode};

use crate::{Bind, ConfigField, ConfigKey, ConfigScope, PeerId, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as nothing and the row is dropped: a peer livemix has half-understood is a
/// machine it would knock on with the wrong credential.
const VERSION: u32 = 1;

/// JSON envelope for [`Peer`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored<'de> {
    version: u32,
    address: Option<Bind>,
    key: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    name: Option<&'de str>,
}

/// One instance this one is joined to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// Where to knock. The same shape [`Bind`] takes, because it is the same
    /// question read from the other side: what somebody typed into the far end's
    /// server settings is what has to be typed here.
    pub address: Bind,
    /// The far end's key, pasted from its own settings page.
    ///
    /// Held here rather than beside this machine's own for the reason a rule is
    /// held on the device it names: a key belongs to the door it opens, and one
    /// key per peer is what lets a machine be joined to two desks that do not
    /// know about each other.
    pub key: String,
    /// What to call it here, or `None` to use whatever the far end calls itself.
    ///
    /// Two names for one link is the ordinary case rather than a mistake: "the
    /// stage box" is what it is to *this* desk, and what it calls itself is
    /// whatever its own operator typed.
    pub name: Option<String>,
}

impl Peer {
    /// Global, because a link is a fact about the machine rather than about who
    /// is looking at it. Two browsers on two screens are one desk with one set
    /// of peers.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// The key one peer is stored under: `peers[0x1f]`.
    pub fn key_of(id: PeerId) -> ConfigKey {
        ConfigKey::field(ConfigField::Peers).with_id(id.into())
    }

    /// Which peer a key names, if it names one.
    pub fn id_of(key: &ConfigKey) -> Option<PeerId> {
        match key.as_slice() {
            [
                crate::ConfigSegment::Field(ConfigField::Peers),
                crate::ConfigSegment::Id(id),
            ] => Some((*id).into()),
            _ => None,
        }
    }

    /// Read one back.
    ///
    /// **A row missing either half is not a peer.** One with no address is a
    /// machine to knock on with no door named, and one with no key is a knock
    /// that will be refused — both are rows that can only ever fail, and a list
    /// that showed them would be a list of things that look configured.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            address: stored.address?,
            key: stored.key?.to_owned(),
            name: stored.name.map(str::to_owned),
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            address: Some(self.address.clone()),
            key: Some(self.key.as_str()),
            name: self.name.as_deref(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> Peer {
        Peer {
            address: Bind {
                host: "stage-left".to_owned(),
                port: 8140,
            },
            key: "hunter2".to_owned(),
            name: Some("Stage left".to_owned()),
        }
    }

    /// A peer survives being written down and read back, address and all.
    #[test]
    fn a_peer_round_trips_through_its_row() {
        let value = peer().encode().unwrap();
        assert_eq!(Peer::decode(&value), Some(peer()));
    }

    /// **A row missing either half is not a peer.** Both are rows that can only
    /// ever fail, and a list that drew them would be a list of things that look
    /// configured and are not.
    #[test]
    fn a_peer_missing_either_half_is_dropped() {
        for (address, key) in [
            (None, Some("hunter2")),
            (
                Some(Bind {
                    host: "x".to_owned(),
                    port: 1,
                }),
                None,
            ),
        ] {
            let value = crate::value_of(&Stored {
                version: VERSION,
                address,
                key,
                name: None,
            })
            .unwrap();

            assert_eq!(Peer::decode(&value), None);
        }
    }

    /// A key names the peer it was made from, and nothing else names one: the
    /// rows all live in one table, so a reader that took any keyed row for a
    /// peer would try to dial a control surface.
    #[test]
    fn only_a_peers_row_names_a_peer() {
        let id = PeerId::new(0x1f);
        assert_eq!(Peer::id_of(&Peer::key_of(id)), Some(id));

        let controller = crate::Controller::key(crate::ControllerId::new(0x1f));
        assert_eq!(Peer::id_of(&controller), None);
        assert_eq!(Peer::id_of(&crate::PeerConfig::KEY), None);
    }
}
