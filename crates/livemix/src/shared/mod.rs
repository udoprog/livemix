// `shared::shared` is deliberate and is what the architecture notes name:
// this file is the wiring, `shared.rs` is the authoritative state itself.
#![allow(clippy::module_inception)]

mod shared;
pub(crate) use self::shared::{
    AtomicMeter, AtomicPluginLevels, AtomicPluginMeters, AtomicPolarity, AtomicSpectrum,
    AtomicState, AtomicTrack, AtomicValue, Bus, BusInput, BusOutput, Dca, GraphLink, Health,
    Placement, Plugin, Port, PortOutput, Recording, RuntimeLink, Session, Shared, SharedState,
    Snippet, State, Timings, Track, TrackState,
};

mod client;
use self::client::ClientNotify;
pub(crate) use self::client::{ClientEvent, SharedClient};

mod spectra;
pub(crate) use self::spectra::SpectraFrame;

mod transport;
pub(crate) use self::transport::{Running, Transport};
