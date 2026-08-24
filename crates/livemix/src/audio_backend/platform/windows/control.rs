//! Turning what the desk says into what the mixer runs, on Windows.
//!
//! **Most of this is not here.** Attaching a strip's fader, making a bus, wiring
//! a send: all of that is [`crate::audio_backend::control`], shared with the
//! PipeWire backend because none of it is a question about an audio stack. What
//! is left in this file is the one thing that *is* — which livemix port is
//! carried by which endpoint channel, and therefore what transport index each
//! channel of each strip sits at.
//!
//! # A link is what binds a strip to a device
//!
//! livemix already knows how to say "this strip is wired to that thing out
//! there": a persistent link, written as a rule over the properties a node and a
//! port announce. `super::publish` puts every WASAPI endpoint into the graph
//! model in exactly that vocabulary, so the rules a user draws in the patchbay
//! match endpoints here the same way they match PipeWire nodes there — and
//! [`control::matching_ports`](crate::audio_backend::control::matching_ports) is
//! the same matcher on both.
//!
//! What differs is what a match *means*. On PipeWire it means "ask the daemon for
//! a link". Here there is nobody to ask: a match means livemix opens that
//! endpoint itself and carries the channel.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use api::{Direction, GlobalId, GraphLinkId, PortId as ApiPortId, Rule};

use crate::SharedClient;
use crate::audio_backend::control;
use crate::mixer::{Format, PortIndex, Processor};
use crate::shared::{AtomicState, ClientEvent};

/// A dense run of slots, per direction.
///
/// Reused as soon as they are given back, so `Processor::inputs` stays as short
/// as the desk is wide — it is walked once per cycle, and a hole in it is a strip
/// that costs a branch and carries nothing.
#[derive(Default)]
struct Slots {
    next: usize,
    free: Vec<usize>,
}

impl Slots {
    fn alloc(&mut self) -> usize {
        match self.free.pop() {
            Some(slot) => slot,
            None => {
                let slot = self.next;
                self.next += 1;
                slot
            }
        }
    }

    fn release(&mut self, slot: usize) {
        self.free.push(slot);
    }
}

/// Where one livemix port sits in the mixer, and what carries each of its
/// channels.
struct Mapping {
    direction: Direction,
    /// The slot every route into and out of this strip is keyed on. Allocated
    /// once and kept for the strip's life, so a layout change never moves it.
    slot: usize,
    /// The transport indices carrying each channel, empty for a channel nothing
    /// is bound to.
    ///
    /// **A strip with no binding is a strip, not an error.** It has a fader, a
    /// meter and somewhere to route to; it simply has no sound arriving yet, and
    /// that is the state every strip is in before it is patched.
    ///
    /// **Several, because a channel is not limited to one device.** An output
    /// channel patched to two endpoints plays the same audio out of both, and an
    /// input channel patched to two sums them — which is what a desk does and
    /// what the patchbay already lets somebody ask for. Held as one index apiece
    /// this was last-one-wins: the second patch overwrote the first, and the
    /// device that lost it went quiet with its cell still ticked.
    channels: Vec<Vec<PortIndex>>,
}

/// What a desired link says: which channel of which strip, wired to whatever the
/// rule names.
#[derive(Clone)]
struct Wanted {
    port: ApiPortId,
    channel: u32,
    direction: Direction,
    rule: Rule,
    enabled: bool,
}

/// The desk, as this backend has to run it.
#[derive(Default)]
pub(super) struct Control {
    to_port: HashMap<ApiPortId, Mapping>,
    inputs: Slots,
    outputs: Slots,
    /// Reused across ports rather than allocated per event; see
    /// `SharedState::dcas_riding`.
    dcas: Vec<std::sync::Arc<AtomicState>>,
    /// The buffers one restatement of the recording tracks reuses.
    tracks: control::TrackScratch,
    /// Every persistent link, as the client last said it.
    wanted: HashMap<GraphLinkId, Wanted>,
}

impl Control {
    /// Drain what the client has said and reconcile the mixer against it.
    ///
    /// Returns whether the set of bindings may have moved, which is what tells
    /// the caller to reopen endpoints and rebuild its wait.
    pub(super) fn update(&mut self, client: &SharedClient, mixer: &mut Processor) -> Result<bool> {
        let mut moved = false;

        // Chains to (re)attach once the pass is done, coalesced: a strip touched
        // a dozen times in one burst is one attach.
        let mut attach: Vec<api::ChainHost> = Vec::new();

        // Coalesced the same way, and for the same reason: assigning a handful of
        // strips to a DCA is one restatement, not one per strip.
        let mut dcas_dirty = false;

        while let Some((_, event)) = client.next() {
            match event {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        continue;
                    };

                    let is_new = !self.to_port.contains_key(&id);
                    let direction = p.direction;
                    let wanted = p.kind.channels();

                    let mut mapping = match self.to_port.remove(&id) {
                        Some(mapping) => mapping,
                        None => Mapping {
                            direction,
                            slot: self.slots(direction).alloc(),
                            channels: Vec::new(),
                        },
                    };

                    // Narrowing drops trailing channels and widening adds
                    // unbound ones. The first channel is never removed, so the
                    // slot every route is keyed on survives a layout change.
                    mapping.channels.resize_with(wanted, Vec::new);

                    control::attach_port(
                        mixer,
                        &shared,
                        &mut self.dcas,
                        id,
                        p,
                        mapping.slot,
                        direction,
                        // Nothing: this backend keeps several indices per channel,
                        // which the shared helper has no shape for, so it does
                        // its own registering below.
                        &[],
                        is_new,
                    );

                    register(mixer, &mapping);

                    self.to_port.insert(id, mapping);

                    // A port that has only just appeared has a chain waiting for
                    // it in shared state with no event of its own, so every port
                    // update re-adopts one.
                    attach.push(api::ChainHost::Port { id });

                    // A port that changed width has different channels to bind:
                    // one that widened has a channel a rule was already written
                    // for, and one that narrowed has a channel whose binding has
                    // to come down.
                    moved = true;
                }
                ClientEvent::PortRemoved(id) => {
                    let Some(mapping) = self.to_port.remove(&id) else {
                        continue;
                    };

                    for index in mapping.channels.iter().flatten() {
                        mixer.set_format(mapping.direction, *index, None);

                        match mapping.direction {
                            Direction::Input => mixer.input_channels.remove(*index),
                            Direction::Output => mixer.output_channels.remove(*index),
                        }
                    }

                    control::remove_port(mixer, mapping.slot, mapping.direction);
                    self.slots(mapping.direction).release(mapping.slot);
                    moved = true;
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    control::attach_bus(mixer, &shared, &mut self.dcas, bus_id, bus);
                    attach.push(api::ChainHost::Bus { id: bus_id });
                }
                ClientEvent::BusRemoved(bus_id) => control::remove_bus(mixer, bus_id),
                ClientEvent::BusInputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(slot) = self.slot_of(port, Direction::Input) else {
                        continue;
                    };

                    let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) else {
                        continue;
                    };

                    control::attach_bus_input(mixer, bus_id, port, slot, bi);
                }
                ClientEvent::BusOutputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(slot) = self.slot_of(port, Direction::Output) else {
                        continue;
                    };

                    let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) else {
                        continue;
                    };

                    control::attach_bus_output(mixer, bus_id, port, slot, bo.channels);
                }
                ClientEvent::PortOutputUpdated(from_port, to_port) => {
                    let Some(from_slot) = self.slot_of(from_port, Direction::Input) else {
                        continue;
                    };

                    let Some(to_slot) = self.slot_of(to_port, Direction::Output) else {
                        continue;
                    };

                    let shared = client.shared();
                    let ports = shared.ports().lock();

                    let Some(&output) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                    else {
                        continue;
                    };

                    drop(ports);

                    control::attach_direct_out(mixer, to_port, from_slot, to_slot, &output);
                }
                ClientEvent::GraphLinkUpdated(_, id) => {
                    let shared = client.shared();
                    let links = shared.graph_links().lock();

                    if let Some(link) = links.get(&id) {
                        self.wanted.insert(
                            id,
                            Wanted {
                                port: link.port,
                                channel: link.channel,
                                direction: link.direction,
                                rule: link.rule.clone(),
                                enabled: link.enabled,
                            },
                        );
                    }

                    drop(links);
                    moved = true;
                }
                // A reapply is somebody asking for the rules to be tried again,
                // which here is a rebind: the rule did not change, but what it
                // matches may have.
                ClientEvent::GraphLinkReapplied(_) => {
                    moved = true;
                }
                ClientEvent::GraphLinkRemoved(_, id) => {
                    self.wanted.remove(&id);
                    moved = true;
                }
                ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                    attach.push(host)
                }
                ClientEvent::PluginRemoved(..) => {
                    // Which chain moved is not carried, so every one is asked
                    // again — a chain is small and this is the control plane.
                    for &id in self.to_port.keys() {
                        attach.push(api::ChainHost::Port { id });
                    }

                    for bus in &mixer.buses {
                        attach.push(api::ChainHost::Bus { id: bus.id });
                    }
                }
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    value,
                } => {
                    let strips = self
                        .to_port
                        .iter()
                        .map(|(&id, m)| (id, (m.slot, m.direction)))
                        .collect::<HashMap<_, _>>();

                    control::set_plugin_setting(mixer, host, plugin_id, &key, &value, |id| {
                        strips.get(&id).copied()
                    });
                }
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target,
                    insertion,
                    key,
                    value,
                } => mixer
                    .spectrum
                    .set_setting(client_id, view_id, target, insertion, key, value),
                ClientEvent::AnalyzerViewRemoved { client_id, view_id } => {
                    mixer.spectrum.remove_view(client_id, view_id);
                }
                ClientEvent::PluginOutViewChanged {
                    client_id,
                    view_id,
                    host,
                    plugin_id,
                } => {
                    mixer.set_plugin_out_view(client_id, view_id, host, plugin_id);
                }
                ClientEvent::PluginOutViewRemoved { client_id, view_id } => {
                    mixer.remove_plugin_out_view(client_id, view_id);
                }
                ClientEvent::ConfigChanged(key) if key == api::SoloConfig::KEY => {
                    let config = client.shared().solo_config();
                    control::apply_solo(mixer, &config);
                }
                // **A DCA is a fader that rides other faders, so moving one has
                // to reach every strip under it.** A strip adopts the DCAs riding
                // it as it is attached, and nothing re-adopts them afterwards —
                // so without this a DCA made, assigned or deleted while the desk
                // was up did nothing at all until the strip happened to be
                // rebuilt for some other reason.
                ClientEvent::DcaUpdated(_)
                | ClientEvent::DcaRemoved(_)
                | ClientEvent::DcaAssigned(..) => {
                    dcas_dirty = true;
                }
                // Everything else is either something this backend has no answer
                // for yet, or something that does not change what it runs.
                _ => {}
            }
        }

        if dcas_dirty {
            let shared = client.shared();

            // Every strip a DCA can ride, restated. The smoother is deliberately
            // left where it is: putting a strip under a DCA that is pulled down,
            // or taking one back out, is a fader move and ramps like one.
            for (&id, mapping) in self.to_port.iter() {
                let dynamics = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(mapping.slot).map(|d| &mut d.dynamics),
                    Direction::Output => {
                        mixer.outputs.get_mut(mapping.slot).map(|d| &mut d.dynamics)
                    }
                };

                let Some(dynamics) = dynamics else {
                    continue;
                };

                shared.dcas_riding(api::DcaTarget::Port { id }, &mut self.dcas);
                dynamics.set_dcas(&self.dcas);
            }

            for bus in mixer.buses.iter_mut() {
                shared.dcas_riding(api::DcaTarget::Bus { id: bus.id }, &mut self.dcas);
                bus.dynamics.set_dcas(&self.dcas);
            }
        }

        if !attach.is_empty() {
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            // Copied out of the map before the borrow of `self` below, since the
            // resolver needs one too.
            let strips = self
                .to_port
                .iter()
                .map(|(&id, m)| (id, (m.slot, m.direction)))
                .collect::<HashMap<_, _>>();

            for host in attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                control::attach_plugins(mixer, host, chain, |id| strips.get(&id).copied());
            }
        }

        // Restated once per pass rather than tracked by a dirty flag: a desk whose
        // tracks have not changed is a walk and no allocation.
        {
            let Self {
                tracks, to_port, ..
            } = self;

            control::refresh_tracks(tracks, mixer, client, |id| {
                to_port.get(&id).map(|m| (m.slot, m.direction))
            });
        }

        control::settle(mixer);

        Ok(moved)
    }

    /// The slot allocator for one direction.
    fn slots(&mut self, direction: Direction) -> &mut Slots {
        match direction {
            Direction::Input => &mut self.inputs,
            Direction::Output => &mut self.outputs,
        }
    }

    /// The slot a port sits at, if it is one and faces the way expected.
    fn slot_of(&self, port: ApiPortId, direction: Direction) -> Option<usize> {
        self.to_port
            .get(&port)
            .filter(|m| m.direction == direction)
            .map(|m| m.slot)
    }

    /// Which endpoints every enabled link names, and which channel of each.
    ///
    /// The answer is keyed on the endpoint's own identifier — `node.name` on the
    /// node this backend published — because that is the thing an endpoint can be
    /// reopened by. Everything else about a match is scoped to one run.
    pub(super) fn bindings(
        &self,
        nodes: &BTreeMap<GlobalId, api::GraphNode>,
        ports: &BTreeMap<GlobalId, api::GraphPort>,
    ) -> Vec<Binding> {
        let mut bindings = Vec::new();

        // **A desk that will not make a sound is a question about this table.**
        // Left in at `trace`, which nothing turns on by accident, because the two
        // ways it goes wrong look identical from outside — no rules to apply, or
        // rules that apply to nothing — and telling them apart is the whole of
        // the diagnosis. `RUST_LOG=livemix::audio_backend=trace`.
        if tracing::enabled!(tracing::Level::TRACE) {
            tracing::trace!(
                wanted = self.wanted.len(),
                nodes = nodes.len(),
                ports = ports.len(),
                "Binding the desk to what has been published"
            );

            for port in ports.values() {
                tracing::trace!(
                    node = ?port.node,
                    endpoint = ?nodes.get(&port.node).and_then(|n| n.name()),
                    direction = ?port.direction,
                    name = ?port.name(),
                    "Published"
                );
            }
        }

        for want in self.wanted.values() {
            if !want.enabled {
                tracing::trace!(port = ?want.port, channel = want.channel, "Rule is disabled");
                continue;
            }

            // A rule may name several ports, and every one of them is wired: two
            // microphones both matching "the ones called input" is two sources
            // into one strip, which is a decision the rule made.
            let matched = control::matching_ports(nodes, ports, &want.rule, want.direction);

            tracing::trace!(
                port = ?want.port,
                channel = want.channel,
                direction = ?want.direction,
                matched = matched.len(),
                "Rule applied"
            );

            for (node, port) in matched {
                let Some(node) = nodes.get(&node) else {
                    continue;
                };

                let Some(endpoint) = node.name() else {
                    continue;
                };

                let Some(channel) = ports.get(&port).and_then(channel_of) else {
                    continue;
                };

                bindings.push(Binding {
                    endpoint: endpoint.to_owned(),
                    endpoint_channel: channel,
                    port: want.port,
                    port_channel: want.channel as usize,
                    direction: want.direction,
                });
            }
        }

        // **Stable, because the rules are walked out of a map.** Which order they
        // come in decides which endpoint is opened first and so what transport
        // index each one lands on, and — where two strips name one endpoint
        // channel — which of them ends up carrying it. Left to the map that came
        // out differently on every repatch, so patching one strip could move the
        // audio of another, and unpatching could move it back. Sorted, the same
        // desk binds the same way every time.
        bindings.sort_by(|a, b| {
            (&a.endpoint, a.endpoint_channel, a.port, a.port_channel).cmp(&(
                &b.endpoint,
                b.endpoint_channel,
                b.port,
                b.port_channel,
            ))
        });

        bindings
    }

    /// Point each bound channel at the transport index now carrying it, and tell
    /// the mixer where every strip's channels are.
    ///
    /// Called after the endpoints have been reopened, since that is what decides
    /// the indices. Clearing first is what takes a binding *down*: a channel
    /// nobody named this pass ends with no index, which is exactly a strip that
    /// has been unpatched.
    pub(super) fn rebind(
        &mut self,
        mixer: &mut Processor,
        rate: u32,
        indices: &HashMap<(String, usize, Direction), PortIndex>,
        bindings: &[Binding],
    ) {
        // **Taken down before they are put up.** The index maps a transport
        // index to a strip and a channel, so a binding that moved would
        // otherwise leave an entry behind delivering somebody else`s audio.
        for mapping in self.to_port.values_mut() {
            for channel in &mut mapping.channels {
                // Every index on the channel, since a channel may be carried by
                // more than one.
                for index in channel.drain(..) {
                    // **Cleared before the index is dropped, not after.** The
                    // format is reached *through* the index — it resolves the
                    // strip and the channel — so clearing it second would find
                    // nothing and leave a stale format behind on a channel
                    // nothing feeds.
                    mixer.set_format(mapping.direction, index, None);

                    match mapping.direction {
                        Direction::Input => mixer.input_channels.remove(index),
                        Direction::Output => mixer.output_channels.remove(index),
                    }
                }
            }
        }

        // **One endpoint channel feeds one strip channel, and no more.** What the
        // mixer is told is a transport index, and `ChannelIndex` holds one strip
        // and one channel per index — so a second strip patched to the same
        // capture channel does not split it, it takes it, and the first goes
        // quiet with its cell still ticked. Said out loud rather than left to be
        // discovered, since nothing else about the desk shows it.
        // Keyed by direction as well as by index, because the two are separate
        // spaces: `Endpoints` counts inputs and outputs from zero apiece, so
        // input 0 and output 0 are both `PortIndex(0)` and are not the same
        // thing at all. Keyed on the index alone, the first output binding
        // collided with the first input one and was refused.
        let mut taken: HashMap<(PortIndex, Direction), (ApiPortId, usize)> = HashMap::new();

        for binding in bindings {
            let key = (
                binding.endpoint.clone(),
                binding.endpoint_channel,
                binding.direction,
            );

            let Some(&index) = indices.get(&key) else {
                continue;
            };

            if let Some(&(port, channel)) = taken.get(&(index, binding.direction)) {
                tracing::warn!(
                    endpoint = %binding.endpoint,
                    endpoint_channel = binding.endpoint_channel,
                    carrying = ?(port, channel),
                    refused = ?(binding.port, binding.port_channel),
                    "An endpoint channel can only feed one strip channel; \
                     the second patch on it is being ignored"
                );

                continue;
            }

            taken.insert(
                (index, binding.direction),
                (binding.port, binding.port_channel),
            );

            let Some(mapping) = self.to_port.get_mut(&binding.port) else {
                continue;
            };

            if mapping.direction != binding.direction {
                continue;
            }

            let Some(carried) = mapping.channels.get_mut(binding.port_channel) else {
                continue;
            };

            // Pushed rather than assigned: a channel patched to a second device
            // gains an index, it does not swap the one it had.
            carried.push(index);
        }

        for mapping in self.to_port.values() {
            register(mixer, mapping);

            for &index in mapping.channels.iter().flatten() {
                // **Set, or the channel is skipped entirely.** A channel with no
                // format does not match the graph rate — see
                // `mixer::format_matches` — and a strip of unmatched channels is
                // one that is patched, drawn, metered at zero, and silent. Every
                // endpoint reaching here was opened at the graph rate, so this is
                // that rate said once per channel.
                //
                // After the insert, since the format is reached through the index
                // the insert just made.
                mixer.set_format(mapping.direction, index, Some(Format { rate }));
            }
        }
    }
}

/// Tell the mixer which strip channel each transport index carries.
///
/// **Any number of indices may name one channel**, and the mixer's own index is
/// keyed the right way round for it: it resolves a transport port to a strip and
/// a channel, so a channel played out of three devices is three ports resolving
/// to the same answer, and three capture ports landing on one channel is the
/// same thing read the other way.
fn register(mixer: &mut Processor, mapping: &Mapping) {
    for (channel, carried) in mapping.channels.iter().enumerate() {
        for &index in carried {
            match mapping.direction {
                Direction::Input => mixer.input_channels.insert(index, mapping.slot, channel),
                Direction::Output => mixer.output_channels.insert(index, mapping.slot, channel),
            }
        }
    }
}

/// One channel of one strip, carried by one channel of one endpoint.
pub(super) struct Binding {
    /// The endpoint's own Windows identifier, which is what it can be reopened
    /// by.
    pub(super) endpoint: String,
    pub(super) endpoint_channel: usize,
    pub(super) port: ApiPortId,
    pub(super) port_channel: usize,
    pub(super) direction: Direction,
}

/// Which channel of its endpoint a published port carries.
///
/// Read from the property the publisher wrote rather than worked out from the
/// name: see [`super::publish::CHANNEL`] for why a position cannot be turned back
/// into an index.
fn channel_of(port: &api::GraphPort) -> Option<usize> {
    port.props.get(super::publish::CHANNEL)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::Slots;

    /// **A slot is what every route into a strip is keyed on**, so one given back
    /// has to be the next one handed out — otherwise a desk that has had strips
    /// added and removed all day walks a `Processor::inputs` full of holes, once
    /// per cycle, forever.
    #[test]
    fn a_slot_given_back_is_handed_out_again() {
        let mut slots = Slots::default();

        assert_eq!(slots.alloc(), 0);
        assert_eq!(slots.alloc(), 1);
        assert_eq!(slots.alloc(), 2);

        slots.release(1);
        assert_eq!(slots.alloc(), 1, "the freed slot should come back first");

        // And once the free list is empty it goes on counting rather than
        // repeating.
        assert_eq!(slots.alloc(), 3);
    }
}

#[cfg(test)]
pub(super) mod binding_tests {
    use std::collections::BTreeMap;

    use api::{
        AudioBackendKind, Direction, GlobalId, GraphLinkId, GraphNode, GraphPort,
        PortId as ApiPortId, Rule,
    };

    use super::{Control, Mapping, Wanted};
    use crate::audio_backend::platform::windows::publish::CHANNEL;

    /// A capture endpoint as `publish` would put it in the patchbay: a source,
    /// with an output port per channel.
    pub(super) fn published() -> (BTreeMap<GlobalId, GraphNode>, BTreeMap<GlobalId, GraphPort>) {
        let node_id = GlobalId::new(1);

        let mut props = api::Props::default();
        props.insert("node.name", "{0.0.1.00000000}.{mic}");
        props.insert("node.description", "Line In");
        props.insert("media.class", "Audio/Source");
        props.insert(api::graph::BACKEND, AudioBackendKind::Wasapi.name());

        let mut nodes = BTreeMap::new();
        nodes.insert(node_id, GraphNode { id: node_id, props });

        let mut ports = BTreeMap::new();

        for (at, channel) in ["FL", "FR"].into_iter().enumerate() {
            let id = GlobalId::new(10 + at as u32);

            let mut props = api::Props::default();
            props.insert("port.name", format!("capture_{channel}"));
            props.insert("audio.channel", channel);
            props.insert(CHANNEL, at.to_string());

            ports.insert(
                id,
                GraphPort {
                    id,
                    node: node_id,
                    // A source's ports are outputs: they are read from.
                    direction: Direction::Output,
                    props,
                },
            );
        }

        (nodes, ports)
    }

    /// **A rule drawn against a WASAPI endpoint has to resolve to a device and a
    /// channel of it.** That is the whole of what makes the patchbay mean the
    /// same thing on Windows as on Linux, and none of it is checked anywhere
    /// else: the matcher is shared, but what a match *means* here is opening a
    /// device, and it is named by `node.name` rather than by any id.
    #[test]
    fn a_rule_binds_a_strip_to_an_endpoint_channel() {
        let (nodes, ports) = published();
        let mut control = Control::default();

        let port = ApiPortId::new(7);

        // Channel one of the strip, wired to the right-hand side of the endpoint.
        control.wanted.insert(
            GraphLinkId::new(1),
            Wanted {
                port,
                channel: 1,
                direction: Direction::Input,
                rule: Rule::parse("audio.channel = \"FR\"").expect("a rule"),
                enabled: true,
            },
        );

        let bindings = control.bindings(&nodes, &ports);

        assert_eq!(
            bindings.len(),
            1,
            "one rule, one matching port, one binding"
        );

        let binding = &bindings[0];
        assert_eq!(binding.endpoint, "{0.0.1.00000000}.{mic}");
        assert_eq!(binding.endpoint_channel, 1, "FR is channel one");
        assert_eq!(binding.port, port);
        assert_eq!(binding.port_channel, 1);
        assert_eq!(binding.direction, Direction::Input);
    }

    /// A link that is switched off names nothing, which is how a patch is muted
    /// without being forgotten.
    #[test]
    fn a_disabled_link_binds_nothing() {
        let (nodes, ports) = published();
        let mut control = Control::default();

        control.wanted.insert(
            GraphLinkId::new(1),
            Wanted {
                port: ApiPortId::new(7),
                channel: 0,
                direction: Direction::Input,
                rule: Rule::parse("audio.channel = \"FL\"").expect("a rule"),
                enabled: false,
            },
        );

        assert!(control.bindings(&nodes, &ports).is_empty());
    }

    /// **The desk`s own direction decides which side is matched.** An input of
    /// the desk is fed by an *output* out there, so a rule on an output strip
    /// must not match the capture ports above — getting this backwards would wire
    /// every microphone to every speaker strip.
    #[test]
    fn an_output_strip_does_not_match_a_source() {
        let (nodes, ports) = published();
        let mut control = Control::default();

        control.wanted.insert(
            GraphLinkId::new(1),
            Wanted {
                port: ApiPortId::new(7),
                channel: 0,
                direction: Direction::Output,
                rule: Rule::parse("audio.channel = \"FL\"").expect("a rule"),
                enabled: true,
            },
        );

        assert!(
            control.bindings(&nodes, &ports).is_empty(),
            "an output strip matched a capture endpoint"
        );
    }

    /// **A channel nothing names ends up unbound, and that is how unpatching
    /// works.** `rebind` clears before it sets, so a strip whose link was deleted
    /// stops being fed rather than going on carrying whatever index it had.
    #[test]
    fn rebinding_takes_down_what_is_no_longer_named() {
        use std::collections::HashMap;

        use crate::mixer::{PortIndex, Processor};

        use super::Binding;

        let mut control = Control::default();
        let port = ApiPortId::new(7);

        control.to_port.insert(
            port,
            Mapping {
                direction: Direction::Input,
                slot: 0,
                channels: vec![Vec::new(), Vec::new()],
            },
        );

        let mut mixer = Processor::new();

        // The strip has to exist in the mixer for a format to be set on it,
        // which `attach_port` would have done on a real pass.
        {
            let data = crate::mixer::entry(&mut mixer.inputs, 0);
            data.channels.push(crate::mixer::PortChannel::default());
        }

        let mut indices = HashMap::new();

        indices.insert(("mic".to_owned(), 0, Direction::Input), PortIndex::new(3));

        let bound = [Binding {
            endpoint: "mic".to_owned(),
            endpoint_channel: 0,
            port,
            port_channel: 0,
            direction: Direction::Input,
        }];

        control.rebind(&mut mixer, 48_000, &indices, &bound);

        assert_eq!(
            mixer.input_channels.get(PortIndex::new(3)),
            Some((0, 0)),
            "the bound channel should resolve to slot zero, channel zero"
        );

        // **A channel with no format is skipped by the mixer entirely.** Binding
        // it and leaving the format unset is a strip that is patched, drawn, and
        // silent — which is what this asserts against.
        assert_eq!(
            mixer.inputs[0].channels[0].format.map(|f| f.rate),
            Some(48_000),
            "a bound channel was left without a format, which the mixer skips"
        );

        // And with nothing named, the index is empty again.
        control.rebind(&mut mixer, 48_000, &indices, &[]);

        assert_eq!(
            mixer.input_channels.get(PortIndex::new(3)),
            None,
            "an unpatched channel went on being fed"
        );
    }
}

#[cfg(test)]
mod initialize_tests {
    use api::{Direction, GraphLinkId, Rule};

    use super::Control;
    use super::binding_tests::published;
    use crate::config::{Config, GraphLink};
    use crate::mixer::Processor;
    use crate::shared::Shared;

    /// **The desk is older than the backend, so the backend has to ask for it.**
    ///
    /// A client hears what changes after it exists, and everything stored — the
    /// strips, and the rules saying which endpoint each one is patched to — was
    /// already true before this one did. Without the ask the only events to drain
    /// are the ones this backend itself just published for its own endpoints:
    /// every rule is then a rule about a strip nothing has heard of, nothing
    /// binds, and the desk runs cycles of silence over a patchbay that looks
    /// correctly wired from the outside. Which is exactly what it did.
    #[test]
    fn a_stored_patch_only_binds_once_the_desk_has_been_asked_for() {
        let (nodes, ports) = published();

        let mut config = Config::default_desk();

        let port = config
            .ports
            .iter()
            .find(|p| p.direction == Direction::Input)
            .expect("the default desk has input channels")
            .id;

        config.graph_links.push(GraphLink {
            id: GraphLinkId::new(1),
            port,
            channel: 0,
            direction: Direction::Input,
            rule: Rule::parse("audio.channel = \"FL\"").expect("a rule"),
            enabled: true,
        });

        let shared = Shared::from_config(&config).expect("a desk");

        // A client that was never asked to restate what is already there.
        let cold = shared.notify_client();
        let mut control = Control::default();
        control
            .update(&cold, &mut Processor::new())
            .expect("draining a fresh client");

        assert!(
            control.bindings(&nodes, &ports).is_empty(),
            "a client that was not initialized cannot know about a stored patch"
        );

        // And the same client, asked.
        let warm = shared.notify_client();
        warm.initialize();
        let mut control = Control::default();
        control
            .update(&warm, &mut Processor::new())
            .expect("draining an initialized client");

        assert_eq!(
            control.bindings(&nodes, &ports).len(),
            1,
            "the stored patch should bind once the desk has been restated"
        );
    }
}

#[cfg(test)]
mod dca_tests {
    use std::collections::BTreeSet;

    use api::{DcaId, DcaTarget, Direction, Style};

    use super::Control;
    use crate::config::{Config, Dca};
    use crate::mixer::Processor;
    use crate::shared::Shared;

    /// **A DCA rides strips that already exist, so assigning one has to reach
    /// them.**
    ///
    /// A strip adopts whatever DCAs ride it at the moment it is attached, and
    /// nothing re-adopts them afterwards. So a DCA assigned while the desk is up
    /// reaches the mixer only if the pass that drains the client restates them —
    /// and until it did, pulling a DCA down moved nothing at all until the strip
    /// happened to be rebuilt for some unrelated reason.
    #[test]
    fn a_dca_assigned_while_running_reaches_the_strip() {
        let dca_id = DcaId::new(1);

        let mut config = Config::default_desk();

        let port = config
            .ports
            .iter()
            .find(|p| p.direction == Direction::Input)
            .expect("the default desk has input channels")
            .id;

        config.dcas.insert(
            dca_id,
            Dca {
                id: dca_id,
                name: String::from("group"),
                style: Style::default(),
                order: 0,
                gain: 1.0,
                mute: false,
                solo: false,
                solo_safe: false,
                desktop: false,
                // Riding nothing yet: the assignment is the thing under test.
                targets: BTreeSet::new(),
            },
        );

        let shared = Shared::from_config(&config).expect("a desk");
        let client = shared.notify_client();
        client.initialize();

        let mut control = Control::default();
        let mut mixer = Processor::new();
        control
            .update(&client, &mut mixer)
            .expect("the desk as it stands");

        let slot = control
            .to_port
            .get(&port)
            .expect("the strip should have been attached")
            .slot;

        assert!(
            mixer.inputs[slot].dynamics.dcas.is_empty(),
            "nothing rides the strip before it is assigned"
        );

        client
            .shared()
            .assign_dca(dca_id, DcaTarget::Port { id: port }, true);

        control
            .update(&client, &mut mixer)
            .expect("draining the assignment");

        assert_eq!(
            mixer.inputs[slot].dynamics.dcas.len(),
            1,
            "the strip should be riding the DCA it was just assigned to"
        );
    }
}

#[cfg(test)]
mod unlink_tests {
    use api::{Direction, GraphLinkId, PortId as ApiPortId, Rule};

    use super::binding_tests::published;
    use super::{Control, Wanted};

    fn want(channel: u32, name: &str) -> Wanted {
        Wanted {
            port: ApiPortId::new(7),
            channel,
            direction: Direction::Input,
            rule: Rule::parse(&format!("port.name = \"{name}\"")).expect("a rule"),
            enabled: true,
        }
    }

    /// Taking one channel of a strip off its endpoint must leave the other where
    /// it was: a stereo pair is two links, and unlinking the right is not a
    /// statement about the left.
    #[test]
    fn unlinking_one_channel_leaves_the_other() {
        let (nodes, ports) = published();
        let mut control = Control::default();

        control
            .wanted
            .insert(GraphLinkId::new(1), want(0, "capture_FL"));
        control
            .wanted
            .insert(GraphLinkId::new(2), want(1, "capture_FR"));

        assert_eq!(control.bindings(&nodes, &ports).len(), 2, "both channels");

        // The right-hand link goes.
        control.wanted.remove(&GraphLinkId::new(2));

        let left = control.bindings(&nodes, &ports);
        assert_eq!(left.len(), 1, "the left channel should survive");
        assert_eq!(left[0].port_channel, 0);
        assert_eq!(left[0].endpoint_channel, 0);
    }
}

#[cfg(test)]
mod order_tests {
    use api::{Direction, GraphLinkId, PortId as ApiPortId, Rule};

    use super::binding_tests::published;
    use super::{Control, Wanted};

    /// **The same desk has to bind the same way every time.**
    ///
    /// The rules are walked out of a map, and the order they come in decides
    /// which endpoint is opened first, what transport index each lands on, and
    /// which of two strips naming one endpoint channel ends up carrying it. Left
    /// to the map that answer changed on every repatch, so patching one strip
    /// could move another strip's audio and unpatching could move it back.
    #[test]
    fn binding_order_does_not_depend_on_the_map() {
        let (nodes, ports) = published();

        // Enough rules that a hash map will not hand them back in insertion
        // order, inserted in a different order each time round.
        let order = |ids: [u32; 4]| {
            let mut control = Control::default();

            // Derived from the id rather than from where it sits, so every
            // ordering below describes the very same desk.
            for id in ids {
                let channel = id % 2;
                let name = ["capture_FL", "capture_FR"][(id % 2) as usize];

                control.wanted.insert(
                    GraphLinkId::new(u64::from(id)),
                    Wanted {
                        port: ApiPortId::new(u64::from(id)),
                        channel,
                        direction: Direction::Input,
                        rule: Rule::parse(&format!("port.name = \"{name}\"")).expect("a rule"),
                        enabled: true,
                    },
                );
            }

            control
                .bindings(&nodes, &ports)
                .into_iter()
                .map(|b| (b.endpoint, b.endpoint_channel, b.port, b.port_channel))
                .collect::<Vec<_>>()
        };

        let first = order([1, 2, 3, 4]);
        assert_eq!(first.len(), 4, "every rule should bind");

        for ids in [[4, 3, 2, 1], [2, 4, 1, 3], [3, 1, 4, 2]] {
            assert_eq!(
                order(ids),
                first,
                "the same desk bound differently depending on insertion order"
            );
        }
    }
}

#[cfg(test)]
mod direction_tests {
    use std::collections::HashMap;

    use api::{Direction, PortId as ApiPortId};

    use super::{Binding, Control, Mapping};
    use crate::mixer::{PortIndex, Processor};

    /// **An input index and an output index are not the same index.**
    ///
    /// `Endpoints` counts each direction from zero, so the first capture channel
    /// and the first render channel are both `PortIndex(0)` while referring to
    /// entirely different transports. Anything that watches which indices are
    /// spoken for has to say which side it means, or the first output binding
    /// looks like a second claim on the first input one and is thrown away.
    #[test]
    fn the_two_directions_do_not_share_an_index_space() {
        let input = ApiPortId::new(1);
        let output = ApiPortId::new(2);

        let mut control = Control::default();

        for (port, direction) in [(input, Direction::Input), (output, Direction::Output)] {
            control.to_port.insert(
                port,
                Mapping {
                    direction,
                    slot: 0,
                    channels: vec![Vec::new()],
                },
            );
        }

        let mut mixer = Processor::new();

        crate::mixer::entry(&mut mixer.inputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        crate::mixer::entry(&mut mixer.outputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        // Both sides land on index zero, which is exactly the case in hand.
        let mut indices = HashMap::new();
        indices.insert(("mic".to_owned(), 0, Direction::Input), PortIndex::new(0));
        indices.insert(("spk".to_owned(), 0, Direction::Output), PortIndex::new(0));

        let bindings = [
            Binding {
                endpoint: "mic".to_owned(),
                endpoint_channel: 0,
                port: input,
                port_channel: 0,
                direction: Direction::Input,
            },
            Binding {
                endpoint: "spk".to_owned(),
                endpoint_channel: 0,
                port: output,
                port_channel: 0,
                direction: Direction::Output,
            },
        ];

        control.rebind(&mut mixer, 48_000, &indices, &bindings);

        for (port, side) in [(input, "input"), (output, "output")] {
            assert_eq!(
                control.to_port[&port].channels[0],
                [PortIndex::new(0)],
                "the {side} binding should have been kept"
            );
        }
    }
}

#[cfg(test)]
mod fan_out_tests {
    use std::collections::HashMap;

    use api::{Direction, PortId as ApiPortId};

    use super::{Binding, Control, Mapping};
    use crate::mixer::{PortIndex, Processor};

    /// **One channel, two devices, both of them fed.**
    ///
    /// A strip channel used to hold a single transport index, so patching it to a
    /// second endpoint overwrote the first and that device went quiet with its
    /// cell still ticked. Both have to be carried, and the mixer's index is keyed
    /// the right way round for it: it resolves a transport port to a strip, so
    /// any number of ports may resolve to the same one.
    #[test]
    fn one_output_channel_reaches_every_device_on_it() {
        let port = ApiPortId::new(1);
        let mut control = Control::default();

        control.to_port.insert(
            port,
            Mapping {
                direction: Direction::Output,
                slot: 0,
                channels: vec![Vec::new()],
            },
        );

        let mut mixer = Processor::new();

        crate::mixer::entry(&mut mixer.outputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        // Two render endpoints, so two transport indices.
        let mut indices = HashMap::new();
        indices.insert(("spk".to_owned(), 0, Direction::Output), PortIndex::new(0));
        indices.insert(("line".to_owned(), 0, Direction::Output), PortIndex::new(1));

        let bindings = ["spk", "line"].map(|endpoint| Binding {
            endpoint: endpoint.to_owned(),
            endpoint_channel: 0,
            port,
            port_channel: 0,
            direction: Direction::Output,
        });

        control.rebind(&mut mixer, 48_000, &indices, &bindings);

        assert_eq!(
            control.to_port[&port].channels[0],
            [PortIndex::new(0), PortIndex::new(1)],
            "the channel should carry both devices"
        );

        // And both transport ports resolve back to the one strip channel, which
        // is what makes the cycle write the same audio into each.
        for index in [PortIndex::new(0), PortIndex::new(1)] {
            assert_eq!(
                mixer.output_channels.get(index),
                Some((0, 0)),
                "{index:?} should be fed by the strip"
            );
        }
    }

    /// The same the other way round: several capture channels landing on one
    /// strip channel are all carried, so the cycle has something to sum.
    #[test]
    fn one_input_channel_takes_every_device_on_it() {
        let port = ApiPortId::new(1);
        let mut control = Control::default();

        control.to_port.insert(
            port,
            Mapping {
                direction: Direction::Input,
                slot: 0,
                channels: vec![Vec::new()],
            },
        );

        let mut mixer = Processor::new();

        crate::mixer::entry(&mut mixer.inputs, 0)
            .channels
            .push(crate::mixer::PortChannel::default());

        let mut indices = HashMap::new();
        indices.insert(("mic".to_owned(), 0, Direction::Input), PortIndex::new(0));
        indices.insert(("line".to_owned(), 0, Direction::Input), PortIndex::new(1));

        let bindings = ["mic", "line"].map(|endpoint| Binding {
            endpoint: endpoint.to_owned(),
            endpoint_channel: 0,
            port,
            port_channel: 0,
            direction: Direction::Input,
        });

        control.rebind(&mut mixer, 48_000, &indices, &bindings);

        assert_eq!(
            control.to_port[&port].channels[0],
            [PortIndex::new(0), PortIndex::new(1)],
            "the channel should take both devices"
        );

        for index in [PortIndex::new(0), PortIndex::new(1)] {
            assert_eq!(mixer.input_channels.get(index), Some((0, 0)));
        }
    }
}
