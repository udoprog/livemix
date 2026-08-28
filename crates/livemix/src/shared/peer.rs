//! What this machine tells another livemix about itself, and who it lets in.

use std::collections::HashMap;

use api::{Peer, PeerConfig, PeerId, PeerState};

use super::{ClientEvent, SharedState};

impl SharedState<'_> {
    /// What this machine calls itself to another livemix, and what one has to
    /// present to be let in.
    pub(crate) fn peer_config(&self) -> PeerConfig {
        self.config()
            .lock()
            .get(&PeerConfig::KEY)
            .and_then(PeerConfig::decode)
            .unwrap_or_default()
    }

    /// Make a key and a name for this machine if it has none, and answer whether
    /// anything was made.
    pub(crate) fn ensure_peer_key(&self) -> bool {
        let mut config = self.peer_config();

        if config.key.is_some() && config.machine.is_some() {
            return false;
        }

        if config.key.is_none() {
            config.key = Some(api::generate_key());
        }

        // Beside the key rather than in a row of its own, because they are made
        // at the same moment for the same reason and a machine with one and not
        // the other is a state nothing wants to reason about.
        if config.machine.is_none() {
            config.machine = Some(api::MachineId::random());
        }

        let Some(payload) = config.encode() else {
            return false;
        };

        self.set_config(PeerConfig::KEY, payload);
        true
    }

    /// Every link this machine is configured to make.
    pub(crate) fn peers(&self) -> Vec<(PeerId, Peer)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| Some((Peer::id_of(key)?, Peer::decode(value)?)))
            .collect()
    }

    /// Where every configured link stands.
    pub(crate) fn peer_states(&self) -> Vec<api::PeerLink> {
        let held = self.inner_peers().lock();
        let fast = self.inner_fast().lock();
        let faults = self.inner_faults().lock();

        self.peers()
            .into_iter()
            .map(|(id, _)| api::PeerLink {
                id,
                state: held.get(&id).copied().unwrap_or_default(),
                fast: fast.contains(&id),
                faults: faults.get(&id).copied().unwrap_or_default(),
            })
            .collect()
    }

    /// Say what one link has failed to carry, and tell everybody if it moved.
    pub(crate) fn set_peer_faults(&self, id: PeerId, faults: api::PeerFaults) {
        {
            let mut held = self.inner_faults().lock();

            if held.get(&id) == Some(&faults) {
                return;
            }

            // A link that has lost nothing is not kept, so that the ordinary
            // case is an empty map rather than a row of zeroes per peer.
            match faults.any() {
                true => held.insert(id, faults),
                false => held.remove(&id),
            };
        }

        self.notify(ClientEvent::PeersChanged);
    }

    /// Say whether one link is carrying over datagrams, and tell everybody if it
    /// moved.
    pub(crate) fn set_peer_fast(&self, id: PeerId, fast: bool) {
        {
            let mut held = self.inner_fast().lock();

            let moved = match fast {
                true => held.insert(id),
                false => held.remove(&id),
            };

            if !moved {
                return;
            }
        }

        self.notify(ClientEvent::PeersChanged);
    }

    /// Say where one link stands, and tell everybody if it moved.
    pub(crate) fn set_peer_state(&self, id: PeerId, state: PeerState) {
        {
            let mut held = self.inner_peers().lock();

            if held.get(&id) == Some(&state) {
                return;
            }

            held.insert(id, state);
        }

        self.notify(ClientEvent::PeersChanged);
    }

    /// Forget the links that are no longer configured.
    pub(crate) fn retain_peer_states(&self, live: &HashMap<PeerId, Peer>) {
        self.inner_fast().lock().retain(|id| live.contains_key(id));
        self.inner_faults()
            .lock()
            .retain(|id, _| live.contains_key(id));

        let mut held = self.inner_peers().lock();
        let before = held.len();
        held.retain(|id, _| live.contains_key(id));

        if held.len() != before {
            drop(held);
            self.notify(ClientEvent::PeersChanged);
        }
    }
}
