//! Listing the folders on the desk's own machine for a folder picker in a
//! browser, which may be on another machine and so cannot browse them itself.

use std::path::{Path, PathBuf};

/// List the folders inside `folder`, named as [`api::ListFoldersRequest`]
/// names them. A folder that does not exist is listed as the nearest one
/// above it that does, so a picker opened on a path not made yet still opens
/// somewhere near it.
pub(crate) fn list_folders(folder: &str) -> api::ListFoldersResponse {
    let mut folder = clean(folder);

    while !folder.is_empty() && !path_of(&folder).is_dir() {
        folder = match folder.rsplit_once('/') {
            Some((parent, _)) => parent.to_owned(),
            None => String::new(),
        };
    }

    let path = path_of(&folder);

    let mut folders = Vec::new();
    let mut refusal = None;

    if folder.is_empty() && cfg!(windows) {
        folders = drives();
    } else {
        match std::fs::read_dir(&path) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());

                    if !is_dir {
                        continue;
                    }

                    let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                        continue;
                    };

                    folders.push(if folder.is_empty() {
                        name
                    } else {
                        format!("{folder}/{name}")
                    });
                }
            }
            Err(error) => {
                tracing::debug!(?error, ?path, "Listing folders");
                refusal = Some(api::ListFoldersRefusal::Unreadable);
            }
        }
    }

    folders.sort_by_key(|name| name.to_lowercase());

    let places = crate::sandbox::places()
        .into_iter()
        .map(|(kind, path)| api::FolderPlace {
            kind,
            folder: clean(&path.display().to_string()),
        })
        .collect();

    api::ListFoldersResponse {
        folder,
        path: path.display().to_string(),
        folders,
        places,
        refusal,
    }
}

/// A folder's name with its slashes made forward and none at either end.
fn clean(folder: &str) -> String {
    folder.replace('\\', "/").trim_matches('/').to_owned()
}

/// Where a folder is on this machine.
fn path_of(folder: &str) -> PathBuf {
    if cfg!(windows) {
        if folder.is_empty() {
            return PathBuf::new();
        }

        let mut path = folder.replace('/', "\\");

        if !path.contains('\\') {
            path.push('\\');
        }

        return PathBuf::from(path);
    }

    Path::new("/").join(folder)
}

/// The drives of a Windows machine, which stand at its top in place of a
/// root folder.
fn drives() -> Vec<String> {
    (b'A'..=b'Z')
        .map(|letter| format!("{}:", char::from(letter)))
        .filter(|drive| path_of(drive).is_dir())
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn folder_of(path: &Path) -> String {
        clean(&path.display().to_string())
    }

    #[test]
    fn a_folder_lists_its_folders_and_not_its_files() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        std::fs::create_dir(root.path().join("b"))?;
        std::fs::create_dir(root.path().join("A"))?;
        std::fs::create_dir(root.path().join(".hidden"))?;
        std::fs::write(root.path().join("take.wav"), b"")?;

        let folder = folder_of(root.path());
        let listed = list_folders(&folder);

        assert_eq!(listed.folder, folder);
        assert_eq!(listed.path, root.path().display().to_string());
        assert_eq!(
            listed.folders,
            [".hidden", "A", "b"].map(|name| format!("{folder}/{name}"))
        );
        assert_eq!(listed.refusal, None);
        Ok(())
    }

    #[test]
    fn a_missing_folder_lists_the_nearest_one_above_it() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let folder = folder_of(root.path());

        let listed = list_folders(&format!("/{folder}/not/made/yet/"));

        assert_eq!(listed.folder, folder);
        Ok(())
    }

    #[test]
    fn the_top_of_the_machine_is_the_root_folder() {
        let listed = list_folders("");

        assert_eq!(listed.folder, "");
        assert_eq!(listed.path, "/");
        assert!(listed.folders.iter().all(|name| !name.contains('/')));
    }
}
