//! The platform layer.
//!
//! # Adding a platform
//!
//! A backend is one module exposing exactly two items:
//!
//! ```ignore
//! pub(crate) async fn status(autostart: &Autostart) -> anyhow::Result<Status>;
//! pub(crate) async fn set(autostart: &Autostart, enabled: bool) -> anyhow::Result<()>;
//! ```
//!
//! `status` answers both halves of the question separately: whether the platform
//! has a mechanism at all, and whether livemix is currently installed into it. A
//! backend which can only *ask* for autostart and never read it back cannot
//! implement this contract on its own; see `xdg` for why that rules the desktop
//! portal out as the sole mechanism.
//!
//! Both are `async` because a backend may well have to talk to a session service
//! to answer at all, even though the one written so far only touches a file.
//! `Autostart::command` is where the argv to be installed comes from, so a
//! backend never works out how to relaunch livemix for itself.

use crate::{Autostart, SetError, SetFailure};

cfg_select! {
    unix => {
        #[path = "platform/xdg.rs"]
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

pub(crate) use self::imp::status;

pub(crate) async fn set(autostart: &Autostart, enabled: bool) -> Result<(), SetError> {
    imp::set(autostart, enabled)
        .await
        .map_err(|source| SetError::new(SetFailure::Failed, source))
}
