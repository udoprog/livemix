//! The control-plane half of the processor.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use api::{ChainHost, PortId as ApiPortId};
use client::{ClientNodeId, Direction, PortId, Stats, Stream};
use protocol::prop;

use crate::SharedClient;
use crate::audio::control;
use crate::mixer::{PortIndex, Processor};
use crate::shared::{AtomicState, ClientEvent};

use super::device::Device;
use super::format::{
    WANTED_DEFAULT_RATE, add_port_params, channel_props, enforce_quantum, format_dsp,
};
use super::graph::{DesiredLink, GraphLinkReconciler};

/// The PipeWire-side state of the backend.
pub(super) struct Bridge {
    pub(super) retiring: Vec<super::retirement::Retirement>,
    pub(super) to_port: HashMap<ApiPortId, PortMapping>,
    pub(super) graph: GraphLinkReconciler,
    pub(super) stats: Stats,
    pub(super) sequence_scratch: super::transport::SequenceScratch,
    pub(super) sequence_events: super::transport::SequenceEvents,
    pub(super) dcas: Vec<Arc<AtomicState>>,
    pub(super) tracks: control::TrackScratch,
    pub(super) devices: Vec<Option<Device>>,
    pub(super) to_device: HashMap<ApiPortId, usize>,
    pub(super) input_slots: Slots,
    pub(super) output_slots: Slots,
    pub(super) icon: Option<String>,
    pub(super) feeds: Vec<(PortIndex, crate::network::Feed)>,
    pub(super) taps: Vec<(PortIndex, crate::network::Tap)>,
    /// The virtual instrument's strike queue, and the port a rule currently
    /// names the device on. See [`Bridge::reconcile_feeds`].
    pub(super) inject: Option<crate::mixer::Injection>,
    pub(super) instrument_ports: Vec<PortIndex>,
    pub(super) engine: Arc<crate::network::Engine>,
    pub(super) feeds_dirty: bool,
    /// Whether any port's latency may need stating afresh. See
    /// [`Bridge::sync_latency`].
    pub(super) latency_dirty: bool,
    pub(super) feedback: control::Feedback,
}

/// Whether the feeds pass has anything to say about a graph object. The daemon's
/// own are the graph reconciler's, standing beside this one; what this pass
/// carries is what does not come down a PipeWire link at all.
#[inline]
fn carried(id: api::GlobalId) -> bool {
    crate::network::is_remote(id) || api::is_synthetic(id)
}

/// The local PipeWire ports backing one livemix port.
#[derive(Clone)]
pub(super) struct PortMapping {
    pub(super) direction: Direction,
    pub(super) channels: Vec<PortId>,
    pub(super) audio_channels: usize,
    pub(super) device: Option<usize>,
    pub(super) slot: usize,
}

impl PortMapping {
    /// The transport index of one of this port's channels: what
    /// [`Transport`] hands the mixer and what [`ChannelIndex`] resolves.
    #[inline]
    pub(super) fn index(&self, channel: usize) -> Option<PortIndex> {
        Some(PortIndex::new(self.channels.get(channel)?.index() as u32))
    }
}

/// A dense run of slots, per direction.
#[derive(Default)]
pub(super) struct Slots {
    pub(super) next: usize,
    pub(super) free: Vec<usize>,
}

impl Slots {
    pub(super) fn alloc(&mut self) -> usize {
        match self.free.pop() {
            Some(slot) => slot,
            None => {
                let slot = self.next;
                self.next += 1;
                slot
            }
        }
    }

    pub(super) fn release(&mut self, slot: usize) {
        self.free.push(slot);
    }
}

impl Bridge {
    /// An empty bridge, holding nothing but the icon a device will name itself
    /// by.
    pub(super) fn new(engine: Arc<crate::network::Engine>, icon: Option<String>) -> Self {
        Self {
            retiring: Vec::new(),
            to_port: HashMap::new(),
            graph: GraphLinkReconciler::default(),
            sequence_scratch: super::transport::SequenceScratch::new(),
            sequence_events: super::transport::SequenceEvents::default(),
            stats: if tracing::enabled!(target: "livemix::schedule", tracing::Level::DEBUG) {
                Stats::with_capacity(super::POLL_EVENTS)
            } else {
                Stats::counters_only()
            },
            dcas: Vec::new(),
            tracks: control::TrackScratch::default(),
            devices: Vec::new(),
            feeds: Vec::new(),
            taps: Vec::new(),
            inject: None,
            instrument_ports: Vec::new(),
            engine,
            feeds_dirty: true,
            latency_dirty: true,
            feedback: control::Feedback::default(),
            to_device: HashMap::new(),
            input_slots: Slots::default(),
            output_slots: Slots::default(),
            icon,
        }
    }

    /// Drain shared changes through the common mixer reconciliation and the
    /// PipeWire-owned ports and links. Dependent tracks and feeds are reconciled
    /// after the batch, against the port mappings that survived it.
    pub(super) fn update_from_client(
        &mut self,
        mixer: &mut Processor,
        client: &SharedClient,
        current_node: Option<ClientNodeId>,
        stream: &mut Stream,
    ) -> Result<()> {
        fn api_direction(direction: api::Direction) -> Direction {
            match direction {
                api::Direction::Input => Direction::Input,
                api::Direction::Output => Direction::Output,
            }
        }

        fn client_direction(direction: Direction) -> api::Direction {
            match direction {
                Direction::Input => api::Direction::Input,
                Direction::Output => api::Direction::Output,
            }
        }

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let mut node_changed = false;
        self.latency_dirty = true;

        let mut pass = control::Reconcile::begin(mixer, client);

        while let Some((_, ev)) = client.next() {
            tracing::trace!(?ev, "Processing client event");

            let Some(ev) = pass.event(
                mixer,
                client,
                &mut self.dcas,
                |id| {
                    self.to_port
                        .get(&id)
                        .map(|m| (m.slot, client_direction(m.direction)))
                },
                ev,
            ) else {
                continue;
            };

            let ev = match ev {
                ClientEvent::PortConfigChanged(id, key)
                    if matches!(
                        api::ConfigField::from_key(&key),
                        Some(
                            api::ConfigField::Device
                                | api::ConfigField::Name
                                | api::ConfigField::Channel
                        )
                    ) =>
                {
                    ClientEvent::PortUpdated(id)
                }
                ev => ev,
            };

            match ev {
                ClientEvent::PortUpdated(id) => {
                    self.feeds_dirty = true;

                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        continue;
                    };

                    let rate = if mixer.graph_rate != 0 {
                        mixer.graph_rate
                    } else {
                        WANTED_DEFAULT_RATE
                    };

                    let is_new = !self.to_port.contains_key(&id);

                    let direction = api_direction(p.direction);
                    let audio_channels = p.kind.channels();
                    let wanted = audio_channels + usize::from(p.midi_enabled);

                    let mut mapping = match self.to_port.remove(&id) {
                        Some(mapping) => mapping,
                        None => PortMapping {
                            direction,
                            channels: Vec::new(),
                            audio_channels,
                            device: None,
                            slot: self.slots(direction).alloc(),
                        },
                    };

                    let device = p.device && audio_channels != 0;
                    if mapping.device.is_some() != device {
                        if let Some(device) = mapping.device.take() {
                            self.drop_device(device, stream)?;
                        }

                        if device {
                            mapping.device = Some(self.open_device(id, direction, p, stream)?);
                        }
                    }

                    let mut host_changed = false;
                    let node = stream.node_mut(node_id)?;

                    let keep = if mapping.audio_channels != audio_channels {
                        mapping.audio_channels.min(audio_channels)
                    } else {
                        wanted
                    };

                    while mapping.channels.len() > keep {
                        let channel = mapping.channels.len() - 1;

                        let index = mapping.index(channel);

                        let Some(local) = mapping.channels.pop() else {
                            break;
                        };

                        if node.ports.remove(direction, local) {
                            host_changed = true;
                        }

                        if let Some(index) = index {
                            if direction == Direction::Input
                                && let Some(notes) = self
                                    .inject
                                    .as_mut()
                                    .and_then(|inject| inject.take_notes(index))
                            {
                                mixer.release_input_notes(id, &notes);
                            }
                            match direction {
                                Direction::Input => mixer.input_channels.remove(index),
                                Direction::Output => mixer.output_channels.remove(index),
                            }
                        }
                    }

                    while mapping.channels.len() < wanted {
                        host_changed = true;

                        let signal = if mapping.channels.len() < audio_channels {
                            api::Signal::Audio
                        } else {
                            api::Signal::Midi
                        };
                        let port = node.ports.insert(direction)?;
                        port.props.insert(prop::FORMAT_DSP, format_dsp(signal));
                        add_port_params(port, rate, signal)?;

                        mapping.channels.push(port.id);
                    }

                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        let signal = if channel < audio_channels {
                            api::Signal::Audio
                        } else {
                            api::Signal::Midi
                        };
                        let (name, audio_channel) =
                            channel_props(&p.name, p.channel, p.kind, signal, channel);
                        let port = node.ports.get_mut(direction, local)?;

                        if port.props.insert(prop::PORT_NAME, &name) {
                            host_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &name) {
                            host_changed = true;
                        }

                        if let Some(audio_channel) = audio_channel
                            && port.props.insert(prop::AUDIO_CHANNEL, audio_channel)
                        {
                            host_changed = true;
                        }
                    }

                    node_changed |= host_changed;
                    mapping.audio_channels = audio_channels;
                    self.feeds_dirty = true;

                    self.graph.dirty = true;

                    if let Some(index) = mapping.device {
                        if let Some(device) = self.device_mut(index) {
                            device.control = Some(p.control.clone());
                        }

                        self.sync_device_ports(index, p, rate, audio_channels, stream)?;

                        self.publish_device_format(index, stream, rate, audio_channels)?;
                        self.publish_device_props(index, stream, p.state)?;
                    }

                    let slot = mapping.slot;

                    let indices = (0..mapping.channels.len())
                        .map(|channel| mapping.index(channel))
                        .collect::<Vec<_>>();

                    control::attach_port(
                        mixer,
                        &shared,
                        &mut self.dcas,
                        id,
                        p,
                        slot,
                        p.direction,
                        &indices,
                        is_new,
                    );

                    self.to_port.insert(id, mapping);

                    self.graph.dirty = true;

                    pass.attach(ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(port_id) => {
                    self.feeds_dirty = true;

                    let Some(mapping) = self.to_port.remove(&port_id) else {
                        continue;
                    };

                    let direction = mapping.direction;

                    if direction == Direction::Output
                        && self.begin_output_retirement(
                            mixer,
                            port_id,
                            &mapping,
                            node_id,
                            stream,
                            std::time::Instant::now(),
                        )?
                    {
                        continue;
                    }

                    for channel in 0..mapping.channels.len() {
                        let Some(index) = mapping.index(channel) else {
                            continue;
                        };

                        if direction == Direction::Input
                            && let Some(notes) = self
                                .inject
                                .as_mut()
                                .and_then(|inject| inject.take_notes(index))
                        {
                            mixer.release_input_notes(port_id, &notes);
                        }

                        match direction {
                            Direction::Input => mixer.input_channels.remove(index),
                            Direction::Output => mixer.output_channels.remove(index),
                        }
                    }

                    {
                        let node = stream.node_mut(node_id)?;

                        for &local in &mapping.channels {
                            if node.ports.remove(direction, local) {
                                node_changed = true;
                            }
                        }
                    }

                    if let Some(device) = mapping.device {
                        self.drop_device(device, stream)?;
                    }

                    let slot = mapping.slot;
                    self.slots(direction).release(slot);

                    control::remove_port(mixer, slot, client_direction(direction));
                }
                ClientEvent::ConfigChanged(key) if key == api::GraphConfig::KEY => {
                    enforce_quantum(client, stream)?;
                }
                ClientEvent::ConfigChanged(_)
                | ClientEvent::ConfigRemoved(_)
                | ClientEvent::SessionSettingRemoved(..) => {}
                ClientEvent::ForceQuantum { quantum, rate } => {
                    let wrote_quantum = stream.force_graph_quantum(quantum)?;
                    let wrote_rate = stream.force_graph_rate(rate)?;

                    if !wrote_quantum || !wrote_rate {
                        tracing::warn!(
                            ?quantum,
                            ?rate,
                            "Cannot write the graph clock: no graph settings bound"
                        );
                    }
                }
                ClientEvent::PortConfigChanged(..) | ClientEvent::PortConfigRemoved(..) => {}
                ClientEvent::BusConfigChanged(..) | ClientEvent::BusConfigRemoved(..) => {}
                ClientEvent::DcaConfigChanged(..) | ClientEvent::DcaConfigRemoved(..) => {}
                ClientEvent::DcasReordered => {}
                ClientEvent::SessionUpdated(..)
                | ClientEvent::SessionConfigChanged(..)
                | ClientEvent::SessionRemoved(..)
                | ClientEvent::SessionSettingChanged(..)
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(..) => {}
                ClientEvent::MidiPanic => mixer.arm_midi_panic(),
                ClientEvent::PortsReordered => {}
                ClientEvent::BusesReordered => {}
                ClientEvent::GraphLinkUpdated(_, id) => {
                    let shared = client.shared();
                    let graph_links = shared.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        self.graph.desired.insert(
                            id,
                            DesiredLink {
                                port: gl.port,
                                target: gl.target,
                                direction: gl.direction,
                                rule: gl.rule.clone(),
                                enabled: gl.enabled,
                            },
                        );
                    }

                    self.graph.dirty = true;
                    self.feeds_dirty = true;
                }
                ClientEvent::GraphLinkRemoved(_, id) => {
                    if let Some(links) = self.take_removed_graph_link(id) {
                        for live in links.into_values() {
                            self.graph.by_object.remove(&live.object);
                            stream.destroy_graph_link(live.object)?;
                        }
                    }
                }
                ClientEvent::GraphLinkReapplied(id) => {
                    if let Some(links) = self.graph.created.remove(&id) {
                        for live in links.into_values() {
                            self.graph.by_object.remove(&live.object);
                            stream.destroy_graph_link(live.object)?;
                        }
                    }

                    self.graph.dirty = true;
                    self.feeds_dirty = true;
                }
                ClientEvent::GraphNodeUpdated(node) => {
                    self.feeds_dirty |= carried(node.id);
                }
                ClientEvent::GraphPortUpdated(port) => {
                    self.feeds_dirty |= carried(port.id);
                }
                ClientEvent::VirtualInstrumentReady => {
                    self.feeds_dirty = true;
                }
                ClientEvent::GraphNodeRemoved(id) | ClientEvent::GraphPortRemoved(id) => {
                    if id == api::VIRTUAL_INSTRUMENT_NODE || id == api::VIRTUAL_INSTRUMENT_PORT {
                        self.drop_instrument(mixer);
                    }
                    self.feeds_dirty |= carried(id);
                }
                ClientEvent::ForeignLinksChanged => {}
                ClientEvent::TrackUpdated(_) | ClientEvent::TrackRemoved(_) => {}
                ClientEvent::SnippetUpdated(_)
                | ClientEvent::SnippetRemoved(..)
                | ClientEvent::HistoryChanged
                | ClientEvent::RecordingUpdated(_)
                | ClientEvent::RecordingRemoved(_)
                | ClientEvent::TrackConfigChanged(..)
                | ClientEvent::TrackConfigRemoved(..)
                | ClientEvent::TracksReordered => {}
                ClientEvent::TransportChanged => {}
                _ => {}
            }
        }

        let strips = self
            .to_port
            .iter()
            .map(|(&id, m)| (id, (m.slot, client_direction(m.direction))))
            .collect::<HashMap<_, _>>();

        pass.finish(mixer, client, &mut self.dcas, &mut self.tracks, &strips);

        self.reconcile_ears(client, mixer);

        if node_changed {
            stream.node_updated(node_id);
        }

        self.reconcile_graph(client, node_id, stream)?;

        self.reconcile_feeds(client, mixer);
        self.refresh_connections(mixer, node_id, stream);

        Ok(())
    }

    /// What the mixer knows one of our own PipeWire ports as.
    pub(super) fn transport_index(&self, node: ClientNodeId, local: PortId) -> Option<PortIndex> {
        if self.device_for_node(node).is_some() {
            return None;
        }

        Some(PortIndex::new(local.index() as u32))
    }

    /// Make the mixer's ears match the desk's control ports, and its watched
    /// buses match what the traffic window has been asked to listen to.
    fn reconcile_ears(&mut self, client: &SharedClient, mixer: &mut Processor) {
        let shared = client.shared();

        mixer.set_ears(&shared.control_ports());
        mixer.watch_buses(&shared.watched_buses());
    }

    /// The slots for one side of the graph.
    #[inline]
    pub(super) fn slots(&mut self, direction: Direction) -> &mut Slots {
        match direction {
            Direction::Input => &mut self.input_slots,
            Direction::Output => &mut self.output_slots,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A device is beside a strip's port, never instead of it.**
    #[test]
    fn a_ports_index_is_the_same_whether_or_not_it_is_a_device() {
        let mut mapping = PortMapping {
            direction: Direction::Input,
            channels: vec![PortId::new(3), PortId::new(9)],
            audio_channels: 2,
            device: None,
            slot: 0,
        };

        let plain = [mapping.index(0), mapping.index(1)];

        assert_eq!(plain[0], Some(PortIndex::new(3)));
        assert_eq!(plain[1], Some(PortIndex::new(9)));
        assert_eq!(mapping.index(2), None);

        mapping.device = Some(0);

        assert_eq!([mapping.index(0), mapping.index(1)], plain);
    }

    /// A slot is what `Processor::inputs` is indexed by *and walked over* every
    /// cycle, so a run of them that grew instead of reusing would be a hole
    /// looked at and skipped for as long as livemix ran.
    #[test]
    fn slots_are_handed_back_out_rather_than_grown_past() {
        let mut slots = Slots::default();

        assert_eq!(slots.alloc(), 0);
        assert_eq!(slots.alloc(), 1);
        assert_eq!(slots.alloc(), 2);

        slots.release(1);
        assert_eq!(slots.alloc(), 1, "a freed slot is the next one out");

        assert_eq!(slots.alloc(), 3);
    }
}
