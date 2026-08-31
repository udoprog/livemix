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
    Application::new(listener, db)
        .with_tracks_dir(TRACKS)
        .with_storage(Memory::new())
}
