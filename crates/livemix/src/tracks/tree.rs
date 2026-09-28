//! **Paths under the takes folder**: how one is spelled in a recording row,
//! with `/` between the parts whatever the platform, and how to walk them.
//! Library folders are spelled the same way, though they are rows rather than
//! directories.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};

use crate::storage::Storage;

use super::retired;

/// How deep a walk goes, so a folder that loops back on itself through the
/// filesystem cannot keep it going forever.
const DEPTH: usize = 16;

/// `path` under `tracks`, spelled with `/`: what a recording row stores.
pub(crate) fn relative(tracks: &Path, path: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(tracks)
        .ok()?
        .components()
        .map(|part| match part {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;

    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Where the path `relative` names under `tracks`, or `None` for one that is
/// not a plain path down from it: empty, absolute, or climbing out.
pub(crate) fn resolve(tracks: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains(['\\', '\0']) {
        return None;
    }

    let mut path = tracks.to_path_buf();

    for part in relative.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return None;
        }

        path.push(part);
    }

    Some(path)
}

/// The folder part of a relative path, empty for one at the top.
pub(crate) fn folder_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The last part of a relative path.
pub(crate) fn file_name_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or(relative, |(_, name)| name)
}

/// A file name without its ending.
pub(crate) fn stem_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// `folder` and `name` joined into one relative path.
pub(crate) fn join(folder: &str, name: &str) -> String {
    match folder {
        "" => name.to_owned(),
        folder => format!("{folder}/{name}"),
    }
}

/// Whether a directory under the takes folder is one a walk leaves alone:
/// hidden, or the folder earlier desks moved removed takes into.
fn skipped(name: &str, depth: usize) -> bool {
    name.starts_with('.') || (depth == 0 && name == retired::DIRECTORY)
}

/// **Every file and folder under `tracks`**, each with its relative path, in
/// a stable order: `file` is called for each file and `folder` for each
/// folder, hidden ones and the removed-takes folder left out.
pub(crate) fn walk(
    storage: &dyn Storage,
    tracks: &Path,
    file: &mut dyn FnMut(&Path, String),
    folder: &mut dyn FnMut(&Path, String),
) -> Result<()> {
    walk_in(storage, tracks, tracks, 0, file, folder)
}

fn walk_in(
    storage: &dyn Storage,
    tracks: &Path,
    directory: &Path,
    depth: usize,
    file: &mut dyn FnMut(&Path, String),
    folder: &mut dyn FnMut(&Path, String),
) -> Result<()> {
    let mut entries = storage
        .list(directory)
        .with_context(|| anyhow::anyhow!("Reading {}", directory.display()))?;

    entries.sort();

    let mut directories = storage
        .directories(directory)
        .with_context(|| anyhow::anyhow!("Reading {}", directory.display()))?;

    directories.sort();

    for path in entries {
        if directories.contains(&path) {
            continue;
        }

        if let Some(relative) = relative(tracks, &path) {
            file(&path, relative);
        }
    }

    if depth >= DEPTH {
        return Ok(());
    }

    for child in directories {
        let Some(name) = child.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        if skipped(name, depth) {
            continue;
        }

        if let Some(relative) = relative(tracks, &child) {
            folder(&child, relative);
        }

        walk_in(storage, tracks, &child, depth + 1, file, folder)?;
    }

    Ok(())
}

/// Every file under `directory`, however deep, as [`walk`] finds them.
#[cfg(test)]
pub(crate) fn files(storage: &dyn Storage, directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();

    walk(
        storage,
        directory,
        &mut |path, _| found.push(path.to_owned()),
        &mut |_, _| {},
    )
    .expect("a walk through the takes folder");

    found
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{folder_of, join, resolve, stem_of};

    #[test]
    fn a_relative_path_stays_under_the_takes_folder() {
        let tracks = Path::new("/takes");

        assert_eq!(
            resolve(tracks, "a/b.wav").as_deref(),
            Some(Path::new("/takes/a/b.wav"))
        );

        for bad in [
            "",
            "/etc/passwd",
            "../x.wav",
            "a/../../x",
            "a//b",
            "a\\b",
            "./x",
        ] {
            assert_eq!(resolve(tracks, bad), None, "{bad:?}");
        }

        assert_eq!(folder_of("a/b/c.wav"), "a/b");
        assert_eq!(folder_of("c.wav"), "");
        assert_eq!(stem_of("Take 3.wav"), "Take 3");
        assert_eq!(stem_of(".wav"), ".wav");
        assert_eq!(join("", "x.wav"), "x.wav");
        assert_eq!(join("a", "x.wav"), "a/x.wav");
    }
}
