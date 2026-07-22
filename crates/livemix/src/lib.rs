#[cfg(feature = "bundle")]
#[path = "bundle.rs"]
mod bundle;

#[cfg(not(feature = "bundle"))]
#[path = "api.rs"]
mod bundle;

mod audio_backend;
pub(crate) use audio_backend::AudioBackend;

pub(crate) mod web;

mod shared;
pub(crate) use shared::{Shared, SharedClient};

mod config;
pub(crate) use config::Config;

mod db;
pub(crate) use db::Db;

mod gain_sampler;
pub(crate) use gain_sampler::GainSampler;

mod application;
pub use self::application::Application;
