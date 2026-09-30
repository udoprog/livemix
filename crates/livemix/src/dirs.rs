//! The directories livemix keeps its data, logs and configuration in.

use std::path::PathBuf;

use anyhow::{Result, bail};

/// The directories livemix keeps its own things in.
#[derive(Debug, Clone)]
pub(crate) struct Dirs {
    /// Recordings, by default: `$XDG_DATA_HOME/livemix`.
    pub(crate) data: PathBuf,
    /// Logs: the same place on Linux, the local rather than roaming one on
    /// Windows.
    pub(crate) data_local: PathBuf,
    /// The configuration database: `$XDG_CONFIG_HOME/livemix`.
    pub(crate) config: PathBuf,
}

/// livemix's own directories.
pub(crate) fn project() -> Option<Dirs> {
    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")?;

    Some(Dirs {
        data: dirs.data_dir().to_owned(),
        data_local: dirs.data_local_dir().to_owned(),
        config: dirs.config_dir().to_owned(),
    })
}

/// The user's own folders a folder picker offers as shortcuts, where they
/// exist: the home folder and, on Linux, the XDG user directories.
pub(crate) fn places() -> Vec<(api::PlaceKind, PathBuf)> {
    let Some(user) = directories_next::UserDirs::new() else {
        return Vec::new();
    };

    let home = user.home_dir().to_owned();

    let found = [
        (api::PlaceKind::Home, Some(home.as_path())),
        (api::PlaceKind::Desktop, user.desktop_dir()),
        (api::PlaceKind::Documents, user.document_dir()),
        (api::PlaceKind::Downloads, user.download_dir()),
        (api::PlaceKind::Music, user.audio_dir()),
        (api::PlaceKind::Pictures, user.picture_dir()),
        (api::PlaceKind::Videos, user.video_dir()),
    ];

    found
        .into_iter()
        .filter_map(|(kind, dir)| Some((kind, dir?.to_owned())))
        .filter(|(kind, dir)| *kind == api::PlaceKind::Home || *dir != home)
        .filter(|(_, dir)| dir.is_dir())
        .collect()
}

/// Where the configuration database is when none is named.
pub fn database() -> Option<PathBuf> {
    Some(project()?.config.join("livemix.db"))
}

/// The desktop's data directory, per the XDG Base Directory specification --
/// where menu entries and icons are installed.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn data_home() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
        let dir = PathBuf::from(dir);

        if dir.is_absolute() {
            return Ok(dir);
        }
    }

    let Some(home) = std::env::var_os("HOME") else {
        bail!("Neither XDG_DATA_HOME nor HOME is set");
    };

    Ok(PathBuf::from(home).join(".local").join("share"))
}
