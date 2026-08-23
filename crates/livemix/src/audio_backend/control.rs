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

use api::PortId as ApiPortId;

use std::collections::BTreeMap;
use std::sync::Arc;

use api::{BusId as ApiBusId, Direction, GlobalId};

use crate::mixer::{
    Analysis, Balance, BusData, BusId, Dynamics, PortChannel, PortIndex, Processor, Scratch, entry,
};
use crate::plugins::Inserts;
use crate::shared::{AtomicState, Bus, BusInput, Port, PortOutput, SharedState};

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

    mixer.buses.swap_remove(bus_id.index());

    // Map the moved bus to the correct id.
    if let Some(bus) = mixer.buses.get_mut(bus_id.index()) {
        mixer.to_bus.insert(bus.id, bus_id);
    }
}
