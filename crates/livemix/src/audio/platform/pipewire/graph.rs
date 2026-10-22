//! Persistent links, reconciled against the graph that is actually up.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use api::{AudioBackendKind, GraphLinkId, PortId as ApiPortId};
use std::time::{Duration, Instant};

use client::{
    Direction, GlobalId, GraphConnection, GraphLinkObjectId, LinkState, NodeState, Stream,
};
use protocol::{Properties, prop};

use crate::SharedClient;
use crate::mixer::{PortIndex, Processor};

use super::Bridge;
use super::format::WANTED_DEFAULT_RATE;
use super::targets::{self, AppTarget, Decision, Seen, Stage};

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone, PartialEq)]
pub(super) struct DesiredLink {
    pub(super) port: ApiPortId,
    pub(super) target: api::LinkTarget,
    pub(super) direction: api::Direction,
    pub(super) rule: api::Rule,
    pub(super) enabled: bool,
    pub(super) exclusive: bool,
}

/// Where one end of a rule's link attaches, or why it does not.
pub(super) enum Endpoint {
    At(GlobalId, GlobalId),
    Absent,
    Pending,
}

/// One wire of a rule: the strip channel, and the port out in the graph.
pub(super) type WireKey = (u32, GlobalId);

/// One wire a rule wants made: the strip channel, and the node and port out in
/// the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WantedWire {
    pub(super) channel: u32,
    pub(super) node: GlobalId,
    pub(super) port: GlobalId,
}

/// One wire of a rule placed in the graph: the wire, and the node and port it
/// lands on at livemix's end.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placed {
    pub(super) wire: WantedWire,
    pub(super) node: GlobalId,
    pub(super) own: GlobalId,
}

/// How long a link of ours may sit without a format before it is taken for
/// one that will never carry anything, and made again.
pub(super) const STUCK_AFTER: Duration = Duration::from_secs(5);

/// How many times in a row one wire's link is made again after it failed to
/// carry anything, before the rule is shown as refused instead.
pub(super) const MAX_REMAKES: u32 = 3;

/// A graph link this backend has created (or is waiting to bind).
pub(super) struct LiveLink {
    pub(super) object: GraphLinkObjectId,
    pub(super) global: Option<GlobalId>,
    /// The port at livemix's end.
    pub(super) own: GlobalId,
    /// The external node at the far end.
    pub(super) peer: GlobalId,
    /// What the daemon last said of the link, if anything yet.
    pub(super) state: Option<LinkState>,
    /// When it was asked for; a link that has not carried anything some
    /// while after is stuck. `None` is never taken for stuck.
    pub(super) since: Option<Instant>,
    /// The link, or the node at its far end, went into error: it carries
    /// nothing however long it stands.
    pub(super) broken: bool,
}

impl LiveLink {
    /// Whether this link is standing without carrying anything, and will not.
    fn unhealthy(&self, now: Instant) -> bool {
        if self.broken {
            return true;
        }

        if self.state.is_some_and(LinkState::is_flowing) {
            return false;
        }

        self.since
            .is_some_and(|since| now.saturating_duration_since(since) >= STUCK_AFTER)
    }
}

/// Reconciles the set of desired persistent graph links against the live
/// PipeWire graph, creating links when both endpoints are present and
/// recreating them when an endpoint disappears and later returns.
#[derive(Default)]
pub(super) struct GraphLinkReconciler {
    pub(super) desired: HashMap<GraphLinkId, DesiredLink>,
    pub(super) created: HashMap<GraphLinkId, HashMap<WireKey, LiveLink>>,
    pub(super) by_object: HashMap<GraphLinkObjectId, (GraphLinkId, WireKey)>,
    /// The wires of each rule whose last link was refused, so a rule is shown
    /// as refused until every one of them is linked.
    pub(super) refused: HashMap<GraphLinkId, HashSet<WireKey>>,
    /// How many times in a row each wire's link has been made again after it
    /// failed to carry anything; see [`MAX_REMAKES`].
    pub(super) remakes: HashMap<(GraphLinkId, WireKey), u32>,
    /// The apps livemix pointed at a strip rather than linking them, by the
    /// rule and the app's node; see `targets`.
    pub(super) app_targets: HashMap<(GraphLinkId, GlobalId), AppTarget>,
    /// Links somebody else made that an exclusive rule asked to have taken
    /// down, so each is asked for once rather than on every pass.
    pub(super) unlinking: HashSet<GlobalId>,
    pub(super) nodes_seen: BTreeMap<api::GlobalId, api::GraphNode>,
    pub(super) ports_seen: BTreeMap<api::GlobalId, api::GraphPort>,
    pub(super) dirty: bool,
    /// Leave every link to a node livemix does not own alone: make none and
    /// take none down, so a second desk can watch the graph without touching it.
    pub(super) unlinked: bool,
}

impl Bridge {
    /// Record that a link we created has bound to a global id.
    pub(super) fn note_graph_link_created(
        &mut self,
        client: &SharedClient,
        object: GraphLinkObjectId,
        id: GlobalId,
    ) {
        if let Some(&(glid, key)) = self.graph.by_object.get(&object)
            && let Some(live) = self
                .graph
                .created
                .get_mut(&glid)
                .and_then(|m| m.get_mut(&key))
        {
            live.global = Some(id);
            self.graph.dirty = true;
            self.clear_refused(client, glid, key);
        }
    }

    /// Forget that one wire of a rule was refused, and stop showing the rule
    /// as refused once none of its wires are.
    fn clear_refused(&mut self, client: &SharedClient, glid: GraphLinkId, key: WireKey) {
        if let Some(refused) = self.graph.refused.get_mut(&glid) {
            refused.remove(&key);

            if !refused.is_empty() {
                return;
            }

            self.graph.refused.remove(&glid);
        }

        client.shared().set_graph_link_failed(glid, false);
    }

    /// Whether the wire a link of ours was asked for is already joined by a
    /// link somebody else made, which is what a refusal for a link that
    /// already exists means.
    pub(super) fn joined_by_other(&self, object: GraphLinkObjectId, stream: &Stream) -> bool {
        let Some(&(glid, (channel, ext))) = self.graph.by_object.get(&object) else {
            return false;
        };

        let Some(want) = self.graph.desired.get(&glid) else {
            return false;
        };

        match self.wire_endpoint(want.port, channel as usize, stream) {
            Endpoint::At(_, own) => joined_by_other(stream, own, ext),
            Endpoint::Absent | Endpoint::Pending => false,
        }
    }

    /// Record that a link we created has gone, so it is made again as soon as
    /// both of its ends are there to name.
    pub(super) fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, key)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&key);
            }

            self.graph.dirty = true;
        }
    }

    /// **What the daemon says of a link of ours.** One carrying data has
    /// proven its wire, so its earlier remakes are forgotten; one in error is
    /// taken down and made again on the next pass.
    pub(super) fn note_graph_link_state(&mut self, object: GraphLinkObjectId, state: LinkState) {
        let Some(&(glid, key)) = self.graph.by_object.get(&object) else {
            return;
        };

        let Some(live) = self
            .graph
            .created
            .get_mut(&glid)
            .and_then(|m| m.get_mut(&key))
        else {
            return;
        };

        live.state = Some(state);
        self.latency_dirty = true;

        if state.is_flowing() {
            self.graph.remakes.remove(&(glid, key));
        }

        if state == LinkState::Error {
            live.broken = true;
            self.graph.dirty = true;
        }
    }

    /// **A node at the far end of links of ours changed state.** When it goes
    /// into error (a Bluetooth transport failing during a profile switch) its
    /// links can stand on without ever carrying anything again, so they count
    /// as not made: taken down, and made again once it is out of error.
    pub(super) fn note_peer_node_state(&mut self, node: GlobalId, state: NodeState) {
        if state == NodeState::Error {
            for live in self.graph.created.values_mut().flat_map(|m| m.values_mut()) {
                if live.peer == node {
                    live.broken = true;
                    self.latency_dirty = true;
                }
            }
        }

        self.graph.dirty = true;
    }

    /// Mark the graph for a pass once a link of ours has sat long enough
    /// without carrying anything, answering how long until the next one
    /// would, in milliseconds, for the poll.
    pub(super) fn stuck_link_timeout(&mut self, now: Instant) -> Option<i32> {
        let mut next = None::<Duration>;

        for live in self.graph.created.values_mut().flat_map(|m| m.values_mut()) {
            if live.broken || live.state.is_some_and(LinkState::is_flowing) {
                continue;
            }

            let Some(since) = live.since else {
                continue;
            };

            let left = (since + STUCK_AFTER).saturating_duration_since(now);

            if left.is_zero() {
                live.broken = true;
                self.graph.dirty = true;
                self.latency_dirty = true;
                continue;
            }

            next = Some(next.map_or(left, |next| next.min(left)));
        }

        for target in self.graph.app_targets.values() {
            let deadline = match (target.stage, target.stalled) {
                (Stage::Held, Some(stalled)) if target.unsticks < targets::MAX_UNSTICKS => {
                    stalled + targets::STALL_AFTER
                }
                (Stage::Waiting, _) => target.since + targets::TARGET_GRACE,
                _ => continue,
            };

            let left = deadline.saturating_duration_since(now);

            if left.is_zero() {
                self.graph.dirty = true;
                continue;
            }

            next = Some(next.map_or(left, |next| next.min(left)));
        }

        next.map(|left| i32::try_from(left.as_millis()).unwrap_or(i32::MAX).max(1))
    }

    /// **Whether a link in the graph carries data**, as far as livemix
    /// knows: one of ours does once the daemon says it has a format and
    /// buffers, and not while it is broken; anybody else's is taken at its
    /// word. Latency is only followed over links that carry.
    pub(super) fn carrying(&self, link: GlobalId) -> bool {
        let ours = self
            .graph
            .created
            .values()
            .flat_map(|m| m.values())
            .find(|live| live.global == Some(link));

        match ours {
            Some(live) => !live.broken && live.state.is_none_or(LinkState::is_flowing),
            None => true,
        }
    }

    /// **A port that has gone takes every link of ours on it along**, bound or
    /// not, answering the handles to let go of. The daemon hands a removed
    /// port's id out again, often to the port of the node replacing it (a
    /// Bluetooth headset switching profile), and a link still remembered under
    /// that id would stand for the new port and never be made.
    pub(super) fn note_graph_port_removed(&mut self, port: GlobalId) -> Vec<GraphLinkObjectId> {
        let mut gone = Vec::new();

        for links in self.graph.created.values_mut() {
            links.retain(|&(_, ext), live| {
                if ext != port && live.own != port {
                    return true;
                }

                gone.push(live.object);
                false
            });
        }

        self.graph.created.retain(|_, links| !links.is_empty());
        self.graph.remakes.retain(|&(_, (_, ext)), _| ext != port);

        for object in &gone {
            self.graph.by_object.remove(object);
        }

        if !gone.is_empty() {
            self.graph.dirty = true;
        }

        gone
    }

    /// Record that a link we asked for was refused, so the next pass asks for
    /// it again rather than believing it already made one, and so the rule
    /// behind it can be shown as refused rather than merely silent. Warns
    /// once per problem rather than once per retry: a link that stays unable
    /// to bind is asked for again every time the graph moves, and would
    /// otherwise warn forever with nothing to show for it.
    ///
    /// A refusal because somebody else already joined the same ports
    /// (`joined`) is no failure: that link carries the rule, and is kept.
    pub(super) fn note_graph_link_failed(
        &mut self,
        client: &SharedClient,
        object: GraphLinkObjectId,
        error: &str,
        joined: bool,
    ) {
        let Some((glid, key)) = self.graph.by_object.remove(&object) else {
            return;
        };

        if let Some(m) = self.graph.created.get_mut(&glid) {
            m.remove(&key);
        }

        if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
            self.graph.created.remove(&glid);
        }

        if joined {
            tracing::debug!(
                ?glid,
                ?key,
                error,
                "A link a rule asked for is already there"
            );
            self.clear_refused(client, glid, key);
            return;
        }

        self.graph.refused.entry(glid).or_default().insert(key);

        if client.shared().set_graph_link_failed(glid, true) {
            tracing::warn!(
                ?glid,
                ?key,
                error,
                "The daemon refused a link a rule asked for; it will be asked for \
                 again when the graph next moves"
            );
        }
    }

    /// Reconcile desired graph links, the streams they land on and the
    /// external-port mirror against the live graph. Coalesced: only runs when
    /// the graph or desired set changed.
    pub(super) fn reconcile_graph(
        &mut self,
        client: &SharedClient,
        mixer: &mut Processor,
        stream: &mut Stream,
    ) -> Result<()> {
        if !self.graph.dirty {
            if self.rebuild_endpoints() {
                self.sync_formats(mixer, stream);
            }

            return Ok(());
        }

        self.graph.dirty = false;

        self.publish_graph(client, stream);

        if !self.graph.unlinked {
            let rate = match mixer.graph_rate {
                0 => WANTED_DEFAULT_RATE,
                rate => rate,
            };

            self.reconcile_streams(rate, stream)?;
        }

        if self.rebuild_endpoints() {
            self.sync_formats(mixer, stream);
        }

        if !self.graph.unlinked {
            self.reconcile_graph_links(client, stream)?;
        }

        self.publish_foreign_links(client, stream);
        Ok(())
    }

    /// Read one rule afresh into the desired set and schedule a pass. A rule on
    /// a disconnected strip is desired as though it were disabled, so the pass
    /// takes its links down and makes them again once the strip is connected.
    pub(super) fn restate_graph_link(
        &mut self,
        client: &SharedClient,
        port: ApiPortId,
        id: GraphLinkId,
    ) {
        let shared = client.shared();
        let connected = shared.port_connected(port);
        let graph_links = shared.graph_links().lock();

        if let Some(gl) = graph_links.get(&id) {
            let want = DesiredLink {
                port: gl.port,
                target: gl.target,
                direction: gl.direction,
                rule: gl.rule.clone(),
                enabled: gl.enabled && connected,
                exclusive: gl.exclusive,
            };

            if self.graph.desired.get(&id) != Some(&want) {
                for ((glid, _), target) in &mut self.graph.app_targets {
                    if *glid == id {
                        target.refresh = true;
                    }
                }
            }

            self.graph.desired.insert(id, want);
        }

        self.graph.dirty = true;
        self.feeds_dirty = true;
    }

    /// **Every wire each rule wants**, resolved over the graph as last seen:
    /// port rules onto their channel, device rules spread over their strip's
    /// audio, a device a port rule has taken over left to it, and a wire two
    /// rules name made once, by the first.
    pub(super) fn wanted_wires(&self) -> HashMap<GraphLinkId, Vec<WantedWire>> {
        let mut desired = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| api::crossing::Link {
                id,
                port: want.port,
                target: want.target,
                direction: want.direction,
                rule: &want.rule,
                enabled: want.enabled,
            })
            .collect::<Vec<_>>();

        desired.sort_by_key(|link| link.id);

        let width = |port: ApiPortId| {
            self.to_port
                .get(&port)
                .map_or(0, |mapping| mapping.audio_channels)
        };

        let mut out = HashMap::<GraphLinkId, Vec<WantedWire>>::new();

        for wire in api::crossing::wires(
            &desired,
            &width,
            &self.graph.nodes_seen,
            &self.graph.ports_seen,
        ) {
            out.entry(wire.link).or_default().push(WantedWire {
                channel: wire.channel,
                node: GlobalId::new(wire.node.get()),
                port: GlobalId::new(wire.ext.get()),
            });
        }

        out
    }

    /// Every port of livemix's carrying a strip channel, by its global id.
    fn strip_endpoints(&self, stream: &Stream) -> HashMap<GlobalId, (ApiPortId, u32)> {
        let mut by_global = HashMap::new();

        for (&port, mapping) in &self.to_port {
            for channel in 0..mapping.channels.len() {
                for own in self.channel_globals(port, channel, stream) {
                    by_global.insert(own, (port, channel as u32));
                }
            }
        }

        by_global
    }

    /// The global ids of every port carrying one channel of a strip.
    pub(super) fn channel_globals<'a>(
        &'a self,
        port: ApiPortId,
        channel: usize,
        stream: &'a Stream,
    ) -> impl Iterator<Item = GlobalId> + 'a {
        self.to_port
            .get(&port)
            .and_then(|mapping| {
                let id = mapping.channels.get(channel)?;

                Some(self.endpoints.globals(
                    mapping.direction,
                    PortIndex::new(id.index() as u32),
                    stream,
                ))
            })
            .into_iter()
            .flatten()
    }

    /// Where a rule's wire from one channel of a strip attaches on livemix's
    /// side: the strip's virtual device for its audio, and otherwise the
    /// strip's stream.
    pub(super) fn wire_endpoint(
        &self,
        port: ApiPortId,
        channel: usize,
        stream: &Stream,
    ) -> Endpoint {
        let Some(mapping) = self.to_port.get(&port) else {
            return Endpoint::Pending;
        };

        let Some(&id) = mapping.channels.get(channel) else {
            return Endpoint::Absent;
        };

        let (node, local) = match self.stream_key(port, channel) {
            None => {
                let Some(device) = mapping.device.and_then(|index| self.device(index)) else {
                    return Endpoint::Pending;
                };

                let Some(node) = device.node else {
                    return Endpoint::Pending;
                };

                match device.channels.get(channel) {
                    Some(&local) => (node, local),
                    None => return Endpoint::Absent,
                }
            }
            Some(key) => {
                let Some(node) = self.streams.get(&key) else {
                    return Endpoint::Pending;
                };

                match node.ports.get(&id) {
                    Some(&local) => (node.node, local),
                    None => return Endpoint::Pending,
                }
            }
        };

        let resolved =
            stream
                .node_global(node)
                .zip(stream.own_port_global(node, mapping.direction, local));

        match resolved {
            Some((node, port)) => Endpoint::At(node, port),
            None => Endpoint::Pending,
        }
    }

    pub(super) fn refresh_connections(&self, mixer: &mut Processor, stream: &Stream) {
        for (&port, mapping) in &self.to_port {
            if mapping.direction != Direction::Input {
                continue;
            }

            let Some(input) = mixer.inputs.get_mut(mapping.slot) else {
                continue;
            };

            input.connected = api::Carries {
                audio: false,
                events: false,
            };

            for channel in 0..mapping.channels.len() {
                let Some(index) = mapping.index(channel) else {
                    continue;
                };

                let linked = self.channel_globals(port, channel, stream).any(|own| {
                    stream
                        .graph_connections()
                        .any(|link| link.input_port == own)
                });
                let fed = self.feeds.iter().any(|(at, _)| *at == index)
                    || self.instrument_ports.contains(&index);

                if channel < mapping.audio_channels {
                    input.connected.audio |= linked || fed;
                } else {
                    input.connected.events |= linked || fed;
                }
            }
        }

        mixer.refresh_feeds();
    }

    /// Tell shared state which links onto livemix's ports are somebody else's.
    pub(super) fn publish_foreign_links(&mut self, client: &SharedClient, stream: &Stream) {
        let endpoints = self.strip_endpoints(stream);
        let mut links = Vec::new();

        for connection in stream.graph_connections() {
            if stream.is_own_graph_link(connection.id) {
                continue;
            }

            for (own, peer) in [
                (connection.output_port, connection.input_port),
                (connection.input_port, connection.output_port),
            ] {
                let Some(&(port, channel)) = endpoints.get(&own) else {
                    continue;
                };

                let peer = api::GlobalId::new(peer.get());

                if !self.graph.ports_seen.contains_key(&peer) {
                    continue;
                }

                links.push(api::ForeignLink {
                    id: api::GlobalId::new(connection.id.get()),
                    port,
                    channel,
                    peer,
                });
            }
        }

        links.sort_by_key(|l| (l.port, l.channel, l.peer, l.id));
        client.shared().set_foreign_links(links);
    }

    /// Create/destroy PipeWire links so the graph matches the desired set.
    pub(super) fn reconcile_graph_links(
        &mut self,
        client: &SharedClient,
        stream: &mut Stream,
    ) -> Result<()> {
        let mut wanted = self.wanted_wires();
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.port, want.direction, want.exclusive))
            .collect::<Vec<_>>();

        let endpoints = self.strip_endpoints(stream);
        self.graph
            .unlinking
            .retain(|&id| stream.graph_connections().any(|c| c.id == id));

        let desired = &self.graph.desired;
        self.graph
            .refused
            .retain(|glid, _| desired.contains_key(glid));
        self.graph
            .remakes
            .retain(|(glid, _), _| desired.contains_key(glid));

        let now = Instant::now();

        let mut pending = false;
        let mut visited = HashSet::new();
        let mut skipped = HashSet::new();

        'links: for (glid, port, direction, exclusive) in wants {
            let mut targets = Vec::new();

            for wire in wanted.remove(&glid).unwrap_or_default() {
                match self.wire_endpoint(port, wire.channel as usize, stream) {
                    Endpoint::At(node, own) => targets.push(Placed { wire, node, own }),
                    Endpoint::Absent => {}
                    Endpoint::Pending => {
                        pending = true;
                        skipped.insert(glid);
                        continue 'links;
                    }
                }
            }

            for placed in &targets {
                stream.watch_node_props(placed.wire.node)?;
            }

            let matched = targets.iter().map(|placed| placed.wire).collect::<Vec<_>>();
            let mut unmoved = HashMap::new();

            self.point_apps(
                glid,
                port,
                exclusive,
                &mut targets,
                stream,
                now,
                &mut visited,
                &mut unmoved,
            )?;

            for (key, unhealthy) in self.stale_wires(glid, &targets, now) {
                if let Some(m) = self.graph.created.get_mut(&glid)
                    && let Some(live) = m.remove(&key)
                {
                    self.graph.by_object.remove(&live.object);
                    stream.destroy_graph_link(live.object)?;
                }

                if unhealthy {
                    self.note_remake(client, glid, key);
                }
            }

            targets.retain(|placed| stream.node_state(placed.wire.node) != Some(NodeState::Error));

            let itself = targets.iter().any(|placed| {
                if self
                    .graph
                    .app_targets
                    .contains_key(&(glid, placed.wire.node))
                {
                    return false;
                }

                let (Some(peer), Some(ours)) = (
                    stream.node_info(placed.wire.node),
                    stream.graph_node(placed.node),
                ) else {
                    return false;
                };

                links_itself(
                    peer,
                    stream.metadata_target(placed.wire.node),
                    &ours.props,
                    placed.node,
                )
            });

            client.shared().set_graph_link_links_itself(glid, itself);

            let make = self.settle_wires(client, glid, targets, |own, ext| {
                joined_by_other(stream, own, ext)
            });

            for Placed { wire, node, own } in make {
                let key = (wire.channel, wire.port);

                let (out_node, out_port, in_node, in_port) = match direction {
                    api::Direction::Output => (node, own, wire.node, wire.port),
                    api::Direction::Input => (wire.node, wire.port, node, own),
                };

                let object = stream.create_graph_link(out_node, out_port, in_node, in_port)?;
                self.graph.created.entry(glid).or_default().insert(
                    key,
                    LiveLink {
                        object,
                        global: None,
                        own,
                        peer: wire.node,
                        state: None,
                        since: Some(now),
                        broken: false,
                    },
                );
                self.graph.by_object.insert(object, (glid, key));
            }

            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }

            let elsewhere = elsewhere(
                stream.graph_connections(),
                &endpoints,
                port,
                direction,
                &matched,
            );

            if exclusive {
                for &(link, _, _) in &elsewhere {
                    if stream.is_own_graph_link(link) || !self.graph.unlinking.insert(link) {
                        continue;
                    }

                    tracing::info!(
                        ?glid,
                        ?link,
                        "Taking down a link an exclusive rule shuts out"
                    );
                    stream.destroy_graph_connection(link)?;
                }
            }

            let also = also_linked(&elsewhere, &unmoved);
            client.shared().set_graph_link_also_linked(glid, also);
        }

        self.release_apps(stream, &visited, &skipped)?;

        if pending {
            self.graph.dirty = true;
        }

        Ok(())
    }

    /// **Point the apps a rule matches at the strip** where that is how they
    /// are best held (see `targets`), and take their wires out of `targets`
    /// for as long as livemix leaves their linking to the session manager.
    #[allow(clippy::too_many_arguments)]
    fn point_apps(
        &mut self,
        glid: GraphLinkId,
        port: ApiPortId,
        exclusive: bool,
        targets: &mut Vec<Placed>,
        stream: &mut Stream,
        now: Instant,
        visited: &mut HashSet<(GraphLinkId, GlobalId)>,
        unmoved: &mut HashMap<GlobalId, api::Unmoved>,
    ) -> Result<()> {
        let hold = if exclusive {
            api::AppHold::Enforce
        } else {
            self.labels
                .get(&port)
                .map_or(api::AppHold::Suggest, |label| label.hold)
        };

        let Some(mapping) = self.to_port.get(&port) else {
            return Ok(());
        };

        let audio = mapping.audio_channels;
        let facing = match mapping.direction {
            Direction::Input => api::Direction::Output,
            Direction::Output => api::Direction::Input,
        };

        let peers = targets
            .iter()
            .map(|placed| placed.wire.node)
            .collect::<std::collections::BTreeSet<_>>();

        let mut leave = HashSet::new();

        for peer in peers {
            let is_stream = stream
                .graph_node(peer)
                .and_then(|node| node.props.get(prop::MEDIA_CLASS))
                .is_some_and(|class| class.starts_with("Stream/") && class.ends_with("/Audio"));

            if !is_stream {
                continue;
            }

            let wires = targets
                .iter()
                .filter(|placed| placed.wire.node == peer)
                .collect::<Vec<_>>();

            let Some(ours) = wires.first().map(|placed| placed.node) else {
                continue;
            };

            let Some(serial) = stream
                .graph_node(ours)
                .and_then(|node| node.props.get(prop::OBJECT_SERIAL))
                .map(str::to_owned)
            else {
                leave.insert(peer);
                continue;
            };

            visited.insert((glid, peer));

            let info = stream.node_info(peer);
            let known = info.is_some();
            let flag = |key: &str| {
                info.and_then(|props| props.get(key))
                    .is_some_and(|value| matches!(value, "true" | "1"))
            };
            let movable =
                flag(prop::NODE_AUTOCONNECT.as_str()) && !flag(prop::NODE_DONT_MOVE.as_str());

            let wired = wires
                .iter()
                .map(|placed| api::GlobalId::new(placed.wire.port.get()))
                .collect::<HashSet<_>>();

            let covers = self
                .graph
                .ports_seen
                .values()
                .filter(|p| p.node.get() == peer.get() && p.direction == facing)
                .filter(|p| {
                    p.props
                        .get(prop::FORMAT_DSP.as_str())
                        .is_some_and(|dsp| dsp.contains("audio"))
                })
                .all(|p| wired.contains(&p.id));

            // Only a strip that is a device can take an app: pipewire-pulse
            // completes a new stream only once it is linked to a sink or a
            // source, so an app pointed at a strip's own stream never plays.
            // Such a strip has the app linked to it directly instead.
            let device = stream
                .graph_node(ours)
                .and_then(|node| node.props.get(prop::MEDIA_CLASS))
                .is_some_and(|class| {
                    matches!(class, "Audio/Sink" | "Audio/Source" | "Audio/Duplex")
                });

            let eligible = device
                && movable
                && covers
                && wires
                    .iter()
                    .all(|placed| (placed.wire.channel as usize) < audio && placed.node == ours);

            let why = if !device {
                Some(api::Unmoved::NotDevice)
            } else if !movable {
                Some(api::Unmoved::Refuses)
            } else if !eligible {
                Some(api::Unmoved::Partial)
            } else if hold == api::AppHold::LinkDirectly {
                Some(api::Unmoved::LinkDirectly)
            } else {
                None
            };

            if known && let Some(why) = why {
                unmoved.insert(peer, why);
            }

            let current = stream.metadata_target(peer).map(str::to_owned);
            let joining = stream
                .graph_connections()
                .filter(|c| {
                    (c.output_node == peer && c.input_node == ours)
                        || (c.input_node == peer && c.output_node == ours)
                })
                .map(|c| c.id)
                .collect::<Vec<_>>();

            for &link in &joining {
                stream.watch_connection_state(link)?;
            }

            let linked = !joining.is_empty();
            let flowing = joining.iter().any(|&link| {
                stream
                    .connection_state(link)
                    .is_some_and(LinkState::is_flowing)
            });

            let mut record = self.graph.app_targets.remove(&(glid, peer));

            if known && (!eligible || hold == api::AppHold::LinkDirectly) {
                if let Some(target) = record.take()
                    && targets::clears(&target, current.as_deref())
                {
                    tracing::info!(
                        ?glid,
                        ?peer,
                        movable,
                        covers,
                        ?hold,
                        "Released an app from a strip it no longer qualifies for"
                    );
                    stream.set_metadata_target(peer, None)?;
                }
            }

            let before = record.as_ref().map(|target| target.stage);

            let decision = targets::decide(
                &mut record,
                Seen {
                    eligible,
                    known,
                    hold,
                    ours: &serial,
                    current: current.as_deref(),
                    linked,
                    flowing,
                },
                now,
            );

            match &decision {
                Decision::Link => {
                    if before != Some(Stage::Fallback)
                        && record.as_ref().is_some_and(|t| t.stage == Stage::Fallback)
                    {
                        tracing::warn!(
                            ?glid,
                            ?peer,
                            "An app pointed at a strip was not linked there in time; \
                             linking it directly"
                        );
                    }
                }
                Decision::Leave => {
                    leave.insert(peer);
                }
                Decision::Point(serial) => {
                    if !stream.set_metadata_target(peer, Some(serial))? {
                        tracing::debug!(?peer, "No default metadata to point an app with");
                    }

                    tracing::info!(?glid, ?peer, %serial, "Pointed an app at a strip");
                    leave.insert(peer);
                }
                Decision::Unstick => {
                    tracing::warn!(
                        ?glid,
                        ?peer,
                        "The link to an app pointed at a strip carries nothing; \
                         taking it down for the session manager to make again"
                    );

                    for &link in &joining {
                        stream.destroy_graph_connection(link)?;
                    }

                    leave.insert(peer);
                }
            }

            if let Some(record) = record {
                self.graph.app_targets.insert((glid, peer), record);
            }
        }

        targets.retain(|placed| !leave.contains(&placed.wire.node));
        Ok(())
    }

    /// **Take back the targets of apps no rule wants any more** (the rule
    /// disabled or removed, the strip disconnected), so they return to the
    /// default device rather than playing into a strip that no longer
    /// carries them. A rule this pass could not place keeps its apps.
    fn release_apps(
        &mut self,
        stream: &mut Stream,
        visited: &HashSet<(GraphLinkId, GlobalId)>,
        skipped: &HashSet<GraphLinkId>,
    ) -> Result<()> {
        let gone = self
            .graph
            .app_targets
            .keys()
            .filter(|key| !visited.contains(key) && !skipped.contains(&key.0))
            .copied()
            .collect::<Vec<_>>();

        for key in gone {
            let Some(target) = self.graph.app_targets.remove(&key) else {
                continue;
            };

            if stream.graph_node(key.1).is_some()
                && targets::clears(&target, stream.metadata_target(key.1))
            {
                tracing::info!(glid = ?key.0, peer = ?key.1, "Released an app from a strip");
                stream.set_metadata_target(key.1, None)?;
            }
        }

        Ok(())
    }

    /// The links of ours a rule no longer wants as they are: their wire is
    /// not among `targets`, it now lands on another port of livemix's, or the
    /// link stands without carrying anything and will not (`true` beside
    /// those, which are made again).
    pub(super) fn stale_wires(
        &self,
        glid: GraphLinkId,
        targets: &[Placed],
        now: Instant,
    ) -> Vec<(WireKey, bool)> {
        let Some(created) = self.graph.created.get(&glid) else {
            return Vec::new();
        };

        created
            .iter()
            .filter_map(|(&key, live)| {
                let wanted = targets.iter().any(|placed| {
                    (placed.wire.channel, placed.wire.port) == key && placed.own == live.own
                });

                if !wanted {
                    return Some((key, false));
                }

                live.unhealthy(now).then_some((key, true))
            })
            .collect()
    }

    /// Count one more remake of a wire whose link stood without carrying
    /// anything, and show the rule as refused once that has happened
    /// [`MAX_REMAKES`] times in a row. Answers whether it may be made again.
    pub(super) fn note_remake(
        &mut self,
        client: &SharedClient,
        glid: GraphLinkId,
        key: WireKey,
    ) -> bool {
        let count = self.graph.remakes.entry((glid, key)).or_default();
        *count += 1;

        if *count < MAX_REMAKES {
            tracing::info!(
                ?glid,
                ?key,
                count,
                "Making a link that carried nothing again"
            );
            return true;
        }

        self.graph.refused.entry(glid).or_default().insert(key);

        if client.shared().set_graph_link_failed(glid, true) {
            tracing::warn!(
                ?glid,
                ?key,
                "A link a rule asked for never carried anything, however often it was made; \
                 giving up until the rule is applied again"
            );
        }

        false
    }

    /// **A link already joining a wire's ports carries it, whoever made it.**
    /// The daemon refuses a second link between the same two ports, so a
    /// rule asking for one an app's session manager has already made would
    /// only ever be refused. Such a wire is left to the link that is there,
    /// and is made again by the rule once that link goes. Returns the wires
    /// that still need a link of livemix's own.
    pub(super) fn settle_wires(
        &mut self,
        client: &SharedClient,
        glid: GraphLinkId,
        targets: Vec<Placed>,
        joined: impl Fn(GlobalId, GlobalId) -> bool,
    ) -> Vec<Placed> {
        let mut make = Vec::new();

        for placed in targets {
            let key = (placed.wire.channel, placed.wire.port);

            let ours = self
                .graph
                .created
                .get(&glid)
                .is_some_and(|m| m.contains_key(&key));

            if ours {
                continue;
            }

            let given_up = self
                .graph
                .remakes
                .get(&(glid, key))
                .is_some_and(|&count| count >= MAX_REMAKES);

            if given_up {
                continue;
            }

            if joined(placed.own, placed.wire.port) {
                if self
                    .graph
                    .refused
                    .get(&glid)
                    .is_some_and(|refused| refused.contains(&key))
                {
                    self.clear_refused(client, glid, key);
                }

                continue;
            }

            make.push(placed);
        }

        make
    }

    /// Push what livemix can see of the graph into shared state, so that every
    /// browser has the same model of it. Diffs against the last snapshot so a
    /// graph that has not moved produces nothing.
    pub(super) fn publish_graph(&mut self, client: &SharedClient, stream: &Stream) {
        let mut seen: HashMap<GlobalId, &client::GraphNode> = HashMap::new();

        for node in stream.graph_nodes() {
            seen.insert(node.id, node);
        }

        let mut nodes: BTreeMap<api::GlobalId, api::GraphNode> = BTreeMap::new();
        let mut ports: BTreeMap<api::GlobalId, api::GraphPort> = BTreeMap::new();

        let ours = self
            .own_nodes()
            .filter_map(|node| stream.node_global(node))
            .collect::<HashSet<_>>();

        for port in stream.graph_ports() {
            if ours.contains(&port.node) || !port.is_signal() {
                continue;
            }

            let Some(node) = seen.get(&port.node) else {
                continue;
            };

            let node_id = api::GlobalId::new(node.id.get());

            nodes.entry(node_id).or_insert_with(|| api::GraphNode {
                id: node_id,
                props: stamped(&node.props),
            });

            let id = api::GlobalId::new(port.id.get());

            ports.insert(
                id,
                api::GraphPort {
                    id,
                    node: node_id,
                    direction: client_direction(port.direction),
                    props: props(&port.props),
                },
            );
        }

        let shared = client.shared();

        for (id, node) in &nodes {
            if self.graph.nodes_seen.get(id) != Some(node) {
                shared.upsert_graph_node(node.clone());
            }
        }

        for (id, port) in &ports {
            if self.graph.ports_seen.get(id) != Some(port) {
                shared.upsert_graph_port(port.clone());
            }
        }

        for &id in self.graph.ports_seen.keys() {
            if !ports.contains_key(&id) {
                shared.remove_graph_port(id);
            }
        }

        for &id in self.graph.nodes_seen.keys() {
            if !nodes.contains_key(&id) {
                shared.remove_graph_node(id);
            }
        }

        self.graph.nodes_seen = nodes;
        self.graph.ports_seen = ports;
    }
}

/// **The links on the nodes a rule matches that land anywhere but its strip**:
/// each link, the matched node, and where the link goes, on the side the rule
/// faces (what a matched node plays for an input strip, what it records for an
/// output strip).
fn elsewhere<'a>(
    connections: impl IntoIterator<Item = &'a GraphConnection>,
    endpoints: &HashMap<GlobalId, (ApiPortId, u32)>,
    port: ApiPortId,
    direction: api::Direction,
    matched: &[WantedWire],
) -> Vec<(GlobalId, GlobalId, api::Elsewhere)> {
    let nodes = matched.iter().map(|wire| wire.node).collect::<HashSet<_>>();

    let mut out = Vec::new();

    for c in connections {
        let (peer, far_node, far_port) = match direction {
            api::Direction::Input => (c.output_node, c.input_node, c.input_port),
            api::Direction::Output => (c.input_node, c.output_node, c.output_port),
        };

        if !nodes.contains(&peer) {
            continue;
        }

        let place = match endpoints.get(&far_port) {
            Some(&(strip, _)) if strip == port => continue,
            Some(&(strip, _)) => api::Elsewhere::Strip { port: strip },
            None => api::Elsewhere::Node {
                node: api::GlobalId::new(far_node.get()),
            },
        };

        out.push((c.id, peer, place));
    }

    out.sort_by_key(|&(link, ..)| link);
    out
}

/// What a rule reports of the nodes it matches that are linked elsewhere.
fn also_linked(
    elsewhere: &[(GlobalId, GlobalId, api::Elsewhere)],
    unmoved: &HashMap<GlobalId, api::Unmoved>,
) -> Vec<api::AlsoLinked> {
    let mut by_node = BTreeMap::<GlobalId, Vec<api::Elsewhere>>::new();

    for &(_, peer, place) in elsewhere {
        by_node.entry(peer).or_default().push(place);
    }

    by_node
        .into_iter()
        .map(|(node, mut elsewhere)| {
            elsewhere.sort();
            elsewhere.dedup();

            api::AlsoLinked {
                node: api::GlobalId::new(node.get()),
                elsewhere,
                unmoved: unmoved.get(&node).copied(),
            }
        })
        .collect()
}

/// Copy what an object announced itself with onto the wire.
pub(super) fn props(props: &Properties) -> api::Props {
    props
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect()
}

/// The same, plus the one key livemix owns rather than observes.
fn stamped(props: &Properties) -> api::Props {
    let mut props = self::props(props);
    props.insert(api::graph::BACKEND, AudioBackendKind::PipeWire.name());
    props
}

/// Whether a link somebody other than livemix made joins these two ports.
fn joined_by_other(stream: &Stream, own: GlobalId, ext: GlobalId) -> bool {
    stream
        .graph_connections()
        .any(|c| !stream.is_own_graph_link(c.id) && c.joins(own, ext))
}

/// **Whether the app at the far end of a wire links there on its own**: it
/// is a stream its session manager connects (`node.autoconnect`), and where
/// it asks to go names the livemix node the wire lands on. Where a stream
/// has been moved to (`moved`, from the default metadata) comes before what
/// it asked for itself. `ours` and `id` are the livemix node, which a target
/// may name by its name, its serial or its id.
pub(super) fn links_itself(
    peer: &Properties,
    moved: Option<&str>,
    ours: &Properties,
    id: GlobalId,
) -> bool {
    let autoconnect = peer
        .get(prop::NODE_AUTOCONNECT)
        .is_some_and(|value| matches!(value, "true" | "1"));

    if !autoconnect {
        return false;
    }

    let Some(target) = moved
        .or_else(|| peer.get(prop::TARGET_OBJECT))
        .or_else(|| peer.get(prop::NODE_TARGET))
    else {
        return false;
    };

    let target = target.trim_matches('"');

    ours.get(prop::NODE_NAME) == Some(target)
        || ours.get(prop::OBJECT_SERIAL) == Some(target)
        || target.parse::<u32>().is_ok_and(|n| n == id.get())
}

/// Convert a client-library direction into the api direction.
pub(super) fn client_direction(direction: Direction) -> api::Direction {
    match direction {
        Direction::Input => api::Direction::Input,
        Direction::Output => api::Direction::Output,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bridge with nothing in it, for the passes that only read their own
    /// bookkeeping.
    fn bridge() -> Bridge {
        Bridge::new(std::sync::Arc::default(), None)
    }

    /// A client onto a `Shared` that already carries one persistent link, for
    /// the passes that mark it failed or bound rather than only their own
    /// bookkeeping.
    fn shared_client_with_link(id: GraphLinkId, port: ApiPortId) -> crate::SharedClient {
        let config = crate::config::Config::new();

        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("a shared state");

        shared.shared().graph_links().lock().insert(
            id,
            crate::shared::GraphLink {
                port,
                target: api::LinkTarget::Port { channel: 0 },
                direction: api::Direction::Input,
                rule: api::Rule::always(),
                enabled: true,
                exclusive: false,
                failed: false,
                links_itself: false,
                also_linked: Vec::new(),
            },
        );

        shared.notify_client()
    }

    const STRIP: ApiPortId = ApiPortId::new(5);

    /// A bridge seeing one stereo interface (`FL`, `FR`) and one mono mic, with
    /// one input strip of `width` audio channels.
    fn seeing(width: usize) -> Bridge {
        let mut bridge = bridge();

        let devices: [(&str, &[(&str, &str)]); 2] = [
            ("interface", &[("capture_FR", "FR"), ("capture_FL", "FL")]),
            ("mic", &[("capture_MONO", "MONO")]),
        ];
        let mut next = 1;

        for (name, ports) in devices {
            let node = api::GlobalId::new(next);
            next += 1;
            bridge.graph.nodes_seen.insert(
                node,
                api::GraphNode {
                    id: node,
                    props: [("node.name", name)].into_iter().collect(),
                },
            );

            for (port, position) in ports {
                let id = api::GlobalId::new(next);
                next += 1;
                bridge.graph.ports_seen.insert(
                    id,
                    api::GraphPort {
                        id,
                        node,
                        direction: api::Direction::Output,
                        props: [
                            ("port.name", *port),
                            ("audio.channel", *position),
                            ("format.dsp", "32 bit float mono audio"),
                        ]
                        .into_iter()
                        .collect(),
                    },
                );
            }
        }

        widen(&mut bridge, width);
        bridge
    }

    fn widen(bridge: &mut Bridge, width: usize) {
        bridge.to_port.insert(
            STRIP,
            super::super::bridge::PortMapping {
                direction: Direction::Input,
                channels: (0..width as u32).map(client::PortId::new).collect(),
                audio_channels: width,
                device: None,
                slot: 0,
            },
        );
    }

    fn desire(bridge: &mut Bridge, id: u64, target: api::LinkTarget, rule: &str) {
        bridge.graph.desired.insert(
            GraphLinkId::new(id),
            DesiredLink {
                port: STRIP,
                target,
                direction: api::Direction::Input,
                rule: api::Rule::parse(rule).expect("a rule"),
                enabled: true,
                exclusive: false,
            },
        );
    }

    const AUTO: api::LinkTarget = api::LinkTarget::Node {
        layout: api::Layout::Auto,
    };

    /// `(strip channel, port name)` for every wire one rule wants.
    fn wired(bridge: &Bridge, id: u64) -> Vec<(u32, String)> {
        let mut out = bridge
            .wanted_wires()
            .remove(&GraphLinkId::new(id))
            .unwrap_or_default()
            .into_iter()
            .map(|wire| {
                let port = &bridge.graph.ports_seen[&api::GlobalId::new(wire.port.get())];
                (wire.channel, port.label())
            })
            .collect::<Vec<_>>();
        out.sort();
        out
    }

    #[test]
    fn a_device_rule_links_each_channel_once() {
        let mut bridge = seeing(2);
        desire(&mut bridge, 1, AUTO, "node.name = \"interface\"");
        desire(&mut bridge, 2, AUTO, "node.name ~ \"inter\"");

        assert_eq!(
            wired(&bridge, 1),
            [(0, "capture_FL".to_owned()), (1, "capture_FR".to_owned())]
        );
        assert!(wired(&bridge, 2).is_empty(), "the same wires, made once");
    }

    #[test]
    fn a_mono_device_is_linked_to_both_strip_channels() {
        let mut bridge = seeing(2);
        desire(&mut bridge, 1, AUTO, "node.name = \"mic\"");

        assert_eq!(
            wired(&bridge, 1),
            [
                (0, "capture_MONO".to_owned()),
                (1, "capture_MONO".to_owned())
            ]
        );
    }

    #[test]
    fn a_width_change_rewires_a_device_rule() {
        let mut bridge = seeing(2);
        desire(&mut bridge, 1, AUTO, "node.name = \"interface\"");
        assert_eq!(wired(&bridge, 1).len(), 2);

        widen(&mut bridge, 1);
        assert_eq!(
            wired(&bridge, 1),
            [(0, "capture_FL".to_owned()), (0, "capture_FR".to_owned())]
        );

        widen(&mut bridge, 0);
        assert!(wired(&bridge, 1).is_empty());
    }

    #[test]
    fn a_port_rule_takes_down_the_device_rules_links() {
        let mut bridge = seeing(2);
        desire(&mut bridge, 1, AUTO, "node.name = \"interface\"");
        desire(
            &mut bridge,
            2,
            api::LinkTarget::Port { channel: 0 },
            "port.name = \"capture_FR\"",
        );

        assert!(wired(&bridge, 1).is_empty());
        assert_eq!(wired(&bridge, 2), [(0, "capture_FR".to_owned())]);
    }

    /// **A disconnected strip's rules make no links**, as though each were
    /// disabled, and connecting it again asks for the same links back. The
    /// rule's own enabled flag is never touched.
    #[test]
    fn a_disconnected_strip_drops_its_rules_links_and_reconnecting_restores_them() {
        let mut bridge = seeing(2);

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("a shared state");

        let state = shared.shared();
        state.add_port_with_id(STRIP, api::Direction::Input, false);
        state.set_port_kind(STRIP, api::Kind::Stereo);

        let rule = GraphLinkId::new(1);
        state.graph_links().lock().insert(
            rule,
            crate::shared::GraphLink {
                port: STRIP,
                target: AUTO,
                direction: api::Direction::Input,
                rule: api::Rule::parse("node.name = \"interface\"").expect("a rule"),
                enabled: true,
                exclusive: false,
                failed: false,
                links_itself: false,
                also_linked: Vec::new(),
            },
        );

        let client = shared.notify_client();

        let drain = |bridge: &mut Bridge| {
            while let Some((_, event)) = client.next() {
                if let crate::shared::ClientEvent::GraphLinkUpdated(port, id) = event {
                    bridge.restate_graph_link(&client, port, id);
                }
            }
        };

        bridge.restate_graph_link(&client, STRIP, rule);
        assert_eq!(wired(&bridge, 1).len(), 2, "connected, the rule links");

        state.set_port_config(
            STRIP,
            api::ConfigField::Connected.key(),
            api::Value::from(false),
        );
        bridge.graph.dirty = false;
        drain(&mut bridge);
        assert!(bridge.graph.dirty, "disconnecting schedules a pass");
        assert!(
            wired(&bridge, 1).is_empty(),
            "disconnected, it links nothing"
        );
        assert!(
            state.graph_links().lock()[&rule].enabled,
            "and the rule itself stays enabled"
        );

        state.set_port_config(
            STRIP,
            api::ConfigField::Connected.key(),
            api::Value::from(true),
        );
        drain(&mut bridge);
        assert_eq!(
            wired(&bridge, 1),
            [(0, "capture_FL".to_owned()), (1, "capture_FR".to_owned())],
            "connected again, the same links are asked for"
        );
    }

    /// **A link livemix made is livemix's to keep.**
    #[test]
    fn a_link_removed_from_under_us_is_made_again() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);

        bridge.graph.created.entry(rule).or_default().insert(
            (0, ext),
            LiveLink {
                object,
                global: Some(GlobalId::new(64)),
                own: GlobalId::new(41),
                peer: GlobalId::new(30),
                state: None,
                since: None,
                broken: false,
            },
        );

        bridge.graph.by_object.insert(object, (rule, (0, ext)));

        bridge.note_graph_link_removed(object);

        assert!(
            !bridge.graph.created.contains_key(&rule)
                || !bridge.graph.created[&rule].contains_key(&(0, ext)),
            "a rule's link is forgotten so it can be asked for again"
        );

        assert!(bridge.graph.dirty, "and the pass that asks is scheduled");
    }

    /// **A link the daemon refused is a link that never was**, and nothing else
    /// will ever say so: `GraphLinkRemoved` reaches this bridge through the
    /// registry losing a global, and a link that never bound has no global to
    /// lose. So the handle stood for a link that did not exist, every later pass
    /// saw one it believed it had already made, and the rule behind it stayed
    /// unapplied for the life of the process — through restarts, since the rule
    /// is stored and the belief is rebuilt the same way each time. Deleting the
    /// rule and writing it out again was the only gesture that cleared it.
    #[test]
    fn a_refused_link_is_not_remembered_as_one_that_was_made() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);
        let port = ApiPortId::new(9);

        let client = shared_client_with_link(rule, port);

        bridge.graph.created.entry(rule).or_default().insert(
            (0, ext),
            LiveLink {
                object,
                global: None,
                own: GlobalId::new(41),
                peer: GlobalId::new(30),
                state: None,
                since: None,
                broken: false,
            },
        );

        bridge.graph.by_object.insert(object, (rule, (0, ext)));

        bridge.note_graph_link_failed(&client, object, "unknown resource", false);

        assert!(
            !bridge.graph.created.contains_key(&rule),
            "the rule holds no link it did not get"
        );

        assert!(
            !bridge.graph.by_object.contains_key(&object),
            "and the handle is not answered for either"
        );

        assert!(
            !bridge.graph.dirty,
            "asking again is what the next graph change is for, not a loop"
        );

        assert!(
            client.shared().graph_links().lock()[&rule].failed,
            "the refusal reaches the rule itself, for the UI to show"
        );
    }

    /// **A link that binds is not still shown as refused.** A retry that
    /// finally succeeds clears the mark an earlier refusal left, rather than
    /// leaving the UI pointing at a problem that is already over.
    #[test]
    fn a_link_that_binds_clears_an_earlier_refusal() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);
        let port = ApiPortId::new(9);

        let client = shared_client_with_link(rule, port);
        client.shared().set_graph_link_failed(rule, true);

        bridge.graph.created.entry(rule).or_default().insert(
            (0, ext),
            LiveLink {
                object,
                global: None,
                own: GlobalId::new(41),
                peer: GlobalId::new(30),
                state: None,
                since: None,
                broken: false,
            },
        );

        bridge.graph.by_object.insert(object, (rule, (0, ext)));

        bridge.note_graph_link_created(&client, object, GlobalId::new(64));

        assert!(
            !client.shared().graph_links().lock()[&rule].failed,
            "the refusal is cleared once the link actually binds"
        );
    }

    fn refused_once(bridge: &mut Bridge, rule: GraphLinkId, ext: GlobalId, object: u32) {
        let object = GraphLinkObjectId::new(object);

        bridge.graph.created.entry(rule).or_default().insert(
            (0, ext),
            LiveLink {
                object,
                global: None,
                own: GlobalId::new(41),
                peer: GlobalId::new(30),
                state: None,
                since: None,
                broken: false,
            },
        );

        bridge.graph.by_object.insert(object, (rule, (0, ext)));
    }

    fn placed(ext: GlobalId) -> Placed {
        Placed {
            wire: WantedWire {
                channel: 0,
                node: GlobalId::new(30),
                port: ext,
            },
            node: GlobalId::new(40),
            own: GlobalId::new(41),
        }
    }

    /// **A refusal because the link is already there is no failure.** The
    /// daemon refuses a second link between two ports an app's session
    /// manager has already joined, and that link is carrying the rule.
    #[test]
    fn a_refusal_for_a_link_already_there_is_not_shown() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let client = shared_client_with_link(rule, ApiPortId::new(9));

        refused_once(&mut bridge, rule, ext, 1);
        bridge.note_graph_link_failed(&client, GraphLinkObjectId::new(1), "File exists", true);

        assert!(!bridge.graph.created.contains_key(&rule));
        assert!(!bridge.graph.refused.contains_key(&rule));
        assert!(!client.shared().graph_links().lock()[&rule].failed);
    }

    /// **A link somebody else made satisfies the rule asking for it.** It is
    /// not asked for a second time, and a refusal that came before it was
    /// seen is cleared.
    #[test]
    fn a_wire_already_joined_is_left_to_that_link() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let client = shared_client_with_link(rule, ApiPortId::new(9));

        refused_once(&mut bridge, rule, ext, 1);
        bridge.note_graph_link_failed(&client, GraphLinkObjectId::new(1), "File exists", false);
        assert!(client.shared().graph_links().lock()[&rule].failed);

        let make = bridge.settle_wires(&client, rule, vec![placed(ext)], |own, at| {
            own == GlobalId::new(41) && at == ext
        });

        assert!(make.is_empty(), "no second link is asked for");
        assert!(
            !client.shared().graph_links().lock()[&rule].failed,
            "and the rule is not shown as refused"
        );

        let make = bridge.settle_wires(&client, rule, vec![placed(ext)], |_, _| false);
        assert_eq!(make.len(), 1, "once that link goes, the rule makes its own");
    }

    /// **A rule stays refused while any of its wires is.**
    #[test]
    fn a_rule_is_refused_until_every_wire_is_linked() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let (a, b) = (GlobalId::new(31), GlobalId::new(32));
        let client = shared_client_with_link(rule, ApiPortId::new(9));

        refused_once(&mut bridge, rule, a, 1);
        bridge.note_graph_link_failed(&client, GraphLinkObjectId::new(1), "busy", false);
        refused_once(&mut bridge, rule, b, 2);
        bridge.note_graph_link_failed(&client, GraphLinkObjectId::new(2), "busy", false);

        bridge.settle_wires(&client, rule, vec![placed(a)], |_, at| at == a);
        assert!(client.shared().graph_links().lock()[&rule].failed);

        bridge.settle_wires(&client, rule, vec![placed(b)], |_, at| at == b);
        assert!(!client.shared().graph_links().lock()[&rule].failed);
    }

    fn properties(pairs: &[(&str, &str)]) -> Properties {
        let mut props = Properties::new();

        for (key, value) in pairs {
            props.insert(*key, *value);
        }

        props
    }

    /// **An app that links to livemix itself is told apart from one that
    /// does not**, by what its session manager reads: whether it connects
    /// on its own, and where it asks to go.
    #[test]
    fn an_app_targeting_the_node_links_itself() {
        let ours = properties(&[
            ("node.name", "livemix.to-discord"),
            ("object.serial", "152"),
        ]);
        let id = GlobalId::new(60);

        let peer =
            |target: &str| properties(&[("node.autoconnect", "true"), ("target.object", target)]);

        assert!(links_itself(&peer("livemix.to-discord"), None, &ours, id));
        assert!(links_itself(&peer("152"), None, &ours, id));
        assert!(links_itself(&peer("60"), None, &ours, id));
        assert!(!links_itself(&peer("alsa_input.usb-mic"), None, &ours, id));

        let legacy = properties(&[("node.autoconnect", "true"), ("node.target", "60")]);
        assert!(links_itself(&legacy, None, &ours, id));

        let manual = properties(&[
            ("node.autoconnect", "false"),
            ("target.object", "livemix.to-discord"),
        ]);
        assert!(!links_itself(&manual, None, &ours, id), "linked by hand");

        let untargeted = properties(&[("node.autoconnect", "true")]);
        assert!(
            !links_itself(&untargeted, None, &ours, id),
            "follows the default"
        );

        assert!(
            links_itself(&untargeted, Some("152"), &ours, id),
            "moved to livemix"
        );
        assert!(
            !links_itself(&peer("livemix.to-discord"), Some("99"), &ours, id),
            "moved away from livemix"
        );
    }

    /// Stand `name` in the graph as node `id`, with one output port per
    /// `(port id, port name, position)`.
    fn appear(bridge: &mut Bridge, id: u32, name: &str, ports: &[(u32, &str, &str)]) {
        let node = api::GlobalId::new(id);

        bridge.graph.nodes_seen.insert(
            node,
            api::GraphNode {
                id: node,
                props: [("node.name", name)].into_iter().collect(),
            },
        );

        for &(port, port_name, position) in ports {
            let port = api::GlobalId::new(port);

            bridge.graph.ports_seen.insert(
                port,
                api::GraphPort {
                    id: port,
                    node,
                    direction: api::Direction::Output,
                    props: [
                        ("port.name", port_name),
                        ("audio.channel", position),
                        ("format.dsp", "32 bit float mono audio"),
                    ]
                    .into_iter()
                    .collect(),
                },
            );
        }
    }

    fn vanish(bridge: &mut Bridge, id: u32) {
        let node = api::GlobalId::new(id);
        bridge.graph.nodes_seen.remove(&node);
        bridge.graph.ports_seen.retain(|_, port| port.node != node);
    }

    /// Where each wire of rule `id` lands, as the reconciler would place it on
    /// the strip's stream ports `41 + channel`.
    fn placements(bridge: &Bridge, id: u64) -> Vec<Placed> {
        let mut out = bridge
            .wanted_wires()
            .remove(&GraphLinkId::new(id))
            .unwrap_or_default()
            .into_iter()
            .map(|wire| Placed {
                wire,
                node: GlobalId::new(40),
                own: GlobalId::new(41 + wire.channel),
            })
            .collect::<Vec<_>>();
        out.sort_by_key(|placed| (placed.wire.channel, placed.wire.port));
        out
    }

    fn made(bridge: &mut Bridge, rule: GraphLinkId, placed: &[Placed], object: &mut u32) {
        for placed in placed {
            let handle = GraphLinkObjectId::new(*object);
            *object += 1;
            let key = (placed.wire.channel, placed.wire.port);

            bridge.graph.created.entry(rule).or_default().insert(
                key,
                LiveLink {
                    object: handle,
                    global: None,
                    own: placed.own,
                    peer: placed.wire.node,
                    state: None,
                    since: None,
                    broken: false,
                },
            );
            bridge.graph.by_object.insert(handle, (rule, key));
        }
    }

    /// **A headset switching profile is linked again on its own.** Its node
    /// goes, and a node of the same name comes back under a new id, with other
    /// ports, one of them under the id a port of the old node had. The strip's
    /// stream stays as it was; the old links are let go of, as the port they
    /// were on goes and not only once a link's removal is heard of, and the
    /// rule asks for every wire of the new node.
    #[test]
    fn a_peer_node_replaced_under_the_same_match_is_linked_again() {
        let mut bridge = bridge();
        widen(&mut bridge, 2);
        let rule = GraphLinkId::new(1);
        let client = shared_client_with_link(rule, STRIP);
        desire(&mut bridge, 1, AUTO, "node.name = \"headset\"");

        appear(&mut bridge, 10, "headset", &[(11, "capture_MONO", "MONO")]);

        let streams = bridge.wanted_streams().into_keys().collect::<Vec<_>>();
        let before = placements(&bridge, 1);
        assert_eq!(before.len(), 2, "a mono headset feeds both channels");

        let mut object = 1;
        made(&mut bridge, rule, &before, &mut object);
        assert!(
            bridge
                .settle_wires(&client, rule, before, |_, _| false)
                .is_empty()
        );

        vanish(&mut bridge, 10);
        let gone = bridge.note_graph_port_removed(GlobalId::new(11));
        assert_eq!(gone.len(), 2, "both links on the port are let go of");
        assert!(bridge.graph.by_object.is_empty());
        assert!(bridge.graph.dirty);

        appear(
            &mut bridge,
            20,
            "headset",
            &[(11, "capture_FL", "FL"), (21, "capture_FR", "FR")],
        );

        assert_eq!(
            bridge.wanted_streams().into_keys().collect::<Vec<_>>(),
            streams,
            "the strip keeps the same stream"
        );

        let after = placements(&bridge, 1);
        assert_eq!(
            after
                .iter()
                .map(|placed| (placed.wire.channel, placed.wire.port.get()))
                .collect::<Vec<_>>(),
            [(0, 11), (1, 21)]
        );

        assert!(bridge.stale_wires(rule, &after, Instant::now()).is_empty());
        assert_eq!(
            bridge
                .settle_wires(&client, rule, after, |_, _| false)
                .len(),
            2,
            "every wire of the new node is asked for"
        );
    }

    /// **A link is only kept while it still joins the ports a wire wants**:
    /// one whose port at livemix's end has been made again is made again too,
    /// and one whose wire has gone is taken down.
    #[test]
    fn a_link_on_a_port_no_longer_wanted_is_stale() {
        let mut bridge = bridge();
        widen(&mut bridge, 2);
        let rule = GraphLinkId::new(1);
        desire(&mut bridge, 1, AUTO, "node.name = \"headset\"");
        appear(
            &mut bridge,
            10,
            "headset",
            &[(11, "capture_FL", "FL"), (12, "capture_FR", "FR")],
        );

        let placed = placements(&bridge, 1);
        let mut object = 1;
        made(&mut bridge, rule, &placed, &mut object);
        assert!(bridge.stale_wires(rule, &placed, Instant::now()).is_empty());

        let mut moved = placed.clone();
        moved[0].own = GlobalId::new(99);
        assert_eq!(
            bridge.stale_wires(rule, &moved, Instant::now()),
            [((0, GlobalId::new(11)), false)]
        );

        let mut stale = bridge.stale_wires(rule, &placed[..1], Instant::now());
        stale.sort();
        assert_eq!(stale, [((1, GlobalId::new(12)), false)]);

        assert!(bridge.note_graph_port_removed(GlobalId::new(41)).len() == 1);
        assert!(
            !bridge.graph.created[&rule].contains_key(&(0, GlobalId::new(11))),
            "a link goes with its port at livemix's end too"
        );
    }

    /// Take down what `stale_wires` names, as the pass does, answering how
    /// many of them may be made again.
    fn take_down(
        bridge: &mut Bridge,
        client: &SharedClient,
        rule: GraphLinkId,
        now: Instant,
    ) -> usize {
        let mut again = 0;

        for (key, unhealthy) in bridge.stale_wires(rule, &placements(bridge, 1), now) {
            if let Some(live) = bridge
                .graph
                .created
                .get_mut(&rule)
                .and_then(|m| m.remove(&key))
            {
                bridge.graph.by_object.remove(&live.object);
            }

            if unhealthy && bridge.note_remake(client, rule, key) {
                again += 1;
            }
        }

        again
    }

    fn headset(bridge: &mut Bridge) -> (GraphLinkId, SharedClient) {
        widen(bridge, 2);
        let rule = GraphLinkId::new(1);
        let client = shared_client_with_link(rule, STRIP);
        desire(bridge, 1, AUTO, "node.name = \"headset\"");
        appear(
            bridge,
            10,
            "headset",
            &[(11, "playback_FL", "FL"), (12, "playback_FR", "FR")],
        );
        (rule, client)
    }

    /// **A link left without a format after its peer failed is made again.**
    /// A Bluetooth transport failing during a profile switch puts the sink
    /// into error; the links onto it stand on in init, carrying nothing, and
    /// the sink stays suspended. They count as not made, and the rule asks for
    /// them afresh.
    #[test]
    fn a_link_left_in_init_after_its_peer_errors_is_made_again() {
        let mut bridge = bridge();
        let (rule, client) = headset(&mut bridge);
        let now = Instant::now();

        let placed = placements(&bridge, 1);
        let mut object = 1;
        made(&mut bridge, rule, &placed, &mut object);

        for handle in 1..object {
            bridge.note_graph_link_state(GraphLinkObjectId::new(handle), LinkState::Init);
        }

        assert!(
            bridge.stale_wires(rule, &placed, now).is_empty(),
            "a link just made is given time to negotiate"
        );

        bridge.graph.dirty = false;
        bridge.note_peer_node_state(GlobalId::new(10), NodeState::Error);
        assert!(bridge.graph.dirty);

        assert_eq!(take_down(&mut bridge, &client, rule, now), 2);
        assert!(!client.shared().graph_links().lock()[&rule].failed);

        let make = bridge.settle_wires(&client, rule, placements(&bridge, 1), |_, _| false);
        assert_eq!(make.len(), 2, "both links are asked for again");
    }

    /// **A link that sits in init, or goes into error, is not made**, while
    /// one carrying data is left alone however old it is.
    #[test]
    fn a_link_that_never_negotiates_is_stale() {
        let mut bridge = bridge();
        let (rule, client) = headset(&mut bridge);
        let now = Instant::now();

        let placed = placements(&bridge, 1);
        let mut object = 1;
        made(&mut bridge, rule, &placed, &mut object);

        for live in bridge
            .graph
            .created
            .get_mut(&rule)
            .into_iter()
            .flat_map(|m| m.values_mut())
        {
            live.since = now.checked_sub(STUCK_AFTER);
        }

        bridge.note_graph_link_state(GraphLinkObjectId::new(1), LinkState::Active);
        bridge.note_graph_link_state(GraphLinkObjectId::new(2), LinkState::Init);

        assert_eq!(
            bridge.stale_wires(rule, &placed, now),
            [((1, GlobalId::new(12)), true)],
            "only the link that never negotiated"
        );

        bridge.note_graph_link_state(GraphLinkObjectId::new(2), LinkState::Paused);
        assert!(bridge.stale_wires(rule, &placed, now).is_empty());

        bridge.note_graph_link_state(GraphLinkObjectId::new(1), LinkState::Error);
        assert_eq!(take_down(&mut bridge, &client, rule, now), 1);
    }

    /// **A peer that keeps refusing is shown as a refused rule**, rather than
    /// having its links made again for ever. A link that carries data
    /// resets the count.
    #[test]
    fn a_link_that_never_carries_is_given_up_on() {
        let mut bridge = bridge();
        let (rule, client) = headset(&mut bridge);
        let now = Instant::now();
        let mut object = 1;

        for round in 1..=MAX_REMAKES {
            let make = bridge.settle_wires(&client, rule, placements(&bridge, 1), |_, _| false);
            assert_eq!(make.len(), 2, "round {round} makes both links");
            made(&mut bridge, rule, &make, &mut object);
            bridge.note_peer_node_state(GlobalId::new(10), NodeState::Error);

            let again = take_down(&mut bridge, &client, rule, now);

            if round < MAX_REMAKES {
                assert_eq!(again, 2);
                assert!(!client.shared().graph_links().lock()[&rule].failed);
            } else {
                assert_eq!(again, 0);
            }
        }

        assert!(client.shared().graph_links().lock()[&rule].failed);
        assert!(
            bridge
                .settle_wires(&client, rule, placements(&bridge, 1), |_, _| false)
                .is_empty(),
            "nothing is asked for once given up on"
        );

        bridge.graph.remakes.clear();
        let make = bridge.settle_wires(&client, rule, placements(&bridge, 1), |_, _| false);
        made(&mut bridge, rule, &make, &mut object);
        bridge.note_remake(&client, rule, (0, GlobalId::new(11)));
        bridge.note_graph_link_state(GraphLinkObjectId::new(object - 2), LinkState::Active);
        assert!(
            !bridge
                .graph
                .remakes
                .contains_key(&(rule, (0, GlobalId::new(11)))),
            "a link that carries forgets its remakes"
        );
    }

    fn connection(id: u32, from: (u32, u32), to: (u32, u32)) -> GraphConnection {
        let [a, b, c, d] = [from.0, from.1, to.0, to.1].map(|n| n.to_string());

        let props = properties(&[
            (prop::LINK_OUTPUT_NODE.as_str(), a.as_str()),
            (prop::LINK_OUTPUT_PORT.as_str(), b.as_str()),
            (prop::LINK_INPUT_NODE.as_str(), c.as_str()),
            (prop::LINK_INPUT_PORT.as_str(), d.as_str()),
        ]);

        GraphConnection::from_props(GlobalId::new(id), &props).expect("a link names both ends")
    }

    /// Spotify (node 40, ports 41 and 42) matched by an input strip whose
    /// endpoint is port 101, while another strip owns port 201.
    fn spotify() -> (HashMap<GlobalId, (ApiPortId, u32)>, Vec<WantedWire>) {
        let endpoints = HashMap::from([
            (GlobalId::new(101), (STRIP, 0)),
            (GlobalId::new(201), (ApiPortId::new(6), 0)),
        ]);

        let matched = [41, 42]
            .into_iter()
            .enumerate()
            .map(|(channel, port)| WantedWire {
                channel: channel as u32,
                node: GlobalId::new(40),
                port: GlobalId::new(port),
            })
            .collect();

        (endpoints, matched)
    }

    #[test]
    fn a_matched_app_playing_to_another_strip_and_a_device_is_reported() {
        let (endpoints, matched) = spotify();

        let connections = [
            connection(1, (40, 41), (100, 101)),
            connection(2, (40, 41), (200, 201)),
            connection(3, (40, 42), (300, 301)),
            connection(4, (50, 51), (200, 201)),
            connection(5, (300, 302), (40, 43)),
        ];

        let found = elsewhere(
            &connections,
            &endpoints,
            STRIP,
            api::Direction::Input,
            &matched,
        );

        assert_eq!(
            found,
            [
                (
                    GlobalId::new(2),
                    GlobalId::new(40),
                    api::Elsewhere::Strip {
                        port: ApiPortId::new(6)
                    }
                ),
                (
                    GlobalId::new(3),
                    GlobalId::new(40),
                    api::Elsewhere::Node {
                        node: api::GlobalId::new(300)
                    }
                ),
            ],
            "its own strip, another app and what plays into the app are left out"
        );

        let unmoved = HashMap::from([(GlobalId::new(40), api::Unmoved::NotDevice)]);

        assert_eq!(
            also_linked(&found, &unmoved),
            [api::AlsoLinked {
                node: api::GlobalId::new(40),
                elsewhere: vec![
                    api::Elsewhere::Strip {
                        port: ApiPortId::new(6)
                    },
                    api::Elsewhere::Node {
                        node: api::GlobalId::new(300)
                    },
                ],
                unmoved: Some(api::Unmoved::NotDevice),
            }]
        );
    }

    #[test]
    fn an_output_strip_looks_at_what_else_feeds_the_matched_device() {
        let (endpoints, matched) = spotify();

        let connections = [
            connection(1, (100, 101), (40, 41)),
            connection(2, (60, 61), (40, 42)),
            connection(3, (40, 43), (70, 71)),
        ];

        let found = elsewhere(
            &connections,
            &endpoints,
            STRIP,
            api::Direction::Output,
            &matched,
        );

        assert_eq!(
            found,
            [(
                GlobalId::new(2),
                GlobalId::new(40),
                api::Elsewhere::Node {
                    node: api::GlobalId::new(60)
                }
            )]
        );
    }

    #[test]
    fn a_matched_node_linked_only_to_its_strip_is_not_reported() {
        let (endpoints, matched) = spotify();
        let connections = [
            connection(1, (40, 41), (100, 101)),
            connection(2, (40, 42), (100, 101)),
        ];

        let found = elsewhere(
            &connections,
            &endpoints,
            STRIP,
            api::Direction::Input,
            &matched,
        );

        assert!(found.is_empty());
        assert!(also_linked(&found, &HashMap::new()).is_empty());
    }
}
