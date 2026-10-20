#![allow(clippy::module_inception)]

mod shared;
pub(crate) use self::shared::{
    AtomicChainMeters, AtomicMeter, AtomicPluginLevels, AtomicPluginMeters, AtomicPolarity,
    AtomicSpectrum, AtomicState, AtomicTrack, AtomicValue, Auditioned, Bus, BusInput, BusOutput,
    Dca, GraphLink, Health, Part, Placement, Plugin, PluginView, Port, PortOutput, Project,
    ProjectFile, Recording, Session, Shared, SharedState, Snippet, State, StoredPlugin,
    StoredTrack, Timings, Track, TrackState,
};

/// What the clock livemix runs on will and will not do.
pub(crate) use self::shared::ClockSettings;

#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has an ear to listen with")
)]
mod control;

mod addressable;
pub(crate) use self::addressable::ParamError;

#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has an ear to listen with")
)]
mod midi;

#[cfg(test)]
pub(crate) use self::midi::testing as midi_testing;

mod monitor;
pub(crate) use self::monitor::Monitor;

pub(crate) mod virtual_instrument;

mod peer;

mod client;
use self::client::ClientNotify;
pub(crate) use self::client::{ClientEvent, SharedClient};

mod spectra;
pub(crate) use self::spectra::SpectraFrame;

mod transport;
pub(crate) use self::transport::{Running, Transport};
