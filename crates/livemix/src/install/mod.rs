//! Putting livemix where the desktop can start it, and taking it out again.
//!
//! **What that means is the platform's, and almost nothing is shared.** A
//! freedesktop desktop is told about a program by a desktop entry, an icon and a
//! D-Bus service file written under the user's data directory; Windows is told
//! by a shortcut in the Start menu. The two have no file in common and no
//! directory in common, so what lives here is the handful of things that are
//! true of livemix rather than of either: what it is called, what it is for, and
//! the shape of the answer. See `platform` for the contract.
//!
//! Everything a backend writes is embedded rather than read from the source
//! tree, so an installed binary can be copied anywhere and still install
//! something that works.
//!
//! # Per-user, never system-wide
//!
//! Both backends write where the user running the command can write, and neither
//! asks for privileges. This is a command somebody runs as themselves: writing
//! into `/usr/share` or into the machine's Start menu would install livemix for
//! everyone on one person's say-so, and would need rights livemix has no
//! business holding.

mod platform;

use std::path::PathBuf;

use anyhow::Result;

/// Put livemix where the desktop lists what it can start, reporting what was
/// written.
pub async fn install() -> Result<Report> {
    self::platform::install().await
}

/// Take it back out, reporting what was actually there.
///
/// A file that is already gone is not an error: this is a statement about the
/// end state, so running it twice is not a failure the second time.
pub async fn uninstall() -> Result<Report> {
    self::platform::uninstall().await
}

/// The icon's theme name, if this platform has such a thing and it is actually
/// installed.
///
/// What an entry needs is the *name*, which a theme resolves; naming one that
/// was never installed is worse than naming none at all, since a desktop then
/// draws the broken-image placeholder rather than its generic icon. Asked of the
/// file system at the moment an entry is about to be written rather than once at
/// startup: `livemix --install` may well have been run since.
pub fn installed_icon() -> Option<String> {
    self::platform::installed_icon()
}

/// What livemix is called on the session bus, and therefore what its desktop
/// entry and its D-Bus service file are named.
///
/// The one name the three of them share. A desktop entry claiming
/// `DBusActivatable=true` under some other file name is one the bus will never
/// find the service for, and a service file naming a bus livemix does not claim
/// is a launcher waiting for a name that never appears, so this is exported
/// rather than restated, and `main` claims exactly this.
///
/// Not a bus name on Windows, where there is no bus — but it is still what one
/// running livemix is known by, and `instance` names its pipe after it, so it
/// stays here rather than moving into the backend that reads it as a bus.
pub const APP_ID: &str = "se.tedro.Livemix";

/// What an install or an uninstall did.
///
/// The notes are separate from the paths because they are not about the file
/// system: enabling an extension is the shell's own setting, and it can fail or
/// be impossible on a machine where every file was still written correctly.
pub struct Report {
    pub paths: Vec<PathBuf>,
    pub notes: Vec<String>,
}
