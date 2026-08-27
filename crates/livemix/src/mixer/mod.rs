//! The mixer core: the realtime processing path.
//!
//! Everything here runs inside one graph cycle, which is strictly linear:
//! `read_inputs` -> `acquire_outputs` -> `mix_buses` -> `deliver_direct` ->
//! `deliver_taps` -> `write_outputs`. No allocation happens on this path; every buffer is
//! provisioned to the advertised quantum limit on the control plane, and
//! cycle-local metadata comes from a bump arena that is reset per cycle.
//!
//! Nothing here knows about PipeWire. Audio reaches the mixer through
//! [`Transport`], which [`crate::audio`] implements over a PipeWire
//! client node and [`testing`] implements over plain vectors, which is what
//! lets a whole cycle be driven from a test or a benchmark.
//!
//! `Processor`'s control-plane half, the code that reconciles this state
//! against client events and the PipeWire graph, lives in
//! [`crate::audio`] as a second inherent impl block, which is why the
//! items here are `pub(crate)` rather than private.

// The mixer's surface, most of which only a backend's cycle ever names — so on a
// target with no backend that has one, some of it is re-exported to nobody. Same
// fact as the `dead_code` allow at the crate root, and it goes with it.

mod buffers;
mod bus;
mod capture;
mod ear;
mod events;
mod notes;
mod playback;
mod port;
mod processor;
mod sidechain;
mod solo;
mod strip;
mod tap;
// The rig offers more than any one caller uses: tests reach for the counters and
// the controls, benchmarks only for the topology builder.
#[cfg(any(test, feature = "bench"))]
#[allow(dead_code)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
mod transport;

/// Initial backing storage for cycle-local metadata. Audio samples never live
/// here; this comfortably covers hundreds of acquired output-buffer handles.
pub(crate) const PROCESS_ARENA_BYTES: usize = 16 * 1024;

/// Grow `data` so that `index` is addressable, and return the entry at it.
///
/// Both sides of a route and both port tables are indexed by port slot, so they
/// are grown to fit rather than searched.
pub(crate) fn entry<T>(data: &mut Vec<T>, index: usize) -> &mut T
where
    T: Default,
{
    if data.len() <= index {
        data.resize_with(index + 1, T::default);
    }

    &mut data[index]
}

pub(crate) use self::buffers::{PortChannel, Scratch};
pub(crate) use self::bus::{BusData, BusId, BusInputMix, BusOutputMix};
pub(crate) use self::capture::{Captures, WantedCapture};
// `Event` is named only by something that *produces* one, which today is the
// test rig and tomorrow is the PipeWire sequence reader — the same shape as the
// rest of this list, and the reason the note above it is there.
#[cfg_attr(
    not(any(test, feature = "bench")),
    allow(unused_imports, reason = "awaiting the PipeWire sequence codec")
)]
pub(crate) use self::ear::{Ear, Mouth};
pub(crate) use self::events::{Event, EventSource, Events, carries_events};
pub(crate) use self::notes::{MIDI_1_0, Notes, panic_into};
pub(crate) use self::playback::{Playbacks, WantedPlayback};
pub(crate) use self::port::{ChannelIndex, DirectOutMix, InputPort, OutputPort};
pub(crate) use self::processor::Processor;
pub(crate) use self::sidechain::Sidechains;
pub(crate) use self::solo::SoloBus;
pub(crate) use self::strip::{
    Analysis, Balance, Dynamics, Polarity, SpectrumTap, Trim, event_velocity,
};
pub(crate) use self::tap::{TapRoute, Taps};
pub(crate) use self::transport::{
    Acquire, Acquired, Clock, Deliveries, Delivery, Format, PortIndex, Transport,
};
