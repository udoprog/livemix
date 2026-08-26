//! What this machine tells another livemix about itself, and who it lets in.
//!
//! The protocol is [`peer`], which is a crate of its own and shares nothing with
//! [`api`] but the machinery for defining one; the argument for that is in its
//! own docs. What is here is the state side: reading the credential back, and
//! making one the first time livemix runs.

use api::PeerConfig;

use super::SharedState;

impl SharedState<'_> {
    /// What this machine calls itself to another livemix, and what one has to
    /// present to be let in.
    ///
    /// Decoded on the way out rather than kept beside the rest of the model, for
    /// the reason a MIDI device is: it is read when somebody knocks, which is
    /// rarely, and keeping a second copy in step would cost more than the read.
    pub(crate) fn peer_config(&self) -> PeerConfig {
        self.config()
            .lock()
            .get(&PeerConfig::KEY)
            .and_then(PeerConfig::decode)
            .unwrap_or_default()
    }

    /// Make a key if this machine has none, and answer whether one was made.
    ///
    /// **At startup rather than when the first peer is configured**, because the
    /// key is what somebody *pastes into the other machine* — so it has to exist
    /// before anybody goes looking for it, and a settings page that offered to
    /// generate one would be a step nobody could be expected to guess at.
    ///
    /// Never replaces one. Rolling a key is a deliberate act with a consequence
    /// — every peer already holding it stops being able to connect — and doing
    /// it as a side effect of starting up would be a desk that quietly forgets
    /// its links every time the machine reboots.
    pub(crate) fn ensure_peer_key(&self) -> bool {
        let mut config = self.peer_config();

        if config.key.is_some() {
            return false;
        }

        config.key = Some(api::generate_key());

        let Some(payload) = config.encode() else {
            return false;
        };

        self.set_config(PeerConfig::KEY, payload);
        true
    }
}
