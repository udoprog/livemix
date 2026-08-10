// `shared::shared` is deliberate and is what the architecture notes name:
// this file is the wiring, `shared.rs` is the authoritative state itself.
#![allow(clippy::module_inception)]

mod shared;
use self::shared::SharedState;
pub(crate) use self::shared::{
    AtomicMeter, AtomicPluginLevels, AtomicPolarity, AtomicSpectrum, AtomicState, AtomicValue, Bus,
    BusInput, BusOutput, Dca, GraphLink, Health, Plugin, Port, RuntimeLink, Session, Shared, State,
    Timings,
};

mod client;
use self::client::ClientNotify;
pub(crate) use self::client::{ClientEvent, SharedClient};

mod spectra;
pub(crate) use self::spectra::SpectraFrame;
