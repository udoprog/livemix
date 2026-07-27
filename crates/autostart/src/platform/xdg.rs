//! The XDG backend: a desktop entry in `$XDG_CONFIG_HOME/autostart`.
//!
//! Every desktop worth the name reads this directory — KDE's Autostart page,
//! GNOME through gnome-session, XFCE's Session and Startup — so an entry written
//! here is one the user can also see and untick where they would expect to. That
//! is the deciding property: a mechanism livemix can *read* is the only kind
//! that can answer [`status`].
//!
//! `org.freedesktop.portal.Background` is the D-Bus route to the same thing and
//! is what a sandboxed build would have to use, but `RequestBackground` only
//! ever *asks* for autostart: there is no call which reads back whether it is
//! on. It therefore belongs beside this backend for the Flatpak case rather than
//! instead of it, which is why livemix, shipped as an ordinary binary, writes the
//! entry directly.

use std::env;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};

use crate::desktop::{escape, exec};
use crate::{Autostart, Status};

pub(crate) async fn status(autostart: &Autostart) -> Result<Status> {
    let path = path(autostart)?;

    // Read on the runtime rather than handed to a blocking pool: this is a stat
    // and at most a few hundred bytes out of the config directory, and it is
    // polled often enough that a task spawn would cost more than the read does.
    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Status {
                supported: true,
                enabled: false,
            });
        }
        Err(error) => {
            return Err(error).with_context(|| anyhow!("Reading {}", path.display()));
        }
    };

    Ok(Status {
        supported: true,
        enabled: is_enabled(&contents),
    })
}

pub(crate) async fn set(autostart: &Autostart, enabled: bool) -> Result<()> {
    let path = path(autostart)?;

    // Built before the move so that a failure to name the executable is
    // reported as itself rather than from inside a blocking task.
    let contents = match enabled {
        true => Some(entry(autostart)?),
        false => None,
    };

    // Unlike the read above, this creates a directory and writes through to
    // disk, which is worth keeping off the runtime.
    blocking::spawn("autostart-write", move || -> Result<()> {
        match contents {
            Some(contents) => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)
                        .with_context(|| anyhow!("Creating {}", parent.display()))?;
                }

                fs::write(&path, contents).with_context(|| anyhow!("Writing {}", path.display()))
            }
            // Removing the entry rather than marking it `Hidden=true`, which is
            // what a desktop does when unticking an entry it did not write:
            // this one is livemix's, so taking it away leaves nothing behind to
            // disagree with.
            None => match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error).with_context(|| anyhow!("Removing {}", path.display())),
            },
        }
    })
    .await
    .context("Autostart write panicked")?
}

fn path(autostart: &Autostart) -> Result<PathBuf> {
    Ok(config_home()?
        .join("autostart")
        .join(format!("{}.desktop", autostart.id())))
}

/// The configuration directory, per the XDG Base Directory specification.
///
/// A relative `XDG_CONFIG_HOME` is ignored rather than resolved: the
/// specification says such a value is invalid, and resolving it against whatever
/// the process happens to have as a working directory would write the entry
/// somewhere no desktop is going to read it.
fn config_home() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME") {
        let dir = PathBuf::from(dir);

        if dir.is_absolute() {
            return Ok(dir);
        }
    }

    let Some(home) = env::var_os("HOME") else {
        bail!("Neither XDG_CONFIG_HOME nor HOME is set");
    };

    Ok(PathBuf::from(home).join(".config"))
}

/// The desktop entry livemix installs for itself.
fn entry(autostart: &Autostart) -> Result<String> {
    let argv = autostart.command()?;

    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Type=Application\n");
    out.push_str("Version=1.0\n");
    writeln!(out, "Name={}", escape(autostart.name()))?;

    if !autostart.description().is_empty() {
        writeln!(out, "Comment={}", escape(autostart.description()))?;
    }

    writeln!(out, "Exec={}", exec(&argv))?;

    // Only when there is one to name. An entry pointing at an icon that is not
    // installed draws the broken-image placeholder in a startup-applications
    // list, which is worse than the generic one an entry with no `Icon` gets.
    if let Some(icon) = autostart.icon() {
        writeln!(out, "Icon={}", escape(&icon))?;
    }

    out.push_str("Terminal=false\n");
    // Written out explicitly so that re-enabling overwrites a `false` left
    // behind by GNOME, which disables an entry by rewriting this key rather
    // than by removing the file.
    out.push_str("X-GNOME-Autostart-enabled=true\n");
    Ok(out)
}

/// Whether an installed entry is actually live.
///
/// A file being present is not enough: both of the ways a desktop turns an entry
/// off leave it in place. KDE and the specification use `Hidden`; GNOME uses a
/// key of its own. Either one counts.
fn is_enabled(contents: &str) -> bool {
    let mut in_entry = false;

    for line in contents.lines() {
        let line = line.trim();

        if let Some(group) = line.strip_prefix('[') {
            in_entry = group.strip_suffix(']') == Some("Desktop Entry");
            continue;
        }

        if !in_entry {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        match (key.trim(), value.trim()) {
            ("Hidden", "true") => return false,
            ("X-GNOME-Autostart-enabled", "false") => return false,
            _ => {}
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::{entry, is_enabled};
    use crate::Autostart;

    /// An entry names an icon only when there is one to name, and asks for it at
    /// the moment it is written rather than when the `Autostart` was built.
    #[test]
    fn the_icon_is_named_only_when_there_is_one() {
        let bare = Autostart::new("livemix");
        assert!(!entry(&bare).unwrap().contains("Icon="));

        let missing = Autostart::new("livemix").with_icon(|| None);
        assert!(!entry(&missing).unwrap().contains("Icon="));

        let installed = Autostart::new("livemix").with_icon(|| Some("livemix".to_owned()));
        assert!(entry(&installed).unwrap().contains("\nIcon=livemix\n"));
    }

    /// Both of the ways a desktop turns an entry off, and the case where it has
    /// left it on.
    #[test]
    fn disabled_entries_are_recognised() {
        let base = "[Desktop Entry]\nType=Application\nName=livemix\n";

        assert!(is_enabled(base));
        assert!(!is_enabled(&format!("{base}Hidden=true\n")));
        assert!(!is_enabled(&format!(
            "{base}X-GNOME-Autostart-enabled=false\n"
        )));
        assert!(is_enabled(&format!("{base}Hidden=false\n")));
    }

    /// A key of the same name in some other group says nothing about this one.
    #[test]
    fn only_the_desktop_entry_group_counts() {
        let contents = "[Desktop Entry]\nName=livemix\n\n[Other Group]\nHidden=true\n";
        assert!(is_enabled(contents));
    }
}
