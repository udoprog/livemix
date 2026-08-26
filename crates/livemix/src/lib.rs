// **On a target with no backend that can mix, the mixer is unreachable.** The
// engine — `mixer`, `plugins`, and most of what `shared` hands them — is driven
// from exactly one place, the audio backend's cycle, and a target whose backend
// does not have one yet reports every last function in it as dead. That is two
// hundred and forty warnings saying one thing, and the one thing is already
// written down in `audio::platform`.
//
// Named against Linux rather than against a feature because that is precisely
// what it is: the PipeWire backend is the one that drives a cycle today. **This
// line goes when the WASAPI backend drives one** — at which point anything still
// dead is genuinely dead, and worth being told about.

#[cfg(feature = "bundle")]
mod bundle;

mod serve_dir;

mod audio;
pub(crate) use audio::{
    AudioBackend, audio_backend_is_compiled, audio_backend_statuses, preferred_audio_backend,
};

// Both of these are the machine rather than the mixer, and live in `system`
// beside everything else livemix asks the machine for.
pub(crate) use system::Wake;

mod audio_math;

mod mixer;

/// The synthetic transport, for benchmarks that link this crate externally.
///
/// Not part of the public API; gated behind the `bench` feature.
#[cfg(feature = "bench")]
#[doc(hidden)]
pub mod bench {
    pub use crate::mixer::testing::{Availability, Builder, Rig, Target};
}

mod plugins;

/// Recording tracks: capturing what the mixer is doing, and playing it back.
mod tracks;

/// Largest graph quantum for which realtime buffers are provisioned ahead of
/// processing. This matches PipeWire's default `clock.quantum-limit`.
pub(crate) const MAX_BLOCK_FRAMES: usize = 8192;

// A quantum livemix asks the graph for is clamped against the wire contract's
// copy of this limit, so the two must agree: clamping to a larger value would
// let a cycle arrive with a block no buffer here was provisioned for.
const _: () = assert!(MAX_BLOCK_FRAMES == api::GraphConfig::MAX_QUANTUM as usize);

pub(crate) mod web;

// The socket another livemix arrives on, kept apart from `web` for the reason
// its protocol is kept apart from `api`: what a browser can reach and what a
// peer can reach are two surfaces, and they should not grow into one.
mod peer;

// What livemix reads from the network and writes to it, which is a component the
// mixer reads from rather than a backend it runs inside.
mod network;

mod shared;
pub(crate) use shared::{Shared, SharedClient, SpectraFrame};

mod config;

mod db;
/// A handle on the configuration database. Public for the one caller outside
/// this crate that wants to see what a *running* livemix has written down:
/// `Application::with_db` hands it the same handle, and it reads the rows
/// through `Db::session_settings`.
pub use db::Db;

mod raw;

mod gain_sampler;
pub(crate) use gain_sampler::GainSampler;

mod spectrum_sampler;
pub(crate) use spectrum_sampler::SpectrumSampler;

mod gain_smoother;

mod meter;

mod spectrum;

/// Where a take's audio is kept, as something that can be answered more than one
/// way. Public because a caller chooses (`Application::with_storage`), and
/// because the browser suite is the caller that chooses memory.
pub mod storage;
pub use self::storage::Storage;

mod application;
pub use self::application::{Application, Exit};

/// Putting livemix into the desktop's menu, and taking it back out.
pub mod install;

/// The tray icons, which are livemix's to decide rather than `systray`'s. Public
/// because `main` is what starts a tray, and generated because the same drawing
/// is also the frontend's favicon.
pub mod tray_icons;

/// Where livemix's log goes, and where to look for the last few runs of it.
///
/// Public because `main` starts the logging, and because the tray and the
/// settings page both offer to open the directory it names.
pub mod logging;
