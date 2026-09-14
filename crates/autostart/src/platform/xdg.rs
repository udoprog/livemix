//! The XDG backend: a desktop entry in `$XDG_CONFIG_HOME/autostart`.

use std::env;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};

use crate::desktop::{escape, exec};
use crate::{Autostart, SetError, SetFailure, Status};

pub(crate) async fn status(autostart: &Autostart) -> Result<Status> {
    let path = path(autostart)?;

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

pub(crate) async fn set(autostart: &Autostart, enabled: bool) -> Result<(), SetError> {
    let path = path(autostart).map_err(|error| SetError::new(SetFailure::Failed, error))?;

    let contents = match enabled {
        true => Some(
            entry(autostart)
                .map_err(|error| SetError::new(SetFailure::ResolvingExecutable, error))?,
        ),
        false => None,
    };

    blocking::spawn("autostart-write", move || write_entry(path, contents))
        .await
        .context("Autostart write panicked")
        .map_err(|error| SetError::new(SetFailure::Failed, error))?
}

fn write_entry(path: PathBuf, contents: Option<String>) -> Result<(), SetError> {
    match contents {
        Some(contents) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| anyhow!("Creating {}", parent.display()))
                    .map_err(|error| SetError::new(SetFailure::CreatingDirectory, error))?;
            }
            fs::write(&path, contents)
                .with_context(|| anyhow!("Writing {}", path.display()))
                .map_err(|error| SetError::new(SetFailure::WritingEntry, error))
        }
        None => match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SetError::new(
                SetFailure::RemovingEntry,
                anyhow!("Removing {}: {error}", path.display()),
            )),
        },
    }
}

fn path(autostart: &Autostart) -> Result<PathBuf> {
    Ok(config_home()?
        .join("autostart")
        .join(format!("{}.desktop", autostart.id())))
}

/// The configuration directory, per the XDG Base Directory specification.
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

    if let Some(icon) = autostart.icon() {
        writeln!(out, "Icon={}", escape(&icon))?;
    }

    out.push_str("Terminal=false\n");
    out.push_str("X-GNOME-Autostart-enabled=true\n");
    Ok(out)
}

/// Whether an installed entry is actually live.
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
    use super::{entry, is_enabled, write_entry};
    use crate::Autostart;
    use crate::SetFailure;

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

    #[test]
    fn filesystem_failures_keep_their_operation_stage() {
        let root = std::env::temp_dir().join(format!("livemix-autostart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let ancestor = root.join("ancestor");
        std::fs::write(&ancestor, b"file").unwrap();
        let error = write_entry(ancestor.join("entry"), Some("contents".into())).unwrap_err();
        assert_eq!(error.kind(), SetFailure::CreatingDirectory);

        let target = root.join("target");
        std::fs::create_dir(&target).unwrap();
        let error = write_entry(target.clone(), Some("contents".into())).unwrap_err();
        assert_eq!(error.kind(), SetFailure::WritingEntry);

        let error = write_entry(target, None).unwrap_err();
        assert_eq!(error.kind(), SetFailure::RemovingEntry);
        std::fs::remove_dir_all(root).unwrap();
    }
}
