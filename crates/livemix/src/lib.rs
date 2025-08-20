#[cfg(feature = "bundle")]
#[path = "bundle.rs"]
mod bundle;

#[cfg(not(feature = "bundle"))]
#[path = "api.rs"]
mod bundle;

mod audio_backend;
pub use audio_backend::AudioBackend;

pub mod web;

mod shared;
pub use shared::{Shared, SharedClient};

pub mod config;

mod gain_sampler;
pub use gain_sampler::GainSampler;
