//! The mixer as the audio thread runs it.

// `pub(crate)` so the mixer's own tests can drive a strip being taken apart,
// which is a control-plane act with a consequence the cycle has to carry out;
// see `Processor::midi_pending`.
pub(crate) mod control;

// Compiled everywhere though only one backend asks for it: what is in it is
// arithmetic about two clocks, and the whole reason it is not inside that
// backend is that a platform livemix cannot build on is a platform whose rules
// nothing checks. See the module's own note.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod pacing;

mod platform;
pub(crate) use self::platform::{
    AudioBackend, is_compiled as audio_backend_is_compiled, preferred as preferred_audio_backend,
    statuses as audio_backend_statuses,
};
