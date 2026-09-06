//! Wiring a peer's stream into the port a rule says it feeds.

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
    pub(super) fn drop_instrument(&mut self, mixer: &mut crate::mixer::Processor) {
        if let Some(mut inject) = self.inject.take() {
            for (index, notes) in inject.retarget(Vec::new()) {
                let id = mixer
                    .input_channels
                    .get(index)
                    .and_then(|(slot, _)| mixer.inputs.get(slot))
                    .map(|input| input.id);
                if let Some(id) = id {
                    mixer.release_input_notes(id, &notes);
                }
            }
        }
        self.instrument_ports.clear();
    }

    /// Bring the feeds and the taps into line with what is currently wired.
    pub(super) fn reconcile_feeds(
        &mut self,
        client: &SharedClient,
        mixer: &mut crate::mixer::Processor,
    ) {
        if !mem::take(&mut self.feeds_dirty) {
            return;
        }

        let shared = client.shared();

        let index = |port: ApiPortId, channel: u32| -> Option<PortIndex> {
            self.to_port.get(&port)?.index(channel as usize)
        };
        let wire_index = |port: ApiPortId, channel: u32, midi: bool| -> Option<PortIndex> {
            let mapping = self.to_port.get(&port)?;
            if midi != (channel as usize >= mapping.audio_channels) {
                return None;
            }
            mapping.index(channel as usize)
        };

        let (struck, mut feeding, mut tapping) = {
            let nodes = shared.graph_nodes().lock();
            let ports = shared.graph_ports().lock();
            let desired = || self.graph.desired.values();

            let resolve = |wanted: Vec<(GlobalId, PortIndex)>| {
                wanted
                    .into_iter()
                    .filter_map(|(id, port)| Some((self.engine.stream_at(id)?, port)))
                    .collect::<Vec<_>>()
            };

            let mut feeding = wanted_wires(&nodes, &ports, desired(), wire_index, Direction::Input);

            let struck = take_instrument_wire(&mut feeding);

            (
                struck,
                resolve(feeding),
                resolve(wanted_wires(
                    &nodes,
                    &ports,
                    desired(),
                    wire_index,
                    Direction::Output,
                )),
            )
        };

        for (stream, port, accepts) in self.engine.own() {
            let channel = if self.engine.frames_of(stream) == 0 {
                self.to_port
                    .get(&port)
                    .map(|p| p.audio_channels as u32)
                    .unwrap_or(0)
            } else {
                0
            };
            let Some(port) = index(port, channel) else {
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
        self.instrument_ports.clone_from(&struck);

        // The queue is a source of bytes rather than something bound to an
        // index, so a rule that moved to another channel carries it across.
        // Dropping it here would take the only reading end there was.
        let replacement = if struck.is_empty() {
            None
        } else {
            client.shared().take_virtual_inject()
        };

        if let Some(inject) = self.inject.as_mut() {
            let keep = if replacement.is_some() {
                Vec::new()
            } else {
                struck.clone()
            };
            for (index, notes) in inject.retarget(keep) {
                let id = mixer
                    .input_channels
                    .get(index)
                    .and_then(|(slot, _)| mixer.inputs.get(slot))
                    .map(|input| input.id);
                if let Some(id) = id {
                    mixer.release_input_notes(id, &notes);
                }
            }
        }

        if struck.is_empty() {
            self.inject = None;
        } else if let Some(rx) = replacement {
            self.inject = Some(crate::mixer::Injection::new(struck, rx));
        }
    }

    /// The streams arriving into this desk's ports.
    fn wire_feeds(&mut self, wanted: Vec<(Stream, PortIndex)>) {
        let standing = mem::take(&mut self.feeds);

        for (port, feed) in standing {
            if wanted.contains(&(feed.at(), port)) {
                self.feeds.push((port, feed));
                continue;
            }

            tracing::debug!(?port, at = ?feed.at(), "A link's stream no longer feeds a port");
            self.engine.release(feed.at(), feed.into_receiver());
        }

        for (at, port) in wanted {
            if self.feeds.iter().any(|(p, f)| *p == port && f.at() == at) {
                continue;
            }

            let Some(rx) = self.engine.claim(at) else {
                tracing::debug!(?port, ?at, "Nothing to claim for a link's stream");
                continue;
            };

            tracing::debug!(?port, ?at, "A link's stream now feeds a port");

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

/// Take the virtual instrument's own wire out of what `wanted_wires` found, and
/// say which of the desk's ports it goes to.
///
/// **It has to come out before the rest resolves**, because the rest resolves
/// against the streams a peer's link is carrying and the instrument has no
/// link: its bytes come from a queue this process wrote, and asking the engine
/// for a stream at this identifier would drop the wire without a word.
///
/// The queue is drained once and replayed to each selected endpoint.
pub(super) fn take_instrument_wire(wanted: &mut Vec<(GlobalId, PortIndex)>) -> Vec<PortIndex> {
    let mut mine = Vec::new();

    wanted.retain(|&(id, port)| {
        if id != api::VIRTUAL_INSTRUMENT_PORT {
            return true;
        }

        mine.push(port);

        false
    });

    mine.sort_unstable();
    mine.dedup();
    mine
}

/// Which of the desk's ports a link's streams are wired to, one way round.
pub(super) fn wanted_wires<'a>(
    nodes: &BTreeMap<GlobalId, GraphNode>,
    ports: &BTreeMap<GlobalId, GraphPort>,
    desired: impl Iterator<Item = &'a DesiredLink>,
    index: impl Fn(ApiPortId, u32, bool) -> Option<PortIndex>,
    direction: Direction,
) -> Vec<(GlobalId, PortIndex)> {
    let mut wanted = Vec::new();

    for want in desired {
        if !want.enabled || want.direction != direction {
            continue;
        }

        for (_, id) in control::matching_ports(nodes, ports, &want.rule, want.direction) {
            if !crate::network::is_remote(id) && !api::is_synthetic(id) {
                continue;
            }

            let Some(port) = ports
                .get(&id)
                .and_then(|peer| index(want.port, want.channel, peer.is_midi()))
            else {
                continue;
            };

            let pair = (id, port);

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
    use super::{take_instrument_wire, wanted_wires};

    #[test]
    fn a_virtual_connection_exists_before_a_queue_and_recovers_from_a_replaced_queue() {
        use super::super::bridge::{Bridge, PortMapping};
        use crate::mixer::testing::Rig;
        use api::Kind;
        use std::sync::Arc;

        let shared =
            crate::shared::Shared::from_config(&crate::config::Config::new()).expect("desk");
        let client = shared.notify_client();
        let state = shared.shared();
        state.set_virtual_instrument(true);

        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Stereo)
            .midi_output()
            .direct(0, 0)
            .build();
        let port = rig.mixer.inputs[0].id;
        let mut bridge = Bridge::new(Arc::new(crate::network::Engine::default()), None);
        bridge.to_port.insert(
            port,
            PortMapping {
                direction: client::Direction::Input,
                channels: (0..3).map(client::PortId::new).collect(),
                audio_channels: 2,
                device: None,
                slot: 0,
            },
        );
        bridge.graph.desired.insert(
            api::GraphLinkId::new(1),
            DesiredLink {
                port,
                channel: 2,
                direction: Direction::Input,
                rule: Rule::parse(&format!("node.name == {:?}", api::VIRTUAL_INSTRUMENT_NAME))
                    .expect("rule"),
                enabled: true,
            },
        );
        bridge.feeds_dirty = true;
        bridge.reconcile_feeds(&client, &mut rig.mixer);
        assert_eq!(bridge.instrument_ports, [PortIndex::new(2)]);
        assert!(
            bridge.inject.is_none(),
            "the connected meter must not require a first strike"
        );

        state.virtual_note(60, 96);
        bridge.feeds_dirty = true;
        bridge.reconcile_feeds(&client, &mut rig.mixer);
        rig.exchange_injection(&mut bridge.inject);
        rig.cycle().expect("first strike");
        assert_eq!(rig.published_midi(0), [(0, vec![0x90, 60, 96])]);
        rig.exchange_injection(&mut bridge.inject);

        state.set_virtual_instrument(false);
        state.set_virtual_instrument(true);
        bridge.drop_instrument(&mut rig.mixer);
        bridge.feeds_dirty = true;
        bridge.reconcile_feeds(&client, &mut rig.mixer);
        rig.cycle().expect("old source released");
        assert_eq!(rig.published_midi(0), [(0, vec![0x80, 60, 0])]);

        state.virtual_note(62, 80);
        bridge.feeds_dirty = true;
        bridge.reconcile_feeds(&client, &mut rig.mixer);
        rig.exchange_injection(&mut bridge.inject);
        rig.cycle().expect("replacement source");
        assert_eq!(rig.published_midi(0), [(0, vec![0x90, 62, 80])]);
    }

    /// The instrument, published exactly as shared state publishes it, in the
    /// two maps a rule is matched against.
    fn instrument() -> (BTreeMap<GlobalId, GraphNode>, BTreeMap<GlobalId, GraphPort>) {
        let (node, port) = crate::shared::virtual_instrument::published();

        (
            BTreeMap::from([(node.id, node)]),
            BTreeMap::from([(port.id, port)]),
        )
    }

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
    fn index(port: ApiPortId, channel: u32, _: bool) -> Option<PortIndex> {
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

        assert_eq!(wanted.len(), 2);
        assert_ne!(wanted[0].0, wanted[1].0);
    }

    /// **A rule naming the virtual instrument is a wire like a peer's**, which
    /// is the whole of what makes the device a device: the same stored rule,
    /// matched against the same patchbay, resolved by the same pass. Before
    /// this, a synthetic identifier was skipped here with every other one that
    /// was not a peer's, and a person naming the instrument on a channel got
    /// nothing at all.
    #[test]
    fn a_rule_naming_the_instrument_is_a_wire() {
        let (nodes, ports) = instrument();

        let rule = format!("node.name == {:?}", api::VIRTUAL_INSTRUMENT_NAME);
        let desired = [want(&rule, 3)];

        assert_eq!(
            wanted_wires(&nodes, &ports, desired.iter(), index, Direction::Input),
            [(api::VIRTUAL_INSTRUMENT_PORT, PortIndex::new(103))]
        );
    }

    /// **The instrument's wire comes out before the rest resolves.** What is
    /// left is what the engine has a stream for; what came out is the port the
    /// strike queue is drained into. Asking the engine for a stream at a
    /// synthetic identifier answers nothing, so a wire left in would be dropped
    /// on the floor and every strike would go nowhere.
    #[test]
    fn the_instruments_wire_is_partitioned_out() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let (mut nodes, mut ports) = peer(whose, &[sends(1, "keys")]);

        let (node, port) = crate::shared::virtual_instrument::published();
        nodes.insert(node.id, node);
        ports.insert(port.id, port);

        let desired = [want("node.name ~ \".\"", 3)];
        let mut wanted = wanted_wires(&nodes, &ports, desired.iter(), index, Direction::Input);

        assert_eq!(wanted.len(), 2);

        assert_eq!(take_instrument_wire(&mut wanted), [PortIndex::new(103)]);

        assert_eq!(
            wanted,
            [(
                crate::network::port_of(whose, peer::StreamId::new(1)).expect("an identifier"),
                PortIndex::new(103)
            )]
        );
    }

    /// One reading end fans out to every selected MIDI endpoint.
    #[test]
    fn every_channel_takes_the_strike_queue() {
        let mut wanted = vec![
            (api::VIRTUAL_INSTRUMENT_PORT, PortIndex::new(9)),
            (api::VIRTUAL_INSTRUMENT_PORT, PortIndex::new(4)),
            (api::VIRTUAL_INSTRUMENT_PORT, PortIndex::new(7)),
        ];

        assert_eq!(
            take_instrument_wire(&mut wanted),
            [PortIndex::new(4), PortIndex::new(7), PortIndex::new(9)]
        );
        assert!(wanted.is_empty());
    }

    /// Nothing naming the instrument leaves the pass exactly as it was, which is
    /// what makes the partition free on a desk that has never turned it on.
    #[test]
    fn a_pass_that_names_no_instrument_keeps_everything() {
        let whose = crate::network::Whose::of(None, LinkId::next());
        let peer_port = crate::network::port_of(whose, peer::StreamId::new(1)).expect("an id");

        let mut wanted = vec![(peer_port, PortIndex::new(103))];

        assert!(take_instrument_wire(&mut wanted).is_empty());
        assert_eq!(wanted, [(peer_port, PortIndex::new(103))]);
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
