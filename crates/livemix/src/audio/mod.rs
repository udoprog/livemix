//! The mixer as the audio thread runs it.

pub(crate) mod control;
mod instrument;

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod pacing;

mod platform;
pub(crate) use self::platform::{
    AudioBackend, Identity, is_compiled as audio_backend_is_compiled,
    preferred as preferred_audio_backend, statuses as audio_backend_statuses,
};
