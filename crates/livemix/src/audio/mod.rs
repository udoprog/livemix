//! The mixer as the audio thread runs it.
//!
//! Blocking throughout, and it owns its thread for as long as livemix is up: a
//! cycle has a deadline, so a backend waits for the next one rather than sharing
//! a thread with anything that could be mid-await when a block arrives. See
//! `Application::run`, which is what gives it that thread and what asks for it to
//! be scheduled accordingly.
//!
//! **What livemix *is* does not live here.** The four phases of a cycle are
//! [`crate::mixer`], and they reach audio through [`Transport`] — an interface
//! that has never mentioned an audio stack, and which a test or a benchmark
//! satisfies with plain vectors. What lives here is the other side of that
//! interface: the one piece of livemix that has to be written once per audio
//! stack, because finding devices, negotiating a format, being handed a block and
//! being told when the next one is due are the four things no two of them agree
//! on.
//!
//! [`Transport`]: crate::mixer::Transport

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
