//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly four items:
//!
//! ```ignore
//! pub(crate) const SUPPORTED: bool;
//! pub(crate) fn current() -> u32;
//! pub(crate) async fn promote(thread: u32, priority: u32) -> Granted;
//! pub(crate) fn demote(thread: u32) -> anyhow::Result<()>;
//! ```
//!
//! `current` is called on the thread it names and answers whatever the platform
//! calls a thread; the value is opaque above this layer, and zero where there is
//! no such notion. `promote` tries every route the platform has, in whatever
//! order makes sense there, and says which one worked; a refusal is
//! [`Granted::Denied`] rather than an error, and the reason for each refusal is
//! logged rather than returned, since nothing above can act on it. `demote` is
//! the one call that may report failure, because giving up priority is not
//! something a platform is expected to refuse.
//!
//! Everything else is already decided here: which priority is asked for
//! ([`crate::PRIORITY`]), and that being refused is not a reason to stop the
//! mixer.
//!
//! ## What a backend does *not* answer for
//!
//! Anything that can only be done by the thread itself. `promote` is called from
//! whichever thread is watching the configuration, about a thread that is
//! somewhere else, so a mechanism that only ever affects its caller cannot be
//! reached through it — Windows` MMCSS is exactly that. Those live beside this
//! contract rather than inside it; see [`crate::ProAudio`].
//!
//! [`Granted::Denied`]: crate::Granted::Denied

cfg_select! {
    unix => {
        #[path = "platform/unix.rs"]
        mod imp;
    }
    windows => {
        #[path = "platform/windows.rs"]
        mod imp;
    }
    _ => {
        #[path = "platform/unsupported.rs"]
        mod imp;
    }
}

pub(crate) use self::imp::{SUPPORTED, current, demote, promote};
