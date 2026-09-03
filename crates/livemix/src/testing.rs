//! **The one way a test starts a livemix.**

use tokio::net::TcpListener;

use crate::storage::Memory;
use crate::{Application, Db};

/// Where a test's takes are named: a name that means nothing to a filesystem,
/// so that a stray write to disk fails rather than lands somewhere real.
const TRACKS: &str = "/livemix-takes";

/// **Start a livemix for a test**, keeping its takes in memory rather than on
/// the machine running the suite.
pub fn application(listener: TcpListener, db: Db) -> Application {
    seeded(listener, db, |_| {})
}

/// The same, with the take storage written to before the desk reads it. A test
/// that needs a set-aside take has no other way to make one: retiring is a
/// consequence of recording, and a test does not record.
pub fn seeded(
    listener: TcpListener,
    db: Db,
    write: impl FnOnce(&dyn crate::Storage),
) -> Application {
    let storage = Memory::new();
    write(&storage);

    Application::new(listener, db)
        .with_tracks_dir(TRACKS)
        .with_storage(storage)
}

/// Where a retired take would sit, for a test that seeds one.
pub fn retired_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(TRACKS).join("removed").join(name)
}
