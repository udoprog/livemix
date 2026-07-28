//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one item:
//!
//! ```ignore
//! pub(crate) async fn run(
//!     tray: &Tray,
//!     status: &mut watch::Receiver<Status>,
//! ) -> anyhow::Result<()>;
//! ```
//!
//! It draws whatever the platform calls a tray icon from the [`Status`] it is
//! given, waits on `status` for a new one, and returns when the icon is gone.
//! Returning `Err` is how a backend says the platform could not give it an icon
//! at all; that is reported and otherwise ignored, since a mixer with no tray is
//! still a mixer.
//!
//! Everything else is already decided for it: `Tray::open` opens the web UI,
//! `Tray::quit` asks the application to stop, `Status` renders itself to a
//! `Level` and three lines of text, and `Tray::pixmaps` hands back the [`Pixmap`]s
//! the caller configured for that level, already in ARGB32. A backend which
//! reaches past those is deciding something twice.
//!
//! [`Pixmap`]: crate::Pixmap

#[cfg(target_os = "linux")]
#[path = "platform/linux.rs"]
mod imp;

#[cfg(not(target_os = "linux"))]
#[path = "platform/unsupported.rs"]
mod imp;

pub(crate) use self::imp::run;
