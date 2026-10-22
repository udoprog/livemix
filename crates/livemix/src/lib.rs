#[cfg(feature = "bundle")]
mod bundle;

mod serve_dir;

mod audio;
pub(crate) use audio::{
    AudioBackend, audio_backend_is_compiled, audio_backend_statuses, preferred_audio_backend,
};

pub(crate) use system::Wake;

mod audio_math;

mod mixer;

#[cfg(test)]
mod panic_ban;

#[cfg(test)]
mod alloc_guard;

#[cfg(test)]
#[global_allocator]
static ALLOCATOR: alloc_guard::Counting = alloc_guard::Counting;

/// The synthetic transport, for benchmarks that link this crate externally.
#[cfg(feature = "bench")]
#[doc(hidden)]
pub mod bench {
    pub use crate::mixer::testing::{Availability, Builder, Rig, Target};
    pub use crate::plugins::WARM_UNSELECTED;
    pub use crate::plugins::bench::{Adoption, Dsp, Instance};
}

mod plugins;

/// Recording tracks: capturing what the mixer is doing, and playing it back.
mod tracks;

mod folder_list;

/// Largest graph quantum for which realtime buffers are provisioned ahead of
/// processing. This matches PipeWire's default `clock.quantum-limit`.
pub(crate) const MAX_BLOCK_FRAMES: usize = 8192;

const _: () = assert!(MAX_BLOCK_FRAMES == api::GraphConfig::MAX_QUANTUM as usize);

pub(crate) mod web;

mod peer;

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
/// way. Public because a run says which it wants, and because a test is a run
/// that wants memory; see [`testing`].
pub mod storage;
pub use self::storage::Storage;

mod application;
pub use self::application::{
    Application, ArmedChannels, DeferrableChannels, Exit, GraphLinkFixture, LatencyFixture,
    LibraryFixture,
};

/// How a test starts one of these without recording into, and reaping, the
/// tracks directory of whoever ran the suite.
pub mod testing;

/// Putting livemix into the desktop's menu, and taking it back out.
pub mod install;

/// The tray icons, which are livemix's to decide rather than `systray`'s. Public
/// because `main` is what starts a tray, and generated because the same drawing
/// is also the frontend's favicon.
pub mod tray_icons;

/// The directories livemix keeps its data, logs and configuration in.
pub mod dirs;

/// Where livemix writes its logs, or `None` where this user has no data
/// directory to write them in. See the `logging` crate for the rest.
pub fn log_directory() -> Option<std::path::PathBuf> {
    Some(dirs::project()?.data_local.join("logs"))
}
