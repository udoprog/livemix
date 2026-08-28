//! What this machine calls itself to another livemix, and what another one has
//! to present to be let in.
//!
//! # Why it is not part of [`ServerConfig`](crate::ServerConfig)
//!
//! That row is *where livemix listens*, which is applied once at startup and
//! never again. This is *who is allowed to arrive*, which is checked on every
//! connection and can be changed while the desk is running. Sharing a row would
//! mean a key that could not be rolled without a restart, for no reason beyond
//! the two both being about the network.
//!
//! # What the key is, and is not
//!
//! It stops the wrong mixer joining by accident, and it stops a stray process on
//! the network feeding you signal. It does **not** protect a link crossing an
//! untrusted network: it travels in the clear, because a box on a stage has no
//! hostname and nothing to get a certificate for, and a design that required one
//! would be a design people work around by not using it.
//!
//! That has to be said wherever it is shown, too. A credential trusted for more
//! than it is worth is worse than no credential, because nobody puts a lock on a
//! door they know is open.

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, MachineId, Value, ValueExt, is_default};

/// Bumped only if the shape changes incompatibly. An unrecognized version reads
/// as the defaults, which is a machine with no key — and therefore one that
/// refuses every peer until somebody sets one, rather than one that lets
/// everybody in because its row was written by a build from the future.
const VERSION: u32 = 1;

/// How many bytes of randomness a generated key carries.
pub const KEY_BYTES: usize = 32;

/// JSON envelope for [`PeerConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored<'de> {
    version: u32,
    #[musli(default, skip_encoding_if = is_default)]
    key: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    name: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    machine: Option<MachineId>,
    #[musli(default, skip_encoding_if = is_default)]
    datagrams: Option<u16>,
    #[musli(default, skip_encoding_if = is_default)]
    datagram_host: Option<&'de str>,
    #[musli(default, skip_encoding_if = is_default)]
    jitter: u32,
}

/// This machine, as another livemix sees it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PeerConfig {
    pub key: Option<String>,
    pub name: Option<String>,
    pub datagrams: Option<u16>,
    pub datagram_host: Option<String>,
    pub jitter: u32,
    pub machine: Option<MachineId>,
}

impl PeerConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Peer.key();

    /// Global, because who may join is a fact about the machine rather than
    /// about who is looking at it.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Whether `key` is the one that opens this door.
    pub fn admits(&self, key: &str) -> bool {
        match &self.key {
            Some(ours) => constant_time_eq(ours.as_bytes(), key.as_bytes()),
            None => false,
        }
    }

    /// Read the settings back, or `None` for a payload this build cannot read.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored<'_> = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            key: stored.key.map(str::to_owned),
            name: stored.name.map(str::to_owned),
            machine: stored.machine,
            datagrams: stored.datagrams,
            datagram_host: stored.datagram_host.map(str::to_owned),
            jitter: stored.jitter,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            key: self.key.as_deref(),
            name: self.name.as_deref(),
            machine: self.machine,
            datagrams: self.datagrams,
            datagram_host: self.datagram_host.as_deref(),
            jitter: self.jitter,
        })
    }
}

/// Compare two keys without letting how long they agree for decide how long the
/// comparison takes.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }

    let mut same = 0u8;

    for (a, b) in a.iter().zip(b) {
        same |= a ^ b;
    }

    same == 0
}

/// Make a key nobody has to invent.
#[cfg(feature = "rand")]
pub fn generate_key() -> String {
    use base64::Engine as _;

    // Filled a word at a time through the same `random()` every identifier in
    // this crate is made with, rather than by reaching for a second corner of
    // `rand`: one source of randomness, and one thing to look at if it is ever
    // the wrong one.
    let mut bytes = [0u8; KEY_BYTES];

    for chunk in bytes.chunks_mut(8) {
        let word: u64 = ::rand::random();
        let word = word.to_ne_bytes();
        chunk.copy_from_slice(&word[..chunk.len()]);
    }

    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key survives being written down and read back.
    #[test]
    fn a_key_round_trips_through_its_row() {
        let config = PeerConfig {
            key: Some("hunter2".to_owned()),
            name: Some("stage left".to_owned()),
            machine: Some(MachineId::new(0x1f)),
            datagrams: Some(8141),
            datagram_host: Some("192.168.1.10".to_owned()),
            jitter: 3,
        };

        let value = config.encode().unwrap();
        assert_eq!(PeerConfig::decode(&value), Some(config));
    }

    /// **A row written before there was an address to store still reads.**
    #[test]
    fn a_row_without_an_address_takes_them_everywhere() {
        let old = PeerConfig {
            key: Some("hunter2".to_owned()),
            name: None,
            machine: None,
            datagrams: Some(8141),
            datagram_host: None,
            jitter: 0,
        };

        let value = old.encode().unwrap();

        let json = value.to_json().expect("a row");

        assert!(
            !json.contains("datagram-host"),
            "an unset address is not written at all: {json}"
        );

        assert_eq!(
            PeerConfig::decode(&value).and_then(|config| config.datagram_host),
            None,
        );
    }

    /// **A machine with no key refuses everybody**, including an offer of
    /// nothing. An absent credential is not an absent check: a desk that has not
    /// been set up is a door that is shut, not one standing open.
    #[test]
    fn a_machine_with_no_key_lets_nobody_in() {
        let config = PeerConfig::default();

        assert!(!config.admits(""));
        assert!(!config.admits("hunter2"));
    }

    /// And one with a key admits exactly it.
    #[test]
    fn a_key_admits_itself_and_nothing_else() {
        let config = PeerConfig {
            key: Some("hunter2".to_owned()),
            name: None,
            machine: None,
            datagrams: None,
            datagram_host: None,
            jitter: 0,
        };

        assert!(config.admits("hunter2"));
        assert!(!config.admits("hunter"));
        assert!(!config.admits("hunter22"));
        assert!(!config.admits(""));
    }
}
