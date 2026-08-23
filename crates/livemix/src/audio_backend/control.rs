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

use api::Direction;

use crate::mixer::{PortChannel, PortIndex, Processor, entry};
use crate::shared::{AtomicState, Port, SharedState};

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
    dcas: &mut Vec<std::sync::Arc<AtomicState>>,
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
