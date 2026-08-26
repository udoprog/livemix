//! Wiring a peer's stream into the port a rule says it feeds.
//!
//! **The control-plane half of the seam.** `network::feed` is the other half —
//! what a cycle is handed — and between the two there is nothing in the mixer
//! that knows the word "peer". This is where that stops being an aspiration: a
//! stored rule is matched against the patchbay, some of what it matches is a
//! peer's, and what comes of that is a port with a lock-free ring against it.
//!
//! # Why this is not the graph reconciler
//!
//! `graph::reconcile_graph_links` does the same matching and then asks the
//! daemon to make a link. A peer's port is not something the daemon has ever
//! heard of, so that pass must never see one — and it never does, because it
//! matches against its own registry snapshot (`graph.nodes_seen`), while a peer
//! is published into *shared state* and nowhere else. Two passes over two
//! snapshots, and the split is by construction rather than by a check either of
//! them could forget.
//!
//! # One reader
//!
//! A stream has one handover and a handover has one reading end, so two rules
//! naming the same peer port cannot both be fed: the second finds nothing to
//! claim and is left alone. That is a real limitation rather than an oversight —
//! what would fix it is a fan-out on the reading side, and nothing has asked for
//! one.

use std::collections::BTreeMap;
use std::mem;

use api::{Direction, GlobalId, GraphNode, GraphPort, PortId as ApiPortId};

use crate::audio::control;
use crate::mixer::PortIndex;
use crate::network::{Feed, Stream, Tap};
use crate::shared::SharedClient;

use super::bridge::Bridge;
use super::graph::DesiredLink;

impl Bridge {
    /// Bring the feeds and the taps into line with what is currently wired.
    ///
    /// Runs only when something moved it, which is a rule being edited or a peer
    /// saying what it offers. Both are rare and neither is in a cycle.
    ///
    /// **Both directions in one pass**, because they are one question asked
    /// twice: which of this desk's ports is joined to which of a link's streams,
    /// and which way it points.
    pub(super) fn reconcile_feeds(&mut self, client: &SharedClient) {
        if !mem::take(&mut self.feeds_dirty) {
            return;
        }

        let shared = client.shared();

        let index = |port: ApiPortId, channel: u32| -> Option<PortIndex> {
            self.to_port.get(&port)?.index(channel as usize)
        };

        // **What a rule names**, which is one of the far end's offers: it was
        // published as a port in the patchbay, so it is matched exactly as an
        // interface is, and what comes back is a global id the engine turns into
        // a stream.
        let (mut feeding, mut tapping) = {
            let nodes = shared.graph_nodes().lock();
            let ports = shared.graph_ports().lock();
            let desired = || self.graph.desired.values();

            let resolve = |wanted: Vec<(GlobalId, PortIndex)>| {
                wanted
                    .into_iter()
                    .filter_map(|(id, port)| Some((self.engine.stream_at(id)?, port)))
                    .collect::<Vec<_>>()
            };

            (
                resolve(wanted_wires(
                    &nodes,
                    &ports,
                    desired(),
                    index,
                    Direction::Input,
                )),
                resolve(wanted_wires(
                    &nodes,
                    &ports,
                    desired(),
                    index,
                    Direction::Output,
                )),
            )
        };

        // **And what this end offered**, which is not a rule at all. An offer
        // names one of this desk's own ports, so what a stream carries is
        // settled by the offer itself and there is nothing to match: a peer
        // sending into it is sending into that port, and this desk's output goes
        // out of it. See `peer::offering`.
        for (stream, port, accepts) in self.engine.own() {
            // Channel zero, because a MIDI port is mono: what a message is on is
            // the message's own channel and no part of how the port is laid out.
            let Some(port) = index(port, 0) else {
                continue;
            };

            let pair = (stream, port);

            let side = match accepts {
                true => &mut feeding,
                false => &mut tapping,
            };

            if !side.contains(&pair) {
                side.push(pair);
            }
        }

        self.wire_feeds(feeding);
        self.wire_taps(tapping);
    }

    /// The streams arriving into this desk's ports.
    fn wire_feeds(&mut self, wanted: Vec<(Stream, PortIndex)>) {
        // What is no longer wanted, given back rather than dropped: the writing
        // end is still in the engine's table and still being fed by the link, so
        // a receiver let go is a stream that can never be read again. See
        // `Engine::release`.
        let standing = mem::take(&mut self.feeds);

        for (port, feed) in standing {
            if wanted.contains(&(feed.at(), port)) {
                self.feeds.push((port, feed));
                continue;
            }

            tracing::debug!(?port, at = ?feed.at(), "A link's stream no longer feeds a port");
            self.engine.release(feed.at(), feed.into_receiver());
        }

        // And what is newly wanted. A stream nothing can be claimed for is one
        // somebody else is already reading, or one whose offer has not arrived
        // yet — the second fixes itself, because publishing the port is what
        // dirties this pass.
        for (at, port) in wanted {
            if self.feeds.iter().any(|(p, f)| *p == port && f.at() == at) {
                continue;
            }

            let Some(rx) = self.engine.claim(at) else {
                tracing::debug!(?port, ?at, "Nothing to claim for a link's stream");
                continue;
            };

            tracing::debug!(?port, ?at, "A link's stream now feeds a port");

            // What it carries was settled when it was offered, so this reads it
            // rather than deciding it; see `Engine::frames_of`.
            self.feeds.push((
                port,
                match self.engine.frames_of(at) {
                    0 => Feed::new(at, rx),
                    frames => Feed::blocks(at, rx, frames),
                },
            ));
        }
    }

    /// The streams leaving from them; [`Bridge::wire_feeds`] the other way round.
    fn wire_taps(&mut self, wanted: Vec<(Stream, PortIndex)>) {
        let standing = mem::take(&mut self.taps);

        for (port, tap) in standing {
            if wanted.contains(&(tap.at(), port)) {
                self.taps.push((port, tap));
                continue;
            }

            tracing::debug!(?port, at = ?tap.at(), "A port no longer feeds a link's stream");
            self.engine.release_writing(tap.at(), tap.into_sender());
        }

        for (at, port) in wanted {
            if self.taps.iter().any(|(p, t)| *p == port && t.at() == at) {
                continue;
            }

            let Some(tx) = self.engine.write(at) else {
                tracing::debug!(?port, ?at, "Nothing to write for a link's stream");
                continue;
            };

            tracing::debug!(?port, ?at, "A port now feeds a link's stream");

            self.taps.push((
                port,
                match self.engine.frames_of(at) {
                    0 => Tap::new(at, tx),
                    frames => Tap::blocks(at, tx, frames),
                },
            ));
        }
    }
}

/// Which of the desk's ports a link's streams are wired to, one way round.
///
/// Answered rather than applied, which is what makes the deciding testable: what
/// comes back is a pair per wire, and whether it is the right set is the whole
/// question. `index` is how a stored rule's own end — a port and a channel — is
/// resolved to the number a cycle knows it by.
///
/// `direction` is the desk's own end, so [`Direction::Input`] answers what feeds
/// this desk and [`Direction::Output`] what leaves it. One function for both,
/// because a wire read the wrong way round is the one mistake worth making
/// impossible to make twice.
pub(super) fn wanted_wires<'a>(
    nodes: &BTreeMap<GlobalId, GraphNode>,
    ports: &BTreeMap<GlobalId, GraphPort>,
    desired: impl Iterator<Item = &'a DesiredLink>,
    index: impl Fn(ApiPortId, u32) -> Option<PortIndex>,
    direction: Direction,
) -> Vec<(GlobalId, PortIndex)> {
    let mut wanted = Vec::new();

    for want in desired {
        if !want.enabled || want.direction != direction {
            continue;
        }

        let Some(port) = index(want.port, want.channel) else {
            continue;
        };

        for (_, id) in control::matching_ports(nodes, ports, &want.rule, want.direction) {
            // Everything the daemon knows about is the graph reconciler's, and
            // it is standing right beside this one matching the same rule
            // against its own snapshot. This pass takes only what it could not
            // possibly have seen.
            if !crate::network::is_remote(id) {
                continue;
            }

            let pair = (id, port);

            // A rule that fans out onto two of one peer's ports names this desk
            // port twice, and one port takes one feed: the same "one reader"
            // this module is about, seen from the other side.
            if !wanted.contains(&pair) {
                wanted.push(pair);
            }
        }
    }

    wanted
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use api::{Direction, GlobalId, GraphNode, GraphPort, PortId as ApiPortId, Rule};

    use crate::mixer::PortIndex;
    use crate::network::{LinkId, Shown};

    use super::super::graph::DesiredLink;
    use super::wanted_wires;

    /// One peer's offers, published exactly as a link publishes them — so what a
    /// rule is matched against here is what a rule would be matched against out
    /// there, properties and all.
    fn peer(
        whose: crate::network::Whose,
        offers: &[Shown],
    ) -> (BTreeMap<GlobalId, GraphNode>, BTreeMap<GlobalId, GraphPort>) {
        let (node, ports) = crate::network::publish(whose, "stage left", offers);

        (
            BTreeMap::from([(node.id, node)]),
            ports.into_iter().map(|port| (port.id, port)).collect(),
        )
    }

    fn sends(stream: u32, name: &str) -> Shown {
        Shown {
            stream: peer::StreamId::new(stream),
            name: name.to_owned(),
            midi: true,
            frames: 0,
            accepts: false,
        }
    }

    fn accepts(stream: u32, name: &str) -> Shown {
        Shown {
            stream: peer::StreamId::new(stream),
            name: name.to_owned(),
            midi: true,
            frames: 0,
            accepts: true,
        }
    }

    fn want(rule: &str, port: u32) -> DesiredLink {
        DesiredLink {
            port: ApiPortId::new(port as u64),
            channel: 0,
            direction: Direction::Input,
            rule: Rule::parse(rule).expect("a rule"),
            enabled: true,
        }
    }

    /// The index a rule's own end resolves to, standing in for the bridge's port
    /// table: a desk with one port on it, at a number nothing else uses.
    fn index(port: ApiPortId, channel: u32) -> Option<PortIndex> {
        (channel == 0).then(|| PortIndex::new(port.get() as u32 + 100))
    }

    /// **A rule naming a peer's port is a feed.** The whole of the seam from the
    /// control plane's side: what livemix already had — a stored rule, matched
    /// against the patchbay — is what decides that a link carries into a port,
    /// and nothing new was needed to say it.
    #[test]
    fn a_rule_naming_a_peers_port_is_a_feed() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let (nodes, ports) = peer(whose, &[sends(1, "keys")]);

        let desired = [want("node.name ~ \"^peer\\\\.\"", 3)];

        assert_eq!(
            wanted_wires(&nodes, &ports, desired.iter(), index, Direction::Input),
            [(
                crate::network::port_of(whose, peer::StreamId::new(1)).expect("an identifier"),
                PortIndex::new(103)
            )]
        );
    }

    /// And a rule naming something the daemon knows about is *not*: that one is
    /// the graph reconciler's, standing beside this pass and matching the same
    /// rule against its own snapshot. Two passes over two snapshots, and a port
    /// belongs to exactly one of them.
    #[test]
    fn a_rule_naming_a_local_port_is_not() {
        let mut props = api::Props::default();
        props.insert("node.name".to_owned(), "peer.local".to_owned());
        let node = GraphNode {
            id: GlobalId::new(41),
            props,
        };

        let mut props = api::Props::default();
        props.insert("port.name".to_owned(), "capture_1".to_owned());
        let port = GraphPort {
            id: GlobalId::new(42),
            node: node.id,
            direction: Direction::Output,
            props,
        };

        let nodes = BTreeMap::from([(node.id, node)]);
        let ports = BTreeMap::from([(port.id, port)]);

        let desired = [want("node.name ~ \"^peer\\\\.\"", 3)];

        assert!(wanted_wires(&nodes, &ports, desired.iter(), index, Direction::Input).is_empty());
    }

    /// **A rule pointing the other way is a tap, not a feed.** It names
    /// somewhere to send, and reading it as a feed would wire a destination as a
    /// source: a link that could never carry anything, in the one direction
    /// nothing else would notice was missing.
    #[test]
    fn a_rule_that_names_somewhere_to_send_is_a_tap() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let (nodes, ports) = peer(whose, &[accepts(1, "keys")]);

        let mut out = want("node.name ~ \"^peer\\\\.\"", 3);
        out.direction = Direction::Output;

        // Nothing feeds this desk...
        assert!(
            wanted_wires(
                &nodes,
                &ports,
                [out.clone()].iter(),
                index,
                Direction::Input
            )
            .is_empty()
        );

        // ...and what leaves it is the stream the far end said it would take.
        assert_eq!(
            wanted_wires(&nodes, &ports, [out].iter(), index, Direction::Output),
            [(
                crate::network::port_of(whose, peer::StreamId::new(1)).expect("an identifier"),
                PortIndex::new(103)
            )]
        );
    }

    /// A rule that is stored but switched off names nothing, which is what makes
    /// unticking one the same gesture whichever side of the seam it lands on.
    #[test]
    fn a_rule_that_is_off_names_nothing() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let (nodes, ports) = peer(whose, &[sends(1, "keys")]);

        let mut off = want("node.name ~ \"^peer\\\\.\"", 3);
        off.enabled = false;

        assert!(wanted_wires(&nodes, &ports, [off].iter(), index, Direction::Input).is_empty());
    }

    /// **A rule fans out, and one port takes one feed.** A rule matching a whole
    /// peer names every stream it offers, and a desk port can only be fed by one
    /// of them: the pair is named once, and which one it is is settled by the
    /// order the patchbay holds them in rather than by a race.
    #[test]
    fn one_port_takes_one_feed() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let (nodes, ports) = peer(whose, &[sends(1, "keys"), sends(2, "pads")]);

        let desired = [want("node.name ~ \"^peer\\\\.\"", 3)];
        let wanted = wanted_wires(&nodes, &ports, desired.iter(), index, Direction::Input);

        // Both are named, because both match — and the one reader per stream is
        // what the claim settles. What must not happen is the same pair twice.
        assert_eq!(wanted.len(), 2);
        assert_ne!(wanted[0].0, wanted[1].0);
    }

    /// A rule whose own end is a channel the port does not have resolves to
    /// nothing, the same settled answer the graph reconciler reads it as.
    #[test]
    fn a_channel_the_port_does_not_have_is_no_feed() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let (nodes, ports) = peer(whose, &[sends(1, "keys")]);

        let mut second = want("node.name ~ \"^peer\\\\.\"", 3);
        second.channel = 1;

        assert!(wanted_wires(&nodes, &ports, [second].iter(), index, Direction::Input).is_empty());
    }
}
