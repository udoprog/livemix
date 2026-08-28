//! One livemix instance this one is joined to.
//!
//! A link is one link, not two. A peer is configured on one side, and both sides
//! have the same rights once it is up; only reconnection tells them apart, the
//! dialling side retrying and the answering side waiting. Which end was configured
//! is deliberately not a fact anything downstream reads. So a row here is this
//! machine's instruction to go and knock on that door, and the far end has no row
//! for this one.
//!
//! Stored: the address and the key, which are what dialling takes. Not whether it
//! is up — that is a fact about right now, held in shared state and broadcast, and
//! a stored copy would be a desk claiming a link it has not made yet.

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
    pub address: Bind,
    pub key: String,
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
