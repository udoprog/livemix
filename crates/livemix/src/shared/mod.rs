// `shared::shared` is deliberate and is what the architecture notes name:
// this file is the wiring, `shared.rs` is the authoritative state itself.
#![allow(clippy::module_inception)]
// As `mixer`: some of this is named only by a backend's cycle, and a target with
// no backend that has one re-exports it to nobody. Goes with the `dead_code`
// allow at the crate root.
#![cfg_attr(not(target_os = "linux"), allow(unused_imports))]

mod shared;
pub(crate) use self::shared::{
    AtomicMeter, AtomicPluginLevels, AtomicPluginMeters, AtomicPolarity, AtomicSpectrum,
    AtomicState, AtomicTrack, AtomicValue, Bus, BusInput, BusOutput, ClockSettings, Dca, GraphLink,
    Health, Placement, Plugin, Port, PortOutput, Recording, Session, Shared, SharedState, Snippet,
    State, Timings, Track, TrackState,
};

mod client;
use self::client::ClientNotify;
pub(crate) use self::client::{ClientEvent, SharedClient};

mod spectra;
pub(crate) use self::spectra::SpectraFrame;

mod transport;
pub(crate) use self::transport::{Running, Transport};
