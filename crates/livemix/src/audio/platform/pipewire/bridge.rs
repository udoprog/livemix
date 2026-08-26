//! The control-plane half of the processor.
//!
//! Everything here runs between cycles, on the notify doorbell rather than the
//! process callback, where allocating and locking are already the norm. The
//! realtime half, the four phases of a cycle, lives in [`crate::mixer`].

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `PortId` name, so the api one is aliased here.
use api::{ChainHost, MidiDeviceId, PortId as ApiPortId};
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
///
/// Everything here is about the graph rather than the mix: how livemix ports
/// map onto local node ports, which persistent links are being reconciled, and
/// the per-cycle handover bookkeeping. Kept apart from [`Processor`] so the
/// mixer core stays free of PipeWire entirely, see [`crate::mixer`].
pub(super) struct Bridge {
    pub(super) to_port: HashMap<ApiPortId, PortMapping>,
    /// Reconciles persistent graph links against the live PipeWire graph.
    pub(super) graph: GraphLinkReconciler,
    pub(super) stats: Stats,
    /// Where a published MIDI sequence is assembled, reused across every cycle
    /// and every port; see `transport::PipeWire::publish_events`.
    pub(super) sequence_scratch: super::transport::SequenceScratch,
    /// Where an input port's sequence is read into, reused for the same reason.
    pub(super) sequence_events: super::transport::SequenceEvents,
    /// Scratch for the DCA handles riding one strip, reused across every strip
    /// this pass reconciles so a reconcile is one allocation rather than one per
    /// strip. Control plane only.
    pub(super) dcas: Vec<Arc<AtomicState>>,
    /// Scratch for restating the recording tracks, reused for the same reason.
    ///
    /// This pass runs on every reconcile rather than only when a track moved —
    /// a track's rings are sized against the graph rate, which is not known
    /// until the first cycle has run, and against the width of the strip it
    /// taps, which moves without any track event to say so. Running it always
    /// and comparing is the cheaper half of that trade only if it is not
    /// allocating four vectors each time.
    pub(super) tracks: control::TrackScratch,
    /// Every port standing in the graph as a node of its own.
    ///
    /// A slab rather than a map: a device's place in it *is* its transport
    /// index (see [`device_slot`]), so an entry is left standing empty when a
    /// device goes rather than shuffling every index after it. Bounded by the
    /// desk like everything else here.
    pub(super) devices: Vec<Option<Device>>,
    /// Which of those a livemix port is, so an event naming a port can find it
    /// without walking the slab.
    pub(super) to_device: HashMap<ApiPortId, usize>,
    /// Where each side's ports sit in the mixer's own tables.
    pub(super) input_slots: Slots,
    pub(super) output_slots: Slots,
    /// The icon a device names itself by, when livemix has actually installed
    /// one. Resolved once, off this thread; see `device_props`.
    pub(super) icon: Option<String>,
    /// The streams a link is feeding into this desk's ports.
    ///
    /// Filled by the control-plane pass that knows what is wired to what, and
    /// read by the cycle, which is handed a port and a lock-free ring and asks
    /// nothing else. See `network::Feed`, which is the seam.
    pub(super) feeds: Vec<(PortIndex, crate::network::Feed)>,
    /// The streams this desk's ports are feeding out to a link; the mirror of
    /// `feeds`, filled by the same pass.
    pub(super) taps: Vec<(PortIndex, crate::network::Tap)>,
    /// The network's side of every link, which is where a feed is claimed from.
    ///
    /// Held by the control plane and never touched in a cycle: what crosses into
    /// one is the handover a claim answers with, and that is lock-free. See
    /// [`crate::network`].
    pub(super) engine: Arc<crate::network::Engine>,
    /// Whether what is wired to a peer may have moved since the feeds were last
    /// built.
    ///
    /// Two things move it and they arrive from opposite directions: a rule
    /// edited in the browser, and a peer saying what it offers. Coalesced for
    /// the reason every other flag here is — naming three rules in one edit is
    /// three events and should be one pass.
    pub(super) feeds_dirty: bool,
    /// The port livemix listens to each control surface on; see
    /// [`crate::mixer::Ear`].
    ///
    /// Kept here and not among `to_port`, because an ear is not a livemix port:
    /// it has no row in `ports`, no strip, no slot, and nothing that walks the
    /// desk can reach it. What it has in common with a port is only that it is a
    /// port on this node.
    pub(super) ears: HashMap<MidiDeviceId, super::ear::EarPort>,
    /// What each mapping's control was last reported to its surface as; see
    /// `control::deliver_feedback`.
    pub(super) feedback: control::Feedback,
    /// Whether the set of surfaces has moved since the ears were last built.
    ///
    /// Coalesced for the reason the graph reconciler's own flag is: naming three
    /// devices in one edit is three events and should be one pass. Starts set,
    /// so a desk that came back up with surfaces already stored gets its ears
    /// without waiting for somebody to touch one.
    pub(super) ears_dirty: bool,
}

/// The local PipeWire ports backing one livemix port.
#[derive(Clone)]
pub(super) struct PortMapping {
    /// The direction of the livemix port.
    pub(super) direction: Direction,
    /// The local port of each channel, in channel order.
    pub(super) channels: Vec<PortId>,
    /// Which device this port's channels are on, if it stands as a node of its
    /// own. `None` is the ordinary case — its channels are ports on the one
    /// livemix node. See [`Device`].
    pub(super) device: Option<usize>,
    /// Where this port's data model and routing live, which is what everything
    /// downstream of [`ChannelIndex`] is keyed on.
    ///
    /// **Allocated here rather than being the first channel's local port id**,
    /// which is what it used to be. A local id belongs to the node that handed
    /// it out, so two nodes hand out the same one — and this has to be dense and
    /// small whatever node a port is on, because `Processor::inputs` is a `Vec`
    /// indexed by it *and walked every cycle*. The transport index below is what
    /// carries the disjointness instead; it is only ever looked up.
    ///
    /// Its being the port's own also means it survives a port moving between the
    /// two, so the routes into and out of a channel are still there when it is
    /// made a device and when it is folded back.
    pub(super) slot: usize,
}

impl PortMapping {
    /// The transport index of one of this port's channels: what
    /// [`Transport`] hands the mixer and what [`ChannelIndex`] resolves.
    ///
    /// The livemix node's own local port id, whether or not the strip also
    /// stands as a device: the port never moves, which is the whole of what
    /// makes the switch an ordinary edit.
    #[inline]
    pub(super) fn index(&self, channel: usize) -> Option<PortIndex> {
        Some(PortIndex::new(self.channels.get(channel)?.index() as u32))
    }
}

/// A dense run of slots, per direction.
///
/// Reused as soon as they are given back, so `Processor::inputs` stays as short
/// as the desk is wide — it is walked once per cycle, and a hole in it is a port
/// that is looked at and skipped for as long as livemix runs.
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
            to_port: HashMap::new(),
            graph: GraphLinkReconciler::default(),
            sequence_scratch: super::transport::SequenceScratch::new(),
            sequence_events: super::transport::SequenceEvents::default(),
            // Counts only: livemix reports health through its own window
            // counters, so identifying each peer would hash on the audio thread
            // for nobody to read — unless the scheduling diagnostic is on, which
            // is the one case where *which* peer refused a wakeup is the whole
            // answer. See `AudioBackend::run`.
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
            engine,
            // Set, so a desk that came up with rules already naming a peer gets
            // its feeds without waiting for somebody to touch one — the same
            // reason `ears_dirty` starts set.
            feeds_dirty: true,
            ears: HashMap::new(),
            feedback: control::Feedback::default(),
            ears_dirty: true,
            to_device: HashMap::new(),
            input_slots: Slots::default(),
            output_slots: Slots::default(),
            icon,
        }
    }

    /// Restate every recording track: where it taps, and which rings it uses.
    ///
    /// Control plane only, and the one place a ring is ever made. The width and
    /// the rate a track's rings are built for come from the strip it taps and
    /// from the graph, so this is also what notices that a port went stereo
    /// under a track and rebuilds accordingly — which throws away whatever was
    /// in flight, because audio captured at another width is not audio this
    /// track can carry.

    /// Apply one plugin setting without rebuilding the host's chains.
    ///
    /// A port and a bus each own exactly one runtime chain, which keeps its DSP
    /// history and is reconfigured before the next block is processed.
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

        // The seam `control` sits behind is the transport index, so everything
        // handed across it speaks the model's direction rather than the
        // daemon's.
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

        // **The arms below are the ones that answer to the graph.** A bus, a
        // route, a plugin, a DCA are no question about PipeWire and are answered
        // by the shared pass before an event reaches the match; the coalesced
        // tail every pass ends with is its too. See
        // `audio::control::Reconcile`.
        let mut pass = control::Reconcile::begin(mixer, client);

        // Where a change came from is only of interest to the sockets, which use
        // it to recognise their own work. The backend applies everything.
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

            // **A keyed value the *graph* reads is a port update.** Most of them
            // are how a strip is drawn — its colour, its order, whether the
            // desktop is offered it — and the graph never sees one; that is why
            // the arm below says it is not interested. Three are not like that.
            // `Device` decides whether the port stands in the graph as a node of
            // its own *at all*, and `Name` and `Channel` are what that node and
            // its ports are called. Left with the rest, pressing the switch did
            // nothing until the next launch, and renaming a device left the old
            // name in every desktop's device list.
            //
            // Translated rather than given an arm of its own, because what has
            // to happen is exactly what a port update does: the pass below is
            // the one thing that builds a port into the graph, and the switch is
            // the one edit in it that is not incremental.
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
                    // A port's channels are what a rule's own end resolves
                    // through, so a port that gained or lost one has moved every
                    // feed onto it. See `feeds`.
                    self.feeds_dirty = true;

                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        // Port has already been removed.
                        continue;
                    };

                    // Pin the advertised format to the current graph clock rate
                    // so sources at other rates are resampled to it, rather
                    // than linked through and starving livemix. Falls back to
                    // the default until the first cycle establishes the real
                    // rate.
                    let rate = if mixer.graph_rate != 0 {
                        mixer.graph_rate
                    } else {
                        WANTED_DEFAULT_RATE
                    };

                    // A freshly seen port should adopt its gain immediately; an
                    // update to an existing port should ramp to it.
                    let is_new = !self.to_port.contains_key(&id);

                    let direction = api_direction(p.direction);
                    // One PipeWire port per channel, and a MIDI port has one
                    // whatever its layout says: the fan-out below is how a
                    // stereo strip becomes a front-left/front-right pair, and a
                    // sequence has no sides to split into. `add_port` already
                    // holds a MIDI port at mono, so this agrees with the model
                    // rather than correcting it.
                    let wanted = if p.signal.is_midi() {
                        1
                    } else {
                        p.kind.channels()
                    };

                    let mut mapping = match self.to_port.remove(&id) {
                        Some(mapping) => mapping,
                        None => PortMapping {
                            direction,
                            channels: Vec::new(),
                            device: None,
                            slot: self.slots(direction).alloc(),
                        },
                    };

                    // **Standing in the graph as a device is something added
                    // beside a port, never something done to it.** The livemix
                    // node's own ports are built below whether or not this strip
                    // is also a device, so the transport index the whole mixer is
                    // keyed on never moves and the switch is an ordinary,
                    // incremental edit like every other in this pass.
                    if mapping.device.is_some() != p.device {
                        if let Some(device) = mapping.device.take() {
                            self.drop_device(device, stream)?;
                        }

                        if p.device {
                            mapping.device = Some(self.open_device(id, direction, p, stream)?);
                        }
                    }

                    let mut host_changed = false;
                    let node = stream.node_mut(node_id)?;

                    // Narrowing (stereo -> mono) drops trailing channels. The
                    // first channel is never removed, so the slot the routing
                    // matrices are keyed on survives a layout change.
                    while mapping.channels.len() > wanted {
                        let channel = mapping.channels.len() - 1;

                        let index = mapping.index(channel);

                        let Some(local) = mapping.channels.pop() else {
                            break;
                        };

                        if node.ports.remove(direction, local) {
                            host_changed = true;
                        }

                        if let Some(index) = index {
                            match direction {
                                Direction::Input => mixer.input_channels.remove(index),
                                Direction::Output => mixer.output_channels.remove(index),
                            }
                        }
                    }

                    // Widening (mono -> stereo), or a brand new port, adds the
                    // PipeWire ports the layout is missing.
                    while mapping.channels.len() < wanted {
                        host_changed = true;

                        let port = node.ports.insert(direction)?;
                        port.props.insert(prop::FORMAT_DSP, format_dsp(p.signal));
                        add_port_params(port, rate, p.signal)?;

                        mapping.channels.push(port.id);
                    }

                    // Name and channel-map every backing port. A stereo port
                    // presents itself to the graph as a front left/right pair
                    // so peers auto-connect it as one stereo device.
                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        let (name, audio_channel) =
                            channel_props(&p.name, p.channel, p.kind, p.signal, channel);
                        let port = node.ports.get_mut(direction, local)?;

                        if port.props.insert(prop::PORT_NAME, &name) {
                            host_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &name) {
                            host_changed = true;
                        }

                        // A MIDI port publishes no `audio.channel`; see
                        // `channel_props`.
                        if let Some(audio_channel) = audio_channel
                            && port.props.insert(prop::AUDIO_CHANNEL, audio_channel)
                        {
                            host_changed = true;
                        }
                    }

                    // The livemix node is stated once at the end of the pass,
                    // since every event in this loop can touch it.
                    node_changed |= host_changed;

                    // **And the rules are asked again.**
                    //
                    // A rule's own end is resolved through `strip_endpoint`,
                    // which answers for a *channel of this port* — so a port
                    // that just widened has an end that did not exist a moment
                    // ago, and one that narrowed has lost one. Neither is a
                    // graph event and neither touches the desired set, so
                    // nothing else here dirties the reconciler: a stereo port
                    // taken to mono and back came up with its second channel
                    // unwired, holding a rule that named exactly what it should
                    // have been wired to. Whether it *is* wired is the
                    // reconciler's answer, and this is what asks for it.
                    //
                    // Coalesced like every other reason to reconcile, so an edit
                    // that touches a dozen ports still costs one pass.
                    self.graph.dirty = true;

                    // And the device beside it, which is a node of its own with
                    // its own two sets of ports to keep in step.
                    if let Some(index) = mapping.device {
                        if let Some(device) = self.device_mut(index) {
                            device.control = Some(p.control.clone());
                        }

                        self.sync_device_ports(index, p, rate, wanted, stream)?;

                        // Both stated here as well as when the node is made,
                        // because a width that changed is a different
                        // `channelVolumes` and a different layout, and a strip
                        // made a device while its fader was down is one the
                        // desktop would otherwise draw at unity. The format goes
                        // first: without it there is no device for a volume to
                        // be on.
                        self.publish_device_format(index, stream, rate, wanted)?;
                        self.publish_device_props(index, stream, p.state)?;
                    }

                    let slot = mapping.slot;

                    // The transport index of each channel, which is the whole of
                    // what this backend contributes to the reconcile below; see
                    // `crate::audio::control`.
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

                    // **A port that has changed width has different channels to
                    // link.** A rule names a port *and a channel*, so widening
                    // one from mono back to stereo brings a channel back that
                    // rules were already written for — and nothing else would
                    // ever ask them again. The rules were kept, which is what
                    // makes changing a topology and changing it back
                    // non-destructive; this is what makes it take effect.
                    //
                    // Narrowing needs it just as much, from the other end: the
                    // links for a channel that has gone have to come down, and
                    // the reconcile is what takes them down.
                    //
                    // Set unconditionally rather than only on a change of width.
                    // The reconcile is a comparison against what is already
                    // there, so a pass that finds nothing to do costs a walk of
                    // the desired links and touches nothing.
                    self.graph.dirty = true;

                    pass.attach(ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(port_id) => {
                    self.feeds_dirty = true;

                    let Some(mapping) = self.to_port.remove(&port_id) else {
                        continue;
                    };

                    let direction = mapping.direction;

                    for channel in 0..mapping.channels.len() {
                        let Some(index) = mapping.index(channel) else {
                            continue;
                        };

                        match direction {
                            Direction::Input => mixer.input_channels.remove(index),
                            Direction::Output => mixer.output_channels.remove(index),
                        }
                    }

                    // The livemix node's own ports, which is where a strip's
                    // channels live whether or not it also stands as a device.
                    // A device's own ports go with the node itself, below.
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
                // The wanted quantum is the one application setting the graph
                // cares about. Enforcement is re-evaluated rather than applied:
                // the setting may just as well have been switched off.
                ClientEvent::ConfigChanged(key) if key == api::GraphConfig::KEY => {
                    enforce_quantum(client, stream)?;
                }
                // **Which devices are control surfaces decides which ports
                // this node has.** Naming one, giving one the Surface role, or
                // taking either away is a port to stand up or take down, and
                // nothing else here would ever ask. Dirtied rather than acted
                // on, because what has to be true afterwards is a whole *set*
                // and three devices named in one edit is one pass; see
                // `Bridge::reconcile_ears`.
                ClientEvent::ConfigChanged(key) | ClientEvent::ConfigRemoved(key)
                    if api::MidiDevice::id_of(&key).is_some() =>
                {
                    self.ears_dirty = true;
                }
                // Where a soloed strip is tapped, what happens to everything
                // else, and how loud the cue is, is read by the shared pass on
                // its way out, so the process path finds it already decided.
                ClientEvent::ConfigChanged(_)
                | ClientEvent::ConfigRemoved(_)
                | ClientEvent::SessionSettingRemoved(..) => { /* not interested */ }
                // **Both in the same pass, quantum first.** Each write re-drives
                // every driver in the graph, so doing them a pass apart would be
                // two re-drives for one press with a moment in between where half
                // of what was asked for is in force. Quantum first because it is
                // the one a listener notices — a rate change re-negotiates
                // formats anyway.
                ClientEvent::ForceQuantum { quantum, rate } => {
                    // Not `&&`: both have to be attempted, and short-circuiting
                    // would make the rate depend on the quantum's answer for no
                    // reason. They refuse for the same one cause anyway.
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
                // A name and a colour are how a port or a bus is drawn, not how
                // it is mixed. The one keyed value the graph does care about is
                // a port's channel, which reaches it through `PortUpdated`.
                ClientEvent::PortConfigChanged(..) => { /* not interested */ }
                ClientEvent::BusConfigChanged(..) => { /* not interested */ }
                ClientEvent::DcaConfigChanged(..) => { /* not interested */ }
                ClientEvent::DcasReordered => { /* not interested */ }
                // A session is a way of looking at the mixer. Nothing about one
                // reaches the graph.
                ClientEvent::SessionUpdated(..)
                | ClientEvent::SessionConfigChanged(..)
                | ClientEvent::SessionRemoved(..)
                | ClientEvent::SessionSettingChanged(..)
                | ClientEvent::SessionPresenceChanged
                | ClientEvent::JoinSession(..) => { /* not interested */ }
                // **Armed here, said by the cycle.** Nothing on this thread can
                // write into a destination's messages: what a cycle publishes is
                // cleared at the top of it, so a panic pushed from between two
                // cycles would be swept away before either. So it is a flag the
                // next cycle reads and clears, which also makes two presses in
                // one cycle one panic — which is what they are.
                ClientEvent::MidiPanic => mixer.arm_midi_panic(),
                ClientEvent::PortsReordered => { /* not interested */ }
                ClientEvent::BusesReordered => { /* not interested */ }
                ClientEvent::GraphLinkUpdated(_, id) => {
                    let shared = client.shared();
                    let graph_links = shared.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        self.graph.desired.insert(
                            id,
                            DesiredLink {
                                port: gl.port,
                                channel: gl.channel,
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
                    self.graph.desired.remove(&id);
                    self.feeds_dirty = true;

                    // Tear down every fanned-out link for this desired link.
                    if let Some(links) = self.graph.created.remove(&id) {
                        for live in links.into_values() {
                            self.graph.by_object.remove(&live.object);
                            stream.destroy_graph_link(live.object)?;
                        }
                    }

                    self.graph.dirty = true;
                }
                // **The same tear-down without the removal**, which is the whole
                // of what asking for a rule again means: the desired link stays
                // exactly as it is, and what goes is this backend's belief about
                // what it already wired for it. The next pass then asks the
                // daemon for every one of them afresh.
                //
                // This is what deleting a rule and writing it out again used to
                // be the only way to do, and why that was the workaround for a
                // link the daemon had refused: nothing else clears `created`.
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
                // Produced by this backend from the graph model, so the echo is
                // ignored — **except for the ones that were never this
                // backend's**. A peer's ports are published by the network and
                // are exactly what a stored rule matches to become a feed, so
                // they arrive here as news. Told apart by the identifier, which
                // is what putting the link in it bought; see `network::remote`.
                ClientEvent::GraphNodeUpdated(node) => {
                    self.feeds_dirty |= crate::network::is_remote(node.id);
                }
                ClientEvent::GraphPortUpdated(port) => {
                    self.feeds_dirty |= crate::network::is_remote(port.id);
                }
                ClientEvent::GraphNodeRemoved(id) | ClientEvent::GraphPortRemoved(id) => {
                    self.feeds_dirty |= crate::network::is_remote(id);
                }
                ClientEvent::ForeignLinksChanged => {
                    // Produced by this backend from the graph model; ignore the
                    // echo.
                }
                // Which strip a track taps, and where on it, is what decides
                // which points this cycle captures from and injects into — but
                // no flag is set for it. The set is restated after the loop on
                // every pass regardless, because the things that move it are not
                // all track events; see `refresh_tracks`.
                ClientEvent::TrackUpdated(_) | ClientEvent::TrackRemoved(_) => {
                    /* restated below */
                }
                // A take is a file on disk and a place on the timeline. Neither
                // is something the graph knows about: what the audio thread
                // reads and writes are the ring buffers `crate::tracks` fills
                // and drains, and which takes those are made of is settled
                // there. A lane's order is a fact about the window.
                ClientEvent::SnippetUpdated(_)
                | ClientEvent::SnippetRemoved(..)
                | ClientEvent::HistoryChanged
                | ClientEvent::RecordingUpdated(_)
                | ClientEvent::RecordingRemoved(_)
                | ClientEvent::TrackConfigChanged(..)
                | ClientEvent::TracksReordered => { /* not interested */ }
                // Whether the tape is rolling is polled from its own lock-free
                // cell every cycle, exactly as every fader is, so the event is
                // only how the *other* clients hear about it.
                ClientEvent::TransportChanged => { /* not interested */ }
                // Everything not listed is the shared pass's, and never reaches
                // here: a bus, a route, a plugin, a DCA.
                _ => {}
            }
        }

        let strips = self
            .to_port
            .iter()
            .map(|(&id, m)| (id, (m.slot, client_direction(m.direction))))
            .collect::<HashMap<_, _>>();

        pass.finish(mixer, client, &mut self.dcas, &mut self.tracks, &strips);

        // After the strips, because it is a port edit like theirs and folds into
        // the same one `node_updated` below.
        node_changed |= self.reconcile_ears(client, mixer, node_id, stream)?;

        if node_changed {
            stream.node_updated(node_id);
        }

        self.reconcile_graph(client, node_id, stream)?;

        // After the graph, because it reads what that pass published and because
        // the two are the same question asked of two snapshots: what a rule
        // names out in the daemon's graph is wired there, and what it names on a
        // peer is wired here. See `feeds`.
        self.reconcile_feeds(client);

        Ok(())
    }

    /// What the mixer knows one of our own PipeWire ports as.
    ///
    /// **A local port id only means anything against the node that handed it
    /// out**, which is why this is asked with both. A format arriving for a
    /// device's port and resolved as though it were the livemix node's would
    /// set the format of whichever unrelated channel happened to share the
    /// number — a strip that stops being processed because another one
    /// negotiated.
    /// `None` for a port of a device's own node: those carry a block between
    /// that node's two sides and are no part of the mix, where the port the
    /// strip is actually mixed through has stayed on the livemix node all along.
    pub(super) fn transport_index(&self, node: ClientNodeId, local: PortId) -> Option<PortIndex> {
        if self.device_for_node(node).is_some() {
            return None;
        }

        Some(PortIndex::new(local.index() as u32))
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

/// How many channels the strip a track taps carries.
///
/// `None` for a strip this cycle's graph does not have, which is a track whose
/// port has been unplugged: it captures nothing and plays nothing until the port
/// comes back, rather than recording silence at a width guessed from the last
/// time it was there.
///
/// A free function rather than a method, so that the port table and the reusable
/// buffers beside it can be borrowed apart while the tracks are restated.
#[cfg(test)]
mod tests {
    use super::*;

    /// **A device is beside a strip's port, never instead of it.**
    ///
    /// The transport index the whole mixer is keyed on is the livemix node's own
    /// local port id, and it stays that whether or not the strip also stands in
    /// the graph as a device of its own. It used to move: a device's channels
    /// were addressed in a range of their own, which is why making one rebuilt
    /// the port from nothing and why there were two answers to "which node is
    /// this port on". Now there is one.
    #[test]
    fn a_ports_index_is_the_same_whether_or_not_it_is_a_device() {
        let mut mapping = PortMapping {
            direction: Direction::Input,
            channels: vec![PortId::new(3), PortId::new(9)],
            device: None,
            slot: 0,
        };

        let plain = [mapping.index(0), mapping.index(1)];

        assert_eq!(plain[0], Some(PortIndex::new(3)));
        assert_eq!(plain[1], Some(PortIndex::new(9)));
        assert_eq!(mapping.index(2), None);

        // The switch names a device beside the port; it does not move it.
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
