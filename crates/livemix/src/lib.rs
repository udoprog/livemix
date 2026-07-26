#[cfg(feature = "bundle")]
mod bundle;

mod audio_backend;
pub(crate) use audio_backend::AudioBackend;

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

/// Largest graph quantum for which realtime buffers are provisioned ahead of
/// processing. This matches PipeWire's default `clock.quantum-limit`.
pub(crate) const MAX_BLOCK_FRAMES: usize = 8192;

pub(crate) mod web;

mod shared;
pub(crate) use shared::{Shared, SharedClient, SpectraFrame};

mod config;
pub(crate) use config::Config;

mod db;
pub(crate) use db::Db;

mod gain_sampler;
pub(crate) use gain_sampler::GainSampler;

mod spectrum_sampler;
pub(crate) use spectrum_sampler::SpectrumSampler;

mod gain_smoother;

mod meter;

mod spectrum;

mod application;
pub use self::application::Application;
