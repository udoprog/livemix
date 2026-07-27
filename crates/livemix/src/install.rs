//! Putting livemix into the desktop's own menu, and taking it out again.
//!
//! Two files under the user's data directory: a desktop entry so the launcher
//! lists livemix, and the icon that entry names. Per-user rather than
//! system-wide, because this is a command the user runs as themselves — writing
//! into `/usr/share` would need privileges livemix has no business asking for,
//! and would install it for everyone on the machine on one person's say-so.
//!
//! This is *not* autostart, which is the `autostart` crate: that entry says
//! "launch this with the session" and lives in `autostart/`; this one says "this
//! program exists" and lives in `applications/`. They are the same file format,
//! which is why the escaping for both comes from [`autostart::desktop`] — see
//! there for why a second copy of those rules would be a bug waiting to happen.
//!
//! The icon is embedded rather than read from the source tree, so an installed
//! binary can be copied anywhere and still install a working entry. It is the
//! same drawing as the frontend's favicon, written by `cargo run -p tools --
//! icons`; see `crates/tools/src/icon.rs`.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use autostart::desktop;

/// What the entry and the icon are called. The icon is named without a path in
/// the entry, so the icon theme finds it by this name in any size it has.
const ID: &str = "livemix";

const NAME: &str = "livemix";
const DESCRIPTION: &str = "Low-latency PipeWire mixer";

/// Menu categories, per the desktop menu specification. `AudioVideo` is the main
/// category a mixer belongs to; `Audio` and `Mixer` narrow it for menus that
/// show subcategories.
const CATEGORIES: &str = "AudioVideo;Audio;Mixer;";

/// The icon itself, as markup. See the module docs for why it is embedded.
const ICON: &str = include_str!("../assets/livemix.svg");

/// Install the desktop entry and its icon, reporting what was written.
pub fn install() -> Result<Vec<PathBuf>> {
    let data = data_home()?;
    let entry = entry_path(&data);
    let icon = icon_path(&data);

    write(&icon, ICON.as_bytes())?;
    write(&entry, desktop_entry()?.as_bytes())?;

    Ok(vec![entry, icon])
}

/// The icon's theme name, if it is actually installed.
///
/// What an entry needs is the *name*, which a theme resolves; but naming one
/// that was never installed is worse than naming none at all, since a desktop
/// then draws the broken-image placeholder rather than its generic icon. So the
/// question is asked of the file system, at the moment an entry is about to be
/// written rather than once at startup — `livemix --install` may well have been
/// run since, and this is a file anything outside the process can remove.
///
/// Only this module can answer it: the name and the location are its.
pub fn installed_icon() -> Option<String> {
    let installed = data_home().is_ok_and(|data| icon_path(&data).is_file());
    installed.then(|| ID.to_owned())
}

/// Remove both files, reporting the ones that were actually there.
///
/// A file that is already gone is not an error: `--uninstall` is a statement
/// about the end state, and running it twice should not be a failure the second
/// time.
pub fn uninstall() -> Result<Vec<PathBuf>> {
    let data = data_home()?;
    let mut removed = Vec::new();

    for path in [entry_path(&data), icon_path(&data)] {
        match fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| anyhow!("Removing {}", path.display()));
            }
        }
    }

    Ok(removed)
}

fn entry_path(data: &Path) -> PathBuf {
    data.join("applications").join(format!("{ID}.desktop"))
}

/// Where the icon goes.
///
/// `hicolor` is the fallback theme every other theme inherits from, so an icon
/// here is found whichever theme the user has chosen. `scalable` rather than a
/// pixel size because this is SVG: one file answers every size the desktop asks
/// for.
fn icon_path(data: &Path) -> PathBuf {
    data.join("icons")
        .join("hicolor")
        .join("scalable")
        .join("apps")
        .join(format!("{ID}.svg"))
}

/// The entry itself.
///
/// `Exec` is whatever `current_exe` resolves to, with no arguments: the entry
/// launches livemix exactly as it is installed, and everything else about how it
/// runs is its own defaults. That means an entry written from a build directory
/// points *at that build directory*, which is the honest answer — it is the
/// binary that was asked to install itself.
fn desktop_entry() -> Result<String> {
    let exe = env::current_exe().context("Resolving the executable to launch")?;

    let Some(exe) = exe.to_str() else {
        bail!("Executable path is not valid UTF-8: {}", exe.display());
    };

    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={name}\n\
         Comment={description}\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories={categories}\n",
        name = desktop::escape(NAME),
        description = desktop::escape(DESCRIPTION),
        exec = desktop::exec([exe]),
        icon = desktop::escape(ID),
        categories = desktop::escape(CATEGORIES),
    ))
}

/// The data directory, per the XDG Base Directory specification.
///
/// A relative `XDG_DATA_HOME` is ignored rather than resolved, for the same
/// reason the autostart backend ignores a relative `XDG_CONFIG_HOME`: the
/// specification says such a value is invalid, and resolving it against the
/// working directory would put the entry somewhere no launcher reads.
fn data_home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_DATA_HOME") {
        let dir = PathBuf::from(dir);

        if dir.is_absolute() {
            return Ok(dir);
        }
    }

    let Some(home) = env::var_os("HOME") else {
        bail!("Neither XDG_DATA_HOME nor HOME is set");
    };

    Ok(PathBuf::from(home).join(".local").join("share"))
}

fn write(path: &Path, body: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| anyhow!("Creating {}", parent.display()))?;
    }

    fs::write(path, body).with_context(|| anyhow!("Writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{entry_path, icon_path};

    /// Both files are named after the same identifier, because the entry finds
    /// its icon by that name through the theme rather than by a path.
    #[test]
    fn the_entry_and_its_icon_go_where_the_desktop_looks() {
        let data = Path::new("/home/me/.local/share");

        assert_eq!(
            entry_path(data),
            Path::new("/home/me/.local/share/applications/livemix.desktop")
        );
        assert_eq!(
            icon_path(data),
            Path::new("/home/me/.local/share/icons/hicolor/scalable/apps/livemix.svg")
        );
    }
}
