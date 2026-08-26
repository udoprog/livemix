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
// Its one caller is a MIDI binding, which does not exist yet. Landed ahead of it
// because it is the groundwork the whole of that work stands on and it is
// testable on its own — which it is, against the model, in the module's own
// tests.
#[allow(dead_code, reason = "reached once a surface's messages arrive")]
mod control;

// What the desk does when a control surface sends something: learn a mapping,
// or move whatever the mappings name. Its own module rather than more of
// `control`, because that one is about resolving *an address* and this is about
// answering *a message*, and only one of them is half of a pair with the
// browser.
//
// Nothing calls it until a Surface device is linked to a port livemix can hear,
// which is the item after this.
#[allow(dead_code, reason = "reached once a surface's messages arrive")]
mod midi;

mod client;
use self::client::ClientNotify;
pub(crate) use self::client::{ClientEvent, SharedClient};

mod spectra;
pub(crate) use self::spectra::SpectraFrame;

mod transport;
pub(crate) use self::transport::{Running, Transport};
