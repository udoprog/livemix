//! The mixer core: the realtime processing path.

mod buffers;
mod bus;
mod capture;
mod ear;
mod events;
mod key;
mod notes;
mod playback;
mod port;
mod processor;
mod solo;
mod strip;
mod tap;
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
#[cfg_attr(
    not(any(test, feature = "bench")),
    allow(unused_imports, reason = "awaiting the PipeWire sequence codec")
)]
pub(crate) use self::ear::Ear;
pub(crate) use self::events::{
    Accumulator, EVENT_BYTES, Event, EventSource, Events, carries_events,
};
pub(crate) use self::key::Keys;
pub(crate) use self::notes::{MIDI_1_0, Notes};
pub(crate) use self::playback::{Playbacks, WantedPlayback};
pub(crate) use self::port::{ChannelIndex, DirectOutMix, InputPort, OutputPort, audio_channels};
pub(crate) use self::processor::Processor;
pub(crate) use self::solo::SoloBus;
pub(crate) use self::strip::{
    Analysis, Balance, Dynamics, Polarity, SpectrumTap, Trim, event_message, event_velocity,
};
pub(crate) use self::tap::{TapRoute, Taps};
#[cfg(test)]
pub(crate) use self::transport::InjectedDeliveries;
pub(crate) use self::transport::{
    Acquire, Acquired, Clock, Deliveries, Delivery, Format, Injection, PortIndex, Published,
    Transport,
};
