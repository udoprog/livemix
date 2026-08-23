//! The control-plane half of the processor.
//!
//! Everything here runs between cycles, on the notify doorbell rather than the
//! process callback, where allocating and locking are already the norm. The
//! realtime half, the four phases of a cycle, lives in [`crate::mixer`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use anyhow::Result;
// `client::PortId` (a pipewire buffer/port index) and the api port identifier
// share the bare `PortId` name, so the api one is aliased here.
use api::{
    ChainHost, ChannelMap, Insertion, PluginId, PortId as ApiPortId, TrackId, TrackTarget, Value,
};
use client::{ClientNodeId, Direction, PortId, Stats, Stream};
use protocol::prop;

use crate::SharedClient;
use crate::mixer::{
    Analysis, Balance, BusData, BusId, BusInputMix, BusOutputMix, DirectOutMix, Dynamics,
    PortChannel, PortIndex, Processor, Scratch, entry,
};
use crate::plugins::{ConfigKey, Inserts};
use crate::shared::{AtomicState, AtomicTrack, ClientEvent};

use super::device::Device;
use super::format::{WANTED_DEFAULT_RATE, add_port_params, channel_props, enforce_quantum};
use super::graph::{DesiredLink, GraphLinkReconciler};

/// What one track contributes to a pass, read out from under the tracks lock.
///
/// A named tuple rather than seven positional fields, because it is read back
/// apart in `refresh_tracks` and a `.4` there says nothing about which handle it
/// is.
///
/// The tap is an `Option` and the feed is not, which is the two halves of a lane
/// said exactly: a lane may have nothing to record from, and one with nothing to
/// play into is not a track here at all. See `shared::Track::feeds`.
pub(super) type TrackHandles = (
    TrackId,
    Option<TrackTarget>,
    Insertion,
    ChannelMap,
    (TrackTarget, Insertion),
    Arc<AtomicTrack>,
    Arc<AtomicU64>,
);

/// The buffers one restatement of the recording tracks reuses.
///
/// A struct rather than four fields on [`Bridge`] because they are one thing:
/// they are filled, handed to the mixer, and emptied, all within
/// [`Bridge::refresh_tracks`], and nothing else ever looks at them.
#[derive(Default)]
pub(super) struct TrackScratch {
    /// What was read out from under the tracks lock, so that the handles below
    /// can be asked for without holding it. See `refresh_tracks`.
    pub(super) read: Vec<TrackHandles>,
    pub(super) captures: Vec<crate::mixer::WantedCapture>,
    pub(super) playbacks: Vec<crate::mixer::WantedPlayback>,
    /// Which tracks still exist, so the exchange can forget the rest.
    pub(super) live: HashSet<TrackId>,
}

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
    pub(super) tracks: TrackScratch,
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
    pub(super) fn new(icon: Option<String>) -> Self {
        Self {
            to_port: HashMap::new(),
            graph: GraphLinkReconciler::default(),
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
            tracks: TrackScratch::default(),
            devices: Vec::new(),
            to_device: HashMap::new(),
            input_slots: Slots::default(),
            output_slots: Slots::default(),
            icon,
        }
    }

    /// Adopt a host's plugin chain as the control plane currently describes it.
    ///
    /// A bus gets one copy of the chain per destination it feeds: the only
    /// signal a bus of crosspoints has is what it delivers to a particular
    /// destination, so that is what its plugins act on. Parameters are shared
    /// between the copies; their state, filter memory, envelopes, is not.
    ///
    /// Runs on the control plane between cycles, where allocating and locking
    /// are already the norm.
    pub(super) fn attach_plugins(
        &mut self,
        mixer: &mut Processor,
        host: ChainHost,
        chain: &[crate::shared::Plugin],
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let slot = mapping.slot;

                let inserts = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.inserts),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.attach(chain);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = mixer.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = mixer.buses.get_mut(bus_id.index()) else {
                    return;
                };

                bus.inserts.attach(chain);
            }
        }

        mixer.refresh_sidechains();
        mixer.refresh_taps();
    }

    /// Restate every recording track: where it taps, and which rings it uses.
    ///
    /// Control plane only, and the one place a ring is ever made. The width and
    /// the rate a track's rings are built for come from the strip it taps and
    /// from the graph, so this is also what notices that a port went stereo
    /// under a track and rebuilds accordingly — which throws away whatever was
    /// in flight, because audio captured at another width is not audio this
    /// track can carry.
    pub(super) fn refresh_tracks(&mut self, mixer: &mut Processor, client: &SharedClient) {
        let shared = client.shared();

        // Whatever the graph is running. A track cannot be provisioned before
        // the first cycle has established it, which is why this is asked every
        // pass rather than once.
        let rate = mixer.graph_rate;

        if rate == 0 {
            return;
        }

        let exchange = shared.exchange().clone();

        // Read out whole and the lock let go before anything else is asked for.
        // The strip handles below are behind the *ports* and *buses* mutexes,
        // and taking one of those while holding this would be the only place in
        // the mixer where two of them are held at once — which is how a lock
        // order comes to exist and then to be inverted somewhere else.
        let TrackScratch {
            read,
            captures,
            playbacks,
            live,
        } = &mut self.tracks;

        read.clear();
        captures.clear();
        playbacks.clear();
        live.clear();

        // Read out whole and the lock let go before anything else is asked for.
        // The strip handles below are behind the *ports* and *buses* mutexes,
        // and taking one of those while holding this would be the only place in
        // the mixer where two of them are held at once — which is how a lock
        // order comes to exist and then to be inverted somewhere else.
        {
            let tracks = shared.tracks().lock();

            // **A lane with no tap is not a track here at all.** It has nowhere
            // to read from and nowhere to play into, so the mixer is never told
            // about it — which also means the audio thread never learns that
            // being detached is a state, and every walk goes on comparing a
            // strip against a target that is definitely there.
            // **A lane with no tap *and* no feed is not a track here at all.** It
            // has nowhere to read from and nowhere to play into, so the mixer is
            // never told about it — which also means the audio thread never
            // learns that being detached is a state, and every walk goes on
            // comparing a strip against a target that is definitely there.
            //
            // A lane with a feed and no tap is still a track: it records nothing
            // and plays into the strip it was pointed at, which is a perfectly
            // ordinary thing to want of a lane holding takes recorded elsewhere.
            read.extend(tracks.values().filter_map(|t| {
                let feeds = t.feeds()?;

                Some((
                    t.id,
                    t.target,
                    t.insertion,
                    t.channels,
                    feeds,
                    t.control.clone(),
                    t.arrangement.clone(),
                ))
            }));
        }

        for &(id, target, insertion, channels_map, feeds, ref control, ref arrangement) in
            read.iter()
        {
            // **A track that exists keeps its rings, whatever the graph is doing
            // this pass.** Said before the width is asked for, and that ordering
            // is the whole point: `live` is what `Exchange::retain` keeps, and
            // it has to mean "this track is still a track" rather than "this
            // track has a width right now".
            //
            // It meant the second thing, and the cost was a take that was
            // created and never written to. A strip is momentarily absent from
            // the graph on any reconfigure — a port being remapped, a bus not
            // yet reached — so a single such pass dropped that track's ends;
            // the pass after it provisioned a *fresh* pair and handed the audio
            // thread the new producer, while the disk side went on holding the
            // consumer of the old one, because it only claims when its own end
            // is missing. Two ends of two different rings, no audio between
            // them, and nothing anywhere to say so.
            live.insert(id);

            // How wide the strip is, which is how wide the take is.
            //
            // A strip that is not in this cycle's graph is restated at **the
            // width it was last provisioned at** rather than dropped, for the
            // same reason `live` is set above: `Captures::want` rebuilds its
            // whole list from what it is handed, so a track missing from one
            // pass loses its `Capture` — and the producer inside it — and the
            // pass after that cannot get another, because a ring end is handed
            // out once. Keeping it restated costs a comparison and a clone; it
            // captures nothing while its strip is away, because nothing walks a
            // strip the graph does not have.
            //
            // A track that has never been provisioned has no width to fall back
            // to, and is genuinely nothing yet.
            let (feed_target, feed_insertion) = feeds;
            let held = exchange.formats(id);

            // **Two widths, because the two ends of a lane need not be the same
            // strip**: it captures at its tap and plays into its feed, and a feed
            // pointed elsewhere has a layout of its own. A lane with no tap has
            // no capture width and takes the feed's, which costs a ring nothing
            // ever writes to and keeps the pair one shape.
            let capture = match target.and_then(|t| track_width(&self.to_port, mixer, t)) {
                Some(channels) => channels,
                None => match held {
                    Some(formats) => formats.capture.channels,
                    None => 0,
                },
            };

            let playback = match track_width(&self.to_port, mixer, feed_target) {
                Some(channels) => channels,
                None => match held {
                    Some(formats) => formats.playback.channels,
                    None => continue,
                },
            };

            let formats = crate::tracks::Formats {
                capture: crate::tracks::Format {
                    rate,
                    channels: if capture == 0 { playback } else { capture },
                },
                playback: crate::tracks::Format {
                    rate,
                    channels: playback,
                },
            };

            if held != Some(formats) {
                exchange.provision(id, formats);
            }

            let (capture_ring, playback_ring) = exchange.claim_audio(id);

            // A lane with no tap captures nothing, and is simply not offered to
            // the capture side; a ring with no writer is what it already was.
            if let Some(target) = target {
                captures.push(crate::mixer::WantedCapture {
                    id,
                    target,
                    insertion,
                    channels: channels_map,
                    control: control.clone(),
                    ring: capture_ring,
                });
            }

            playbacks.push(crate::mixer::WantedPlayback {
                id,
                target: feed_target,
                insertion: feed_insertion,
                channels: channels_map,
                control: control.clone(),
                arrangement: arrangement.clone(),
                width: usize::from(formats.playback.channels),
                ring: playback_ring,
            });
        }

        // Anything not restated above has gone, or has no strip to tap. Only the
        // *unclaimed* ends go with it: an end already handed to the audio thread
        // is owned by it and stays alive until `want` drops it below, which is
        // what stops a track removed mid-cycle from pulling a buffer out from
        // under a block being written.
        exchange.retain(live);

        // Drained rather than moved, so both vectors keep their storage for the
        // next pass.
        mixer.captures.want(captures.drain(..));
        mixer.playbacks.want(playbacks.drain(..));
    }

    /// Apply one plugin setting without rebuilding the host's chains.
    ///
    /// A port and a bus each own exactly one runtime chain, which keeps its DSP
    /// history and is reconfigured before the next block is processed.
    pub(super) fn set_plugin_setting(
        &mut self,
        mixer: &mut Processor,
        host: ChainHost,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &Value,
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let slot = mapping.slot;

                let inserts = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|data| &mut data.inserts),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|data| &mut data.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.set_setting(plugin_id, key, value);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = mixer.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = mixer.buses.get_mut(bus_id.index()) else {
                    return;
                };

                bus.inserts.set_setting(plugin_id, key, value);
            }
        }
    }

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

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let mut node_changed = false;

        // Chains are adopted after the event loop rather than inside it:
        // several events imply the same host, the shared `plugins` map has to
        // be locked to read one, and a host that has only just come into
        // existence has no slot to attach to until its own event has been
        // handled.
        let mut attach: Vec<ChainHost> = Vec::new();

        // A DCA appearing, going, or picking up a strip changes what every strip
        // it rides is heading for. Rebuilt once after the loop rather than per
        // event: several events imply the same membership, and the answer is a
        // read of shared state either way.
        let mut dcas_dirty = false;

        // Adopted once, here rather than in `new`, for the reason every other
        // lock-free cell is adopted on this pass: this is the control plane, and
        // it is the only place the process callback's state is allowed to be
        // reached from anything holding a lock.
        if mixer.tape.is_none() {
            mixer.tape = Some(client.shared().transport().clone());
        }

        // Where a change came from is only of interest to the sockets, which use
        // it to recognise their own work. The backend applies everything.
        while let Some((_, ev)) = client.next() {
            tracing::trace!(?ev, "Processing client event");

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
                    let wanted = p.kind.channels();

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
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port, rate)?;

                        mapping.channels.push(port.id);
                    }

                    // Name and channel-map every backing port. A stereo port
                    // presents itself to the graph as a front left/right pair
                    // so peers auto-connect it as one stereo device.
                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        let (name, audio_channel) =
                            channel_props(&p.name, p.channel, p.kind, channel);
                        let port = node.ports.get_mut(direction, local)?;

                        if port.props.insert(prop::PORT_NAME, &name) {
                            host_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &name) {
                            host_changed = true;
                        }

                        if port.props.insert(prop::AUDIO_CHANNEL, audio_channel) {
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

                    // Attach the lock-free control handle; gain/mute/solo are
                    // then polled from it each process cycle rather than
                    // carried on this event. A freshly seen port snaps to its
                    // stored gain, an existing one ramps. The meter and
                    // spectrum cells are where the levels computed each cycle
                    // are published.
                    // Read before the strip is touched, so `attach` below folds
                    // them in and a strip seen for the first time snaps to where
                    // its DCAs actually leave it rather than sliding there a
                    // cycle later. A live assignment takes the other route; see
                    // `ClientEvent::DcaAssigned`.
                    shared.dcas_riding(api::DcaTarget::Port { id }, &mut self.dcas);

                    let (data_channels, dynamics, analysis, balance, head) = match p.direction {
                        api::Direction::Input => {
                            let data = entry(&mut mixer.inputs, slot);
                            data.id = p.id;
                            data.dry.reserve_limit();
                            data.post.reserve_limit();
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                Some((&mut data.trim, &mut data.polarity)),
                            )
                        }
                        api::Direction::Output => {
                            let data = entry(&mut mixer.outputs, slot);
                            data.id = p.id;
                            // Only an output port can be a monitor, and this is
                            // the one flag that changes what a *different*
                            // strip's routing does: while anything is soloed
                            // this port carries the cue instead of its mix. It
                            // also decides what `SoloMode::Auto` resolves to, so
                            // gaining or losing one changes what solo does
                            // everywhere; see the end of this method.
                            data.monitor = p.monitor;
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                None,
                            )
                        }
                    };

                    dynamics.set_dcas(&self.dcas);
                    dynamics.attach(&p.control, p.state, is_new);
                    analysis.attach(&p.meter, &p.spectra, p.meter_insertion, p.analyze);
                    balance.attach(&p.balance_control, p.balance, is_new);

                    // Only an input port has a trim and a polarity; both are the
                    // head of a capture channel strip, and there is nothing
                    // ahead of an output.
                    if let Some((trim, polarity)) = head {
                        trim.attach(&p.trim_control, p.trim, is_new);
                        polarity.attach(&p.polarity_control, p.polarity, is_new);
                    }

                    // Mirror the layout into the data model and the reverse
                    // index the process path resolves ports through.
                    data_channels.resize_with(wanted, PortChannel::default);

                    for channel in 0..mapping.channels.len() {
                        let Some(index) = mapping.index(channel) else {
                            continue;
                        };

                        match direction {
                            Direction::Input => mixer.input_channels.insert(index, slot, channel),
                            Direction::Output => mixer.output_channels.insert(index, slot, channel),
                        }
                    }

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

                    // A port that has only just appeared has a chain waiting
                    // for it in shared state with no event of its own, so every
                    // port update re-adopts one. Rebuilding reuses slots by
                    // identifier, so doing so repeatedly costs nothing and
                    // resets no filter.
                    attach.push(ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(port_id) => {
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

                    match direction {
                        Direction::Input => {
                            if let Some(d) = mixer.inputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                        Direction::Output => {
                            if let Some(d) = mixer.outputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                    }

                    // An output port that is gone is no longer a destination for
                    // anything delivered to it directly. The other direction
                    // needs nothing: a direct out is held on its *source*, so
                    // `InputPort::clear` above has already taken those.
                    if direction == Direction::Output {
                        for input in &mut mixer.inputs {
                            if let Some(direct) = input.outputs.get_mut(slot) {
                                *direct = DirectOutMix::default();
                                input.rebuild_direct();
                            }
                        }
                    }

                    // A port that is gone routes nothing, on whichever side of
                    // the bus it sat. The slot itself is kept: a later port can
                    // reuse it, and its own event is what enables it again.
                    for bus in &mut mixer.buses {
                        match direction {
                            Direction::Input => {
                                if let Some(link) = bus.inputs.get_mut(slot) {
                                    *link = BusInputMix::default();
                                }
                            }
                            Direction::Output => {
                                if let Some(dest) = bus.outputs.get_mut(slot) {
                                    *dest = BusOutputMix::default();
                                }
                            }
                        }

                        bus.rebuild_routes();
                    }
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    let analyze = bus.analyze;

                    shared.dcas_riding(api::DcaTarget::Bus { id: bus_id }, &mut self.dcas);

                    let index = match mixer.to_bus.get(&bus_id) {
                        Some(id) => id.index(),
                        None => {
                            let at = mixer.buses.len();

                            mixer.buses.push(BusData {
                                id: bus_id,
                                inputs: Vec::new(),
                                input_slots: Vec::new(),
                                outputs: Vec::new(),
                                output_slots: Vec::new(),
                                scratch: Scratch::preallocated(),
                                inserts: Inserts::default(),
                                dynamics: Dynamics::default(),
                                balance: Balance::default(),
                                analysis: Analysis::default(),
                                kind: bus.kind,
                            });

                            mixer.to_bus.insert(bus_id, BusId(at));
                            at
                        }
                    };

                    let Some(d) = mixer.buses.get_mut(index) else {
                        continue;
                    };

                    // A bus is a fader like any other: attached to its
                    // lock-free cell once, then polled and ramped every cycle.
                    // A freshly seen bus snaps to its gain, an existing one
                    // ramps. The DCAs riding it go on first, for the same reason
                    // a port's do.
                    let is_new = d.dynamics.control.is_none();
                    d.dynamics.set_dcas(&self.dcas);
                    d.dynamics.attach(&bus.control, bus.state, is_new);

                    d.balance.attach(&bus.balance_control, bus.balance, is_new);

                    d.analysis
                        .attach(&bus.meter, &bus.spectra, bus.meter_insertion, analyze);

                    // The channel layout is the one setting that is still
                    // bus-wide: the bus's analyzer toggle is the bus's alone,
                    // and each route into the bus carries its own.
                    d.kind = bus.kind;

                    attach.push(ChainHost::Bus { id: bus_id });
                }
                ClientEvent::BusRemoved(bus_id) => {
                    let Some(bus_id) = mixer.to_bus.remove(&bus_id) else {
                        continue;
                    };

                    if bus_id.index() >= mixer.buses.len() {
                        continue;
                    }

                    // Remove the bus efficiently.
                    mixer.buses.swap_remove(bus_id.index());

                    // Map the moved bus to the correct id.
                    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
                        mixer.to_bus.insert(bus.id, bus_id);
                    }
                }
                ClientEvent::BusInputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    // A route is keyed on the slot of its port, which is the
                    // local port of the first channel and stays put across
                    // layout changes.
                    let Some(slot) = self
                        .to_port
                        .get(&port)
                        .filter(|m| m.direction == Direction::Input)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) else {
                        continue;
                    };

                    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    let data = entry(&mut bus_data.inputs, slot);

                    data.port = port;
                    data.enabled = bi.enabled;
                    data.insertion = bi.insertion;
                    data.channels = bi.channels;

                    // Attach the lock-free control handle; gain/mute/solo are
                    // polled from it each process cycle. Snap on first attach,
                    // ramp on subsequent updates.
                    // A send carries no DCA: it is a route into a bus rather
                    // than a strip, which is exactly what `DcaTarget` leaves no
                    // room to say.
                    let is_new = data.dynamics.control.is_none();

                    data.dynamics.attach(&bi.control, bi.state, is_new);

                    data.balance.attach(&bi.balance_control, bi.balance, is_new);

                    // Each route carries its own analyzer toggle, so one source
                    // through a bus can be examined on its own.
                    data.analysis
                        .attach(&bi.meter, &bi.spectra, bi.meter_insertion, bi.analyze);

                    // The enabled slots are what the mix walks, so they are
                    // recomputed here rather than derived every cycle.
                    bus_data.rebuild_routes();
                }
                ClientEvent::BusOutputUpdated(bus_id, port) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(slot) = self
                        .to_port
                        .get(&port)
                        .filter(|m| m.direction == Direction::Output)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) else {
                        continue;
                    };

                    let channels = bo.channels;

                    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    let data = entry(&mut bus_data.outputs, slot);
                    data.port = port;
                    // A destination is "routed" as soon as it has a row.
                    // Whether that row delivers anything is its map against the
                    // widths in play, which the mix resolves per cycle,
                    // precomputing it here would go stale the moment either
                    // width changed.
                    data.routed = true;
                    data.channels = channels;

                    bus_data.rebuild_routes();
                }
                ClientEvent::PortOutputUpdated(from_port, to_port) => {
                    // Keyed on the slot of each port, which is the local port of
                    // its first channel and stays put across layout changes —
                    // the same indexing both sides of a bus use.
                    let Some(from_slot) = self
                        .to_port
                        .get(&from_port)
                        .filter(|m| m.direction == Direction::Input)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let Some(to_slot) = self
                        .to_port
                        .get(&to_port)
                        .filter(|m| m.direction == Direction::Output)
                        .map(|m| m.slot)
                    else {
                        continue;
                    };

                    let shared = client.shared();
                    let ports = shared.ports().lock();

                    let Some(&output) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                    else {
                        continue;
                    };

                    drop(ports);

                    let Some(input) = mixer.inputs.get_mut(from_slot) else {
                        continue;
                    };

                    let data = entry(&mut input.outputs, to_slot);
                    data.port = to_port;
                    // Routed as soon as there is a row. Whether it delivers
                    // anything is its map against the two widths in play, which
                    // the cycle resolves; precomputing it here would go stale
                    // the moment either width changed.
                    data.routed = true;
                    data.channels = output.channels;
                    // Resolved here rather than in the cycle, so the never-written
                    // sentinel is a fact about the row and not a branch the audio
                    // thread takes for every direct out on every block.
                    data.insertion = output.insertion.direct_out();

                    input.rebuild_direct();
                }
                ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                    attach.push(host)
                }
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    value,
                } => self.set_plugin_setting(mixer, host, plugin_id, &key, &value),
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
                ClientEvent::PluginRemoved(..) => {
                    // Always followed by a `PluginsChanged` for the same host,
                    // which is what adopts the chain the removal left behind.
                }
                // A DCA moving its fader needs no event at all: every strip
                // under it polls the same lock-free cell. What these carry is
                // the *membership* changing, which is a change to the strips.
                ClientEvent::DcaUpdated(_)
                | ClientEvent::DcaRemoved(_)
                | ClientEvent::DcaAssigned(..) => {
                    dcas_dirty = true;
                }
                // The wanted quantum is the one application setting the graph
                // cares about. Enforcement is re-evaluated rather than applied:
                // the setting may just as well have been switched off.
                ClientEvent::ConfigChanged(key) if key == api::GraphConfig::KEY => {
                    enforce_quantum(client, stream)?;
                }
                // Where a soloed strip is tapped, what happens to everything
                // else, and how loud the cue is. Read on the control plane so
                // the process path finds it already decided, exactly as it finds
                // every fader already polled.
                ClientEvent::ConfigChanged(key) if key == api::SoloConfig::KEY => {
                    // Acted on after the loop, with everything else this pass
                    // brought in; see the end of this method.
                }
                ClientEvent::ConfigChanged(_)
                | ClientEvent::ConfigRemoved(_)
                | ClientEvent::SessionSettingRemoved(..) => { /* not interested */ }
                ClientEvent::ForceQuantum(quantum) => {
                    if !stream.force_graph_quantum(quantum)? {
                        tracing::warn!(
                            ?quantum,
                            "Cannot write the graph quantum: no graph settings bound"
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
                }
                ClientEvent::GraphLinkRemoved(_, id) => {
                    self.graph.desired.remove(&id);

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
                }
                ClientEvent::GraphNodeUpdated(_)
                | ClientEvent::GraphNodeRemoved(_)
                | ClientEvent::GraphPortUpdated(_)
                | ClientEvent::GraphPortRemoved(_)
                | ClientEvent::ForeignLinksChanged => {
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
            }
        }

        if dcas_dirty {
            let shared = client.shared();

            // Every strip a DCA can ride, restated. The smoother is deliberately
            // left where it is: putting a strip under a DCA that is pulled down,
            // or taking one back out, is a fader move and ramps like one.
            for (&id, mapping) in self.to_port.iter() {
                let slot = mapping.slot;

                let dynamics = match mapping.direction {
                    Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.dynamics),
                    Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.dynamics),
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

        // Restated on every pass rather than behind a dirty flag, and that is
        // deliberate: a track's rings are sized against the graph rate, which is
        // not known until the first cycle has run, and against the width of the
        // strip it taps, which moves on a `PortUpdated` that says nothing about
        // tracks. A flag would have to be set at every point either of those can
        // change, including the ones nobody thinks of as touching a track.
        //
        // It compares rather than rebuilds — a ring is only remade when its
        // format actually moved — and it reuses its buffers, so a pass over a
        // mixer whose tracks have not changed is a walk and no allocation. A
        // track that has *gone* needs no flag either: it is simply not in what
        // the walk reads, so its rings are dropped by the same comparison.
        self.refresh_tracks(mixer, client);

        // How soloing listens, restated once per pass rather than tracked by a
        // dirty flag. Two entirely separate things move it (the `solo` config
        // row and whether any output is flagged a monitor), and a flag would
        // have to be set at every point either of them can change, including
        // the port that quietly stopped being a monitor by being removed. It
        // costs one lock on a path that already takes several.
        {
            let config = client.shared().solo_config();

            mixer.solo.insertion = config.insertion;
            mixer.solo.ignores_mute = config.ignores_mute;
            // Decibels are the setting; the audio path only ever wants the
            // linear gain, so the conversion happens here rather than per
            // cycle. `from_db` is exactly zero at the bottom of the range,
            // which is what makes the default a memset rather than a multiply
            // by something very small.
            mixer.solo.dim = dsp::from_db(config.dim_db);
            mixer.solo.level = dsp::from_db(config.level_db);
            // Resolved here and not in the cycle: whether anything is a monitor
            // is a question about the control plane's own list, and a process
            // callback that had to walk it before it knew what a fader meant
            // would be asking it at the worst possible moment.
            mixer.solo.routing = config.mode.resolve(mixer.outputs.iter().any(|d| d.monitor));
        }

        if !attach.is_empty() {
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            for host in attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                self.attach_plugins(mixer, host, chain);
            }
        }

        // After the chains have been attached above, since a plugin tap is one
        // of the three things that can reach an output port.
        mixer.refresh_feeds();

        // This also covers ports, buses, or links attached after the analyzer
        // view that requested them.
        mixer.sync_analyzer_requests();

        // Analyzer settings arrive on this control-plane pass. Rebuild their
        // shared coefficient bank here whenever the graph rate is already
        // known, leaving only an actual graph-rate transition to be handled by
        // the process callback.
        if mixer.graph_rate != 0 {
            drop(mixer.spectrum.config(mixer.graph_rate));
        }

        if node_changed {
            stream.node_updated(node_id);
        }

        self.reconcile_graph(client, node_id, stream)?;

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
pub(super) fn track_width(
    to_port: &HashMap<ApiPortId, PortMapping>,
    mixer: &Processor,
    target: TrackTarget,
) -> Option<u8> {
    let count = match target {
        TrackTarget::Port { id } => {
            let mapping = to_port.get(&id)?;
            let slot = mapping.slot;

            match mapping.direction {
                Direction::Input => mixer.inputs.get(slot)?.channels.len(),
                Direction::Output => mixer.outputs.get(slot)?.channels.len(),
            }
        }
        TrackTarget::Bus { id } => {
            let bus_id = mixer.to_bus.get(&id)?;
            mixer.buses.get(bus_id.index())?.kind.channels()
        }
    };

    // A strip with no channels this cycle is one that is not being fed at all;
    // a ring of zero width would be a take with no frames in it.
    u8::try_from(count.clamp(0, api::MAX_CHANNELS))
        .ok()
        .filter(|&c| c > 0)
}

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
