//! Persistent links, reconciled against the graph that is actually up.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use api::{AudioBackendKind, GraphLinkId, PortId as ApiPortId};
use client::{ClientNodeId, Direction, GlobalId, GraphLinkObjectId, Stream};
use protocol::Properties;

use crate::SharedClient;
use crate::audio::control;

use super::Bridge;

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone)]
pub(super) struct DesiredLink {
    pub(super) port: ApiPortId,
    pub(super) channel: u32,
    pub(super) direction: api::Direction,
    pub(super) rule: api::Rule,
    pub(super) enabled: bool,
}

/// Where one end of a rule's link attaches, or why it does not.
pub(super) enum Endpoint {
    At(GlobalId, GlobalId),
    Absent,
    Pending,
}

/// A graph link this backend has created (or is waiting to bind).
pub(super) struct LiveLink {
    pub(super) object: GraphLinkObjectId,
    pub(super) global: Option<GlobalId>,
}

/// Reconciles the set of desired persistent graph links against the live
/// PipeWire graph, creating links when both endpoints are present and
/// recreating them when an endpoint disappears and later returns.
#[derive(Default)]
pub(super) struct GraphLinkReconciler {
    pub(super) desired: HashMap<GraphLinkId, DesiredLink>,
    pub(super) created: HashMap<GraphLinkId, HashMap<GlobalId, LiveLink>>,
    pub(super) by_object: HashMap<GraphLinkObjectId, (GraphLinkId, GlobalId)>,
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
        if let Some(&(glid, ext_port)) = self.graph.by_object.get(&object)
            && let Some(live) = self
                .graph
                .created
                .get_mut(&glid)
                .and_then(|m| m.get_mut(&ext_port))
        {
            live.global = Some(id);
            self.graph.dirty = true;
            client.shared().set_graph_link_failed(glid, false);
        }
    }

    /// Record that a link we created has gone, so it is made again as soon as
    /// both of its ends are there to name.
    pub(super) fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, ext_port)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&ext_port);
            }

            self.graph.dirty = true;
            return;
        }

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
    }

    /// Record that a link we asked for was refused, so the next pass asks for
    /// it again rather than believing it already made one, and so the rule
    /// behind it can be shown as refused rather than merely silent. Warns
    /// once per problem rather than once per retry: a link that stays unable
    /// to bind is asked for again every time the graph moves, and would
    /// otherwise warn forever with nothing to show for it.
    pub(super) fn note_graph_link_failed(
        &mut self,
        client: &SharedClient,
        object: GraphLinkObjectId,
        error: &str,
    ) {
        let Some((glid, ext_port)) = self.graph.by_object.remove(&object) else {
            return;
        };

        if let Some(m) = self.graph.created.get_mut(&glid) {
            m.remove(&ext_port);
        }

        if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
            self.graph.created.remove(&glid);
        }

        if client.shared().set_graph_link_failed(glid, true) {
            tracing::warn!(
                ?glid,
                ?ext_port,
                error,
                "The daemon refused a link a rule asked for; it will be asked for \
                 again when the graph next moves"
            );
        }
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
            self.graph.dirty = true;
            return Ok(());
        };

        self.publish_graph(client, our_node_global, stream);

        if !self.graph.unlinked {
            self.reconcile_graph_links(node_id, stream)?;
        }

        self.reconcile_device_links(node_id, stream)?;

        self.publish_foreign_links(client, node_id, stream);
        Ok(())
    }

    /// Every graph port a rule currently matches, as `(node, port)` globals.
    pub(super) fn matching_ports(
        &self,
        rule: &api::Rule,
        direction: api::Direction,
    ) -> Vec<(GlobalId, GlobalId)> {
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
    fn strip_endpoints(
        &self,
        node_id: ClientNodeId,
        stream: &Stream,
    ) -> HashMap<GlobalId, (ApiPortId, u32)> {
        let mut by_global = HashMap::new();

        for (&port, mapping) in &self.to_port {
            let channels = mapping.channels.len();

            for channel in 0..channels {
                if let Endpoint::At(_, own) = self.strip_endpoint(port, channel, node_id, stream) {
                    by_global.insert(own, (port, channel as u32));
                }
            }
        }

        by_global
    }

    pub(super) fn refresh_connections(
        &self,
        mixer: &mut crate::mixer::Processor,
        node_id: ClientNodeId,
        stream: &Stream,
    ) {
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

                let linked = match self.strip_endpoint(port, channel, node_id, stream) {
                    Endpoint::At(_, own) => stream
                        .graph_connections()
                        .any(|link| link.input_port == own),
                    _ => false,
                };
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

        links.sort_by_key(|l| (l.port, l.channel, l.peer, l.id));
        client.shared().set_foreign_links(links);
    }

    /// The foreign links joining one strip channel to one graph port, by the
    /// global id each of them is taken down by.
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
    pub(super) fn reconcile_graph_links(
        &mut self,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        let mut pending = false;

        for (glid, want) in wants {
            let own = match want.enabled {
                true => self.strip_endpoint(want.port, want.channel as usize, node_id, stream),
                false => Endpoint::Absent,
            };

            if let Endpoint::Pending = own {
                pending = true;
                continue;
            }

            let own = match own {
                Endpoint::At(node, port) => Some((node, port)),
                _ => None,
            };

            let matches = if own.is_some() {
                self.matching_ports(&want.rule, want.direction)
            } else {
                Vec::new()
            };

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

            if let Some((our_node_global, own_port_global)) = own {
                for (ext_node_global, ext_port_global) in matches {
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

            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }
        }

        if pending {
            self.graph.dirty = true;
        }

        Ok(())
    }

    /// Push what livemix can see of the graph into shared state, so that every
    /// browser has the same model of it. Diffs against the last snapshot so a
    /// graph that has not moved produces nothing.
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

        let ours = self
            .devices
            .iter()
            .flatten()
            .filter_map(|d| stream.node_global(d.node?))
            .chain([our_node_global])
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
                channel: 0,
                direction: api::Direction::Input,
                rule: api::Rule::always(),
                enabled: true,
                failed: false,
            },
        );

        shared.notify_client()
    }

    /// **A link livemix made is livemix's to keep.**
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
    #[test]
    fn a_refused_link_is_not_remembered_as_one_that_was_made() {
        let mut bridge = bridge();

        let rule = GraphLinkId::new(7);
        let ext = GlobalId::new(31);
        let object = GraphLinkObjectId::new(1);
        let port = ApiPortId::new(9);

        let client = shared_client_with_link(rule, port);

        bridge.graph.created.entry(rule).or_default().insert(
            ext,
            LiveLink {
                object,
                global: None,
            },
        );

        bridge.graph.by_object.insert(object, (rule, ext));

        bridge.note_graph_link_failed(&client, object, "unknown resource");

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
            ext,
            LiveLink {
                object,
                global: None,
            },
        );

        bridge.graph.by_object.insert(object, (rule, ext));

        bridge.note_graph_link_created(&client, object, GlobalId::new(64));

        assert!(
            !client.shared().graph_links().lock()[&rule].failed,
            "the refusal is cleared once the link actually binds"
        );
    }
}
