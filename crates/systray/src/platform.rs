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
//!     controls: &mut watch::Receiver<Vec<Control>>,
//!     devices: &mut watch::Receiver<Vec<Device>>,
//!     widgets: &mut watch::Receiver<Vec<Widget>>,
//!     closing: &mut watch::Receiver<bool>,
//! ) -> anyhow::Result<()>;
//! ```
//!
//! It draws whatever the platform calls a tray icon from the [`Status`] it is
//! given, waits on `status` for a new one, and returns when the icon is gone.
//! Returning `Err` is how a backend says the platform could not give it an icon
//! at all; that is reported and otherwise ignored, since a mixer with no tray is
//! still a mixer.
//!
//! `controls` is the second half of that, and the one a backend may decline: the
//! strips the desktop is offered as volume sliders, and `Tray::command` is how a
//! press on one is passed back. A platform with nowhere to draw a slider simply
//! never reads it, exactly as one with no menu never draws a menu.
//!
//! `devices` is the same for the latency devices a menu offers as checkable
//! items, a check passed back as `Command::SetDeviceActive`.
//!
//! `widgets` are the controls pinned to the tray, each drawn by its
//! `WidgetKind`, a press passed back as `Command::SetWidget` with the position
//! it asks for (`Widget::nudged` decides a nudge once for every backend).
//!
//! Everything else is already decided for it: `Tray::open` opens the web UI,
//! `Tray::quit` asks the application to stop, `Status` renders itself to a
//! `Level` and three lines of text, and `Tray::pixmaps` hands back the [`Pixmap`]s
//! the caller configured for that level, already in ARGB32. A backend which
//! reaches past those is deciding something twice.
//!
//! [`Pixmap`]: crate::Pixmap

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

#[cfg(any(windows, test))]
#[path = "platform/windows_menu.rs"]
mod windows_menu;

pub(crate) use self::imp::run;
