//! Putting livemix where the desktop can start it, and taking it out again.
//!
//! What that means is the platform's and almost nothing is shared: a freedesktop
//! desktop is told by a desktop entry, an icon and a D-Bus service file, and
//! Windows by a shortcut in the Start menu. The two have no file and no directory
//! in common, so what lives here is what is true of livemix rather than of either.
//! See `platform` for the contract.
//!
//! Everything a backend writes is embedded rather than read from the source tree,
//! so an installed binary can be copied anywhere.
//!
//! Per-user, never system-wide: both backends write where the user running the
//! command can write, and neither asks for privileges.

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
