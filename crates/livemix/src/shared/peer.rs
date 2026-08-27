//! What this machine tells another livemix about itself, and who it lets in.
//!
//! The protocol is [`peer`], which is a crate of its own and shares nothing with
//! [`api`] but the machinery for defining one; the argument for that is in its
//! own docs. What is here is the state side: reading the credential back, and
//! making one the first time livemix runs.

use std::collections::HashMap;

use api::{Peer, PeerConfig, PeerId, PeerState};

use super::{ClientEvent, SharedState};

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

    /// Make a key and a name for this machine if it has none, and answer whether
    /// anything was made.
    ///
    /// **At startup rather than when the first peer is configured**, because the
    /// key is what somebody *pastes into the other machine* — so it has to exist
    /// before anybody goes looking for it, and a settings page that offered to
    /// generate one would be a step nobody could be expected to guess at.
    ///
    /// Never replaces either. Rolling a key is a deliberate act with a
    /// consequence — every peer already holding it stops being able to connect —
    /// and doing it as a side effect of starting up would be a desk that quietly
    /// forgets its links every time the machine reboots. Rolling the
    /// [`api::MachineId`] is worse and quieter: every subscription any other
    /// machine holds against this one is stored against that name, so a new one
    /// is a control surface that silently stops arriving where it was set up.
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
    ///
    /// Decoded on the way out for the reason the credential is: the list moves
    /// when a person edits it, which is rarely, and a second copy kept in step
    /// would cost more than the read.
    pub(crate) fn peers(&self) -> Vec<(PeerId, Peer)> {
        self.config()
            .lock()
            .iter()
            .filter_map(|(key, value)| Some((Peer::id_of(key)?, Peer::decode(value)?)))
            .collect()
    }

    /// Where every configured link stands.
    ///
    /// A peer nothing has tried yet reads as [`PeerState::Connecting`], which is
    /// where a link starts: the alternative is an entry that exists and says
    /// nothing, and every reader would have to decide separately what to draw
    /// for it.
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
    ///
    /// **The running total, not the increment.** The link keeps its own count
    /// and says where it stands; a caller that handed over deltas would make
    /// this the place that has to know when a conversation began, and the link
    /// is the only thing that does.
    ///
    /// Answers nothing when it has not moved, which is nearly every call: a
    /// link that is carrying perfectly is asked about this once a second and
    /// has the same nothing to say every time.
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
    ///
    /// **A different question from where it stands**, and reported separately
    /// for that reason: a link that gave up on the fast path is carrying
    /// perfectly well over the socket the browser uses, and folding the two
    /// together would make an optimisation look like a fault.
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
    ///
    /// Answers nothing when it has not moved, which is most calls: a link that
    /// is down retries on a clock, and every attempt would otherwise be an event
    /// to every browser saying it is still down.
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
    ///
    /// Called by the pass that starts and stops them, so the bookkeeping cannot
    /// outlive what it is about: a peer removed and one added later must not
    /// find the old one's state waiting for it.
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
