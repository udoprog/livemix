// `shared::shared` is deliberate and is what the architecture notes name:
// this file is the wiring, `shared.rs` is the authoritative state itself.
#![allow(clippy::module_inception)]
// As `mixer`: some of this is named only by a backend's cycle, and a target with
// no backend that has one re-exports it to nobody. Goes with the `dead_code`
// allow at the crate root.

mod shared;
pub(crate) use self::shared::{
    AtomicMeter, AtomicPluginLevels, AtomicPluginMeters, AtomicPolarity, AtomicSpectrum,
    AtomicState, AtomicTrack, AtomicValue, Bus, BusInput, BusOutput, Dca, GraphLink, Health,
    Placement, Plugin, Port, PortOutput, Recording, Session, Shared, SharedState, Snippet, State,
    Timings, Track, TrackState,
};

/// What the clock livemix runs on will and will not do.
///
/// **Not only a graph server's, though it was written as one.** These began as
/// the daemon`s own settings — a fact about a graph livemix is a client of — and
/// were gated away from a backend that opens devices directly on the grounds
/// that it has none. It has them; they are one device's rather than the whole
/// machine's. WASAPI answers every one of them about the endpoint that owns the
/// clock, which is what a settings page needs whichever backend is running.
pub(crate) use self::shared::ClockSettings;

// The other half of `web::components::control`: moving a control the server was
// only told the name of. A second inherent impl on `SharedState`, so it reads as
// what it is — one more thing shared state can be asked to do — rather than as a
// layer over it.
//
// **Both of these are reached only by a backend with a port to hear a controller
// on**, which is the graph and not WASAPI: an endpoint is a rendering or capture
// device and there is nothing on one to carry a sequence. The same division
// `Format::Midi` and `Delivery::Events` are already marked under.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has an ear to listen with")
)]
mod control;

// What the desk does when a controller sends something: learn a mapping,
// or move whatever the mappings name. Its own module rather than more of
// `control`, because that one is about resolving *an address* and this is about
// answering *a message*, and only one of them is half of a pair with the
// browser.
#[cfg_attr(
    not(any(unix, test, feature = "bench")),
    allow(dead_code, reason = "only a graph has an ear to listen with")
)]
mod midi;

#[cfg(test)]
pub(crate) use self::midi::testing as midi_testing;

// Everything those messages *were*, kept so that a controller which does nothing
// can be told from one nobody named. Beside `midi` rather than inside it,
// because that module is about acting on a message and this one is about
// remembering it — and unlike that one it is reached by the web server on every
// platform, so it carries no "only a graph has an ear" gate.
mod monitor;
pub(crate) use self::monitor::Monitor;

// Who this machine lets in, which is a fact about the machine and so lives with
// the rest of them rather than in the socket that checks it.
mod peer;

mod client;
use self::client::ClientNotify;
pub(crate) use self::client::{ClientEvent, SharedClient};

mod spectra;
pub(crate) use self::spectra::SpectraFrame;

mod transport;
pub(crate) use self::transport::{Running, Transport};
