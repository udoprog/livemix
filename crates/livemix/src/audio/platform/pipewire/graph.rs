//! Persistent links, reconciled against the graph that is actually up.
//!
//! **A link livemix stores is a wish, not a fact.** The two endpoints it names
//! may not exist yet, may exist under different global ids than last time, or may
//! be refused by the daemon; and the graph carries links livemix never asked for,
//! which are somebody else's and must survive untouched. So what is kept here is
//! both halves — what was asked for and what is standing — and reconciling is the
//! difference between them.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `PortId` name, so the api one is aliased here.
use api::{AudioBackendKind, GraphLinkId, PortId as ApiPortId};
use client::{ClientNodeId, Direction, GlobalId, GraphLinkObjectId, Stream};
use protocol::Properties;

use crate::SharedClient;
use crate::audio::control;

use super::Bridge;

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone)]
pub(super) struct DesiredLink {
    /// The livemix port to link.
    pub(super) port: ApiPortId,
    /// Which channel of that port to link; `0` for a mono port.
    pub(super) channel: u32,
    /// The direction of the livemix port (determines link orientation).
    pub(super) direction: api::Direction,
    /// What the far end is, as a rule over what a graph port and its node say
    /// about themselves.
    pub(super) rule: api::Rule,
    /// Whether the link should be active.
    pub(super) enabled: bool,
}

/// Where one end of a rule's link attaches, or why it does not.
///
/// **Not there and not yet are different answers**, and the whole of why this
/// is three variants rather than an `Option`: a channel a rule names that the
/// port no longer has is a settled answer and its links come down, where an id
/// the registry has not yet handed over is no answer at all and the links must
/// be left exactly as they are until it has. Read as one, a rule reconciled a
/// moment too early takes its own links down and never puts them back.
pub(super) enum Endpoint {
    /// Both globals resolved: the node, and the port on it.
    At(GlobalId, GlobalId),
    /// The channel this names is not on the port. See
    /// `Bridge::strip_endpoint`.
    Absent,
    /// The graph has not answered with the ids yet.
    Pending,
}

/// A graph link this backend has created (or is waiting to bind).
pub(super) struct LiveLink {
    /// The local handle returned by the stream.
    pub(super) object: GraphLinkObjectId,
    /// The global id, once the link has bound.
    pub(super) global: Option<GlobalId>,
}

/// Reconciles the set of desired persistent graph links against the live
/// PipeWire graph, creating links when both endpoints are present and
/// recreating them when an endpoint disappears and later returns.
#[derive(Default)]
pub(super) struct GraphLinkReconciler {
    /// Desired links, mirrored from `ClientEvents`.
    pub(super) desired: HashMap<GraphLinkId, DesiredLink>,
    /// Live PipeWire links we have created. Because `node.name` is not unique,
    /// a single desired link may fan out to several external ports, so each is
    /// tracked per external-port global id.
    pub(super) created: HashMap<GraphLinkId, HashMap<GlobalId, LiveLink>>,
    /// Reverse index from a created link's local handle to (desired link,
    /// external port global) so bind/removal events can be applied.
    pub(super) by_object: HashMap<GraphLinkObjectId, (GraphLinkId, GlobalId)>,
    /// Last graph snapshot pushed to shared state, which is what a reconcile
    /// pass diffs against so an unmoved graph produces no events at all.
    pub(super) nodes_seen: BTreeMap<api::GlobalId, api::GraphNode>,
    pub(super) ports_seen: BTreeMap<api::GlobalId, api::GraphPort>,
    /// Set when the desired set or the graph model changed; drives a coalesced
    /// reconcile pass.
    pub(super) dirty: bool,
}

impl Bridge {
    /// Record that a link we created has bound to a global id.
    pub(super) fn note_graph_link_created(&mut self, object: GraphLinkObjectId, id: GlobalId) {
        if let Some(&(glid, ext_port)) = self.graph.by_object.get(&object)
            && let Some(live) = self
                .graph
                .created
                .get_mut(&glid)
                .and_then(|m| m.get_mut(&ext_port))
        {
            live.global = Some(id);
            // The link's active status changed; re-run so the UI snapshot is
            // republished with `active = true`.
            self.graph.dirty = true;
        }
    }

    /// Record that a link we created has gone, so it is made again as soon as
    /// both of its ends are there to name.
    ///
    /// **A link livemix made is livemix's to keep.** The server tears one down
    /// when an endpoint disappears, and `pw-link -d` or a patchbay tears one
    /// down because somebody asked it to — and neither of those is a change to
    /// what livemix was told to wire, which is the rule (or the device switch)
    /// that asked for the link in the first place. Forgetting the handle here is
    /// the whole of the repair: the next reconciliation finds the slot empty and
    /// asks for the link again.
    pub(super) fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, ext_port)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&ext_port);
            }

            self.graph.dirty = true;
            return;
        }

        // A device's internal wiring is kept on the device rather than in
        // `by_object`, so it is searched for here. There is one slot per channel
        // of each device node, which is a handful of entries at most.
        for device in self.devices.iter_mut().flatten() {
            let found = device.links.iter().position(|&link| link == Some(object));

            let Some(slot) = found.and_then(|channel| device.links.get_mut(channel)) else {
                continue;
            };

            *slot = None;
            self.graph.dirty = true;

            tracing::debug!(
                port = ?device.port,
                ?object,
                "A device's link was removed from under it; relinking"
            );

            return;
        }

        // And a control surface's, kept on the ear for the same reason and
        // searched here for the same one. A handful of entries: a desk has a
        // surface or two.
        for (&device, ear) in self.ears.iter_mut() {
            let found = ear
                .links
                .iter()
                .chain(ear.mouth_links.iter())
                .find(|&(_, &link)| link == object)
                .map(|(&port, _)| port);

            let Some(port) = found else {
                continue;
            };

            // Whichever of the two it was: a port is on one side or the other,
            // so at most one of these holds it.
            ear.links.remove(&port);
            ear.mouth_links.remove(&port);
            self.graph.dirty = true;

            tracing::debug!(
                %device,
                ?object,
                "A control surface's link was removed from under it; relinking"
            );

            return;
        }
    }

    /// Record that a link we asked for was refused, so the next pass asks for
    /// it again rather than believing it already made one.
    ///
    /// **A refused link is a link that never was**, and nothing else will ever
    /// say so: `GraphLinkRemoved` reaches this bridge through the registry, and
    /// a link that never bound has no global for the registry to lose. So the
    /// slot stayed occupied for the life of the process, every later pass saw a
    /// link it believed it had already made, and the rule behind it stayed
    /// unapplied until somebody deleted and remade it — which is the one gesture
    /// that clears `created` (see `ClientEvent::GraphLinkRemoved`). That is
    /// exactly the shape of "the rule does nothing, even after a restart".
    ///
    /// **The reconciler is deliberately *not* dirtied.** The pass that asks
    /// again is scheduled by the world moving — a node appearing, a port
    /// changing width, a rule being edited, or the reapply button — because a
    /// link the daemon will refuse whatever happens would otherwise be asked
    /// for, refused, forgotten and asked for again as fast as the loop turns.
    pub(super) fn note_graph_link_failed(&mut self, object: GraphLinkObjectId, error: &str) {
        let Some((glid, ext_port)) = self.graph.by_object.remove(&object) else {
            return;
        };

        if let Some(m) = self.graph.created.get_mut(&glid) {
            m.remove(&ext_port);
        }

        if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
            self.graph.created.remove(&glid);
        }

        tracing::warn!(
            ?glid,
            ?ext_port,
            error,
            "The daemon refused a link a rule asked for; it will be asked for \
             again when the graph next moves"
        );
    }

    /// Reconcile desired graph links and the external-port mirror against the
    /// live graph. Coalesced: only runs when the graph or desired set changed.
    pub(super) fn reconcile_graph(
        &mut self,
        client: &SharedClient,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        if !self.graph.dirty {
            return Ok(());
        }

        self.graph.dirty = false;

        let Some(our_node_global) = stream.node_global(node_id) else {
            // Our node isn't bound yet; retry on the next graph change.
            self.graph.dirty = true;
            return Ok(());
        };

        // Before the links are reconciled, because that is what they are
        // matched against: a rule is answered with exactly the ports the
        // browser was told about.
        self.publish_graph(client, our_node_global, stream);
        self.reconcile_graph_links(node_id, stream)?;

        // Livemix's own wiring, and it belongs here for the reason the rules'
        // links do: a link is asked for by global id, and this pass is what runs
        // again each time the registry answers with one.
        self.reconcile_device_links(node_id, stream)?;

        // And each control surface to the ear livemix listens to it on, which is
        // the same kind of wiring for the same reason: nobody drew it, it
        // follows from a setting, and it is remade when the device comes back.
        self.reconcile_ear_links(node_id, stream)?;

        // Last, so what is published is the wiring left over once every rule has
        // taken the pairings it names: a link a rule has just been asked to
        // replace is not offered for adopting on the way out.
        self.publish_foreign_links(client, node_id, stream);
        Ok(())
    }

    /// Every graph port a rule currently matches, as `(node, port)` globals.
    ///
    /// Answered from the snapshot rather than from the live graph, so what a
    /// link connects and what the rules window lists as matching are the same
    /// set by construction, including both filters, since a rule that named a
    /// MIDI port would otherwise link one that no browser ever showed.
    ///
    /// `direction` is the *livemix* port's, and what is looked for is the other
    /// way round. Not something the rule is left to say: a rule broad enough to
    /// name a whole node names both sides of it, and a link from an input to an
    /// input is not a link at all.
    pub(super) fn matching_ports(
        &self,
        rule: &api::Rule,
        direction: api::Direction,
    ) -> Vec<(GlobalId, GlobalId)> {
        // Converted back on the way out: the shared matcher answers in the
        // graph model`s identifiers, and this backend speaks the client
        // library`s. They are the same numbers under two names.
        control::matching_ports(
            &self.graph.nodes_seen,
            &self.graph.ports_seen,
            rule,
            direction,
        )
        .into_iter()
        .map(|(node, port)| (GlobalId::new(node.get()), GlobalId::new(port.get())))
        .collect()
    }

    /// Every strip channel that has a port out in the graph, by the global id of
    /// that port.
    ///
    /// [`Bridge::strip_endpoint`] read backwards, and built by calling it rather
    /// than by walking the mappings a second way: a rule's own end and the end a
    /// foreign link is found to land on are then the same answer by
    /// construction, device nodes and all. A channel still waiting on the
    /// registry simply is not in here, which is the same "nothing to say yet"
    /// its forward answer is.
    fn strip_endpoints(
        &self,
        node_id: ClientNodeId,
        stream: &Stream,
    ) -> HashMap<GlobalId, (ApiPortId, u32)> {
        let mut by_global = HashMap::new();

        for (&port, mapping) in &self.to_port {
            let channels = match mapping.device.and_then(|index| self.device(index)) {
                Some(device) => device.channels.len(),
                None => mapping.channels.len(),
            };

            for channel in 0..channels {
                if let Endpoint::At(_, own) = self.strip_endpoint(port, channel, node_id, stream) {
                    by_global.insert(own, (port, channel as u32));
                }
            }
        }

        by_global
    }

    /// Tell shared state which links onto livemix's ports are somebody else's.
    ///
    /// **A link is foreign when livemix did not ask for it.** Its own — a rule's
    /// links and a device's internal wiring alike — are known by their globals
    /// (`Stream::is_own_graph_link`), and reporting one here would draw a cell
    /// livemix had already ticked as something unadopted standing beside it.
    ///
    /// A link with a livemix port at *both* ends is livemix's own wiring by
    /// definition and is skipped whoever made it: the far end has to be a port
    /// the patchbay actually draws a row for, which is what `ports_seen`
    /// answers, so a link to a node this build filtered out of the graph cannot
    /// produce a tick with nowhere to sit.
    pub(super) fn publish_foreign_links(
        &mut self,
        client: &SharedClient,
        node_id: ClientNodeId,
        stream: &Stream,
    ) {
        let endpoints = self.strip_endpoints(node_id, stream);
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

        // Stable order, so an unmoved graph produces one comparison and no
        // event.
        links.sort_by_key(|l| (l.port, l.channel, l.peer, l.id));
        client.shared().set_foreign_links(links);
    }

    /// The foreign links joining one strip channel to one graph port, by the
    /// global id each of them is taken down by.
    ///
    /// Answered from the stream rather than from what was last published,
    /// because the two are asked at different moments: this runs inside the
    /// reconcile pass, before anything has been published for it.
    fn foreign_links_joining(
        &self,
        stream: &Stream,
        own: GlobalId,
        peer: GlobalId,
    ) -> Vec<GlobalId> {
        stream
            .graph_connections()
            .filter(|c| !stream.is_own_graph_link(c.id) && c.joins(own, peer))
            .map(|c| c.id)
            .collect()
    }

    /// Create/destroy PipeWire links so the graph matches the desired set.
    ///
    /// A link names a rule rather than one endpoint, so it fans out to *every*
    /// port currently matching it, which is what makes one link able to say
    /// "both capture channels of that interface", and what always had to happen
    /// anyway, since `node.name` is not unique and two identical devices share
    /// one.
    ///
    /// Matched against the snapshot `publish_graph` just took rather than
    /// against the live graph, which is what makes the ports this connects
    /// exactly the ports the browser listed as matching: one filter, one
    /// conversion, one answer.
    pub(super) fn reconcile_graph_links(
        &mut self,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        // Every rule's own end is a port of the livemix node, so this is
        // Snapshot desired links so `created`/`by_object` can be mutated
        // freely.
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        // Whether anything here is waiting on ids the registry has not answered
        // with yet, so the pass can ask to be run again. Coalesced into one flag
        // rather than a re-dirty per link: the pass is the whole desired set
        // either way.
        let mut pending = false;

        for (glid, want) in wants {
            // Our own end of the link, if it is enabled and the channel it
            // attaches to has been echoed by the registry yet.
            let own = match want.enabled {
                true => self.strip_endpoint(want.port, want.channel as usize, node_id, stream),
                false => Endpoint::Absent,
            };

            // **A link whose own end is not resolved yet is left exactly as it
            // is.** Tearing it down would be answering "where does this attach"
            // with "nowhere" on the strength of not having been told yet, and
            // the answer would stand: this pass runs only when something dirties
            // it, and an id arriving from the registry is not always something
            // that does.
            if let Endpoint::Pending = own {
                pending = true;
                continue;
            }

            // Every external port this link should currently connect to. Empty
            // when disabled, or when the channel it names is not on the port —
            // which is how a narrowed port takes its links down while keeping
            // the rules that put them up.
            let own = match own {
                Endpoint::At(node, port) => Some((node, port)),
                _ => None,
            };

            let matches = if own.is_some() {
                self.matching_ports(&want.rule, want.direction)
            } else {
                Vec::new()
            };

            // Tear down any links whose external port is no longer wanted.
            let existing = self
                .graph
                .created
                .get(&glid)
                .map(|m| m.keys().copied().collect::<Vec<_>>())
                .unwrap_or_default();

            for ext_port in existing {
                if matches.iter().any(|(_, port)| *port == ext_port) {
                    continue;
                }

                if let Some(m) = self.graph.created.get_mut(&glid)
                    && let Some(live) = m.remove(&ext_port)
                {
                    self.graph.by_object.remove(&live.object);
                    stream.destroy_graph_link(live.object)?;
                }
            }

            // Create a link for each newly matching external port.
            if let Some((our_node_global, own_port_global)) = own {
                for (ext_node_global, ext_port_global) in matches {
                    // **A rule takes over the pairing it names.** Whatever
                    // somebody wired here by hand says the same thing the rule
                    // says, and two links carrying one signal into one port is
                    // that signal at twice the level — so the rule's link
                    // replaces it rather than standing beside it.
                    //
                    // Asked on every pass rather than only where a link is about
                    // to be made: a rule already in force is exactly the case
                    // where somebody wires the same pair again afterwards, and
                    // that link has to go the same way as the one that was there
                    // before the rule.
                    for id in self.foreign_links_joining(stream, own_port_global, ext_port_global) {
                        tracing::debug!(?glid, ?id, "Taking down a foreign link a rule now covers");

                        stream.destroy_graph_connection(id)?;
                    }

                    let already = self
                        .graph
                        .created
                        .get(&glid)
                        .is_some_and(|m| m.contains_key(&ext_port_global));

                    if already {
                        continue;
                    }

                    // Orient: a livemix output feeds an external input; a
                    // livemix input captures from an external output.
                    let (out_node, out_port, in_node, in_port) = match want.direction {
                        api::Direction::Output => (
                            our_node_global,
                            own_port_global,
                            ext_node_global,
                            ext_port_global,
                        ),
                        api::Direction::Input => (
                            ext_node_global,
                            ext_port_global,
                            our_node_global,
                            own_port_global,
                        ),
                    };

                    let object = stream.create_graph_link(out_node, out_port, in_node, in_port)?;
                    self.graph.created.entry(glid).or_default().insert(
                        ext_port_global,
                        LiveLink {
                            object,
                            global: None,
                        },
                    );
                    self.graph.by_object.insert(object, (glid, ext_port_global));
                }
            }

            // Drop the (now empty) map so a disabled/removed link leaves no
            // trace.
            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }
        }

        // Something is still waiting on the registry, so this pass is owed
        // another. Set after the loop rather than inside it, so a whole pass is
        // asked for once however many links are waiting.
        if pending {
            self.graph.dirty = true;
        }

        Ok(())
    }

    /// Push what livemix can see of the graph into shared state, so that every
    /// browser has the same model of it. Diffs against the last snapshot so a
    /// graph that has not moved produces nothing.
    ///
    /// Two filters, and they are the only two. Our own node is left out (its
    /// ports are livemix's own strips, and offering them here would be offering
    /// to link livemix to itself), and so is anything that is not audio, since
    /// a MIDI port shown in a patchbay is one that can be named in a rule and
    /// then never linked. Everything that survives both is reported *whole*:
    /// which properties matter is the rule's business, not this pass's.
    pub(super) fn publish_graph(
        &mut self,
        client: &SharedClient,
        our_node_global: GlobalId,
        stream: &Stream,
    ) {
        let mut seen: HashMap<GlobalId, &client::GraphNode> = HashMap::new();

        for node in stream.graph_nodes() {
            seen.insert(node.id, node);
        }

        let mut nodes: BTreeMap<api::GlobalId, api::GraphNode> = BTreeMap::new();
        let mut ports: BTreeMap<api::GlobalId, api::GraphPort> = BTreeMap::new();

        // Every node of livemix's own, so the patchbay lists what is *out there*
        // rather than offering to wire livemix to itself. A port standing as a
        // node of its own is still livemix's, however much the graph now agrees
        // that it is a device — and the surface that already draws it as a strip
        // would be drawing it a second time, as somewhere to patch it to.
        let ours = self
            .devices
            .iter()
            .flatten()
            .filter_map(|d| stream.node_global(d.node?))
            .chain([our_node_global])
            .collect::<HashSet<_>>();

        for port in stream.graph_ports() {
            // **What livemix can carry, which is not the same as audio.** A
            // graph holds video and control ports too and neither is something a
            // desk can be wired to — but MIDI is, and this read `is_audio` until
            // now: every keyboard and every control surface was filtered out of
            // the one window that exists to find them in, so a MIDI channel
            // could be made and never wired and a device could never be named.
            if ours.contains(&port.node) || !port.is_signal() {
                continue;
            }

            // A port whose node has not been announced yet is one nothing can
            // be said about: it is named as a channel of a device, and half of
            // that is missing. The next graph change brings it back.
            let Some(node) = seen.get(&port.node) else {
                continue;
            };

            let node_id = api::GlobalId::new(node.id.get());

            nodes.entry(node_id).or_insert_with(|| api::GraphNode {
                id: node_id,
                // Stamped rather than left absent, so a rule can name the
                // backend on either one instead of matching one by the
                // silence of the other. See `api::graph::BACKEND`.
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

        // Nodes arrive before the ports that belong to them, and leave after
        // them, so nothing downstream ever holds a port whose node it has not
        // been told about.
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

/// Copy what an object announced itself with onto the wire.
pub(super) fn props(props: &Properties) -> api::Props {
    props
        .iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect()
}

/// The same, plus the one key livemix owns rather than observes.
///
/// Only nodes get it. A port is reached through the node that owns it, so
/// stamping both would be the same fact stored twice and one more place for the
/// two to disagree.
fn stamped(props: &Properties) -> api::Props {
    let mut props = self::props(props);
    props.insert(api::graph::BACKEND, AudioBackendKind::PipeWire.name());
    props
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
    use super::super::device::Device;
    use super::*;

    /// A bridge with nothing in it, for the passes that only read their own
    /// bookkeeping.
    fn bridge() -> Bridge {
        Bridge::new(std::sync::Arc::default(), None)
    }

    /// **A link livemix made is livemix's to keep.**
    ///
    /// `pw-link -d`, a patchbay, or the server tearing a link down because an
    /// endpoint blinked are all the same event from here, and none of them is a
    /// change to what livemix was *asked* to wire. The repair is to forget the
    /// handle and let the next reconciliation ask for the link again — which
    /// only happens if the removal is recognised, and a device's links are kept
    /// on the device rather than in `by_object`, so they were not.
    #[test]
    fn a_link_removed_from_under_us_is_made_again() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);

        bridge.graph.created.entry(rule).or_default().insert(
            ext,
            LiveLink {
                object,
                global: Some(GlobalId::new(64)),
            },
        );

        bridge.graph.by_object.insert(object, (rule, ext));

        bridge.note_graph_link_removed(object);

        assert!(
            !bridge.graph.created.contains_key(&rule)
                || !bridge.graph.created[&rule].contains_key(&ext),
            "a rule's link is forgotten so it can be asked for again"
        );

        assert!(bridge.graph.dirty, "and the pass that asks is scheduled");
    }

    /// The same rule, for the wiring that joins a device node to the strip it
    /// stands for. Nothing outside livemix has any business removing this one,
    /// which is exactly why the strip falls silent when something does.
    #[test]
    fn a_devices_own_link_is_made_again_too() {
        let mut bridge = bridge();

        let left = GraphLinkObjectId::new(1);
        let right = GraphLinkObjectId::new(2);

        bridge.devices.push(Some(Device {
            port: ApiPortId::new(4),
            direction: Direction::Input,
            node: None,
            channels: Vec::new(),
            aux: Vec::new(),
            links: vec![Some(left), Some(right)],
            peers: false,
            control: None,
            published: None,
            format: None,
        }));

        bridge.note_graph_link_removed(right);

        let links = &bridge.devices[0].as_ref().expect("the device").links;

        assert_eq!(
            links,
            &[Some(left), None],
            "only the channel whose link went is relinked"
        );

        assert!(bridge.graph.dirty);
    }

    /// **A link the daemon refused is a link that never was**, and nothing else
    /// will ever say so: `GraphLinkRemoved` reaches this bridge through the
    /// registry losing a global, and a link that never bound has no global to
    /// lose. So the handle stood for a link that did not exist, every later pass
    /// saw one it believed it had already made, and the rule behind it stayed
    /// unapplied for the life of the process — through restarts, since the rule
    /// is stored and the belief is rebuilt the same way each time. Deleting the
    /// rule and writing it out again was the only gesture that cleared it.
    ///
    /// The pass is deliberately **not** scheduled by this: a link that will be
    /// refused whatever happens would otherwise be asked for, refused, forgotten
    /// and asked for again as fast as the loop turns. What asks again is the
    /// world moving, or the reapply button.
    #[test]
    fn a_refused_link_is_not_remembered_as_one_that_was_made() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);

        bridge.graph.created.entry(rule).or_default().insert(
            ext,
            LiveLink {
                object,
                // Never bound, which is exactly what a refusal leaves behind.
                global: None,
            },
        );

        bridge.graph.by_object.insert(object, (rule, ext));

        bridge.note_graph_link_failed(object, "unknown resource");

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
    }
}
