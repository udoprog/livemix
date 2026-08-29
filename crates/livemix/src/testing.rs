//! **The one way a test starts a livemix.**
//!
//! An [`Application`] that was not told where to keep takes resolves the
//! *machine's* own tracks directory and writes to the real filesystem. The pass
//! that runs at startup then sets aside every recording there that the run's
//! database does not name, and a test database names none of them, so the pass
//! collects the lot. `crates/cli`'s suite built its server by hand and did
//! exactly that: a run of it retired the takes out of the developer's own
//! tracks directory, with nothing in the suite to say it had.
//!
//! Isolation used to be a pair of builder calls that each suite made for
//! itself, which is a pair a suite can simply not make. It is this function
//! instead, and [`Application::with_tracks_dir`] and
//! [`Application::with_storage`] are not reachable from outside this crate, so
//! a test cannot arrive at the machine's directory by forgetting.

use tokio::net::TcpListener;

use crate::storage::Memory;
use crate::{Application, Db};

/// Where a test's takes are named: a name that means nothing to a filesystem,
/// so that a stray write to disk fails rather than lands somewhere real.
const TRACKS: &str = "/livemix-takes";

/// **Start a livemix for a test**, keeping its takes in memory rather than on
/// the machine running the suite.
///
/// **Never build an [`Application`] by hand in a test.** One built by hand
/// records into, and reaps, the real tracks directory of whoever ran the suite;
/// see this module. Everything else about the run is still the caller's to
/// choose, since this settles only where takes go.
pub fn application(listener: TcpListener, db: Db) -> Application {
    Application::new(listener, db)
        .with_tracks_dir(TRACKS)
        .with_storage(Memory::new())
}
