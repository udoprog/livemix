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
///
/// Thirty-two, which is more than the threat wants and costs nothing: this is
/// pasted between two machines once and never typed from memory, so the only
/// argument against length is how it looks on a settings page.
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
    /// What another instance must present to be let in.
    ///
    /// `None` is a machine that has not generated one yet, and it refuses
    /// everybody: an absent credential is not an absent *check*. See the module
    /// docs for what having one is worth.
    pub key: Option<String>,
    /// What to call this machine on the other end's settings page, or `None` for
    /// whatever the host is called.
    ///
    /// A label and not an identity: nothing is keyed by it, because two desks
    /// called `mixer` on one network is the ordinary case rather than a mistake.
    pub name: Option<String>,
    /// The port this machine takes datagrams on, or `None` for a machine that
    /// takes none.
    ///
    /// **Off unless somebody says otherwise, and it is said on the end that
    /// *receives*.** That is the end which has to bind a socket and the end
    /// whose firewall has to be opened, so it is the end that decides; a sender
    /// cannot turn it on remotely, which is the whole of why this is not
    /// negotiated from the other side.
    ///
    /// A port rather than a flag, because a firewall wants a number: one the
    /// operating system picked is a rule somebody would have to write again
    /// every time livemix restarted.
    ///
    /// What may feed it is settled over `/peer` — the socket that has already
    /// checked a key — and never here. See `livemix::network::datagram`.
    pub datagrams: Option<u16>,
    /// Which address that socket is bound to, or `None` for every interface.
    ///
    /// `None` is what this always did and is still the right default: a peer
    /// reaches this machine at whatever address it already dialled, and pinning
    /// one interface refuses the others for no reason this end knows.
    ///
    /// It is worth being able to say otherwise on a machine that is on more than
    /// one network and means to take signal on only one of them — a desk with a
    /// stage LAN and a house wifi, where the wifi is not where a monitor mix
    /// should be arriving. That is the same reason the web server's own address
    /// can be pinned, and it is picked from the same menu.
    ///
    /// Stored as the host alone, in the form [`Bind::host`] takes: no brackets
    /// around an IPv6 literal, since those belong to the text form rather than
    /// to the address. A name rather than a number is ordinary here — the first
    /// choice offered for it is `localhost` — so it is resolved where it is
    /// bound rather than parsed.
    ///
    /// An address this machine does not have takes no datagrams at all, rather
    /// than falling back to every interface: this is set to keep signal *off* a
    /// network, and the fallback would do the opposite of that silently. See
    /// `livemix::network::fast::bind`.
    pub datagram_host: Option<String>,
    /// How many runs out of order an arriving stream will wait through.
    ///
    /// **The trade is latency against dropouts, and only the person listening
    /// knows which way they want it.** Waiting for a run that has not come costs
    /// the time it is waited for whether or not it turns up; not waiting loses
    /// the run when it was merely late. There is no answer that is right for a
    /// desk on one switch and a desk across a building both.
    ///
    /// Zero is none, which is the default and what every link did before this
    /// existed: nothing arrives out of order on the control socket, so a buffer
    /// there would hold nothing and cost the holding. It is worth setting only
    /// where datagrams are, which is why it sits beside that port.
    ///
    /// Counted in runs rather than in milliseconds, because a run is one
    /// wakeup's worth and the two are only the same unit once a run is a block
    /// of audio. See `livemix::network::jitter`.
    pub jitter: u32,
    /// What *is* the identity; see [`MachineId`].
    ///
    /// `None` is a machine that has not generated one yet, which is the same
    /// state as having no key: neither is set until livemix has run once. It is
    /// said in the greeting and it is what a subscription is stored against, so
    /// a machine without one can be joined and cannot be subscribed to.
    pub machine: Option<MachineId>,
}

impl PeerConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Peer.key();

    /// Global, because who may join is a fact about the machine rather than
    /// about who is looking at it.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// Whether `key` is the one that opens this door.
    ///
    /// A machine with no key of its own refuses every offer, including an empty
    /// one, which is what makes "not set up yet" a closed door rather than an
    /// open one.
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
///
/// **A precaution rather than a defence.** What this credential is worth is
/// stated in the module docs, and it is not "safe against somebody who can time
/// a thousand connections" — but a comparison that returns early is a habit
/// worth not having in a file whose whole subject is a secret, and the cost is
/// nothing on a string this short.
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
///
/// URL-safe base64 for the reason an identifier is: it is copied between two
/// machines by a person, and a spelling that survives a chat window and a
/// terminal without being escaped is one fewer way for that to go wrong.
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
    ///
    /// The field was added to a config that machines already have written down,
    /// and it is written only when it is set, so every row stored by an older
    /// build simply lacks it. Landing on `None` is what makes that row mean what
    /// it always meant: take datagrams on every interface.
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
