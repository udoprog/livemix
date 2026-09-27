//! **Where a desk may reach on the machine it runs on.**
//!
//! Every directory livemix derives from the platform -- its data, logs and
//! configuration, and the desktop's own data home -- is resolved here and
//! nowhere else; `sandbox_ban` holds the rest of the crate to that. A process
//! that runs desks under test is *confined* ([`confine`]): from then on those
//! directories resolve under the root it was given instead of the user's own,
//! a path handed in from outside that falls outside the root is refused and
//! written down as an escape, and the desk keeps off the machine's ports:
//! it moves no listener, takes datagrams only on a port the system picks, and
//! dials only desks this same process is serving.
//!
//! Escapes are kept rather than panicked on, so the desk goes on running and
//! the suite can fail the test that caused one by name; see [`take_escapes`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Result, bail};
use parking_lot::Mutex;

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

/// A process's confinement, once it has one.
struct Confinement {
    root: PathBuf,
    serving: Mutex<HashSet<u16>>,
    escapes: Mutex<Vec<String>>,
    bind_observers: Arc<Mutex<HashMap<u16, BindObservation>>>,
}

static CONFINED: OnceLock<Confinement> = OnceLock::new();

/// **Confine every desk this process runs to `root`**, for the rest of its
/// life. There is no way back out, and a second call only succeeds if it names
/// the same root: a process whose desks answered to two roots would be one
/// whose checks meant nothing.
pub fn confine(root: impl Into<PathBuf>) -> Result<()> {
    let root = root.into();

    if !root.is_absolute() {
        bail!("A sandbox root must be absolute, not {}", root.display());
    }

    let confinement = CONFINED.get_or_init(|| Confinement {
        root: root.clone(),
        serving: Mutex::new(HashSet::new()),
        escapes: Mutex::new(Vec::new()),
        bind_observers: Arc::default(),
    });

    if confinement.root != root {
        bail!(
            "This process is already confined to {}, not {}",
            confinement.root.display(),
            root.display()
        );
    }

    Ok(())
}

struct BindObservation {
    expected: Vec<api::Bind>,
    seen: Arc<Mutex<Vec<api::Bind>>>,
}

impl BindObservation {
    fn record(&self, bind: &api::Bind) -> bool {
        if !self.expected.contains(bind) {
            return false;
        }
        self.seen.lock().push(bind.clone());
        true
    }
}

/// An observation of refused binds for one confined listener. Dropping it
/// restores ordinary escape reporting for that listener.
pub struct BindAttempts {
    observers: Arc<Mutex<HashMap<u16, BindObservation>>>,
    listener_port: u16,
    seen: Arc<Mutex<Vec<api::Bind>>>,
}

impl BindAttempts {
    /// Read only this listener's matched attempts.
    pub fn snapshot(&self) -> Vec<api::Bind> {
        self.seen.lock().clone()
    }
}

impl Drop for BindAttempts {
    fn drop(&mut self) {
        self.observers.lock().remove(&self.listener_port);
    }
}

/// Observe exact expected bind requests from a single confined listener.
/// Every request is still refused; unexpected requests remain escapes.
pub fn observe_bind_attempts(listener_port: u16, expected: Vec<api::Bind>) -> Result<BindAttempts> {
    let Some(confined) = CONFINED.get() else {
        bail!("Bind observations require a confined process");
    };
    register_bind_observer(
        Arc::clone(&confined.bind_observers),
        listener_port,
        expected,
    )
}

fn register_bind_observer(
    registry: Arc<Mutex<HashMap<u16, BindObservation>>>,
    listener_port: u16,
    expected: Vec<api::Bind>,
) -> Result<BindAttempts> {
    let mut observers = registry.lock();
    if observers.contains_key(&listener_port) {
        bail!("Listener {listener_port} already has a bind observer");
    }
    let seen = Arc::default();
    observers.insert(
        listener_port,
        BindObservation {
            expected,
            seen: Arc::clone(&seen),
        },
    );
    drop(observers);
    Ok(BindAttempts {
        observers: registry,
        listener_port,
        seen,
    })
}

pub(crate) fn observed_bind_attempt(listener_port: Option<u16>, bind: &api::Bind) -> bool {
    let Some(confined) = CONFINED.get() else {
        return false;
    };
    record_bind_attempt(&confined.bind_observers.lock(), listener_port, bind)
}

fn record_bind_attempt(
    observers: &HashMap<u16, BindObservation>,
    listener_port: Option<u16>,
    bind: &api::Bind,
) -> bool {
    listener_port
        .and_then(|port| observers.get(&port))
        .is_some_and(|observer| observer.record(bind))
}

/// The root this process is confined to, if it is.
pub fn root() -> Option<&'static Path> {
    CONFINED.get().map(|confinement| confinement.root.as_path())
}

/// Whether this process runs its desks confined.
#[inline]
pub fn is_confined() -> bool {
    CONFINED.get().is_some()
}

/// Every escape written down since the last call, emptying the list.
pub fn take_escapes() -> Vec<String> {
    match CONFINED.get() {
        Some(confinement) => std::mem::take(&mut *confinement.escapes.lock()),
        None => Vec::new(),
    }
}

/// Write down that a confined desk reached for something outside its root.
pub(crate) fn escape(what: impl Into<String>) {
    let what = what.into();

    tracing::error!("A confined desk reached outside its sandbox: {what}");

    if let Some(confinement) = CONFINED.get() {
        confinement.escapes.lock().push(what);
    }
}

/// Whether `path`, which `what` names, is somewhere this process may use:
/// always when it is not confined, and only under the root when it is. A path
/// refused here has already been written down as an escape.
pub(crate) fn admit(path: &Path, what: &str) -> bool {
    let Some(confinement) = CONFINED.get() else {
        return true;
    };

    let climbs = path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir));

    if path.is_absolute() && !climbs && path.starts_with(&confinement.root) {
        return true;
    }

    escape(format!(
        "{what} at {}, outside {}",
        path.display(),
        confinement.root.display()
    ));

    false
}

/// livemix's own directories: the platform's, or the root's when confined.
pub(crate) fn project() -> Option<Dirs> {
    if let Some(root) = root() {
        return Some(Dirs {
            data: root.join("data").join("livemix"),
            data_local: root.join("data").join("livemix"),
            config: root.join("config").join("livemix"),
        });
    }

    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")?;

    Some(Dirs {
        data: dirs.data_dir().to_owned(),
        data_local: dirs.data_local_dir().to_owned(),
        config: dirs.config_dir().to_owned(),
    })
}

/// The user's own folders a folder picker offers as shortcuts, where they
/// exist: the home folder and, on Linux, the XDG user directories. A confined
/// process offers only its root, as home.
pub(crate) fn places() -> Vec<(api::PlaceKind, PathBuf)> {
    if let Some(root) = root() {
        return vec![(api::PlaceKind::Home, root.to_owned())];
    }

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
/// where menu entries and icons are installed -- or the root's when confined.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn data_home() -> Result<PathBuf> {
    if let Some(root) = root() {
        return Ok(root.join("data"));
    }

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

/// Say that a desk in this process serves on `port`, which makes it one a
/// confined desk may dial.
pub(crate) fn serving(port: u16) {
    if let Some(confinement) = CONFINED.get() {
        confinement.serving.lock().insert(port);
    }
}

/// Whether a desk may dial `host:port`: always when unconfined, and only a
/// desk this process serves on loopback when confined. A refusal is not an
/// escape -- dialing a peer that is not there is an ordinary thing for a test
/// to do -- but it never leaves the process.
pub(crate) fn may_dial(host: &str, port: u16) -> bool {
    let Some(confinement) = CONFINED.get() else {
        return true;
    };

    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");

    loopback && confinement.serving.lock().contains(&port)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// **An unconfined process admits anything and dials anywhere.** The
    /// crate's unit tests run unconfined, so this is also what they rely on.
    #[test]
    fn an_unconfined_process_is_not_held_back() {
        if super::is_confined() {
            return;
        }

        assert!(super::admit(Path::new("/anywhere"), "a test"));
        assert!(super::may_dial("stage-left", 8140));
        assert!(super::take_escapes().is_empty());
    }
}

#[cfg(test)]
mod bind_observation_tests {
    use super::*;

    #[test]
    fn expected_binds_are_observed_only_for_the_registered_listener() {
        let expected = api::Bind::local();
        let mut other = expected.clone();
        other.port = 8157;
        let observers = Arc::default();
        let handle = register_bind_observer(Arc::clone(&observers), 12345, vec![expected.clone()])
            .expect("register");
        assert!(
            register_bind_observer(Arc::clone(&observers), 12345, vec![expected.clone()]).is_err()
        );
        assert!(!record_bind_attempt(
            &observers.lock(),
            Some(54321),
            &expected
        ));
        assert!(!record_bind_attempt(&observers.lock(), None, &expected));
        assert!(!record_bind_attempt(&observers.lock(), Some(12345), &other));
        assert!(handle.snapshot().is_empty());
        assert!(record_bind_attempt(
            &observers.lock(),
            Some(12345),
            &expected
        ));
        assert_eq!(handle.snapshot(), vec![expected.clone()]);
        drop(handle);
        assert!(!record_bind_attempt(
            &observers.lock(),
            Some(12345),
            &expected
        ));
    }
}
