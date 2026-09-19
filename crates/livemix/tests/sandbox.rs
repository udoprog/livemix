//! What a confined process may reach, from outside the crate the way a suite
//! reaches it. Its own binary because confinement is for the life of the
//! process: the crate's unit tests run unconfined.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use livemix::Storage;
use livemix::storage::Disk;
use tokio::net::TcpListener;

/// The root every test here is confined to, made once for the process.
fn root() -> &'static Path {
    static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();

    ROOT.get_or_init(|| {
        let dir = tempfile::tempdir().expect("a directory to confine to");
        livemix::sandbox::confine(dir.path()).expect("confining this process");
        dir
    })
    .path()
}

/// Escapes are one list for the whole process, so the tests that read it take
/// turns.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let guard = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    root();
    _ = livemix::sandbox::take_escapes();
    guard
}

/// Somewhere that is certainly not under the root, and that nothing here ever
/// creates: the refusal comes before the filesystem is asked.
fn outside() -> PathBuf {
    Path::new("/livemix-sandbox-test-outside").join("tracks")
}

/// **Every directory livemix derives resolves under the root.**
#[test]
fn derived_directories_resolve_under_the_root() {
    let _turn = turn();

    let logs = livemix::logging::directory().expect("a log directory");
    assert!(logs.starts_with(root()), "logs at {}", logs.display());

    let db = livemix::sandbox::database().expect("a database path");
    assert!(db.starts_with(root()), "database at {}", db.display());

    assert!(livemix::sandbox::take_escapes().is_empty());
}

/// **Opening a database outside the root is refused and written down**, and
/// one kept in memory is not a path at all.
#[test]
fn a_database_outside_the_root_is_refused() {
    let _turn = turn();

    let path = outside().join("livemix.db");
    assert!(livemix::Db::open(&path).is_err());
    assert!(!path.exists());

    let uri = format!("file:{}?mode=rwc", path.display());
    assert!(livemix::Db::open(&uri).is_err());

    let escapes = livemix::sandbox::take_escapes();
    assert_eq!(escapes.len(), 2, "{escapes:?}");

    livemix::Db::open("file:sandbox-test?mode=memory&cache=shared").expect("a desk in memory");
    assert!(livemix::sandbox::take_escapes().is_empty());
}

/// **Takes on disk stay inside the root**: every operation outside it is
/// refused before it reaches the filesystem, and one inside goes through.
#[test]
fn takes_on_disk_outside_the_root_are_refused() {
    let _turn = turn();

    let take = outside().join("take.wav");

    assert!(Disk.list(&outside()).is_err());
    assert!(Disk.write(&take, b"RIFF").is_err());
    assert!(Disk.remove(&take).is_err());
    assert!(
        Disk.rename(&take, &outside().join("removed").join("take.wav"))
            .is_err()
    );
    assert!(Disk.open(&take).is_err());
    assert!(!outside().exists());

    let climbing = root().join("..").join("take.wav");
    assert!(Disk.write(&climbing, b"RIFF").is_err());

    assert_eq!(livemix::sandbox::take_escapes().len(), 6);

    let inside = root().join("data").join("take.wav");
    Disk.write(&inside, b"RIFF")
        .expect("a take inside the root");
    assert_eq!(Disk.read(&inside).expect("reading it back"), b"RIFF");
    Disk.remove(&inside).expect("removing it");

    assert!(livemix::sandbox::take_escapes().is_empty());
}

/// **A confined desk handed an autostart entry drops it and says so**, since
/// setting one writes into the desktop's own autostart folder.
#[test]
fn a_confined_desk_refuses_autostart() {
    let _turn = turn();

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime");

    runtime.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let db = livemix::Db::open("file:sandbox-autostart?mode=memory&cache=shared")
            .expect("a desk in memory");

        let app = livemix::testing::application(listener, db)
            .without_audio()
            .with_autostart(autostart::Autostart::new("livemix-sandbox-test"))
            .with_shutdown(async { livemix::Exit::Quit });

        app.run().await.expect("the desk to start and stop");
    });

    let escapes = livemix::sandbox::take_escapes();
    assert_eq!(escapes.len(), 1, "{escapes:?}");
    assert!(escapes[0].contains("autostart"), "{escapes:?}");
}
