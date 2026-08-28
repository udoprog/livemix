//! What reconciling the mixer means, with no audio stack in it.
//!
//! **Everything here was a backend's, and none of it should have been.** Drawing
//! a strip's gain from shared state, folding in the DCAs riding it, pointing the
//! meter at the right tap — none of that is a question about PipeWire or WASAPI,
//! but all of it lived inside the PipeWire backend, because that was the only
//! place it had ever been asked. A second backend is what makes the difference
//! visible: it needs exactly this and none of what surrounds it.
//!
//! So this is not an abstraction invented in advance. Each function here is a
//! block lifted out of `pipewire::Bridge::update_from_client` once a second
//! caller wanted it, which is the only way to know where the seam actually runs
//! rather than where it looks like it should.
//!
//! # What stays behind
//!
//! Anything that answers to a graph. Creating the ports a strip is carried on,
//! standing one up as a device, reconciling links, forcing a quantum: those are
//! the backend's, and they differ so completely between the two that sharing
//! them would mean inventing a vocabulary neither speaks. The seam is at the
//! *transport index* — once a backend has said which index each channel of a
//! strip sits at, everything downstream of that is here.
//!
//! # The pass itself
//!
//! With two backends real, the *shape* of the pass turned out to be shared too,
//! and not only its pieces: drain the client, answer the events that are the
//! same everywhere, and close with the same coalesced tail — the chains to
//! adopt, the DCAs to restate, the tracks and the solo to refresh, the mixer to
//! settle. [`Reconcile`] is that shape written once. What it hands back to the
//! backend is exactly the list in the paragraph above: a port appearing or
//! going, a link moving, the graph's own settings, and the events one stack
//! has that the other has no word for.

use api::PortId as ApiPortId;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use api::{BusId as ApiBusId, Direction, GlobalId, TrackId};

use crate::SharedClient;
use crate::mixer::{
    Analysis, Balance, BusData, BusId, Dynamics, Events, PortChannel, PortIndex, Processor,
    Scratch, entry,
};
use crate::plugins::Inserts;
use crate::shared::{
    AtomicState, AtomicTrack, Bus, BusInput, ClientEvent, Port, PortOutput, SharedState,
};

/// One pass over what the client has said, with every answer that is the same
/// on every backend given once.
///
/// **The backend keeps the loop and this keeps the arms.** A backend drains
/// [`SharedClient::next`] itself — it owns the thread and knows what else has to
/// happen between events — and offers each event to [`Reconcile::event`], which
/// answers the ones that are no question about an audio stack and hands the
/// rest back. [`Reconcile::finish`] is the tail every pass ends with. Between
/// the two the backend answers for what is its own: which transport index each
/// channel of a strip sits at, which is the whole of the seam this module is
/// written around.
///
/// Held for exactly one pass, which is what makes the coalescing correct: a
/// strip touched a dozen times in one burst is one attach, and a DCA assigned to
/// a handful of strips is one restatement.
pub(crate) struct Reconcile {
    /// Chains to (re)attach once the pass is done, coalesced.
    attach: Vec<api::ChainHost>,
    /// Whether a DCA appeared, went, or picked up a strip. A DCA moving its
    /// fader needs no event at all: every strip under it polls the same
    /// lock-free cell. What the events carry is the *membership* changing,
    /// which is a change to the strips.
    dcas_dirty: bool,
}

impl Reconcile {
    /// Open a pass.
    ///
    /// **The tape is adopted here, and nowhere else.** This is the control
    /// plane, and it is the only place the process callback's state may be
    /// reached from something holding a lock — the same reason every other
    /// lock-free cell is adopted on this pass. Without it the cycle has no tape
    /// to poll, so `Running` stays at its default: nothing ever records, no
    /// take ever plays, and the playhead never moves. The rings are built
    /// either way, which is what made it look like a recorder that worked.
    pub(crate) fn begin(mixer: &mut Processor, client: &SharedClient) -> Self {
        if mixer.tape.is_none() {
            mixer.tape = Some(client.shared().transport().clone());
        }

        Self {
            attach: Vec::new(),
            dcas_dirty: false,
        }
    }

    /// Note that `host`'s chain is to be adopted once the pass is done.
    ///
    /// For a backend that has just attached a port: one that has only just
    /// appeared has a chain waiting for it in shared state with no event of
    /// its own, so every port update re-adopts one. Rebuilding reuses slots by
    /// identifier, so doing so repeatedly costs nothing and resets no filter.
    pub(crate) fn attach(&mut self, host: api::ChainHost) {
        self.attach.push(host);
    }

    /// Answer `event` where the answer is the same on every backend, and hand
    /// it back where it is not.
    ///
    /// `strip` is where a livemix port sits in the mixer, if it is one this
    /// backend has attached: the slot every route is keyed on, and which side
    /// of the desk it is. The one thing here that is the backend's to know.
    /// `dcas` is the backend's scratch for the handles riding one strip or
    /// bus, handed in rather than held so the backend can use the same one in
    /// the arms it keeps.
    pub(crate) fn event(
        &mut self,
        mixer: &mut Processor,
        client: &SharedClient,
        dcas: &mut Vec<Arc<AtomicState>>,
        strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
        event: ClientEvent,
    ) -> Option<ClientEvent> {
        match event {
            ClientEvent::BusUpdated(bus_id) => {
                let shared = client.shared();
                let buses = shared.shared_buses();

                let Some(bus) = buses.get(&bus_id) else {
                    return None;
                };

                attach_bus(mixer, &shared, dcas, bus_id, bus);
                self.attach.push(api::ChainHost::Bus { id: bus_id });
            }
            ClientEvent::BusRemoved(bus_id) => remove_bus(mixer, bus_id),
            ClientEvent::BusInputUpdated(bus_id, port) => {
                let shared = client.shared();
                let buses = shared.shared_buses();

                // A route is keyed on the slot of its port, which stays put
                // across layout changes.
                let Some((slot, Direction::Input)) = strip(port) else {
                    return None;
                };

                let Some(bi) = buses.get(&bus_id).and_then(|b| b.inputs.get(&port)) else {
                    return None;
                };

                attach_bus_input(mixer, bus_id, port, slot, bi);
            }
            ClientEvent::BusOutputUpdated(bus_id, port) => {
                let shared = client.shared();
                let buses = shared.shared_buses();

                let Some((slot, Direction::Output)) = strip(port) else {
                    return None;
                };

                let Some(bo) = buses.get(&bus_id).and_then(|b| b.outputs.get(&port)) else {
                    return None;
                };

                attach_bus_output(mixer, bus_id, port, slot, bo.channels);
            }
            ClientEvent::PortOutputUpdated(from_port, to_port) => {
                // Keyed on the slot of each port, the same indexing both sides
                // of a bus use.
                let Some((from_slot, Direction::Input)) = strip(from_port) else {
                    return None;
                };

                let Some((to_slot, Direction::Output)) = strip(to_port) else {
                    return None;
                };

                let shared = client.shared();
                let ports = shared.ports().lock();

                let Some(&output) = ports.get(&from_port).and_then(|p| p.outputs.get(&to_port))
                else {
                    return None;
                };

                drop(ports);

                attach_direct_out(mixer, to_port, from_slot, to_slot, &output);
            }
            ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                self.attach.push(host);
            }
            ClientEvent::PluginRemoved(..) => {
                // Always followed by a `PluginsChanged` for the same host,
                // which is what adopts the chain the removal left behind.
            }
            ClientEvent::PluginSettingChanged {
                host,
                plugin_id,
                key,
                value,
            } => {
                set_plugin_setting(mixer, host, plugin_id, &key, &value, strip);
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
            ClientEvent::DcaUpdated(_)
            | ClientEvent::DcaRemoved(_)
            | ClientEvent::DcaAssigned(..) => {
                self.dcas_dirty = true;
            }
            // Everything else is the backend's: a port appearing or going, a
            // link moving, the graph's own settings, and whatever one stack has
            // that the other has no word for.
            other => return Some(other),
        }

        None
    }

    /// Close the pass.
    ///
    /// `strips` is every port this backend has attached, as [`Reconcile::event`]
    /// answers `strip` for one of them: the tail walks all of them, and it is
    /// cheaper to be handed the table once than to ask a closure per strip per
    /// step.
    ///
    /// **The tracks and the solo are restated on every pass rather than behind a
    /// dirty flag**, and that is deliberate. A track's rings are sized against
    /// the graph rate, which is not known until the first cycle has run, and
    /// against the width of the strip it taps, which moves on a port update that
    /// says nothing about tracks; how soloing listens is moved by the `solo`
    /// config row and by whether any output is flagged a monitor, including the
    /// port that quietly stopped being one by being removed. A flag would have
    /// to be set at every point any of those can change. Both compare rather
    /// than rebuild, and cost a walk on a path that already takes several locks.
    pub(crate) fn finish(
        self,
        mixer: &mut Processor,
        client: &SharedClient,
        dcas: &mut Vec<Arc<AtomicState>>,
        tracks: &mut TrackScratch,
        strips: &HashMap<ApiPortId, (usize, Direction)>,
    ) {
        let strip = |id: ApiPortId| strips.get(&id).copied();

        if self.dcas_dirty {
            restate_dcas(
                mixer,
                &client.shared(),
                dcas,
                strips
                    .iter()
                    .map(|(&id, &(slot, direction))| (id, direction, slot)),
            );
        }

        refresh_tracks(tracks, mixer, client, strip);
        apply_solo(mixer, &client.shared().solo_config());

        if !self.attach.is_empty() {
            let mut attach = self.attach;
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            for host in attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                attach_plugins(mixer, host, chain, strip);
            }
        }

        settle(mixer);
    }
}

/// What one track contributes to a pass, read out from under the tracks lock.
///
/// A named tuple rather than seven positional fields, because it is read back
/// apart in [`refresh_tracks`] and a `.4` there says nothing about which handle
/// it is.
///
/// The tap is an `Option` and the feed is not, which is the two halves of a lane
/// said exactly: a lane may have nothing to record from, and one with nothing to
/// play into is not a track here at all. See `shared::Track::feeds`.
pub(crate) type TrackHandles = (
    TrackId,
    Option<api::TrackTarget>,
    api::Insertion,
    api::ChannelMap,
    (api::TrackTarget, api::Insertion),
    Arc<AtomicTrack>,
    Arc<std::sync::atomic::AtomicU64>,
);

/// Attach one port's controls, layout and channel indices to the mixer.
///
/// `channels` is what the backend answered with: the transport index of each
/// channel of this strip, in order, and `None` for a channel that has no index
/// yet. That is the whole of what a backend contributes here.
///
/// `is_new` decides whether the strip snaps to its stored gain or ramps to it. A
/// port seen for the first time snaps — a desk that faded every strip up from
/// silence on connect would be a desk that cannot be left set up.
pub(crate) fn attach_port(
    mixer: &mut Processor,
    shared: &SharedState<'_>,
    dcas: &mut Vec<Arc<AtomicState>>,
    id: ApiPortId,
    p: &Port,
    slot: usize,
    direction: Direction,
    channels: &[Option<PortIndex>],
    is_new: bool,
) {
    // Read before the strip is touched, so `attach` below folds them in and a
    // strip seen for the first time snaps to where its DCAs actually leave it
    // rather than sliding there a cycle later. A live assignment takes the other
    // route; see `ClientEvent::DcaAssigned`.
    shared.dcas_riding(api::DcaTarget::Port { id }, dcas);

    let wanted = p.kind.channels();

    let (data_channels, dynamics, analysis, balance, head) = match direction {
        Direction::Input => {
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
        Direction::Output => {
            let data = entry(&mut mixer.outputs, slot);
            data.id = p.id;
            // Only an output port can be a monitor, and this is the one flag
            // that changes what a *different* strip's routing does: while
            // anything is soloed this port carries the cue instead of its mix.
            // It also decides what `SoloMode::Auto` resolves to, so gaining or
            // losing one changes what solo does everywhere.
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

    dynamics.set_dcas(dcas);
    dynamics.attach(&p.control, p.state, is_new);
    analysis.attach(&p.meter, &p.spectra, p.meter_insertion, p.analyze);
    balance.attach(&p.balance_control, p.balance, is_new);

    // Only an input port has a trim and a polarity; both are the head of a
    // capture channel strip, and there is nothing ahead of an output.
    if let Some((trim, polarity)) = head {
        trim.attach(&p.trim_control, p.trim, is_new);
        polarity.attach(&p.polarity_control, p.polarity, is_new);
    }

    // Mirror the layout into the data model and the reverse index the process
    // path resolves ports through.
    data_channels.resize_with(wanted, PortChannel::default);

    for (channel, index) in channels.iter().enumerate() {
        let Some(index) = *index else {
            continue;
        };

        match direction {
            Direction::Input => mixer.input_channels.insert(index, slot, channel),
            Direction::Output => mixer.output_channels.insert(index, slot, channel),
        }
    }
}

/// Attach one bus's controls to the mixer, making it if it is new.
///
/// **A bus is a fader like any other**, which is most of why this is here: what a
/// bus needs doing to it is what a port needs doing to it, minus the part a
/// backend carries. There is no graph in any of it — a bus is not published, not
/// linked and not opened; it exists only inside the mixer.
pub(crate) fn attach_bus(
    mixer: &mut Processor,
    shared: &SharedState<'_>,
    dcas: &mut Vec<Arc<AtomicState>>,
    bus_id: ApiBusId,
    bus: &Bus,
) {
    shared.dcas_riding(api::DcaTarget::Bus { id: bus_id }, dcas);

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
                signal: bus.signal,
                events: Events::default(),
                notes: Vec::new(),
            });

            mixer.to_bus.insert(bus_id, BusId(at));
            at
        }
    };

    let Some(d) = mixer.buses.get_mut(index) else {
        return;
    };

    // Attached to its lock-free cell once, then polled and ramped every cycle. A
    // freshly seen bus snaps to its gain, an existing one ramps. The DCAs riding
    // it go on first, for the same reason a port's do.
    let is_new = d.dynamics.control.is_none();
    d.dynamics.set_dcas(dcas);
    d.dynamics.attach(&bus.control, bus.state, is_new);

    d.balance.attach(&bus.balance_control, bus.balance, is_new);

    d.analysis
        .attach(&bus.meter, &bus.spectra, bus.meter_insertion, bus.analyze);

    // The channel layout is the one setting that is still bus-wide: the bus's
    // analyzer toggle is the bus's alone, and each route into the bus carries its
    // own.
    d.kind = bus.kind;

    // Restated rather than set once, for the reason the layout is: this runs on
    // every reconcile and the alternative is a field that is only right if the
    // first pass happened to see it. It cannot actually change — a bus's signal
    // is fixed when it is made — so this is a write of the same value.
    d.signal = bus.signal;
}

/// Attach one route *into* a bus, at the slot the backend resolved for its port.
///
/// The slot is the seam again, in its other form: a route is keyed on the slot of
/// its port — the first channel's, which stays put across layout changes — and
/// which slot that is is the backend's to know.
pub(crate) fn attach_bus_input(
    mixer: &mut Processor,
    bus_id: ApiBusId,
    port: ApiPortId,
    slot: usize,
    bi: &BusInput,
) {
    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
        return;
    };

    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
        return;
    };

    let data = entry(&mut bus_data.inputs, slot);

    data.port = port;
    data.enabled = bi.enabled;
    data.insertion = bi.insertion;
    data.channels = bi.channels;

    // Attach the lock-free control handle; gain/mute/solo are polled from it each
    // process cycle. Snap on first attach, ramp on subsequent updates.
    //
    // A send carries no DCA: it is a route into a bus rather than a strip, which
    // is exactly what `DcaTarget` leaves no room to say.
    let is_new = data.dynamics.control.is_none();

    data.dynamics.attach(&bi.control, bi.state, is_new);
    data.balance.attach(&bi.balance_control, bi.balance, is_new);

    // Each route carries its own analyzer toggle, so one source through a bus can
    // be examined on its own.
    data.analysis
        .attach(&bi.meter, &bi.spectra, bi.meter_insertion, bi.analyze);

    // The enabled slots are what the mix walks, so they are recomputed here
    // rather than derived every cycle.
    bus_data.rebuild_routes();
}

/// Attach one delivery *out of* a bus, at the slot the backend resolved.
pub(crate) fn attach_bus_output(
    mixer: &mut Processor,
    bus_id: ApiBusId,
    port: ApiPortId,
    slot: usize,
    channels: api::ChannelMap,
) {
    let Some(bus_local_id) = mixer.to_bus.get(&bus_id) else {
        return;
    };

    let Some(bus_data) = mixer.buses.get_mut(bus_local_id.index()) else {
        return;
    };

    let data = entry(&mut bus_data.outputs, slot);
    data.port = port;
    // A destination is "routed" as soon as it has a row. Whether that row
    // delivers anything is its map against the widths in play, which the mix
    // resolves per cycle; precomputing it here would go stale the moment either
    // width changed.
    data.routed = true;
    data.channels = channels;

    bus_data.rebuild_routes();
}

/// Attach one direct out: an input port delivered straight to an output port,
/// with no bus in between.
pub(crate) fn attach_direct_out(
    mixer: &mut Processor,
    to_port: ApiPortId,
    from_slot: usize,
    to_slot: usize,
    output: &PortOutput,
) {
    let Some(input) = mixer.inputs.get_mut(from_slot) else {
        return;
    };

    let data = entry(&mut input.outputs, to_slot);
    data.port = to_port;
    // Routed as soon as there is a row; see `attach_bus_output` for why the map
    // is not resolved here.
    data.routed = true;
    data.channels = output.channels;
    // Resolved here rather than in the cycle, so the never-written sentinel is a
    // fact about the row and not a branch the audio thread takes for every direct
    // out on every block.
    data.insertion = output.insertion.direct_out();

    input.rebuild_direct();
}

/// Every external port a rule currently names, as (node, port) pairs.
///
/// **A rule is matched against properties, and properties are all this needs to
/// know.** That is what makes wiring the same question on both platforms: one
/// backend's ports come from a PipeWire registry and the other's from endpoints
/// it published itself, but both arrive as [`api::GraphNode`] and
/// [`api::GraphPort`], and a rule cannot tell the difference.
///
/// `direction` is livemix's own end, so what is matched is the opposite: an
/// input of the desk is fed by an *output* out there.
pub(crate) fn matching_ports(
    nodes: &BTreeMap<GlobalId, api::GraphNode>,
    ports: &BTreeMap<GlobalId, api::GraphPort>,
    rule: &api::Rule,
    direction: Direction,
) -> Vec<(GlobalId, GlobalId)> {
    let mut matches = Vec::new();
    let wanted = direction.opposite();

    for port in ports.values() {
        if port.direction != wanted {
            continue;
        }

        let Some(node) = nodes.get(&port.node) else {
            continue;
        };

        if !rule.is_match(&port.matched(node)) {
            continue;
        }

        matches.push((node.id, port.id));
    }

    matches
}

/// Take a bus out of the mixer.
///
/// **Swapped out rather than shifted down**, because `buses` is walked once per
/// cycle and shifting would move every bus after it — so the one that took its
/// place is re-keyed here instead. Nothing about that is a backend's business.
pub(crate) fn remove_bus(mixer: &mut Processor, bus_id: ApiBusId) {
    let Some(bus_id) = mixer.to_bus.remove(&bus_id) else {
        return;
    };

    if bus_id.index() >= mixer.buses.len() {
        return;
    }

    // What this bus left each of its destinations holding, before it goes. Same
    // case as an input port being removed: the bus takes its trackers with it,
    // and every synth on the far end is still holding whatever it was last sent.
    // See `Processor::midi_pending`.
    let mut deferred = Vec::new();

    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
        for (slot, notes) in bus.notes.iter_mut().enumerate() {
            if !notes.is_empty() {
                deferred.push((slot, core::mem::take(notes)));
            }
        }
    }

    mixer.midi_pending.extend(deferred);
    mixer.buses.swap_remove(bus_id.index());

    // Map the moved bus to the correct id.
    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
        mixer.to_bus.insert(bus.id, bus_id);
    }
}

/// Put one chain of plugins into whatever hosts it.
///
/// `strip` answers where a port sits, which is the one thing a backend knows and
/// this does not — everything else about a chain is the mixer's.
pub(crate) fn attach_plugins(
    mixer: &mut Processor,
    host: api::ChainHost,
    chain: &[crate::shared::Plugin],
    strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
) {
    match host {
        api::ChainHost::Port { id } => {
            let Some((slot, direction)) = strip(id) else {
                return;
            };

            let inserts = match direction {
                Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.inserts),
                Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.inserts),
            };

            if let Some(inserts) = inserts {
                inserts.attach(chain);
            }
        }
        api::ChainHost::Bus { id } => {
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

/// Apply what solo means on this desk.
///
/// **Resolved here and not in the cycle**: whether anything is a monitor is a
/// question about the desk's own list, and a process callback that had to walk it
/// before it knew what a fader meant would be asking at the worst possible
/// moment.
pub(crate) fn apply_solo(mixer: &mut Processor, config: &api::SoloConfig) {
    mixer.solo.insertion = config.insertion;
    mixer.solo.ignores_mute = config.ignores_mute;
    // Decibels are the setting; the audio path only ever wants the linear gain,
    // so the conversion happens here rather than per cycle. `from_db` is exactly
    // zero at the bottom of the range, which is what makes the default a memset
    // rather than a multiply by something very small.
    mixer.solo.dim = dsp::from_db(config.dim_db);
    mixer.solo.level = dsp::from_db(config.level_db);
    mixer.solo.routing = config.mode.resolve(mixer.outputs.iter().any(|d| d.monitor));
}

/// Tell every strip and every bus which DCAs are riding it, again.
///
/// **A DCA rides strips that already exist**, so a strip picks its DCAs up as it
/// is attached and nothing re-adopts them afterwards. Without this, making a DCA,
/// assigning a strip to one, or deleting one does nothing at all until that strip
/// happens to be rebuilt for some unrelated reason.
///
/// Called once at the end of a pass rather than per event: a handful of strips
/// assigned in one burst is one restatement, not one apiece.
///
/// The strips arrive as an iterator because the two backends keep entirely
/// different books about what carries a port — the mapping is the one thing in
/// the control plane that really is a question about an audio stack — and all
/// this needs of it is which port sits at which slot, in which direction.
///
/// The smoother is deliberately left where it is: putting a strip under a DCA
/// that is pulled down, or taking one back out, is a fader move and ramps like
/// one.
pub(crate) fn restate_dcas(
    mixer: &mut Processor,
    shared: &SharedState<'_>,
    dcas: &mut Vec<Arc<AtomicState>>,
    ports: impl IntoIterator<Item = (ApiPortId, Direction, usize)>,
) {
    for (id, direction, slot) in ports {
        let dynamics = match direction {
            Direction::Input => mixer.inputs.get_mut(slot).map(|d| &mut d.dynamics),
            Direction::Output => mixer.outputs.get_mut(slot).map(|d| &mut d.dynamics),
        };

        let Some(dynamics) = dynamics else {
            continue;
        };

        shared.dcas_riding(api::DcaTarget::Port { id }, dcas);
        dynamics.set_dcas(dcas);
    }

    for bus in mixer.buses.iter_mut() {
        shared.dcas_riding(api::DcaTarget::Bus { id: bus.id }, dcas);
        bus.dynamics.set_dcas(dcas);
    }
}

/// Act on everything livemix's ears heard last cycle.
///
/// **The seam between the two halves of a controller.** The cycle hears
/// and may lock nothing; this decides, and needs the model for every part of
/// it: which mappings answer to the message, what the control they move is
/// worth now, whether a learn is armed. See [`crate::mixer::Ear`].
///
/// Here rather than in the backend that calls it because there is nothing about
/// it that is PipeWire's, and because a seam nothing can reach without a graph
/// is a seam nothing can test.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has an ear to listen with")
)]
pub(crate) fn deliver_controllers(
    feedback: &mut Feedback,
    mixer: &mut Processor,
    shared: &SharedState<'_>,
) {
    mixer.drain_ears(&mut |port, data| {
        shared.on_midi_message(port, data);

        // Before the mix has been asked where the control now is, and
        // deliberately: what the controller just said is where the controller already
        // has it, so this is what stops the answer going back out. See
        // [`note_heard`].
        note_heard(feedback, shared, data);
    });
}

/// What each mapping's control was last reported to its controller as.
///
/// Held by the caller for the reason [`TrackScratch`] is: this runs on every
/// control-plane pass, and most passes move nothing.
///
/// **The comparison is the whole mechanism.** A fader drag is one gesture and a
/// hundred and twenty messages down a 31250-baud wire is a controller that lags a
/// second behind the hand — so what goes out is the *difference*, and a pass
/// that finds every control where it left it says nothing at all. That is also
/// what makes a poll acceptable where the plan said "on change": noticing a
/// change by looking is still only telling the controller about changes.
#[derive(Default)]
pub(crate) struct Feedback {
    /// What machines driving this desk's controllers have told them, by the
    /// controller each is for. Reused across passes so that a link nobody is
    /// driving costs no allocation.
    pub(crate) told_here: Vec<(api::ControllerId, Vec<u8>)>,
    /// On the *control's* own scale rather than seven bits, which is what makes
    /// the comparison honest for an MCU fader: two positions a fourteen-bit
    /// message can tell apart must not fold into one number here, or the second
    /// of them is never sent and the controller sits an inch behind the mix.
    told: HashMap<api::MidiBindingId, i32>,
}

/// Tell every controller with motors where the controls it drives are.
///
/// **Between cycles, like [`deliver_controllers`] and for the same reason**: what
/// a control is worth is the model's, and reading the model takes a lock. What
/// comes out of here is bytes in a buffer the cycle publishes.
///
/// Only where a value means a *position*. An endless encoder has none — its
/// messages say "one step that way", so a value sent to one would be read as a
/// step and the controller would walk the control across the room. The three modes
/// with a position are the three that are told.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has a port to speak on")
)]
pub(crate) fn deliver_feedback(
    feedback: &mut Feedback,
    mixer: &mut Processor,
    shared: &SharedState<'_>,
) {
    // **Where each controller is told**, worked out once per pass rather than per
    // mapping: it reads the stored controllers, and the mappings below are
    // walked anyway.
    //
    // A controller may be told on several ports, so this is a list rather than an
    // answer — and one with no feedback port has an empty list, which is the
    // whole of what "no motors" means now that there is no flag for it.
    let mouths = shared
        .controllers()
        .into_iter()
        .map(|(id, _)| (id, shared.controller_mouths(id)))
        .collect::<HashMap<_, _>>();

    // What machines driving this desk's controllers have said, passed on before
    // anything is worked out: it is somebody else's answer about where a control
    // is, and it must not be overwritten by this desk's own in the same pass.
    shared.take_told(&mut feedback.told_here);

    for (controller, message) in feedback.told_here.drain(..) {
        // Passed on as it arrived, on every port the controller is told through:
        // it is the driving machine's bytes about its own controller, already
        // encoded over there, and re-encoding it here would be this desk
        // second-guessing a message it did not compose.
        for (mouth, _) in shared.controller_mouths(controller) {
            mixer.tell(mouth, &message);
        }
    }

    // Which of the controllers this desk answers to are on another machine and held
    // by this one. Asked once per pass rather than per mapping: it is a walk of
    // the stored rows, and the mappings below are walked anyway.
    let driven = shared.driven_here();

    if mouths.is_empty() && driven.is_empty() {
        return;
    }

    let mut live = HashSet::new();

    for (id, mapping) in shared.midi_mappings() {
        let value = match mapping.mode {
            api::MidiMode::Absolute | api::MidiMode::Toggle | api::MidiMode::Momentary => {
                let Some((position, (min, max))) = shared.control_position(mapping.control) else {
                    // A mapping onto a strip that has gone. Nothing to say about
                    // it, and nothing to remember either: if it comes back, the
                    // controller is told then.
                    continue;
                };

                scaled(position, min, max, full(&mapping.trigger))
            }
            // See above: an encoder has no position to be told about.
            api::MidiMode::RelativeTwos
            | api::MidiMode::RelativeSigned
            | api::MidiMode::RelativeOffset => continue,
        };

        live.insert(id);

        if feedback.told.get(&id) == Some(&value) {
            continue;
        }

        let Some(message) = message(&mapping.trigger, value) else {
            // Nothing to say about this control on this protocol -- an MCU
            // V-pot, which is an endless encoder with no position and a ring
            // that is a control of its own. Left out of `live` above as well
            // would be wrong: the mapping is fine, there is simply nothing to
            // send, and forgetting it would make every pass reconsider it.
            continue;
        };

        // **Told on every feedback port the controller has that speaks the
        // message's own protocol**, and `tell` answering false on all of them
        // is what stops this remembering a message that never went: a controller
        // with no feedback port has nothing to move.
        //
        // **The protocol has to match**, and that is the item's whole point:
        // the encoding belongs to the connection rather than to the delivery
        // path. An MCU fader's pitch bend sent down a raw connection is three
        // bytes a raw controller reads as its pitch wheel, and a raw controller
        // message sent to an MCU controller is one it has no word for. A controller
        // joined on both is told on the connection the mapping was learned
        // over, which is the one that can act on it.
        let wanted = match mapping.trigger.mcu.is_some() {
            true => api::MidiProtocol::Mcu,
            false => api::MidiProtocol::Raw,
        };

        let mut sent = false;

        for &(mouth, protocol) in mouths.get(&mapping.controller).into_iter().flatten() {
            if protocol != wanted {
                continue;
            }

            sent |= mixer.tell(mouth, &message);
        }

        // Or over the link, for a controller that is not on this machine at all —
        // and only where this desk actually holds the claim, since driving one
        // it does not hold is the thing the claim exists to stop.
        if !sent && driven.contains(&mapping.controller) {
            shared.tell_shared(mapping.controller, &message);
            sent = true;
        }

        if sent {
            feedback.told.insert(id, value);
        }
    }

    // A mapping that has been cleared, or one whose control has gone: forgotten
    // rather than kept, so a mapping made onto the same binding later is told
    // where things are rather than compared against what the last one said.
    feedback.told.retain(|id, _| live.contains(id));
}

/// What was said to a controller, so the next pass knows whether to say it again.
///
/// Recorded when a message *arrives* as well as when one is sent, which is what
/// stops a knob being answered with what it just said: moving a fader from the
/// controller moves the mix to exactly where the controller already has it, and a
/// message going back would be livemix and the desk each telling the other
/// something neither needed to hear.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has an ear to listen with")
)]
pub(crate) fn note_heard(feedback: &mut Feedback, shared: &SharedState<'_>, data: &[u8]) {
    for (id, mapping) in shared.midi_mappings() {
        if let Some(value) = mapping.trigger.matches(data) {
            feedback
                .told
                .insert(id, value.clamp(0, full(&mapping.trigger)));
        }
    }
}

/// How wide the message telling this control is, which is seven bits for
/// everything but an MCU fader; see [`api::McuControl::span`].
fn full(trigger: &api::Trigger) -> i32 {
    trigger
        .mcu
        .map(|mcu| mcu.span())
        .unwrap_or(api::midi_binding::MIDI_MAX)
}

/// One control's position on the scale the message telling it carries.
fn scaled(position: i32, min: i32, max: i32, full: i32) -> i32 {
    let span = max.saturating_sub(min);

    if span <= 0 {
        return 0;
    }

    let offset = position.saturating_sub(min).clamp(0, span) as i64;
    ((offset * i64::from(full)) / span as i64) as i32
}

/// The message that says where one control is, in the shape the mapping is
/// listening for: a pad is told with the note it sends, a knob with the
/// controller it sends, and a named MCU control with its own message.
///
/// `None` is a control there is nothing to say to; see
/// [`api::McuControl::feedback`], which is the one case there is.
fn message(trigger: &api::Trigger, value: i32) -> Option<[u8; 3]> {
    if let Some(mcu) = trigger.mcu {
        return mcu.feedback(value);
    }

    let status = if trigger.note { 0x90 } else { 0xb0 };
    let value = value.clamp(0, api::midi_binding::MIDI_MAX) as u8;

    Some([
        status | (trigger.channel & 0x0f),
        trigger.controller,
        value,
    ])
}

/// Everything that has to be true again once a pass has finished changing things.
///
/// Called at the end of a control-plane pass rather than after each change: every
/// one of these is a whole-desk answer, and asking for it per event would be the
/// same answer computed a dozen times.
pub(crate) fn settle(mixer: &mut Processor) {
    // After the chains, since a plugin tap is one of the three things that can
    // reach an output port.
    mixer.refresh_feeds();

    // This also covers ports, buses, or links attached after the analyzer view
    // that requested them.
    mixer.sync_analyzer_requests();

    // Analyzer settings arrive on this pass. Rebuild the shared coefficient bank
    // here whenever the graph rate is already known, leaving only an actual
    // rate transition to the process callback.
    if mixer.graph_rate != 0 {
        drop(mixer.spectrum.config(mixer.graph_rate));
    }
}

/// Scratch the track pass reuses, so a desk full of takes does not allocate
/// four vectors every time anything moves.
///
/// Held by the caller rather than made here for exactly that reason: this runs
/// on every control-plane pass, and most passes change no tracks at all.
#[derive(Default)]
pub(crate) struct TrackScratch {
    /// What was read out from under the tracks lock, so that the handles below
    /// can be asked for without holding it. See [`refresh_tracks`].
    pub(crate) read: Vec<TrackHandles>,
    pub(crate) captures: Vec<crate::mixer::WantedCapture>,
    pub(crate) playbacks: Vec<crate::mixer::WantedPlayback>,
    /// Which tracks still exist, so the exchange can forget the rest.
    pub(crate) live: HashSet<TrackId>,
}

pub(crate) fn refresh_tracks(
    scratch: &mut TrackScratch,
    mixer: &mut Processor,
    client: &SharedClient,
    strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
) {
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
    } = scratch;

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

    for &(id, target, insertion, channels_map, feeds, ref control, ref arrangement) in read.iter() {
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
        let capture = match target.and_then(|t| track_width(&strip, mixer, t)) {
            Some(channels) => channels,
            None => match held {
                Some(formats) => formats.capture.channels,
                None => 0,
            },
        };

        let playback = match track_width(&strip, mixer, feed_target) {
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

/// How wide a track's rings have to be, which is how wide the strip it taps is.
///
/// `None` for a strip that is not there or is carrying nothing: a ring of zero
/// width would be a take with no frames in it.
pub(crate) fn track_width(
    strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
    mixer: &Processor,
    target: api::TrackTarget,
) -> Option<u8> {
    let count = match target {
        api::TrackTarget::Port { id } => {
            let (slot, direction) = strip(id)?;

            match direction {
                Direction::Input => mixer.inputs.get(slot)?.channels.len(),
                Direction::Output => mixer.outputs.get(slot)?.channels.len(),
            }
        }
        api::TrackTarget::Bus { id } => {
            let bus_id = mixer.to_bus.get(&id)?;
            mixer.buses.get(bus_id.index())?.kind.channels()
        }
    };

    u8::try_from(count.clamp(0, api::MAX_CHANNELS))
        .ok()
        .filter(|&c| c > 0)
}

/// Change one setting of one plugin, wherever its chain is hosted.
///
/// Separate from [`attach_plugins`] because it is the hot path of the two: a
/// knob being turned sends one of these per movement, where a chain is attached
/// only when its shape changes.
pub(crate) fn set_plugin_setting(
    mixer: &mut Processor,
    host: api::ChainHost,
    plugin_id: api::PluginId,
    key: &crate::plugins::ConfigKey,
    value: &api::Value,
    strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
) {
    match host {
        api::ChainHost::Port { id } => {
            let Some((slot, direction)) = strip(id) else {
                return;
            };

            let inserts = match direction {
                Direction::Input => mixer.inputs.get_mut(slot).map(|data| &mut data.inserts),
                Direction::Output => mixer.outputs.get_mut(slot).map(|data| &mut data.inserts),
            };

            if let Some(inserts) = inserts {
                inserts.set_setting(plugin_id, key, value);
            }
        }
        api::ChainHost::Bus { id } => {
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

/// Publish the window of cycle times the mixer has been collecting.
///
/// **Summed here rather than shipped.** The window is a few hundred numbers and
/// what is wanted of it is four: a mean, a deviation, and the two ends. Working
/// them out on this side means the audio thread hands over a fixed-size answer
/// instead of a growing array, and it is the same arithmetic whatever stack the
/// cycles came from.
///
/// **The health counters ride along, and do not depend on the times.** A
/// transport that cannot observe how long a cycle took still knows what went
/// wrong in it, and a window with no times in it is a window with `count` zero —
/// which readers already treat as "nothing measured yet" — rather than a window
/// that is never published. Gating the whole update on having a timing meant a
/// backend reporting none had a permanently clean DSP panel, status badge and
/// tray, however badly it was actually glitching.
pub(crate) fn publish_timings(mixer: &mut Processor, client: &SharedClient) {
    if !mixer.publish_timings {
        return;
    }

    mixer.publish_timings = false;
    client.shared().update_timings(summarize_timings(mixer));
}

/// Reduce the window the mixer has been collecting to the fixed-size reading
/// that is published.
///
/// Split out from [`publish_timings`] so what it does can be asserted on without
/// a shared client behind it.
pub(crate) fn summarize_timings(mixer: &Processor) -> crate::shared::Timings {
    let timings = &mixer.timings;

    let mut update = crate::shared::Timings {
        sum: 0,
        sum_squares: 0,
        count: timings.len() as u64,
        // Zero rather than the identities the fold wants, so a window with no
        // times in it reports two ends that read as "nothing measured" instead
        // of a minimum of `u64::MAX`.
        min: 0,
        max: 0,
        health: mixer.health,
    };

    if timings.is_empty() {
        return update;
    }

    update.min = u64::MAX;
    update.max = u64::MIN;

    for &s in timings {
        update.sum = update.sum.saturating_add(s);
        // Squared in the same pass, which is what lets a deviation be worked out
        // without keeping the window around to walk a second time. A cycle is
        // bounded by the graph's own period, so the square of one is far inside
        // `u64` and a window of them is too; the saturation is there for the same
        // reason `sum`'s is, which is that a pathological reading must not panic
        // the audio thread.
        update.sum_squares = update.sum_squares.saturating_add(s.saturating_mul(s));
        update.min = update.min.min(s);
        update.max = update.max.max(s);
    }

    update
}

/// Forget a strip that has gone, and everything routed to or from it.
///
/// **Not just the strip.** A slot is reused as soon as it is given back, so a
/// strip left half-cleared is one the *next* port to take that slot inherits —
/// its fader, its plugins, and every route into it. That is a desk where deleting
/// a channel and adding another gives you the deleted one back.
pub(crate) fn remove_port(mixer: &mut Processor, slot: usize, direction: Direction) {
    match direction {
        Direction::Input => {
            // **What its routes left sounding, before the routes go.** Clearing
            // an input takes its direct outs with it, trackers and all — and
            // every destination on the far end of one is still holding whatever
            // it was last sent. Handed over here so the next cycle finishes
            // them; see `Processor::midi_pending`.
            if let Some(d) = mixer.inputs.get_mut(slot) {
                let mut deferred = Vec::new();

                for (to, direct) in d.outputs.iter_mut().enumerate() {
                    if direct.routed && !direct.notes.is_empty() {
                        deferred.push((to, core::mem::take(&mut direct.notes)));
                    }
                }

                mixer.midi_pending.extend(deferred);
            }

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

    // An output port that is gone is no longer a destination for anything
    // delivered to it directly. The other direction needs nothing: a direct out
    // is held on its *source*, so `InputPort::clear` above has already taken
    // those.
    if direction == Direction::Output {
        for input in &mut mixer.inputs {
            if let Some(direct) = input.outputs.get_mut(slot) {
                *direct = crate::mixer::DirectOutMix::default();
                input.rebuild_direct();
            }
        }
    }

    // A port that is gone routes nothing, on whichever side of the bus it sat.
    // The slot itself is kept: a later port can reuse it, and its own event is
    // what enables it again.
    for bus in &mut mixer.buses {
        match direction {
            Direction::Input => {
                if let Some(link) = bus.inputs.get_mut(slot) {
                    *link = crate::mixer::BusInputMix::default();
                }
            }
            Direction::Output => {
                if let Some(dest) = bus.outputs.get_mut(slot) {
                    *dest = crate::mixer::BusOutputMix::default();
                }
            }
        }

        bus.rebuild_routes();
    }
}

#[cfg(test)]
mod tests {
    use api::Kind;

    use crate::mixer::testing::{Availability, Rig};

    /// Cycles to close one health window at a 64-frame quantum and 48 kHz.
    ///
    /// A cycle is `64 * 1e9 / 48000` nanoseconds and a window is a second of
    /// them, so 751 would do; the rounding up is so a change to either number
    /// makes this fail loudly rather than by one cycle.
    const WINDOW: usize = 800;

    /// **Health reaches shared state even when no cycle could be timed.**
    ///
    /// [`Transport::end_cycle`] is allowed to answer `None` — a backend that
    /// owns its own thread has no graph bookkeeping to read a cycle time out of,
    /// which is exactly the WASAPI case — and the published window used to be
    /// suppressed outright whenever nothing had been measured. The health
    /// counters ride in that same window, so a backend reporting no times left
    /// the DSP panel, the status badge and the tray reading clean no matter what
    /// the cycles actually did.
    ///
    /// [`Transport::end_cycle`]: crate::mixer::Transport::end_cycle
    #[test]
    fn health_is_published_without_cycle_times() {
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build();

        let out = rig.output_port(0, 0);

        rig.transport.set_timed(false);
        rig.transport.set_availability(out, Availability::Busy);
        rig.feed(0, &vec![1.0f32; 64]);

        for _ in 0..WINDOW {
            rig.cycle().expect("cycle");
        }

        assert!(
            rig.mixer.publish_timings,
            "a window must have closed within {WINDOW} cycles"
        );

        let update = super::summarize_timings(&rig.mixer);

        assert_eq!(update.count, 0, "no cycle was timed");
        assert_eq!(update.min, 0, "an untimed window has no lower end");
        assert_eq!(update.max, 0, "an untimed window has no upper end");
        assert!(
            update.health.output_xruns > 0,
            "a busy output must be published without a cycle time beside it"
        );
    }

    /// The other half of the same rule: a window that *was* timed still reports
    /// its two ends, so relaxing the guard above cannot quietly flatten them.
    #[test]
    fn a_timed_window_reports_its_ends() {
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .build();

        rig.feed(0, &vec![1.0f32; 64]);

        for _ in 0..WINDOW {
            rig.cycle().expect("cycle");
        }

        let update = super::summarize_timings(&rig.mixer);

        assert!(update.count > 0, "the rig's transport times every cycle");
        assert!(update.min <= update.max);
    }
    /// **A knob on a controller moves a fader, with nobody watching.**
    ///
    /// The whole arc, and the one test that crosses the seam: a mapping is
    /// stored, a message arrives on livemix's ear in a cycle, the pass between
    /// cycles delivers it, and the mix moves. No browser is connected and none
    /// has to be — that is the argument the address moved into `api` for, and
    /// this is what it bought.
    ///
    /// Everything but PipeWire itself. What is left uncovered is one call in
    /// the backend's loop, which is why [`super::deliver_controllers`] is a
    /// function here rather than a closure there.
    #[test]
    fn a_knob_on_a_controller_moves_a_fader() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // **The control port, named the same on both sides.** The rig hands
        // out its own port identifiers, and a message crossing between the two
        // models is only the same port if they agree on what it is called; see
        // `SharedState::add_port_with_id`. It is the rig's first input, so it
        // is the first thing the rig's builder declares below.
        //
        // The controller is what makes it a control port at all, and what the
        // mapping learned below names.
        let ear = api::PortId::new(1);
        state.add_port_with_id(ear, api::Direction::Input, api::Signal::Midi);
        crate::shared::midi_testing::own(&state, api::MidiProtocol::Raw, Some(ear), None);

        // The desk, as the model holds it: one audio input with a fader.
        let port = state.add_port(api::Direction::Input, Kind::Mono, api::Signal::Audio);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        // Learned the way somebody learns one: arm the control, turn the knob.
        state.arm_midi_learn(control);
        state.on_midi_message(ear, &[0xb0, 7, 64]);
        assert_eq!(state.midi_mappings().len(), 1, "nothing was learned");

        // Put the fader somewhere that is not where it ships, so that what is
        // asserted below is a move and not the default.
        state.apply_control(control, 500);
        assert_eq!(state.ports().lock()[&port].state.gain, 0.25);

        // And the same desk as the cycle holds it. Two models on purpose: the
        // rig is the mixer, `shared` is what the control plane writes, and the
        // point of this test is the message crossing between them.
        // The control port first, so it is the rig's input 0 and carries the
        // identifier the model was given above.
        let mut rig = Rig::builder().duration(64).control_input().build();

        let mut feedback = super::Feedback::default();

        let mut turn = |rig: &mut Rig, value: u8| {
            rig.feed_midi(0, &[(0, &[0xb0, 7, value])]);
            rig.cycle().expect("cycle");
            super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
            state.ports().lock()[&port].state.gain
        };

        // **The first message drives, and that is the point of the default.**
        // A learned mapping takes over at once (`Takeover::Now`), so the fader
        // goes where the knob already is rather than waiting to be caught. This
        // used to assert the opposite, because the default used to be
        // `Takeover::Pickup` -- under which the first touch of every fader did
        // nothing and was reported as MIDI lag. Pickup's own behaviour is still
        // covered, by its three unit tests in `api::midi_binding`.
        assert_eq!(
            turn(&mut rig, 127),
            1.0,
            "the fader did not follow the knob"
        );

        // And it goes on driving, in both directions.
        assert_eq!(turn(&mut rig, 0), 0.0);

        // Half way up the knob is half way up the fader -- near enough, and the
        // "near enough" is the point: seven bits do not divide a thousand-step
        // travel evenly, so 64 of 127 lands on 503 rather than 500. Asserting
        // the exact float would be asserting the rounding.
        let gain = turn(&mut rig, 64);
        assert!(gain > 0.2 && gain < 0.3, "a knob half way landed at {gain}");
    }
    /// A controller, under the identifiers the rig hands out to its first input
    /// and its first output.
    ///
    /// **Both models have to agree on what a port is called**, because these
    /// tests deliberately run two: the rig is the mixer and `shared` is what
    /// the control plane writes, and the whole point is a message crossing
    /// between them. See `SharedState::add_port_with_id`.
    ///
    /// The controller is what joins the two ports into one controller, and what a
    /// mapping names — there is no flag on either port and no rule pairing
    /// them.
    fn controller_ports(
        state: &crate::shared::SharedState<'_>,
    ) -> (api::ControllerId, api::PortId, api::PortId) {
        let ear = api::PortId::new(1);
        let mouth = api::PortId::new(0x1000 + 1);

        state.add_port_with_id(ear, api::Direction::Input, api::Signal::Midi);
        state.add_port_with_id(mouth, api::Direction::Output, api::Signal::Midi);

        let id = crate::shared::midi_testing::own(
            state,
            api::MidiProtocol::Raw,
            Some(ear),
            Some(mouth),
        );

        (id, ear, mouth)
    }

    /// **A fader moved on screen reaches the controller driving it**, which is the
    /// whole of what a motor is for: the fader on the desk is wrong the moment
    /// the mix moves without it.
    ///
    /// And it is said once. A drag is one gesture and a hundred and twenty
    /// messages down a 31250-baud wire is a controller a second behind the hand, so
    /// what goes out is the difference and a pass that finds nothing moved says
    /// nothing at all.
    #[test]
    fn a_fader_moved_on_screen_is_told_to_the_controller() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        // The controller, as the desk holds it: a control port to hear it on and
        // a feedback port to tell it on, paired by naming the same hardware.
        // Both under the identifiers the rig hands out, since a message
        // crossing between the two models is only the same port if they agree.
        let (_device, ear, mouth_id) = controller_ports(&state);

        let port = state.add_port(api::Direction::Input, Kind::Mono, api::Signal::Audio);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control);
        state.on_midi_message(ear, &[0xb0, 7, 64]);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let _ = mouth_id;
        let mut feedback = super::Feedback::default();

        // What was said this cycle, or `None` for a cycle that said nothing —
        // which is the distinction the whole mechanism turns on.
        //
        // **Read off the events rather than off a count of publishes**, and
        // that is a consequence of the feedback port being a strip. It used to
        // be a port of its own that was acquired only when it had something to
        // carry, so "was it published to" answered this exactly. A strip is
        // acquired and published every cycle whether or not it carries
        // anything — so the count now answers *yes* forever, and what says
        // whether the desk spoke is whether this cycle's publish held a message.
        // `published_events` holds the last publish until the next, so after a
        // cycle it is this cycle's.
        let mut settle = |rig: &mut Rig| {
            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            let said = rig.published_midi(0).to_vec();
            (!said.is_empty()).then_some(said)
        };

        // The first pass tells it where things are, whatever they are: a controller
        // that has just been plugged in knows nothing.
        assert_eq!(
            settle(&mut rig),
            Some(vec![(0, vec![0xb0, 7, 127])]),
            "the controller was never told where the fader was"
        );

        assert_eq!(settle(&mut rig), None, "it repeated itself");

        // And then only what moves. Half way up the travel is a quarter of the
        // power and the middle of the controller's range.
        state.apply_control(control, 500);
        assert_eq!(settle(&mut rig), Some(vec![(0, vec![0xb0, 7, 63])]));
        assert_eq!(settle(&mut rig), None, "it repeated itself");

        // The feedback port removed: there is nothing to say it on, and what
        // would have been said is dropped rather than queued against a port
        // that is not there. Removing it is what switching the motors off *is*
        // now — there is no flag for it, only the port. Retired rather than
        // removed, which is the *desk's* call and the only one a controller's
        // port answers to; see `SharedState::remove_port`.
        state.retire_port(mouth_id);
        state.apply_control(control, 0);
        assert_eq!(settle(&mut rig), None, "it spoke with nothing to speak on");
    }

    /// **A fader moved on screen reaches an MCU controller as a fader**, which is
    /// the done-criterion of the item that put the encoding on the connection.
    ///
    /// Three things are being asserted and each of them was a different bug:
    ///
    /// - the path runs *through the controller* -- the mapping names a controller,
    ///   the controller names its feedback connections, and nothing anywhere
    ///   matches a rule to work out where to speak;
    /// - what goes out is the fader's own message, fourteen bits of pitch bend
    ///   on the strip's channel, rather than the seven-bit controller message
    ///   the delivery path used to write for everything;
    /// - and it is still said only once, because the comparison is kept on the
    ///   *control's* scale: folded to seven bits, two positions a fourteen-bit
    ///   message tells apart become one number and the second is never sent.
    #[test]
    fn an_mcu_fader_is_told_as_a_fader() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let ear = api::PortId::new(1);
        let mouth = api::PortId::new(0x1000 + 1);

        state.add_port_with_id(ear, api::Direction::Input, api::Signal::Midi);
        state.add_port_with_id(mouth, api::Direction::Output, api::Signal::Midi);

        // **MCU**, which is what says how the controller is read and how it is
        // told. Nothing else on the desk says so.
        let _device =
            crate::shared::midi_testing::own(&state, api::MidiProtocol::Mcu, Some(ear), Some(mouth));

        let port = state.add_port(api::Direction::Input, Kind::Mono, api::Signal::Audio);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        // Learned by moving strip 3's fader, which is what makes the mapping
        // name a fader rather than a channel and a number.
        state.arm_midi_learn(control);
        state.on_midi_message(ear, &[0xe3, 0x00, 0x40]);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let mut feedback = super::Feedback::default();

        let mut settle = |rig: &mut Rig| {
            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            let said = rig.published_midi(0).to_vec();
            (!said.is_empty()).then_some(said)
        };

        // The fader ships at unity, and the whole of a fourteen-bit fader's top
        // is both halves full.
        assert_eq!(
            settle(&mut rig),
            Some(vec![(0, vec![0xe3, 0x7f, 0x7f])]),
            "the controller was not told where its fader was, as a fader"
        );

        assert_eq!(settle(&mut rig), None, "it repeated itself");

        // **A step no seven-bit message could carry.** The control's travel is
        // 0..=1000 and the message is 0..=16383, so one step of the control is
        // sixteen of the message and well under one of a controller's 127 --
        // which is exactly the move a folded comparison would swallow.
        state.apply_control(control, 999);

        let said = settle(&mut rig).expect("a step of the control said nothing");

        let [(_, message)] = &said[..] else {
            panic!("expected one message, got {said:?}");
        };

        assert_eq!(message[0], 0xe3, "it was not told as strip 3's fader");

        let value = i32::from(message[1]) | (i32::from(message[2]) << 7);

        assert!(
            (16000..16383).contains(&value),
            "a fader one step off the top read {value}"
        );
    }

    /// **A knob turned on the controller is not answered with what it just said.**
    ///
    /// The mix ends up exactly where the controller already has it, so a message
    /// going back would be livemix and the desk each telling the other something
    /// neither needed to hear — and on a controller that echoes what it is sent,
    /// the beginning of a loop.
    #[test]
    fn a_knob_is_not_answered_with_its_own_value() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(&config).unwrap();
        let state = shared.shared();

        let (_device, ear, _) = controller_ports(&state);

        let port = state.add_port(api::Direction::Input, Kind::Mono, api::Signal::Audio);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control);
        state.on_midi_message(ear, &[0xb0, 7, 127]);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let mut feedback = super::Feedback::default();

        // Where the fader is, said first so the passes below have nothing of
        // their own left to report.
        super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        // Whether the desk said anything back, which is what this test is
        // about. Read off the events for the reason the test above reads them:
        // a feedback port is a strip, so it is published to every cycle and the
        // count cannot tell a message from a silence.
        let mut turn = |rig: &mut Rig, value: u8| {
            rig.feed_midi(0, &[(0, &[0xb0, 7, value])]);
            rig.cycle().expect("cycle");

            super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            !rig.published_midi(0).is_empty()
        };

        // Touched, which under pickup moves nothing: the first message after a
        // mapping is made says where the knob *is*.
        assert!(!turn(&mut rig, 127), "the desk answered a knob it ignored");

        // And now it is driving. The fader lands exactly where the controller
        // already has it, which is the case this is about.
        assert!(
            !turn(&mut rig, 0),
            "the desk answered the knob with the knob"
        );

        assert_eq!(
            state.ports().lock()[&port].state.gain,
            0.0,
            "the knob never took hold, so the silence above proves nothing"
        );
    }
}
