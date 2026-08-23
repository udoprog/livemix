//! The audio thread's doorbell.
//!
//! Two of these stand between the runtime and the mixer: one that says a
//! shutdown has been asked for, and one that says the control plane has left
//! client events to be picked up. Neither carries anything — what changed is
//! read out of shared state once the thread is awake — so all either has to do
//! is survive being raised more often than it is answered, and be something the
//! backend's own wait can be woken by.
//!
//! That last part is why this is a platform question rather than a channel. A
//! backend waits the way its audio stack wants to be waited on; the doorbell has
//! to fit *inside* that wait rather than beside it, or the mixer is a thread
//! that hears the door only when the graph happens to knock.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one type and three items:
//!
//! ```ignore
//! pub(crate) struct Wake;
//! impl Wake {
//!     pub(crate) fn new() -> std::io::Result<Self>;
//!     pub(crate) fn signal(&self) -> std::io::Result<()>;
//!     pub(crate) fn take(&self) -> std::io::Result<bool>;
//! }
//! ```
//!
//! `signal` is called from anywhere, including a thread that is not allowed to
//! block, so it must not. `take` answers whether the doorbell had been raised
//! since it was last taken and clears it in the same breath; it must never wait
//! for one, because it is called for every wakeup and most wakeups are the audio
//! stack's rather than this.
//!
//! **Raising it twice before it is taken is one ring, not two.** Nothing counts
//! these, and a backend that answered a stale second ring would do a whole
//! control-plane pass for events it had already consumed.
//!
//! Whatever a backend's wait is built on, the doorbell has to be something that
//! wait accepts. A platform is free to expose that as an extra inherent item
//! beside the three above — Linux hands out its file descriptor, which is how
//! the PipeWire backend adds it to the same poller the graph is waited on with.

#[cfg(target_os = "linux")]
#[path = "wake/linux.rs"]
mod imp;

#[cfg(target_os = "windows")]
#[path = "wake/windows.rs"]
mod imp;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[path = "wake/unsupported.rs"]
mod imp;

pub(crate) use self::imp::Wake;
