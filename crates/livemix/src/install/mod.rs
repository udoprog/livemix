//! Putting livemix where the desktop can start it, and taking it out again.

mod platform;

use std::path::PathBuf;

use anyhow::Result;

/// Put livemix where the desktop lists what it can start, reporting what was
/// written.
pub async fn install() -> Result<Report> {
    self::platform::install().await
}

/// Take it back out, reporting what was actually there.
pub async fn uninstall() -> Result<Report> {
    self::platform::uninstall().await
}

/// The icon's theme name, if this platform has such a thing and it is actually
/// installed.
pub fn installed_icon() -> Option<String> {
    self::platform::installed_icon()
}

/// What livemix is called on the session bus, and therefore what its desktop
/// entry and its D-Bus service file are named.
pub const APP_ID: &str = "se.tedro.Livemix";

/// What an install or an uninstall did.
pub struct Report {
    pub paths: Vec<PathBuf>,
    pub notes: Vec<String>,
}
