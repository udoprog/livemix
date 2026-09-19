//! **The one way a test starts a livemix.**

use std::sync::Arc;

use tokio::net::TcpListener;

use crate::storage::Memory;
use crate::{Application, Db};

/// Where a test's takes are named: a name that means nothing to a filesystem,
/// so that a stray write to disk fails rather than lands somewhere real.
pub const TRACKS: &str = "/livemix-takes";

/// **Start a livemix for a test**, keeping its takes in memory rather than on
/// the machine running the suite, and confining the process it runs in (see
/// [`crate::sandbox`]) if nothing has yet.
pub fn application(listener: TcpListener, db: Db) -> Application {
    seeded(listener, db, |_| {}).0
}

/// The same, with the take storage written to before the desk reads it, and
/// handed back so a caller can go on writing to it (or corrupting a take
/// already on disk) after the desk has started -- see
/// `e2e::Session::storage`. A test on the default fixture that needs a
/// set-aside take seeds it here: retiring is a consequence of recording, and
/// that fixture does not record.
pub fn seeded(
    listener: TcpListener,
    db: Db,
    write: impl FnOnce(&dyn crate::Storage),
) -> (Application, Arc<Memory>) {
    if !crate::sandbox::is_confined() {
        let root = std::env::temp_dir().join(format!("livemix-sandbox-{}", std::process::id()));
        _ = crate::sandbox::confine(root);
    }

    if let Ok(address) = listener.local_addr() {
        crate::sandbox::serving(address.port());
    }

    let storage = Arc::new(Memory::new());
    write(&*storage);

    (
        Application::new(listener, db, storage.clone()).with_tracks_dir(TRACKS),
        storage,
    )
}

/// Where a retired take would sit, for a test that seeds one.
pub fn retired_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(TRACKS).join("removed").join(name)
}

/// **A MIDI take as a file, for a test that needs one to import.** A browser
/// test on the default fixture records nothing, so this is how it puts notes
/// in front of a piano roll; one registered `(internal_audio)` records them
/// itself.
///
/// It goes through the writer the desk itself uses rather than laying the bytes
/// out again, so a test cannot go on passing against a format that has moved.
pub fn midi_take(rate: u32, messages: &[(u64, u32, &[u8])]) -> anyhow::Result<Vec<u8>> {
    use crate::Storage;

    let storage = Memory::new();
    let path = std::path::Path::new("/fixture.lmid");

    let mut writer = crate::tracks::midi::create(&storage, path, rate)?;

    for &(frame, kind, data) in messages {
        writer.push(frame, kind, data)?;
    }

    writer.finalize()?;
    Ok(storage.read(path)?)
}

/// The control kind a MIDI 1.0 message travels as, so a fixture can say which
/// kind it is writing without the number being spelled out again.
pub const MIDI_1_0: u32 = crate::tracks::midi::MIDI_1_0;
