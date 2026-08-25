//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly one type and three items:
//!
//! ```ignore
//! pub(crate) struct Primary;
//! pub(crate) async fn acquire(id: &str) -> Option<Primary>;
//! pub(crate) async fn serve(primary: Primary, url: String) -> anyhow::Result<()>;
//! pub(crate) async fn reload_services() -> crate::Reload;
//! ```
//!
//! `acquire` answers `None` only when another instance was found *and* was
//! successfully asked to show itself; that is the one case where this process
//! has nothing left to do. Every other outcome is `Some`, including a platform
//! that cannot tell one instance from another and a machine with no bus to ask:
//! a mixer that would not start because it could not find out whether it was
//! alone is worse than a second mixer, which the port bind refuses anyway.
//!
//! `serve` answers activation requests until the process ends or the connection
//! goes, and returning `Err` is how it reports that whatever it was serving on
//! has gone away. That is logged and otherwise ignored, since the mixer is still
//! a mixer without it.
//!
//! `reload_services` tells whatever registry the platform activates through that
//! a service description has been written or removed. A platform with no such
//! registry answers [`Reload::NoBus`], which is not a failure: it is what
//! "nothing to tell" looks like.
//!
//! What an activation *does* is not a backend's to decide ([`crate::activated`]
//! is), so a new platform is a new module here and no change anywhere else.
//!
//! [`Reload::NoBus`]: crate::Reload::NoBus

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

pub(crate) use self::imp::{Primary, acquire, reload_services, serve};
