//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly three items:
//!
//! ```ignore
//! pub(crate) async fn install() -> anyhow::Result<Report>;
//! pub(crate) async fn uninstall() -> anyhow::Result<Report>;
//! pub(crate) fn installed_icon() -> Option<String>;
//! ```
//!
//! `install` puts livemix where the desktop lists the things it can start, and
//! `uninstall` takes it back out. What that *is* differs completely between the
//! two written so far — one writes a desktop entry, an icon and a D-Bus service
//! file under the user's data directory; the other writes a single shortcut into
//! the Start menu — and neither shape is a subset of the other, which is why the
//! whole of it is the platform's rather than a path or two.
//!
//! Both are `async` because a backend may have to tell a session service that
//! something appeared, which `xdg` does and `windows` does not.
//!
//! **`uninstall` is a statement about the end state, not an undo log.** Running
//! it twice is not a failure the second time, and running it against a machine
//! livemix was never installed on is not one either: a file that is already gone
//! is the outcome that was asked for. Both backends are written that way.
//!
//! [`Report`] is what came of it, and is answered rather than printed so that
//! `main` decides how to say it. The paths are what was actually written or
//! actually removed — not what would have been — so a report with nothing in it
//! is how "there was nothing there" reaches the caller.
//!
//! [`Report`]: super::Report

#[cfg(all(unix, not(target_os = "macos")))]
#[path = "platform/xdg.rs"]
mod imp;

#[cfg(target_os = "windows")]
#[path = "platform/windows.rs"]
mod imp;

#[cfg(not(any(all(unix, not(target_os = "macos")), target_os = "windows")))]
#[path = "platform/unsupported.rs"]
mod imp;

pub(crate) use self::imp::{install, installed_icon, uninstall};
