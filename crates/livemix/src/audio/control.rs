//! What reconciling the mixer means, with no audio stack in it.

use api::PortId as ApiPortId;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use api::{BusId as ApiBusId, Carries, Direction, GlobalId, MeterTaps, TrackId};

use crate::SharedClient;
use crate::mixer::{
    Analysis, Balance, BusData, BusId, Dynamics, Events, PortChannel, PortIndex, Processor,
    Scratch, entry,
};
use crate::plugins::Inserts;
use crate::shared::{
    AtomicState, AtomicTrack, Auditioned, Bus, BusInput, ClientEvent, Port, PortOutput, SharedState,
};

/// One pass over what the client has said, with every answer that is the same
/// on every backend given once.
pub(crate) struct Reconcile {
    attach: Vec<api::ChainHost>,
    dcas_dirty: bool,
}

impl Reconcile {
    /// Open a pass.
    pub(crate) fn begin(mixer: &mut Processor, client: &SharedClient) -> Self {
        if mixer.tape.is_none() {
            mixer.tape = Some(client.shared().transport().clone());
        }

        Self {
            attach: core::mem::take(&mut mixer.adopting),
            dcas_dirty: false,
        }
    }

    /// Note that `host`'s chain is to be adopted once the pass is done.
    pub(crate) fn attach(&mut self, host: api::ChainHost) {
        self.attach.push(host);
    }

    /// Answer `event` where the answer is the same on every backend, and hand
    /// it back where it is not.
    pub(crate) fn event(
        &mut self,
        mixer: &mut Processor,
        client: &SharedClient,
        dcas: &mut Vec<Arc<AtomicState>>,
        strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
        event: ClientEvent,
    ) -> Option<ClientEvent> {
        match event {
            // Only wake capture provisioning in finish; the bus is attached.
            ClientEvent::BusCarriesChanged(_) => {}
            ClientEvent::BusPlayerChanged(bus_id) => {
                let shared = client.shared();
                let buses = shared.shared_buses();
                if let Some(bus) = buses.get(&bus_id) {
                    attach_bus(mixer, &shared, dcas, bus_id, bus);
                }
            }
            // Unlike a bus, a port's channel/slot mapping is owned by the
            // platform backend, which this layer does not have -- so this
            // only refreshes the take player at whatever slot the port
            // already holds, rather than running a full attach_port.
            ClientEvent::PortPlayerChanged(port_id) => {
                let shared = client.shared();
                if let Some((slot, Direction::Output)) = strip(port_id) {
                    let ports = shared.shared_ports();
                    if let (Some(port), Some(data)) =
                        (ports.get(port_id), mixer.outputs.get_mut(slot))
                    {
                        attach_port_player(data, &port.take_player);
                    }
                }
            }
            ClientEvent::BusUpdated(bus_id) => {
                let shared = client.shared();
                let buses = shared.shared_buses();

                let bus = buses.get(&bus_id)?;

                attach_bus(mixer, &shared, dcas, bus_id, bus);
                self.attach.push(api::ChainHost::Bus { id: bus_id });
            }
            ClientEvent::BusRemoved(bus_id) => remove_bus(mixer, bus_id),
            ClientEvent::BusInputUpdated(bus_id, port) => {
                let shared = client.shared();
                let buses = shared.shared_buses();

                let Some((slot, Direction::Input)) = strip(port) else {
                    return None;
                };

                let bi = buses.get(&bus_id).and_then(|b| b.inputs.get(&port))?;

                attach_bus_input(mixer, bus_id, port, slot, bi);
            }
            ClientEvent::BusOutputUpdated(bus_id, port) => {
                let shared = client.shared();
                let buses = shared.shared_buses();

                let Some((slot, Direction::Output)) = strip(port) else {
                    return None;
                };

                let bo = buses.get(&bus_id).and_then(|b| b.outputs.get(&port))?;

                attach_bus_output(mixer, bus_id, port, slot, bo.channels);
            }
            ClientEvent::PortOutputUpdated(from_port, to_port) => {
                let Some((from_slot, Direction::Input)) = strip(from_port) else {
                    return None;
                };

                let Some((to_slot, Direction::Output)) = strip(to_port) else {
                    return None;
                };

                let shared = client.shared();
                let ports = shared.ports().lock();

                let &output = ports
                    .get(&from_port)
                    .and_then(|p| p.outputs.get(&to_port))?;

                drop(ports);

                attach_direct_out(mixer, to_port, from_slot, to_slot, &output);
            }
            ClientEvent::PluginsChanged(host) | ClientEvent::PluginAdded(host, _) => {
                self.attach.push(host);
            }
            ClientEvent::PluginRemoved(..) => {}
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
                view,
            } => {
                mixer.set_plugin_out_view(client_id, view_id, view);
            }
            ClientEvent::PluginOutViewRemoved { client_id, view_id } => {
                mixer.remove_plugin_out_view(client_id, view_id);
            }
            ClientEvent::DcaUpdated(_)
            | ClientEvent::DcaRemoved(_)
            | ClientEvent::DcaAssigned(..) => {
                self.dcas_dirty = true;
            }
            other => return Some(other),
        }

        None
    }

    /// Close the pass.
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

        let mut attach = self.attach;

        if !attach.is_empty() {
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            for &host in &attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                attach_plugins(mixer, host, chain, strip);
            }

            drop(plugins);

            mixer.refresh_keys();
            mixer.refresh_taps();
        }

        attach.clear();
        mixer.adopting = attach;

        settle(mixer, client);
    }
}

/// What one track contributes to a pass, read out from under the tracks lock.
pub(crate) type TrackHandles = (
    TrackId,
    Option<api::TrackTarget>,
    api::Insertion,
    api::ChannelMap,
    (api::TrackTarget, api::Insertion),
    api::TrackCapture,
    api::TrackAudioLayout,
    api::Fold,
    Arc<AtomicTrack>,
    Arc<std::sync::atomic::AtomicU64>,
);

/// Attach one port's controls, layout and channel indices to the mixer.
#[allow(clippy::too_many_arguments)] // each argument is a distinct part of the mixer wiring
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
    shared.dcas_riding(api::DcaTarget::Port { id }, dcas);

    let wanted = p.kind.channels() + usize::from(p.midi_enabled);

    let (data_channels, dynamics, analysis, balance, inserts, head) = match direction {
        Direction::Input => {
            let data = entry(&mut mixer.inputs, slot);
            data.id = p.id;
            if is_new {
                data.carries = p.carries;
                data.connected = Carries {
                    audio: false,
                    events: false,
                };
            }
            data.dry.reserve_limit();
            data.post.reserve_limit();
            (
                &mut data.channels,
                &mut data.dynamics,
                &mut data.analysis,
                &mut data.balance,
                &mut data.inserts,
                Some((&mut data.trim, &mut data.polarity)),
            )
        }
        Direction::Output => {
            let data = entry(&mut mixer.outputs, slot);
            // Recreating the MIDI suffix is a new endpoint, not somewhere an
            // older panic should eventually arrive after being stalled.
            if is_new || !p.midi_enabled || data.audio_channels() != p.kind.channels() {
                data.panic = Default::default();
            }
            data.id = p.id;
            if is_new {
                data.carries = p.carries;
            }
            data.monitor = p.monitor;
            data.output_gain
                .attach(&p.output_gain_control, p.output_gain, is_new);
            data.delay.configure(p.output_delay, p.kind.channels());
            data.report_latency = p.report_latency;
            data.auto_output_delay = p.auto_output_delay;
            attach_port_player(data, &p.take_player);
            (
                &mut data.channels,
                &mut data.dynamics,
                &mut data.analysis,
                &mut data.balance,
                &mut data.inserts,
                None,
            )
        }
    };

    dynamics.set_dcas(dcas);
    dynamics.attach(&p.control, p.state, is_new);
    analysis.attach(&p.meter, &p.spectra, p.meter_taps, p.analyze);
    analysis.attach_taps(&p.tap_meters);
    analysis.attach_arriving(&p.arriving);
    inserts.attach_meters(&p.chain_meters);
    balance.attach(&p.balance_control, p.balance, is_new);

    if let Some((trim, polarity)) = head {
        trim.attach(&p.trim_control, p.trim, is_new);
        polarity.attach(&p.polarity_control, p.polarity, is_new);
    }

    data_channels.resize_with(wanted, PortChannel::default);

    for (channel, data) in data_channels.iter_mut().enumerate() {
        if channel == p.kind.channels() {
            data.format = Some(crate::mixer::Format::Midi);
        } else if crate::mixer::carries_events(data.format) {
            data.format = None;
        }
    }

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
/// **A new bus starts where the desk's answer stands**, as a port does. This
/// copy is what routing delivers, and only a departure from it is published, so
/// seeding it anywhere else would leave the desk holding an answer the mixer
/// never disagrees with. `Carries::configured` is the other reading - what the
/// bus is set up to carry, which is what its strip is drawn from - and is where
/// the desk's own seed comes from, not this one.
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
                take_player: None,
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
                carries: bus.carries,
                events: Events::default(),
                released: Default::default(),
                notes: Vec::new(),
                sounding: false,
                tail: 0,
                holding: false,
            });

            mixer.to_bus.insert(bus_id, BusId(at));
            at
        }
    };

    let Some(d) = mixer.buses.get_mut(index) else {
        return;
    };

    let is_new = d.dynamics.control.is_none();
    d.dynamics.set_dcas(dcas);
    d.dynamics.attach(&bus.control, bus.state, is_new);

    d.balance.attach(&bus.balance_control, bus.balance, is_new);

    d.analysis
        .attach(&bus.meter, &bus.spectra, bus.meter_taps, bus.analyze);
    d.analysis.attach_taps(&bus.tap_meters);
    d.analysis.attach_arriving(&bus.arriving);

    d.inserts.attach_meters(&bus.chain_meters);

    d.kind = bus.kind;
    match &bus.take_player {
        Some(player)
            if d.take_player
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(&p.player, player)) => {}
        Some(player) => d.take_player = Some(player.attach()),
        None => d.take_player = None,
    }
}

/// Sync one output port's transient take player from the shared model, the
/// same reattach-only-when-changed check [`attach_bus`] runs for a bus's.
fn attach_port_player(
    data: &mut crate::mixer::OutputPort,
    take_player: &Option<Arc<crate::tracks::player::Player>>,
) {
    match take_player {
        Some(player)
            if data
                .take_player
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(&p.player, player)) => {}
        Some(player) => data.take_player = Some(player.attach()),
        None => data.take_player = None,
    }
}

/// Attach one route *into* a bus, at the slot the backend resolved for its port.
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

    let is_new = data.dynamics.control.is_none();

    data.dynamics.attach(&bi.control, bi.state, is_new);
    data.balance.attach(&bi.balance_control, bi.balance, is_new);

    data.analysis.attach(
        &bi.meter,
        &bi.spectra,
        MeterTaps::single(bi.meter_insertion.to_tap()),
        bi.analyze,
    );

    bus_data.rebuild_routes();
}

/// Attach one delivery *out of* a bus, at the slot the backend resolved.
///
/// **The destination's note tracker is grown here and nowhere else.**
/// [`BusData::deliver_events`] reads that list once per cycle on the audio
/// thread, which never allocates; the destination is already known here and the
/// control plane is already writing to the same slot, so the growth belongs on
/// this side of the line. It is grown and never cleared: what a receiver is
/// holding outlives every edit to the route that reaches it, the untick that is
/// about to finish it included.
///
/// [`BusData::deliver_events`]: crate::mixer::BusData::deliver_events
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
    data.routed = true;
    data.channels = channels;

    entry(&mut bus_data.notes, slot);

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
    data.routed = true;
    data.channels = output.channels;
    data.insertion = output.insertion.direct_out();

    input.rebuild_direct();
}

/// Every external port a rule currently names, as (node, port) pairs.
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
pub(crate) fn remove_bus(mixer: &mut Processor, bus_id: ApiBusId) {
    let Some(bus_id) = mixer.to_bus.remove(&bus_id) else {
        return;
    };

    if bus_id.index() >= mixer.buses.len() {
        return;
    }

    let mut deferred = Vec::new();

    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
        for (slot, notes) in bus.notes.iter_mut().enumerate() {
            if notes.is_empty() {
                continue;
            }

            let Some(port) = bus.outputs.get(slot).map(|o| o.port) else {
                continue;
            };

            deferred.push((slot, port, core::mem::take(notes)));
        }
    }

    mixer.midi_pending.extend(deferred);

    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
        bus.inserts.clear();
    }

    mixer.buses.swap_remove(bus_id.index());

    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
        mixer.to_bus.insert(bus.id, bus_id);
    }
}

/// Put one chain of plugins into whatever hosts it.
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
}

/// Apply what solo means on this desk.
pub(crate) fn apply_solo(mixer: &mut Processor, config: &api::SoloConfig) {
    mixer.solo.insertion = config.insertion;
    mixer.solo.level = dsp::from_db(config.level_db);
    mixer.solo.sum = config.sum;
    mixer.solo.duck = dsp::from_db(config.duck_db);
}

/// Tell every strip and every bus which DCAs are riding it, again.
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

        note_heard(feedback, shared, data);
    });

    // A bus is only ever written down. Nothing reads one in a controller's
    // vocabulary, so there is no mapping to move and no motor to tell.
    mixer.drain_bus_traffic(&mut |bus, data| {
        shared.note_bus_midi(bus, data);
    });
}

/// **Play everything the piano roll has pressed since the last pass**, where
/// each of those lanes plays back.
///
/// Kept apart from [`deliver_controllers`] because it is the other direction: a
/// controller is something the desk heard and has to act on, an audition is
/// something a person asked for and the desk has to play. What resolves the
/// destination is `Playbacks::audition`, which is where a lane's feed is
/// already known.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has anywhere to play a pitch")
)]
pub(crate) fn deliver_auditions(mixer: &mut Processor, shared: &SharedState<'_>) {
    let mut queued = Vec::new();

    shared.take_auditions(&mut queued);

    for auditioned in queued {
        match auditioned {
            Auditioned::Note {
                owner,
                track,
                note,
                velocity,
            } => {
                // Offered to both halves, because a pressed key is one gesture
                // that two things are true of: it sounds where the lane plays
                // back, and it is recorded if the lane is capturing. Neither
                // reads the other, and the arm that decides the second is the
                // one every other capture is held to.
                mixer.captures.audition(track, note, velocity);
                mixer.playbacks.audition(owner, track, note, velocity);
            }
            Auditioned::Gone { owner } => mixer.playbacks.release_auditions(owner),
        }
    }
}

/// What each mapping's control was last reported to its controller as.
#[derive(Default)]
pub(crate) struct Feedback {
    pub(crate) told_here: Vec<(api::ControllerId, Vec<u8>)>,
    told: HashMap<api::MidiBindingId, i32>,
    scribbled: HashMap<(api::ControllerId, u8), String>,
    metered: HashMap<(api::ControllerId, u8), u8>,
    timecoded: HashMap<api::ControllerId, Vec<u8>>,
    scratch: Vec<u8>,
}

/// Tell every controller with motors where the controls it drives are.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has a port to speak on")
)]
pub(crate) fn deliver_feedback(
    feedback: &mut Feedback,
    mixer: &mut Processor,
    shared: &SharedState<'_>,
) {
    let mouths = shared
        .controllers()
        .into_iter()
        .map(|(id, _)| (id, shared.controller_mouths(id)))
        .collect::<HashMap<_, _>>();

    shared.take_told(&mut feedback.told_here);

    for (controller, message) in feedback.told_here.drain(..) {
        for (mouth, _) in shared.controller_mouths(controller) {
            mixer.tell(mouth, &message);
        }
    }

    let driven = shared.driven_here();

    if mouths.is_empty() && driven.is_empty() {
        return;
    }

    let mut live = HashSet::new();
    let mut strips = HashMap::new();

    for (id, mapping) in shared.midi_mappings() {
        let value = match mapping.mode {
            api::MidiMode::Absolute | api::MidiMode::Toggle | api::MidiMode::Momentary => {
                let Some((position, (min, max))) = shared.control_position(mapping.control) else {
                    continue;
                };

                scaled(position, min, max, full(&mapping.trigger))
            }
            api::MidiMode::RelativeTwos
            | api::MidiMode::RelativeSigned
            | api::MidiMode::RelativeOffset => continue,
        };

        live.insert(id);

        if let Some(mcu) = mapping.trigger.mcu()
            && mcu.kind == api::McuKind::Fader
            && mcu.strip < api::mcu::STRIPS
            && let api::ControlAddress::Strip { strip, .. } = mapping.control
        {
            strips.insert((mapping.controller, mcu.strip), strip.target());
        }

        if feedback.told.get(&id) == Some(&value) {
            continue;
        }

        let Some(message) = message(&mapping.trigger, value) else {
            continue;
        };

        let wanted = match mapping.trigger.mcu().is_some() {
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

        if !sent && driven.contains(&mapping.controller) {
            shared.tell_shared(mapping.controller, &message);
            sent = true;
        }

        if sent {
            feedback.told.insert(id, value);
        }
    }

    feedback.told.retain(|id, _| live.contains(id));

    displays(feedback, mixer, shared, &mouths, strips);
    readout(feedback, mixer, &mouths);
}

/// Write what each strip is, and what it is reading, on the controllers that can
/// show it.
fn displays(
    feedback: &mut Feedback,
    mixer: &mut Processor,
    shared: &SharedState<'_>,
    mouths: &HashMap<api::ControllerId, Vec<(ApiPortId, api::MidiProtocol)>>,
    strips: HashMap<(api::ControllerId, u8), api::ControlTarget>,
) {
    for (&controller, ports) in mouths {
        if !ports
            .iter()
            .any(|&(_, protocol)| protocol == api::MidiProtocol::Mcu)
        {
            continue;
        }

        for strip in 0..api::mcu::STRIPS {
            let key = (controller, strip);
            let target = strips.get(&key).copied();

            let name = target
                .and_then(|target| shared.control_name(target))
                .unwrap_or_default();

            if feedback.scribbled.get(&key).map(String::as_str) != Some(name.as_str()) {
                feedback.scratch.clear();

                api::mcu_display::scribble(
                    &mut feedback.scratch,
                    api::mcu_display::McuDevice::MACKIE_CONTROL,
                    strip,
                    api::mcu_display::Row::Top,
                    &name,
                );

                if tell_all(mixer, ports, &feedback.scratch) {
                    feedback.scribbled.insert(key, name);
                }
            }

            let lit = target
                .and_then(|target| shared.control_meter(target))
                .map(|levels| segment(levels.left.max(levels.right)))
                .unwrap_or(0);

            if feedback.metered.get(&key) == Some(&lit) {
                continue;
            }

            let Some(message) = api::mcu_display::meter(strip, api::mcu_display::Meter::Level(lit))
            else {
                continue;
            };

            if tell_all(mixer, ports, &message) {
                feedback.metered.insert(key, lit);
            }
        }
    }

    feedback
        .scribbled
        .retain(|(controller, _), _| mouths.contains_key(controller));
    feedback
        .metered
        .retain(|(controller, _), _| mouths.contains_key(controller));
    feedback
        .timecoded
        .retain(|controller, _| mouths.contains_key(controller));
}

/// Write where the playhead is on the readout, a digit at a time.
fn readout(
    feedback: &mut Feedback,
    mixer: &mut Processor,
    mouths: &HashMap<api::ControllerId, Vec<(ApiPortId, api::MidiProtocol)>>,
) {
    if mixer.graph_rate == 0 {
        return;
    }

    let seconds = mixer.position as f64 / f64::from(mixer.graph_rate);

    let whole = seconds as u64;
    let hundredths = ((seconds - whole as f64) * 100.0) as u64;

    let text = format!(
        "{:02}:{:02}:{:02}.{:02}",
        whole / 3600,
        (whole / 60) % 60,
        whole % 60,
        hundredths
    );

    feedback.scratch.clear();
    api::mcu_display::timecode(&mut feedback.scratch, &text);

    for (&controller, ports) in mouths {
        if !ports
            .iter()
            .any(|&(_, protocol)| protocol == api::MidiProtocol::Mcu)
        {
            continue;
        }

        let last = feedback.timecoded.entry(controller).or_default();
        let mut sent = false;

        for (index, digit) in feedback.scratch.as_chunks::<3>().0.iter().enumerate() {
            let at = index * 3;

            if last.len() == feedback.scratch.len() && last[at..at + 3] == *digit {
                continue;
            }

            sent |= tell_all(mixer, ports, digit);
        }

        if sent || last.is_empty() {
            last.clear();
            last.extend_from_slice(&feedback.scratch);
        }
    }
}

/// Say one thing on every MCU connection a controller is told through, answering
/// whether any of them took it.
fn tell_all(
    mixer: &mut Processor,
    ports: &[(ApiPortId, api::MidiProtocol)],
    message: &[u8],
) -> bool {
    let mut sent = false;

    for &(mouth, protocol) in ports {
        if protocol != api::MidiProtocol::Mcu {
            continue;
        }

        sent |= mixer.tell(mouth, message);
    }

    sent
}

/// Which segment of a twelve-segment ladder a linear level lights.
fn segment(level: f32) -> u8 {
    /// Where the ladder bottoms out.
    const FLOOR_DB: f32 = -60.0;

    let db = dsp::to_db(level);

    if db <= FLOOR_DB {
        return 0;
    }

    let of_full = (db - FLOOR_DB) / -FLOOR_DB;
    let lit = (of_full * f32::from(api::mcu_display::Meter::SEGMENTS)).round();

    lit.clamp(0.0, f32::from(api::mcu_display::Meter::SEGMENTS)) as u8
}

/// What was said to a controller, so the next pass knows whether to say it again.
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
/// everything but an MCU fader.
fn full(trigger: &api::Trigger) -> i32 {
    trigger
        .mcu
        .map(|mcu| mcu.carries())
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
fn message(trigger: &api::Trigger, value: i32) -> Option<[u8; 3]> {
    if let Some(mcu) = trigger.mcu() {
        return mcu.feedback(value);
    }

    let status = if trigger.note { 0x90 } else { 0xb0 };
    let value = value.clamp(0, api::midi_binding::MIDI_MAX) as u8;

    Some([status | (trigger.channel & 0x0f), trigger.controller, value])
}

/// Everything that has to be true again once a pass has finished changing things.
pub(crate) fn settle(mixer: &mut Processor, client: &SharedClient) {
    mixer.refresh_feeds();

    mixer.sync_analyzer_requests();

    if mixer.graph_rate != 0 {
        drop(mixer.spectrum.config(mixer.graph_rate));
    }

    publish_carries(mixer, client);
}

/// Tell clients what the mixer worked out about which channels carry what.
///
/// **Between cycles, like everything else here that reads the model.** A format
/// negotiated while nothing is being reconciled moves the answer too, so a
/// backend calls this after draining its stream as well as at the end of a
/// pass; both are cheap when nothing moved, because `refresh_feeds` writes down
/// only what changed.
pub(crate) fn publish_carries(mixer: &mut Processor, client: &SharedClient) {
    if !mixer.carries_changed.is_empty() {
        client.shared().set_bus_carries(&mixer.carries_changed);
        mixer.carries_changed.clear();
    }

    if !mixer.port_carries_changed.is_empty() {
        client
            .shared()
            .set_port_carries(&mixer.port_carries_changed);
        mixer.port_carries_changed.clear();
    }
}

/// Scratch the track pass reuses, so a desk full of takes does not allocate
/// four vectors every time anything moves.
#[derive(Default)]
pub(crate) struct TrackScratch {
    pub(crate) read: Vec<TrackHandles>,
    pub(crate) captures: Vec<crate::mixer::WantedCapture>,
    pub(crate) playbacks: Vec<crate::mixer::WantedPlayback>,
    pub(crate) live: HashSet<TrackId>,
}

/// **Which halves of a lane are provisioned to record**, given what the target
/// offers, what it is actually carrying, and what the lane was told to take.
///
/// The three are different questions and capture answers to all of them. A bus
/// **offers** both kinds whatever it was made as, deliberately: it holds
/// samples and messages side by side and a source of either may arrive later,
/// which is why `TrackTarget::offers` is unconditional and why narrowing it
/// would be the wrong fix. But provisioning off the offer alone writes the half
/// that got nothing - a lane on an audio-only bus wrote a `.lmid`, a recording
/// row and a snippet spanning the whole pass holding no messages, and on a
/// notes-only bus a WAV of gap-padded silence, once per pass and never reaped
/// because a snippet names it.
///
/// So the offer is intersected with what the desk says the target **carries**,
/// which `refresh_feeds` has already worked out. `refresh_tracks` runs on every
/// reconcile. Publishing changed bus Carries wakes another pass when a lane
/// taps that bus, so a late source provisions capture without another edit.
fn captured(wants: api::TrackCapture, offers: (bool, bool), carries: api::Carries) -> (bool, bool) {
    let (audio, notes) = offers;
    wants.on(audio && carries.audio, notes && carries.events)
}

pub(crate) fn refresh_tracks(
    scratch: &mut TrackScratch,
    mixer: &mut Processor,
    client: &SharedClient,
    _strip: impl Fn(ApiPortId) -> Option<(usize, Direction)>,
) {
    let shared = client.shared();

    let rate = mixer.graph_rate;

    if rate == 0 {
        return;
    }

    let exchange = shared.exchange().clone();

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

    {
        let tracks = shared.tracks().lock();

        read.extend(tracks.values().filter_map(|t| {
            let feeds = t.feeds()?;

            Some((
                t.id,
                t.target,
                t.insertion,
                t.channels,
                feeds,
                t.capture,
                t.audio_layout,
                t.fold,
                t.control.clone(),
                t.arrangement.clone(),
            ))
        }));
    }

    for &(
        id,
        target,
        insertion,
        channels_map,
        feeds,
        wants,
        layout,
        fold,
        ref control,
        ref arrangement,
    ) in read.iter()
    {
        live.insert(id);

        let (feed_target, feed_insertion) = feeds;
        let held = exchange.formats(id);

        let capture = layout.channels();
        let playback = layout.channels();

        // What a strip carries is read off its configuration rather than off a
        // negotiated channel format, because a lane is provisioned before
        // anything is linked to the port it names.
        let offered = |t: api::TrackTarget| {
            t.offers(|id| {
                shared
                    .ports()
                    .lock()
                    .get(&id)
                    .map(|p| Carries::configured(p.kind, p.midi_enabled))
            })
        };

        let carried = |t: api::TrackTarget| match t {
            api::TrackTarget::Bus { id } => shared
                .buses()
                .lock()
                .get(&id)
                .map(|b| api::Carries {
                    audio: b.carries.audio,
                    events: b.carries.events,
                })
                // Not `Carries::default()`, which is the audio seed a strip
                // starts at. A bus that is not there carries nothing.
                .unwrap_or(api::Carries {
                    audio: false,
                    events: false,
                }),
            api::TrackTarget::Port { .. } => {
                let (audio, events) = offered(t);
                api::Carries { audio, events }
            }
        };

        let (capture_audio, capture_notes) = match target {
            Some(t) => {
                let (audio, notes) = offered(t);
                captured(wants, (audio, notes), carried(t))
            }
            None => (false, false),
        };

        let (feed_audio, playback_notes) = offered(feed_target);
        let playback_audio = playback != 0 && feed_audio;

        let formats = crate::tracks::Formats {
            capture: crate::tracks::Format {
                rate,
                audio: capture_audio && capture != 0,
                notes: capture_notes,
                channels: capture,
            },
            playback: crate::tracks::Format {
                rate,
                audio: playback_audio,
                notes: playback_notes,
                channels: playback,
            },
        };

        if held != Some(formats) {
            exchange.provision(id, formats);
        }

        let ends = exchange.claim_audio(id);

        if let Some(target) = target {
            captures.push(crate::mixer::WantedCapture {
                id,
                target,
                insertion,
                channels: channels_map,
                width: usize::from(capture),
                fold,
                audio: capture_audio && capture != 0,
                notes: capture_notes,
                control: control.clone(),
                ring: ends.capture,
                events: ends.capture_events,
            });
        }

        playbacks.push(crate::mixer::WantedPlayback {
            id,
            target: feed_target,
            insertion: feed_insertion,
            channels: channels_map,
            audio: playback_audio,
            notes: playback_notes,
            control: control.clone(),
            arrangement: arrangement.clone(),
            width: usize::from(formats.playback.channels),
            fold,
            ring: ends.playback,
            events: ends.playback_events,
        });
    }

    exchange.retain(live);

    mixer.captures.want(captures.drain(..));
    mixer.playbacks.want(playbacks.drain(..));
}

/// Change one setting of one plugin, wherever its chain is hosted.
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
pub(crate) fn publish_timings(mixer: &mut Processor, client: &SharedClient) {
    if !mixer.publish_timings {
        return;
    }

    mixer.publish_timings = false;
    client.shared().update_timings(summarize_timings(mixer));
}

/// Reduce the window the mixer has been collecting to the fixed-size reading
/// that is published.
pub(crate) fn summarize_timings(mixer: &Processor) -> crate::shared::Timings {
    let timings = &mixer.timings;

    let mut update = crate::shared::Timings {
        sum: 0,
        sum_squares: 0,
        count: timings.len() as u64,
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
        update.sum_squares = update.sum_squares.saturating_add(s.saturating_mul(s));
        update.min = update.min.min(s);
        update.max = update.max.max(s);
    }

    update
}

/// Forget a strip that has gone, and everything routed to or from it.
///
/// **Whatever it left sounding leaves with it, on both sides.** A source that
/// goes hands its destinations' trackers to `midi_pending`, and so does a
/// destination that goes: the notes were started on a receiver, and the only
/// place that can still say who that receiver is, is here. Wiping them where
/// the route is wiped destroys the record with no chance of finishing it, and a
/// tracker left behind is worse - the slot is recycled at once, and the next
/// strip to take it inherits a belief about notes it never played.
pub(crate) fn remove_port(mixer: &mut Processor, slot: usize, direction: Direction) {
    detach_port(mixer, slot, direction, false);
}

/// Disconnect producers while the original MIDI transport finishes its debt.
pub(crate) fn retire_output(mixer: &mut Processor, slot: usize) {
    detach_port(mixer, slot, Direction::Output, true);
    if let Some(output) = mixer.outputs.get_mut(slot) {
        output.retiring = true;
        output.fed = false;
        output.monitor = false;
        output.dynamics = Default::default();
    }
}

fn detach_port(mixer: &mut Processor, slot: usize, direction: Direction, retiring: bool) {
    match direction {
        Direction::Input => {
            if let Some(d) = mixer.inputs.get_mut(slot) {
                let mut deferred = Vec::new();

                for (to, direct) in d.outputs.iter_mut().enumerate() {
                    if direct.routed && !direct.notes.is_empty() {
                        deferred.push((to, direct.port, core::mem::take(&mut direct.notes)));
                    }
                }

                mixer.midi_pending.extend(deferred);
            }

            if let Some(d) = mixer.inputs.get_mut(slot) {
                d.clear();
            }
        }
        Direction::Output => {
            if !retiring && let Some(d) = mixer.outputs.get_mut(slot) {
                d.clear();
            }
        }
    }

    if direction == Direction::Output {
        let mut deferred = Vec::new();

        for input in &mut mixer.inputs {
            if let Some(direct) = input.outputs.get_mut(slot) {
                if direct.routed && !direct.notes.is_empty() {
                    deferred.push((slot, direct.port, core::mem::take(&mut direct.notes)));
                }

                *direct = crate::mixer::DirectOutMix::default();
                input.rebuild_direct();
            }
        }

        mixer.midi_pending.extend(deferred);
    }

    for bus in &mut mixer.buses {
        match direction {
            Direction::Input => {
                if let Some(link) = bus.inputs.get_mut(slot) {
                    // What the link was holding outlives the link. Wiping it
                    // outright destroys the only record that those notes were
                    // ever started, and `BusData::merge_sources` finds a
                    // disabled link still holding and releases it into the
                    // merge - which is where a chain on this bus is listening.
                    *link = crate::mixer::BusInputMix {
                        notes: core::mem::take(&mut link.notes),
                        ..crate::mixer::BusInputMix::default()
                    };
                }
            }
            Direction::Output => {
                if let Some(dest) = bus.outputs.get_mut(slot) {
                    let port = dest.port;

                    *dest = crate::mixer::BusOutputMix::default();

                    if let Some(notes) = bus.notes.get_mut(slot).filter(|n| !n.is_empty()) {
                        mixer
                            .midi_pending
                            .push((slot, port, core::mem::take(notes)));
                    }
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
    const WINDOW: usize = 800;

    /// Marking, unlinking, retiring or removing one output as a monitor never
    /// touches what an unrelated, never-monitor output publishes.
    #[test]
    fn changing_another_outputs_monitor_status_never_touches_an_unrelated_output() {
        use crate::mixer::testing::Target;
        let mut rig = Rig::builder()
            .duration(64)
            .input(Kind::Mono)
            .output(Kind::Mono)
            .output(Kind::Mono)
            .midi_output()
            .direct(0, 0)
            .build();
        rig.feed(0, &[0.25; 64]);
        rig.set_solo(Target::Input(0), 1.0, true);
        let midi_slot = rig
            .mixer
            .output_channels
            .get(crate::mixer::PortIndex::new(rig.output_port(2, 0) as u32))
            .unwrap()
            .0;
        let monitor_slot = rig
            .mixer
            .output_channels
            .get(crate::mixer::PortIndex::new(rig.output_port(1, 0) as u32))
            .unwrap()
            .0;
        rig.mixer.outputs[midi_slot].monitor = true;
        super::apply_solo(&mut rig.mixer, &api::SoloConfig::default());
        rig.cycle()
            .expect("a MIDI-only monitor flag beside plain audio");
        assert_eq!(rig.published(0, 0), &[0.25; 64]);

        rig.mixer.outputs[monitor_slot].monitor = true;
        rig.unlink(1);
        super::apply_solo(&mut rig.mixer, &api::SoloConfig::default());
        rig.cycle()
            .expect("a disconnected audio monitor beside an unrelated output");
        assert_eq!(rig.published(0, 0), &[0.25; 64]);

        super::retire_output(&mut rig.mixer, monitor_slot);
        super::apply_solo(&mut rig.mixer, &api::SoloConfig::default());
        rig.cycle()
            .expect("retiring the monitor leaves the other output alone");
        assert_eq!(rig.published(0, 0), &[0.25; 64]);
        super::remove_port(&mut rig.mixer, monitor_slot, api::Direction::Output);
        super::apply_solo(&mut rig.mixer, &api::SoloConfig::default());
        rig.cycle()
            .expect("removing the monitor leaves the other output alone");
        assert_eq!(rig.published(0, 0), &[0.25; 64]);
    }

    #[test]
    fn watched_bus_publication_cannot_evict_device_history_or_revive_a_removed_bus() {
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let bus = *state.buses().lock().keys().next().expect("default bus");
        let (_, device) =
            crate::shared::midi_testing::deaf_controller(&state, api::MidiProtocol::Raw);
        state.on_midi_message(device, &[0xb0, 7, 64]);
        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .bus(Kind::Mono)
            .route(0, 0)
            .build();
        rig.mixer.buses[0].id = bus;
        rig.mixer.watch_buses(&[bus]);
        let mut feedback = super::Feedback::default();
        let clock: &[u8] = &[0xf8];
        rig.feed_midi(0, &vec![(0, clock); 1024]);
        for _ in 0..3 {
            rig.cycle().expect("bus event merge");
            super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
        }
        let answer = state.midi_monitor(0);
        assert!(answer.missed);
        assert_eq!(answer.events.first().map(|event| event.port), Some(device));
        assert_eq!(answer.events.len(), 2001);
        let bus_source = answer
            .sources
            .iter()
            .find(|source| source.subject == api::MidiSubject::Bus { id: bus })
            .unwrap();
        assert_eq!(bus_source.count, 3072);
        super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
        assert_eq!(
            state.midi_monitor(0).next,
            answer.next,
            "one cycle was published twice"
        );
        state.remove_bus(bus);
        // The old backend watch can outlive the authoritative removal until
        // its next reconcile; that delayed publication must be rejected.
        rig.cycle().expect("old backend snapshot");
        super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
        let retired = state.midi_monitor(answer.next - 1);
        assert!(retired.events.is_empty());
        assert!(!retired.missed);
        assert_eq!(retired.next, answer.next);
        assert_eq!(retired.sources.len(), 1);
        assert_eq!(state.midi_monitor(0).events.len(), 1);
    }

    #[test]
    fn recreated_midi_suffixes_do_not_inherit_an_earlier_panic() {
        use crate::mixer::PortIndex;
        use api::{Direction, PortId};

        fn configure(rig: &mut Rig, kind: Kind, midi: bool) {
            let shared = crate::shared::Shared::from_config(
                &crate::config::Config::new(),
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .expect("desk");
            let state = shared.shared();
            let id = rig.mixer.outputs[0].id;
            state.add_port_with_id(id, Direction::Output, midi);
            state.set_port_kind(id, kind);
            let ports = state.ports().lock();
            let port = &ports[&id];
            let channels = (0..kind.channels() + usize::from(midi))
                .map(|channel| Some(PortIndex::new(channel as u32)))
                .collect::<Vec<_>>();
            rig.mixer.output_channels.slots.clear();
            super::attach_port(
                &mut rig.mixer,
                &state,
                &mut Vec::new(),
                id,
                port,
                0,
                Direction::Output,
                &channels,
                false,
            );
        }

        for width_change in [false, true] {
            let mut rig = Rig::builder()
                .duration(64)
                .mixed_output(Kind::Stereo)
                .build();
            rig.transport.set_availability(2, Availability::Busy);
            rig.mixer.arm_midi_panic();
            rig.cycle().expect("old suffix is inactive");
            if width_change {
                configure(&mut rig, Kind::Mono, true);
            } else {
                configure(&mut rig, Kind::Stereo, false);
            }
            // The original shape can return before the next processing cycle.
            configure(&mut rig, Kind::Stereo, true);
            rig.transport.set_availability(2, Availability::Ready);
            rig.cycle().expect("new suffix takes the old index");
            assert!(rig.published_midi(0).is_empty());
            rig.mixer.arm_midi_panic();
            rig.cycle().expect("new request for new endpoint");
            assert_eq!(rig.published_midi(0).len(), 64);
            assert_eq!(rig.published_midi(0).last(), Some(&(0, vec![0xbf, 120, 0])));

            // A different identity must remain clear even if an allocator
            // reuses a slot without calling its old transport's clear method.
            rig.transport.set_availability(2, Availability::Busy);
            rig.mixer.arm_midi_panic();
            rig.mixer.outputs[0].id = PortId::new(99_999);
            rig.transport.set_availability(2, Availability::Ready);
            rig.cycle().expect("replacement identity");
            assert!(rig.published_midi(0).is_empty());
        }
    }

    #[test]
    fn a_new_mixed_port_publishes_only_what_is_connected() {
        use crate::mixer::{Format, PortIndex, Processor};
        use api::{Carries, Direction};

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("desk");
        let client = shared.notify_client();
        let state = shared.shared();
        let id = state.add_port(Direction::Input, Kind::Mono, true);
        let mut mixer = Processor::new();

        {
            let ports = state.ports().lock();
            let port = ports.get(&id).expect("mixed port");
            assert_eq!(
                port.carries,
                Carries {
                    audio: true,
                    events: true
                }
            );
            super::attach_port(
                &mut mixer,
                &state,
                &mut Vec::new(),
                id,
                port,
                0,
                Direction::Input,
                &[Some(PortIndex::new(0)), Some(PortIndex::new(1))],
                true,
            );
        }

        mixer.inputs[0].connected = Carries {
            audio: true,
            events: false,
        };
        mixer.set_format(
            Direction::Input,
            PortIndex::new(0),
            Some(Format::Audio { rate: 48_000 }),
        );
        super::publish_carries(&mut mixer, &client);
        assert_eq!(
            state.ports().lock().get(&id).expect("port").carries,
            Carries {
                audio: true,
                events: false
            }
        );
    }

    #[test]
    fn output_negotiation_publishes_carries_before_the_next_cycle() {
        use crate::mixer::testing::Rig;
        use crate::mixer::{Format, PortIndex};
        use api::{Carries, Direction};

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("desk");
        let client = shared.notify_client();
        let state = shared.shared();
        let id = state.add_port(Direction::Output, Kind::Mono, true);
        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Mono)
            .output(Kind::Mono)
            .direct(0, 0)
            .build();
        rig.mixer.outputs[0].id = id;
        rig.mixer.port_carries_changed.clear();
        let output = PortIndex::new(rig.output_port(0, 0) as u32);

        for (format, expected) in [
            (
                Some(Format::Midi),
                Carries {
                    audio: false,
                    events: true,
                },
            ),
            (
                Some(Format::Audio { rate: 48_000 }),
                Carries {
                    audio: true,
                    events: false,
                },
            ),
        ] {
            // This is the entry point used by a negotiated transport format,
            // with no route mutation or backend settle to refresh its answer.
            rig.mixer.set_format(Direction::Output, output, format);
            assert_eq!(rig.mixer.port_carries_changed, [(id, expected)]);
            super::publish_carries(&mut rig.mixer, &client);
            assert_eq!(state.ports().lock()[&id].carries, expected);
            assert!(rig.mixer.port_carries_changed.is_empty());

            rig.feed(0, &[0.25; 64]);
            rig.feed_midi(0, &[(4, &[0x90, 60, 100]), (32, &[0x80, 60, 0])]);
            rig.cycle().expect("negotiated output cycle");
            if expected.events {
                assert_eq!(
                    rig.transport.published_events(0),
                    [(4, vec![0x90, 60, 100]), (32, vec![0x80, 60, 0]),]
                );
                rig.mixer.set_format(Direction::Output, output, None);
                assert!(rig.mixer.port_carries_changed.is_empty());
                rig.feed_midi(0, &[]);
                rig.cycle().expect("MIDI survives temporary format removal");
                assert!(rig.transport.published_events(0).is_empty());
            } else {
                assert_eq!(rig.published(0, 0), &[0.25; 64]);
                assert!(rig.transport.published_events(0).is_empty());
            }

            rig.mixer.set_format(Direction::Output, output, format);
            assert!(
                rig.mixer.port_carries_changed.is_empty(),
                "unchanged negotiation"
            );
        }
    }

    // Exercise authoritative provisioning as well as delivery to the tapped synth.
    #[test]
    fn a_playback_track_with_no_explicit_feed_reaches_the_synth_it_taps() {
        use api::{Direction, Kind, PluginKind, TrackTarget};

        use crate::mixer::MIDI_1_0;
        use crate::mixer::testing::{Rig, Target};

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("desk");
        let client = shared.notify_client();
        let state = shared.shared();

        let port_id = state.add_port(Direction::Input, Kind::Mono, true);

        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Mono)
            .bus(Kind::Mono)
            .output(Kind::Mono)
            .route(0, 0)
            .send(0, 0)
            .builtin(
                Target::Input(0),
                api::Insertion::PreFader,
                PluginKind::Synth,
            )
            .build();

        rig.mixer.inputs[0].id = port_id;
        rig.mixer.graph_rate = 48_000;
        rig.connected(0, false, false);

        let track_id = state
            .add_track(
                Some(TrackTarget::Port { id: port_id }),
                api::Insertion::PreFader,
            )
            .expect("the track taps a port that exists");

        let mut scratch = super::TrackScratch::default();
        super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, |id| {
            (id == port_id).then_some((0, Direction::Input))
        });

        let (_formats, mut disk) = shared.exchange().claim_disk(track_id);
        let mut events = disk
            .playback_events
            .take()
            .expect("a MIDI-carrying lane claims a playback events end");

        assert!(events.write(0, MIDI_1_0, &[0x90, 60, 100]));

        rig.set_transport(true, false);

        for _ in 0..8 {
            rig.cycle().expect("sounding cycle");
        }

        let loudest = rig
            .published(0, 0)
            .iter()
            .fold(0.0f32, |peak, &s| peak.max(s.abs()));

        assert!(
            loudest > 0.0,
            "a MIDI take played into a track with no explicit feed never reached \
             the synth on the channel it taps"
        );
    }

    #[test]
    fn track_feed_policy_and_destination_changes_reach_the_live_mixer() {
        use crate::mixer::testing::Rig;
        use api::{Direction, Fold, Kind, TrackAudioLayout, TrackTarget};
        for layout in [TrackAudioLayout::Mono, TrackAudioLayout::Stereo] {
            let shared = crate::shared::Shared::from_config(
                &crate::config::Config::new(),
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .unwrap();
            let client = shared.notify_client();
            let state = shared.shared();
            let mono = state.add_port(Direction::Input, Kind::Mono, true);
            let stereo = state.add_port(Direction::Input, Kind::Stereo, true);
            let mut rig = Rig::builder()
                .duration(64)
                .mixed_input(Kind::Mono)
                .mixed_input(Kind::Stereo)
                .mixed_output(Kind::Mono)
                .mixed_output(Kind::Stereo)
                .direct(0, 0)
                .direct(1, 1)
                .build();
            rig.mixer.inputs[0].id = mono;
            // Mono audio plus MIDI occupies two transport slots.
            rig.mixer.inputs[2].id = stereo;
            rig.mixer.graph_rate = 48_000;
            let id = state
                .add_track(
                    Some(TrackTarget::Port { id: mono }),
                    api::Insertion::PreFader,
                )
                .unwrap();
            state.set_track_config(
                id,
                api::ConfigField::AudioLayout.key(),
                api::Value::i64(layout.to_stored()),
            );
            let mut scratch = super::TrackScratch::default();
            let strip = |port| {
                if port == mono {
                    Some((0, Direction::Input))
                } else if port == stereo {
                    Some((2, Direction::Input))
                } else {
                    None
                }
            };
            super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
            let (_, mut disk) = state.exchange().claim_disk(id);
            let mut samples = disk.playback.take().unwrap();
            let mut notes = disk.playback_events.take().unwrap();
            rig.set_transport(true, false);
            let (matching, other) = if layout == TrackAudioLayout::Mono {
                (mono, stereo)
            } else {
                (stereo, mono)
            };
            for (step, (destination, fold)) in [
                (other, Fold::Refuse),
                (other, Fold::Natural),
                (matching, Fold::Refuse),
                (other, Fold::Refuse),
                (other, Fold::Natural),
            ]
            .into_iter()
            .enumerate()
            {
                state.set_track_fold(id, fold);
                state.set_track_feed(
                    id,
                    Some(api::TrackFeed {
                        target: TrackTarget::Port { id: destination },
                        insertion: api::Insertion::PreFader,
                    }),
                );
                super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
                rig.mixer.refresh_feeds();
                let (formats, ends) = state.exchange().claim_disk(id);
                assert_eq!(formats.unwrap().playback.channels, layout.channels());
                assert!(ends.playback.is_none());
                assert!(ends.playback_events.is_none());
                let left = [0.25; 64];
                let right = [0.75; 64];
                let channels: Vec<&[f32]> = if layout == TrackAudioLayout::Mono {
                    vec![&left]
                } else {
                    vec![&left, &right]
                };
                assert!(samples.write(&channels, 64));
                let key = 60 + step as u8;
                assert!(notes.write(0, crate::mixer::MIDI_1_0, &[0x90, key, 96]));
                rig.cycle().unwrap();
                let output = usize::from(destination == stereo);
                let expected = if destination != matching && fold == Fold::Refuse {
                    0.0
                } else if destination == mono && layout == TrackAudioLayout::Stereo {
                    1.0
                } else {
                    0.25
                };
                assert_eq!(
                    rig.published(output, 0),
                    &[expected; 64],
                    "{layout:?}, {destination:?}, {fold:?}"
                );
                assert_eq!(rig.published(1 - output, 0), &[0.0; 64]);
                assert!(
                    rig.published_midi(output)
                        .iter()
                        .any(|(_, bytes)| bytes == &[0x90, key, 96]),
                    "step {step}: {layout:?}, {destination:?}, {fold:?}: {:?}",
                    rig.published_midi(output)
                );
            }
        }
    }

    #[test]
    fn track_layout_changes_reprovision_audio_and_keep_midi_rings_independent() {
        use crate::mixer::testing::Rig;
        use api::{Direction, Kind, TrackAudioLayout, TrackTarget};
        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let client = shared.notify_client();
        let state = shared.shared();
        let port = state.add_port(Direction::Input, Kind::Mono, true);
        let feed = state.add_port(Direction::Input, Kind::Stereo, true);
        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Mono)
            .mixed_input(Kind::Stereo)
            .mixed_output(Kind::Stereo)
            .direct(0, 0)
            .direct(1, 0)
            .build();
        rig.mixer.inputs[0].id = port;
        rig.mixer.inputs[1].id = feed;
        rig.mixer.graph_rate = 48_000;
        let id = state
            .add_track(
                Some(TrackTarget::Port { id: port }),
                api::Insertion::PreFader,
            )
            .unwrap();
        let mut scratch = super::TrackScratch::default();
        let strip = |id| {
            if id == port {
                Some((0, Direction::Input))
            } else if id == feed {
                Some((1, Direction::Input))
            } else {
                None
            }
        };
        super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
        let (_, mut disk) = shared.exchange().claim_disk(id);
        let mut midi = disk.playback_events.take().unwrap();
        for playing in [false, true] {
            rig.set_transport(playing, false);
            for layout in [
                TrackAudioLayout::None,
                TrackAudioLayout::Mono,
                TrackAudioLayout::Stereo,
            ] {
                state.set_track_config(
                    id,
                    api::ConfigField::AudioLayout.key(),
                    api::Value::i64(layout.to_stored()),
                );
                super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
                let formats = shared.exchange().formats(id).unwrap();
                assert_eq!(formats.capture.channels, layout.channels());
                assert_eq!(formats.capture.audio, layout != TrackAudioLayout::None);
                assert_eq!(formats.playback.channels, layout.channels());
                assert_eq!(formats.playback.audio, layout != TrackAudioLayout::None);
                assert!(formats.playback.notes);
                let (_, ends) = shared.exchange().claim_disk(id);
                assert_eq!(ends.capture.is_some(), layout != TrackAudioLayout::None);
                assert!(ends.capture_events.is_none());
                assert!(ends.playback_events.is_none());
                assert_eq!(ends.playback.is_some(), layout != TrackAudioLayout::None);
                rig.cycle().unwrap();
                if playing {
                    assert!(midi.write(0, crate::mixer::MIDI_1_0, &[0x90, 60, 100]));
                    rig.cycle().unwrap();
                    assert!(
                        rig.published_midi(0)
                            .iter()
                            .any(|(_, bytes)| bytes == &[0x90, 60, 100])
                    );
                }
            }
        }
        state.set_track_feed(
            id,
            Some(api::TrackFeed {
                target: TrackTarget::Port { id: feed },
                insertion: api::Insertion::PreFader,
            }),
        );
        super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
        assert_eq!(shared.exchange().formats(id).unwrap().playback.channels, 2);
        state.set_track_config(id, api::ConfigField::AudioLayout.key(), api::Value::i64(1));
        super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
        assert_eq!(shared.exchange().formats(id).unwrap().playback.channels, 1);
        state.set_track_feed(id, None);
        super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, strip);
        assert_eq!(shared.exchange().formats(id).unwrap().playback.channels, 1);
    }

    #[test]
    fn a_track_on_a_midi_only_channel_still_gets_provisioned() {
        use api::{Direction, Kind, TrackTarget};

        use crate::mixer::testing::Rig;

        let shared = crate::shared::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .expect("desk");
        let client = shared.notify_client();
        let state = shared.shared();

        let port_id = state.add_port(Direction::Input, Kind::None, true);

        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_output()
            .direct(0, 0)
            .build();

        rig.mixer.inputs[0].id = port_id;
        rig.mixer.graph_rate = 48_000;

        let track_id = state
            .add_track(
                Some(TrackTarget::Port { id: port_id }),
                api::Insertion::PreFader,
            )
            .expect("the track taps a port that exists");

        let mut scratch = super::TrackScratch::default();
        super::refresh_tracks(&mut scratch, &mut rig.mixer, &client, |id| {
            (id == port_id).then_some((0, Direction::Input))
        });

        let formats = shared.exchange().formats(track_id).unwrap();
        assert_eq!(formats.playback.channels, 0);
        assert!(!formats.playback.audio);
        assert!(formats.playback.notes);
        let (_, ends) = shared.exchange().claim_disk(track_id);
        assert!(ends.playback.is_none());
        assert!(ends.playback_events.is_some());
    }

    /// **A lane records the half its target is actually carrying**, not the
    /// half it is offered. A bus offers both kinds whatever it was made as, and
    /// that offer is deliberate - but a lane on an audio-only bus that
    /// provisions notes writes a `.lmid`, a recording row and a snippet
    /// spanning the pass with no messages in it, every pass, and nothing reaps
    /// it because a snippet names it. The mirror on a notes-only bus is a WAV
    /// of gap-padded silence.
    #[test]
    fn a_lane_records_the_half_its_target_carries() {
        use api::{Carries, TrackCapture};

        use super::captured;

        const OFFERS_BOTH: (bool, bool) = (true, true);

        let audio_only = Carries {
            audio: true,
            events: false,
        };

        let notes_only = Carries {
            audio: false,
            events: true,
        };

        let both = Carries {
            audio: true,
            events: true,
        };

        assert_eq!(
            captured(TrackCapture::Both, OFFERS_BOTH, audio_only),
            (true, false),
            "a lane taking both on an audio-only bus provisioned a note take \
             that nothing would ever write to"
        );

        assert_eq!(
            captured(TrackCapture::Both, OFFERS_BOTH, notes_only),
            (false, true),
            "a lane taking both on a notes-only bus provisioned a WAV of silence"
        );

        assert_eq!(
            captured(TrackCapture::Both, OFFERS_BOTH, both),
            (true, true),
            "a bus carrying both is what the offer was always for"
        );

        assert_eq!(
            captured(TrackCapture::Audio, OFFERS_BOTH, both),
            (true, false),
            "what the lane was told to take still narrows it"
        );

        let nothing = Carries {
            audio: false,
            events: false,
        };

        assert_eq!(
            captured(TrackCapture::Both, OFFERS_BOTH, nothing),
            (false, false),
            "a bus carrying nothing yet records nothing, and gains the half it \
             is given on the next reconcile"
        );

        assert_eq!(
            Carries::default(),
            Carries {
                audio: true,
                events: false,
            },
            "Carries::default is the audio seed a strip starts at, not an \
             empty one - so a bus that is not there must say so itself"
        );
    }

    /// **Health reaches shared state even when no cycle could be timed.**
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

    /// The connection a press comes from, where a test is not about whose
    /// press it is. A held pitch belongs to the browser that made it, and every
    /// test here but the two about a browser going has one browser in it.
    const HAND: usize = 0;

    /// **A pitch pressed in the piano roll is heard where its lane plays
    /// back**, and released when the key is let go.
    ///
    /// The destination is the lane's own feed rather than anything the press
    /// carried, so the second output here is the control: a desk with two
    /// places a note could come out of has to put it in exactly one of them.
    #[test]
    fn an_auditioned_pitch_is_heard_where_its_lane_plays_back() {
        use crate::mixer::testing::Target;

        let mut rig = Rig::builder()
            .duration(64)
            .midi_output()
            .midi_output()
            .build();

        let _feed = rig.play_events(Target::Output(1), api::Insertion::PostFader);
        let track = api::TrackId::new(1);

        rig.mixer.playbacks.audition(HAND, track, 60, 100);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(1),
            [(0, vec![0x90, 60, 100])],
            "the pitch was not heard where the lane plays back"
        );

        assert!(
            rig.published_midi(0).is_empty(),
            "the pitch was heard somewhere the lane does not play back"
        );

        rig.mixer.playbacks.audition(HAND, track, 60, 0);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(1),
            [(0, vec![0x80, 60, 0])],
            "letting the key go did not release the pitch"
        );

        rig.cycle().expect("cycle");

        assert!(
            rig.published_midi(1).is_empty(),
            "a finished audition went on saying something"
        );
    }

    /// **A press with nowhere to go opens nothing.** A release nothing was
    /// holding, a lane that is not there, and a lane playing back somewhere
    /// that takes no messages are the three ways one arrives, and none of them
    /// may leave a note the desk then has to remember to close.
    #[test]
    fn an_audition_with_nowhere_to_go_is_not_opened() {
        use crate::mixer::testing::Target;

        let mut rig = Rig::builder()
            .duration(64)
            .midi_output()
            .output(Kind::Mono)
            .build();

        let _feed = rig.play_events(Target::Output(0), api::Insertion::PostFader);

        rig.mixer
            .playbacks
            .audition(HAND, api::TrackId::new(1), 60, 0);
        rig.cycle().expect("cycle");

        assert!(
            rig.published_midi(0).is_empty(),
            "a release nothing was holding was sent anyway"
        );

        rig.mixer
            .playbacks
            .audition(HAND, api::TrackId::new(9), 60, 100);
        rig.cycle().expect("cycle");

        assert!(
            rig.published_midi(0).is_empty(),
            "a lane that is not there was auditioned"
        );

        // The second lane plays audio into an audio port, so there is no
        // message endpoint anywhere on its way.
        let _audio = rig.play(Target::Output(1), api::Insertion::PostFader);

        rig.mixer
            .playbacks
            .audition(HAND, api::TrackId::new(2), 60, 100);
        rig.cycle().expect("cycle");

        assert!(
            rig.published_midi(0).is_empty(),
            "a lane that plays no messages was auditioned"
        );
    }

    /// **A press does not follow its lane.** Repointing a lane's feed while a
    /// pitch is held owes the release to where the strike went, and says
    /// nothing at all to where the lane has since been pointed: the hand is
    /// holding a key, not asking for whatever the feed becomes next.
    #[test]
    fn a_repointed_lane_releases_what_it_was_holding_where_it_struck_it() {
        use crate::mixer::testing::Target;

        let mut rig = Rig::builder()
            .duration(64)
            .midi_output()
            .midi_output()
            .build();

        let _feed = rig.play_events(Target::Output(0), api::Insertion::PostFader);
        let track = api::TrackId::new(1);

        rig.mixer.playbacks.audition(HAND, track, 64, 100);
        rig.cycle().expect("cycle");

        assert_eq!(rig.published_midi(0), [(0, vec![0x90, 64, 100])]);

        let _moved = rig.refeed_events(0, Target::Output(1), api::Insertion::PostFader);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x80, 64, 0])],
            "the pitch was left sounding on the destination it was struck at"
        );

        assert!(
            rig.published_midi(1).is_empty(),
            "the press followed the feed instead of ending with it"
        );
    }

    /// The other way a held pitch loses the destination it was struck at.
    #[test]
    fn a_deleted_lane_releases_the_pitch_it_was_holding() {
        use crate::mixer::testing::Target;

        let mut rig = Rig::builder().duration(64).midi_output().build();

        let _feed = rig.play_events(Target::Output(0), api::Insertion::PostFader);

        rig.mixer
            .playbacks
            .audition(HAND, api::TrackId::new(1), 67, 100);
        rig.cycle().expect("cycle");

        assert_eq!(rig.published_midi(0), [(0, vec![0x90, 67, 100])]);

        rig.drop_lane(0);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x80, 67, 0])],
            "a deleted lane left its audition sounding"
        );
    }

    /// **The whole crossing, from what the roll sends to the bytes a port
    /// publishes.** The two halves name the same lane by identifier and by
    /// nothing else, which is the one thing a browser and a cycle have to agree
    /// about here.
    #[test]
    fn a_pressed_pitch_crosses_from_the_desk_into_a_cycle() {
        use crate::mixer::testing::Target;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let track = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane with nothing tapped");

        let mut rig = Rig::builder().duration(64).midi_output().build();

        let _feed = rig.play_events_as(track, Target::Output(0), api::Insertion::PostFader);

        state.audition_note(HAND, track, 62, 100);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x90, 62, 100])],
            "a press on the desk never reached a cycle"
        );

        state.audition_note(HAND, track, 62, 0);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(rig.published_midi(0), [(0, vec![0x80, 62, 0])]);

        // A lane nothing knows about is refused before it is ever queued, so a
        // browser holding a stale identifier cannot open a note here.
        state.audition_note(HAND, api::TrackId::random(), 62, 100);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert!(rig.published_midi(0).is_empty());
    }

    /// **A browser that goes while a key is down leaves nothing sounding.**
    ///
    /// This is the half a press cannot send for itself. Closing the tab,
    /// reloading it or losing the network takes the release with it, and the
    /// desk-side releases answer the *lane* moving rather than the client
    /// going - so the pitch stayed down until the arrangement next changed,
    /// which on a desk left alone is never.
    ///
    /// The connection is dropped rather than any release being asked for, so
    /// what is asserted is the path a lost browser actually takes.
    #[test]
    fn a_lost_client_releases_the_pitch_it_was_holding() {
        use crate::mixer::testing::Target;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let track = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane with nothing tapped");

        let mut rig = Rig::builder().duration(64).midi_output().build();

        let _feed = rig.play_events_as(track, Target::Output(0), api::Insertion::PostFader);

        let client = shared.notify_client();

        state.audition_note(client.index(), track, 62, 100);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x90, 62, 100])],
            "a press never reached the cycle to be left sounding"
        );

        drop(client);

        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x80, 62, 0])],
            "a browser that went while a key was down left the pitch sounding"
        );

        rig.cycle().expect("cycle");

        assert!(
            rig.published_midi(0).is_empty(),
            "the released press went on saying something"
        );
    }

    /// **A pressed key is recorded for exactly as long as it was held.**
    ///
    /// The note is never given a length. Both halves of the press are stamped
    /// against the tape as they arrive, so what comes out is a note that ends
    /// where the hand let go -- and a press held across a cycle boundary is a
    /// note that crosses it, rather than one the browser measured with a clock
    /// of its own.
    #[test]
    fn a_pressed_pitch_is_recorded_for_as_long_as_it_is_held() {
        use crate::mixer::testing::Target;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let track = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane with nothing tapped");

        let mut rig = Rig::builder().duration(64).midi_input().build();

        let mut taken = rig.record_events_as(track, Target::Input(0), api::Insertion::PreFader);

        rig.set_transport(true, true);

        state.audition_note(HAND, track, 62, 100);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        // Two more cycles of tape under the key before it is let go, which is
        // the length the note has to come out as.
        rig.cycle().expect("cycle");

        state.audition_note(HAND, track, 62, 0);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        let mut out = Vec::new();
        taken.drain(&mut out);

        let recorded = crate::tracks::midi::records(&out)
            .map(|m| (m.frame, m.data.to_vec()))
            .collect::<Vec<_>>();

        assert_eq!(
            recorded,
            [(0, vec![0x90, 62, 100]), (128, vec![0x80, 62, 0])],
            "a key held across two cycles did not record as a note that long"
        );
    }

    /// **All three have to be open before a press is recorded**: the transport
    /// rolling, the transport recording, and the lane armed.
    ///
    /// They are not asked again for the piano roll. A press is written through
    /// the same arm every other capture is held to, which is what stops the two
    /// answers from ever disagreeing -- so what this holds is that the roll is
    /// standing behind that arm rather than beside it.
    ///
    /// **A press that is not recorded still sounds.** Playing a pitch and
    /// recording one are two paths that do not read each other, and a keyboard
    /// that went silent whenever the tape was stopped would be unusable for the
    /// thing it is mostly used for.
    #[test]
    fn a_pressed_pitch_is_recorded_only_while_the_desk_is_capturing() {
        use crate::mixer::testing::Target;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let track = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane with nothing tapped");

        let mut rig = Rig::builder()
            .duration(64)
            .midi_input()
            .midi_output()
            .build();

        let taken = rig.record_events_as(track, Target::Input(0), api::Insertion::PreFader);
        let _feed = rig.play_events_as(track, Target::Output(0), api::Insertion::PostFader);

        for (playing, recording, armed, missing) in [
            (false, true, true, "the transport standing still"),
            (true, false, true, "the transport not recording"),
            (true, true, false, "the lane disarmed"),
        ] {
            rig.set_transport(playing, recording);
            rig.arm(track, armed);

            state.audition_note(HAND, track, 62, 100);
            super::deliver_auditions(&mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            assert_eq!(taken.available(), 0, "a press was recorded with {missing}");

            assert_eq!(
                rig.published_midi(0),
                [(0, vec![0x90, 62, 100])],
                "a press that is not recorded stopped sounding, with {missing}"
            );

            // Let the pitch go before the next turn, or the strike after it has
            // an audition already open on this lane and never sounds.
            state.audition_note(HAND, track, 62, 0);
            super::deliver_auditions(&mut rig.mixer, &state);
            rig.cycle().expect("cycle");
        }

        // And with all three open, the same press is recorded.
        rig.set_transport(true, true);
        rig.arm(track, true);

        state.audition_note(HAND, track, 62, 100);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert!(
            taken.available() > 0,
            "nothing was recorded with every gate open, so the gates prove nothing"
        );
    }

    /// **One browser going releases its own pitches and nobody else's.** Two
    /// browsers open on one lane are two hands on one keyboard: they are told
    /// apart by the connection they arrived on and by nothing else, and a lane
    /// is not enough to tell them apart by.
    ///
    /// A press that no cycle has played yet goes with its browser rather than
    /// being played and then released - a strike nothing has heard has nothing
    /// to let go of - which is the second half here.
    #[test]
    fn a_lost_client_leaves_another_browsers_pitch_where_it_was() {
        use crate::mixer::testing::Target;

        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let track = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane with nothing tapped");

        let mut rig = Rig::builder().duration(64).midi_output().build();

        let _feed = rig.play_events_as(track, Target::Output(0), api::Insertion::PostFader);

        let one = shared.notify_client();
        let two = shared.notify_client();

        state.audition_note(one.index(), track, 62, 100);
        state.audition_note(two.index(), track, 67, 100);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x90, 62, 100]), (0, vec![0x90, 67, 100])],
            "two browsers on one lane did not both sound"
        );

        // Struck and lost inside one pass: this one is dropped rather than
        // played and released.
        state.audition_note(one.index(), track, 64, 100);
        drop(one);

        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x80, 62, 0])],
            "one browser going released the wrong pitches"
        );

        state.audition_note(two.index(), track, 67, 0);
        super::deliver_auditions(&mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        assert_eq!(
            rig.published_midi(0),
            [(0, vec![0x80, 67, 0])],
            "the browser that stayed could no longer release its own pitch"
        );
    }

    /// **A message the transport delivered reaches the traffic window**, over
    /// the ears the desk itself opens.
    ///
    /// The browser test injects at `SharedState::on_midi_message`, so it says
    /// nothing about the span in front of one: the cycle copying MIDI into an
    /// [`crate::mixer::ear::Ear`], the pass between cycles draining it, and
    /// `SharedState::control_ports` deciding which ports get an ear at all.
    /// The ears here are set from that reading rather than from the rig's own
    /// list, because it is what `Bridge::reconcile_ears` restates every pass,
    /// and a controller joined after startup gets its ear from the same place.
    #[test]
    fn a_message_from_the_transport_reaches_the_traffic_window() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let first = api::PortId::new(1);
        let second = api::PortId::new(2);

        state.add_port_with_id(first, api::Direction::Input, true);
        let one =
            crate::shared::midi_testing::own(&state, api::MidiProtocol::Raw, Some(first), None);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .control_input()
            .build();

        rig.set_ears(&state.control_ports());

        let mut feedback = super::Feedback::default();

        let mut turn = |rig: &mut Rig, index: usize, events: &[(u32, &[u8])]| {
            rig.feed_midi(0, &[]);
            rig.feed_midi(1, &[]);
            rig.feed_midi(index, events);
            rig.cycle().expect("cycle");
            super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
        };

        turn(&mut rig, 0, &[(0, &[0xb0, 7, 64]), (8, &[0x90, 60, 100])]);

        let heard = |state: &crate::shared::SharedState<'_>| {
            state
                .midi_monitor(0)
                .events
                .into_iter()
                .map(|event| (event.subject, event.port, event.data))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            heard(&state),
            [
                (
                    api::MidiSubject::Controller { id: one },
                    first,
                    vec![0xb0, 7, 64]
                ),
                (
                    api::MidiSubject::Controller { id: one },
                    first,
                    vec![0x90, 60, 100]
                ),
            ],
            "the traffic window did not hear what the cycle delivered"
        );

        turn(&mut rig, 1, &[(0, &[0xb0, 7, 0])]);

        assert_eq!(
            heard(&state).len(),
            2,
            "a port no controller reads and nobody watches was written down"
        );

        // A controller joined after the desk started. Nothing reopens an ear
        // but the pass that restates them.
        let two =
            crate::shared::midi_testing::own(&state, api::MidiProtocol::Raw, Some(second), None);
        rig.set_ears(&state.control_ports());

        turn(&mut rig, 1, &[(0, &[0xb0, 7, 0])]);

        assert_eq!(
            heard(&state).into_iter().skip(2).collect::<Vec<_>>(),
            [(
                api::MidiSubject::Controller { id: two },
                second,
                vec![0xb0, 7, 0]
            )],
            "a controller joined after startup was never heard"
        );
    }

    /// **A watched port fed by the virtual instrument is written down.**
    ///
    /// This is the shape a reported silence was configured in: no controller on
    /// the desk at all, two ports on the traffic window's list, and one of them
    /// patched to `livemix.virtual-instrument` on a stereo strip's MIDI
    /// channel. A watch is the only thing that opens an ear there, so the port
    /// subject and the controller subject reach the window by different
    /// readings and neither covers the other.
    ///
    /// `a_virtual_instrument_moves_the_input_meter_without_native_links`
    /// establishes that a strike reaches the port. It stops at the meter.
    #[test]
    fn a_watched_port_fed_by_the_virtual_instrument_is_written_down() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let port = api::PortId::new(1);
        let watch = api::MidiWatchTarget::Port { id: port };

        state.add_port_with_id(port, api::Direction::Input, true);
        state.set_port_kind(port, Kind::Stereo);
        state.set_virtual_instrument(true);
        state.add_graph_link(port, 2, crate::shared::virtual_instrument::rule());

        if let Some(payload) = api::MidiWatch.encode() {
            state.set_config(api::MidiWatch::key(watch), payload);
        }

        state.virtual_note(HAND, 0, 60, 96);

        let rx = state
            .take_virtual_inject()
            .expect("a strike queue to read from");

        let mut rig = Rig::builder()
            .duration(64)
            .mixed_input(Kind::Stereo)
            .build();

        rig.inject(0, rx);
        rig.set_ears(&state.control_ports());

        assert_eq!(
            state.control_ports(),
            [port],
            "a watch did not open the ear it is the only reason for"
        );

        let mut feedback = super::Feedback::default();

        rig.cycle().expect("cycle");
        super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);

        assert_eq!(
            state
                .midi_monitor(0)
                .events
                .into_iter()
                .map(|event| (event.subject, event.port, event.data))
                .collect::<Vec<_>>(),
            [(watch.subject(), port, vec![0x90, 60, 96])],
            "a strike on a watched port never reached the traffic window"
        );
    }

    /// **A knob on a controller moves a fader, with nobody watching.**
    #[test]
    fn a_knob_on_a_controller_moves_a_fader() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let ear = api::PortId::new(1);
        state.add_port_with_id(ear, api::Direction::Input, true);
        crate::shared::midi_testing::own(&state, api::MidiProtocol::Raw, Some(ear), None);

        let port = state.add_port(api::Direction::Input, Kind::Mono, false);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);
        state.on_midi_message(ear, &[0xb0, 7, 64]);
        assert_eq!(state.midi_mappings().len(), 1, "nothing was learned");

        state.apply_control(control, 500);
        assert_eq!(
            state.ports().lock()[&port].state.gain,
            api::fader::to_gain(500, api::fader::FADER_STEPS)
        );

        let mut rig = Rig::builder().duration(64).control_input().build();

        let mut feedback = super::Feedback::default();

        let mut turn = |rig: &mut Rig, value: u8| {
            rig.feed_midi(0, &[(0, &[0xb0, 7, value])]);
            rig.cycle().expect("cycle");
            super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
            state.ports().lock()[&port].state.gain
        };

        assert_eq!(
            turn(&mut rig, 127),
            api::fader::to_gain(api::fader::FADER_MAX, api::fader::FADER_STEPS),
            "the fader did not follow the knob"
        );

        assert_eq!(turn(&mut rig, 0), 0.0);

        let gain = turn(&mut rig, 64);
        assert!(
            gain > 0.025 && gain < 0.04,
            "a knob half way landed at {gain}"
        );
    }
    /// A controller, under the identifiers the rig hands out to its first input
    /// and its first output.
    fn controller_ports(
        state: &crate::shared::SharedState<'_>,
    ) -> (api::ControllerId, api::PortId, api::PortId) {
        let ear = api::PortId::new(1);
        let mouth = api::PortId::new(0x1000 + 1);

        state.add_port_with_id(ear, api::Direction::Input, true);
        state.add_port_with_id(mouth, api::Direction::Output, true);

        let id =
            crate::shared::midi_testing::own(state, api::MidiProtocol::Raw, Some(ear), Some(mouth));

        (id, ear, mouth)
    }

    /// **A fader moved on screen reaches the controller driving it**, which is the
    /// whole of what a motor is for: the fader on the desk is wrong the moment
    /// the mix moves without it.
    #[test]
    fn a_fader_moved_on_screen_is_told_to_the_controller() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let (_device, ear, mouth_id) = controller_ports(&state);

        let port = state.add_port(api::Direction::Input, Kind::Mono, false);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);
        state.on_midi_message(ear, &[0xb0, 7, 64]);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let _ = mouth_id;
        let mut feedback = super::Feedback::default();

        let mut settle = |rig: &mut Rig| {
            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            let said = rig.published_midi(0).to_vec();
            (!said.is_empty()).then_some(said)
        };

        let unity = i32::from(
            u8::try_from(
                i64::from(api::fader::FADER_UNITY) * 127 / i64::from(api::fader::FADER_MAX),
            )
            .expect("a seven-bit reading"),
        );

        assert_eq!(
            settle(&mut rig),
            Some(vec![(0, vec![0xb0, 7, unity as u8])]),
            "the controller was never told where the fader was"
        );

        assert_eq!(settle(&mut rig), None, "it repeated itself");

        state.apply_control(control, 500);
        assert_eq!(settle(&mut rig), Some(vec![(0, vec![0xb0, 7, 52])]));
        assert_eq!(settle(&mut rig), None, "it repeated itself");

        crate::shared::midi_testing::unjoin_and_remove(&state, mouth_id);
        state.apply_control(control, 0);
        assert_eq!(settle(&mut rig), None, "it spoke with nothing to speak on");
    }

    /// **The readout is written a digit at a time**, and only the digits that
    /// moved.
    #[test]
    fn the_readout_is_written_a_digit_at_a_time() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let ear = api::PortId::new(1);
        let mouth = api::PortId::new(0x1000 + 1);

        state.add_port_with_id(ear, api::Direction::Input, true);
        state.add_port_with_id(mouth, api::Direction::Output, true);

        let _device = crate::shared::midi_testing::own(
            &state,
            api::MidiProtocol::Mcu,
            Some(ear),
            Some(mouth),
        );

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let mut feedback = super::Feedback::default();

        let mut digits = |rig: &mut Rig, position: u64| {
            rig.mixer.graph_rate = 48_000;
            rig.mixer.position = position;

            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            rig.published_midi(0)
                .iter()
                .filter(|(_, message)| {
                    matches!(message.as_slice(), [0xb0, number, ..] if (0x40..=0x49).contains(number))
                })
                .count()
        };

        assert_eq!(
            digits(&mut rig, 0),
            api::mcu_display::TIMECODE_DIGITS,
            "the readout was not written out in full the first time"
        );

        assert_eq!(
            digits(&mut rig, 0),
            0,
            "the readout was written again with the playhead where it was"
        );

        assert_eq!(
            digits(&mut rig, 480),
            1,
            "a tick of the lowest digit rewrote more of the readout than it moved"
        );
    }

    /// **Silence is dark rather than one lit segment**, and full scale is the
    /// whole ladder. Between them it is decibels and not amplitude, or every
    /// reading below the top would sit in the bottom segment.
    #[test]
    fn a_level_lights_a_segment_of_the_ladder() {
        let top = api::mcu_display::Meter::SEGMENTS;

        assert_eq!(super::segment(0.0), 0, "silence lit a segment");
        assert_eq!(super::segment(1.0), top, "full scale did not fill it");

        assert_eq!(super::segment(dsp::from_db(-60.0)), 0);
        assert_eq!(super::segment(dsp::from_db(-70.0)), 0);

        assert_eq!(super::segment(dsp::from_db(-30.0)), top / 2);
    }

    /// Whether a message is one of the displays rather than one of the
    /// controls: sysex is a scribble row, channel pressure is a meter, and the
    /// readout uses Control Change messages in its own range.
    fn is_display(message: &[u8]) -> bool {
        match message {
            [0xf0, ..] | [0xd0, ..] => true,
            [0xb0, number, ..] => (0x40..=0x49).contains(number),
            _ => false,
        }
    }

    /// **A controller is told what its strips are called**, which is the half of
    /// MCU support that drove the faders and left the screen blank.
    #[test]
    fn a_controller_is_told_what_its_strips_are_called() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let ear = api::PortId::new(1);
        let mouth = api::PortId::new(0x1000 + 1);

        state.add_port_with_id(ear, api::Direction::Input, true);
        state.add_port_with_id(mouth, api::Direction::Output, true);

        let _device = crate::shared::midi_testing::own(
            &state,
            api::MidiProtocol::Mcu,
            Some(ear),
            Some(mouth),
        );

        let port = state.add_port(api::Direction::Input, Kind::Mono, false);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);
        state.on_midi_message(ear, &[0xe3, 0x00, 0x40]);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let mut feedback = super::Feedback::default();

        let mut scribbles = |rig: &mut Rig| {
            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            rig.published_midi(0)
                .iter()
                .filter(|(_, message)| message.first() == Some(&0xf0))
                .map(|(_, message)| message.clone())
                .collect::<Vec<_>>()
        };

        let first = scribbles(&mut rig);

        assert_eq!(
            first.len(),
            usize::from(api::mcu::STRIPS),
            "every strip is written, not only the one with a mapping"
        );

        let third = first
            .iter()
            .find(|message| message[6] == 3 * 7)
            .expect("strip 3 to have been written");

        let name = state
            .control_name(
                api::ControlStrip::Port {
                    direction: api::Direction::Input,
                    port,
                }
                .target(),
            )
            .expect("the port to have a name");

        let mut expected = name.into_bytes();
        expected.resize(7, b' ');
        assert_eq!(&third[7..14], &expected[..], "strip 3 is not named for it");

        let first_strip = first
            .iter()
            .find(|message| message[6] == 0)
            .expect("strip 0 to have been written");

        assert_eq!(&first_strip[7..14], b"       ");

        assert!(
            scribbles(&mut rig).is_empty(),
            "the controller was told its strip names again with nothing changed"
        );
    }

    /// **A fader moved on screen reaches an MCU controller as a fader**, which is
    /// the done-criterion of the item that put the encoding on the connection.
    #[test]
    fn an_mcu_fader_is_told_as_a_fader() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let ear = api::PortId::new(1);
        let mouth = api::PortId::new(0x1000 + 1);

        state.add_port_with_id(ear, api::Direction::Input, true);
        state.add_port_with_id(mouth, api::Direction::Output, true);

        let _device = crate::shared::midi_testing::own(
            &state,
            api::MidiProtocol::Mcu,
            Some(ear),
            Some(mouth),
        );

        let port = state.add_port(api::Direction::Input, Kind::Mono, false);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);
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

            let said = rig
                .published_midi(0)
                .iter()
                .filter(|(_, message)| !is_display(message))
                .cloned()
                .collect::<Vec<_>>();

            (!said.is_empty()).then_some(said)
        };

        let unity =
            (i64::from(api::fader::FADER_UNITY) * 16383 / i64::from(api::fader::FADER_MAX)) as u16;

        assert_eq!(
            settle(&mut rig),
            Some(vec![(
                0,
                vec![0xe3, (unity & 0x7f) as u8, (unity >> 7) as u8]
            )]),
            "the controller was not told where its fader was, as a fader"
        );

        assert_eq!(settle(&mut rig), None, "it repeated itself");

        state.apply_control(control, (api::fader::FADER_MAX - 1) as i32);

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
    #[test]
    fn a_knob_is_not_answered_with_its_own_value() {
        let config = crate::config::Config::new();
        let shared = crate::shared::Shared::from_config(
            &config,
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();

        let (_device, ear, _) = controller_ports(&state);

        let port = state.add_port(api::Direction::Input, Kind::Mono, false);

        let control = api::ControlAddress::Strip {
            strip: api::ControlStrip::Port {
                direction: api::Direction::Input,
                port,
            },
            control: api::StripControl::Gain,
        };

        state.arm_midi_learn(control, None);
        state.on_midi_message(ear, &[0xb0, 7, 127]);

        let mut rig = Rig::builder()
            .duration(64)
            .control_input()
            .feedback_output()
            .build();

        let mut feedback = super::Feedback::default();

        super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
        rig.cycle().expect("cycle");

        let mut turn = |rig: &mut Rig, value: u8| {
            rig.feed_midi(0, &[(0, &[0xb0, 7, value])]);
            rig.cycle().expect("cycle");

            super::deliver_controllers(&mut feedback, &mut rig.mixer, &state);
            super::deliver_feedback(&mut feedback, &mut rig.mixer, &state);
            rig.cycle().expect("cycle");

            !rig.published_midi(0).is_empty()
        };

        assert!(!turn(&mut rig, 127), "the desk answered a knob it ignored");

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
