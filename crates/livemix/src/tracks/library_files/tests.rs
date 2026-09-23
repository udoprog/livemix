use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::{LibraryRefusal, RecordingId};

use super::{create_folder, migrate, place, remove_folder, rename_folder};
use crate::shared::Shared;
use crate::storage::{Handle, Memory, Storage};
use crate::tracks::{file, import::Imported, retired};

const TRACKS: &str = "/takes";

const IMPORTED: Imported = Imported {
    rate: 48_000,
    channels: 1,
    format: api::SampleFormat::Float32,
    frames: 5,
    signal: api::Signal::Audio,
};

/// A desk keeping its takes in `storage`, under [`TRACKS`].
fn desk(storage: Arc<dyn Storage>) -> Shared {
    let config = crate::config::Config::new();
    let shared = Shared::from_config(&config, storage).expect("a desk");
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    shared
}

/// A recording in the Library, its file and summary on `memory`.
fn recording(shared: &Shared, memory: &Memory, started: u64) -> RecordingId {
    let id = RecordingId::random();
    let state = shared.shared();
    state.add_library_recording(id, &IMPORTED, started);

    let name = state.recording(id).expect("the row").file;
    let path = Path::new(TRACKS).join(&name);
    memory.write(&path, b"audio").expect("a write");
    memory
        .write(&state.track_files().peaks_path(id).unwrap(), b"summary")
        .expect("a write");
    id
}

fn at(relative: &str) -> PathBuf {
    Path::new(TRACKS).join(relative)
}

/// **A rename moves audio and keeps the identifier-keyed summary**, and the Library shows the name without the ending.
#[test]
fn a_rename_moves_audio_and_keeps_the_identifier_summary() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);

    assert_eq!(place(&state, id, None, Some("Take 3")), Ok(true));

    let row = state.recording(id).expect("the row");
    assert_eq!(row.file, "Take 3.wav");
    assert_eq!(memory.read(&at("Take 3.wav")).unwrap(), b"audio");
    assert_eq!(
        memory
            .read(&state.track_files().peaks_path(id).unwrap())
            .unwrap(),
        b"summary"
    );
    assert_eq!(memory.list(Path::new(TRACKS)).unwrap().len(), 1);

    let listed = state.library_recordings();
    assert_eq!(listed[0].name, "Take 3");
    assert_eq!(listed[0].folder, "");

    assert_eq!(place(&state, id, None, Some("Take 3")), Ok(false));
}

/// **Filing moves the file into the folder, making it on the way**, however
/// deep, and back out again.
#[test]
fn filing_moves_the_file_into_a_real_folder() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);
    let name = state.recording(id).unwrap().file;

    assert_eq!(place(&state, id, Some("Drums/Kit"), None), Ok(true));

    let row = state.recording(id).unwrap();
    assert_eq!(row.file, format!("Drums/Kit/{name}"));
    assert_eq!(state.library_recordings()[0].folder, "Drums/Kit");
    assert!(memory.exists(&at(&row.file)));
    assert!(memory.is_dir(&at("Drums")));

    assert_eq!(place(&state, id, Some(""), None), Ok(true));
    assert_eq!(state.recording(id).unwrap().file, name);
    assert!(memory.exists(&at(&name)));
}

/// **Nothing is ever replaced**: a name already taken is refused, and the
/// file and the row are left as they were.
#[test]
fn a_name_already_there_is_refused() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let first = recording(&shared, &memory, 1_000);
    let second = recording(&shared, &memory, 2_000);

    assert_eq!(place(&state, first, None, Some("Kick")), Ok(true));

    let before = state.recording(second).unwrap().file;
    assert_eq!(
        place(&state, second, None, Some("Kick")),
        Err(LibraryRefusal::Exists)
    );
    assert_eq!(state.recording(second).unwrap().file, before);
    assert!(memory.exists(&at(&before)));

    memory.write(&at("Stray.wav"), b"not ours").unwrap();
    assert_eq!(
        place(&state, second, None, Some("Stray")),
        Err(LibraryRefusal::Exists)
    );
    assert_eq!(memory.read(&at("Stray.wav")).unwrap(), b"not ours");
}

/// Names a file cannot have are refused before the disk is asked.
#[test]
fn a_name_a_file_cannot_have_is_refused() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);

    for (name, refusal) in [
        ("", LibraryRefusal::Empty),
        ("   ", LibraryRefusal::Empty),
        ("a/b", LibraryRefusal::Reserved),
        (".hidden", LibraryRefusal::Reserved),
        ("what?", LibraryRefusal::Reserved),
        ("tab\there", LibraryRefusal::Reserved),
        (&"x".repeat(300), LibraryRefusal::TooLong),
    ] {
        assert_eq!(
            place(&state, id, None, Some(name)),
            Err(refusal),
            "{name:?}"
        );
    }

    for folder in ["../out", "a//b", "removed", "removed/x"] {
        assert!(place(&state, id, Some(folder), None).is_err(), "{folder:?}");
    }

    assert_eq!(memory.list(Path::new(TRACKS)).unwrap().len(), 1);
}

/// Storage that refuses every rename, the way a read-only disk does.
struct ReadOnly(Arc<Memory>);

impl Storage for ReadOnly {
    fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        self.0.open(path)
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
        self.0.create(path)
    }

    fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        self.0.list(directory)
    }

    fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
        self.0.directories(directory)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.0.is_dir(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        self.0.create_dir(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.0.remove_dir(path)
    }

    fn rename_dir(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::ReadOnlyFilesystem.into())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.0.remove(path)
    }

    fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::ReadOnlyFilesystem.into())
    }
}

/// **A change the disk refuses changes nothing**, and says what the disk said.
#[test]
fn a_refused_move_leaves_the_row_and_the_file_as_they_were() {
    let memory = Arc::new(Memory::new());
    let shared = desk(Arc::new(ReadOnly(memory.clone())));
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);
    let before = state.recording(id).unwrap();

    assert_eq!(
        place(&state, id, None, Some("Take 3")),
        Err(LibraryRefusal::ReadOnly)
    );

    let after = state.recording(id).unwrap();
    assert_eq!(after.file, before.file);
    assert_eq!(after.name, before.name);
    assert!(memory.exists(&at(&before.file)));
    assert!(!memory.exists(&at("Take 3.wav")));

    assert_eq!(create_folder(&state, "Drums"), Ok(()));
    assert_eq!(
        rename_folder(&state, "Drums", "Perc"),
        Err(LibraryRefusal::ReadOnly)
    );
    assert!(memory.is_dir(&at("Drums")));
}

/// A take being recorded into is not moved out from under the recorder.
#[test]
fn a_recording_being_made_is_not_moved() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
    let (id, _) = state
        .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 1_000)
        .unwrap();

    assert_eq!(
        place(&state, id, None, Some("Take")),
        Err(LibraryRefusal::Missing),
        "a take with no file yet is not in the Library to be moved"
    );

    let stem = file::stem(1_000, id);
    memory.write(&at(&file::wav_name(&stem)), b"audio").unwrap();
    assert!(state.relocate_recording(id, file::wav_name(&stem)));

    assert_eq!(
        place(&state, id, None, Some("Take")),
        Err(LibraryRefusal::Busy)
    );
}

/// **Folders are directories**: made, renamed with everything in them, and
/// removed only once nothing is in them.
#[test]
fn a_folder_is_made_renamed_and_removed_on_the_disk() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let deep = recording(&shared, &memory, 1_000);
    let shallow = recording(&shared, &memory, 2_000);

    assert_eq!(create_folder(&state, "Drums"), Ok(()));
    assert_eq!(create_folder(&state, "Drums"), Err(LibraryRefusal::Exists));
    assert!(memory.is_dir(&at("Drums")));
    assert_eq!(super::folders(&state), ["Drums"]);

    place(&state, deep, Some("Drums/Kit"), Some("Snare")).unwrap();
    place(&state, shallow, Some("Drums"), Some("Kick")).unwrap();

    assert_eq!(rename_folder(&state, "Drums", "Perc"), Ok(()));
    assert_eq!(state.recording(deep).unwrap().file, "Perc/Kit/Snare.wav");
    assert_eq!(state.recording(shallow).unwrap().file, "Perc/Kick.wav");
    assert!(memory.exists(&state.track_files().peaks_path(deep).unwrap()));
    assert!(!memory.is_dir(&at("Drums")));

    assert_eq!(remove_folder(&state, "Perc"), Err(LibraryRefusal::NotEmpty));
    assert_eq!(state.recording(shallow).unwrap().file, "Perc/Kick.wav");

    place(&state, shallow, Some(""), None).unwrap();
    assert_eq!(
        remove_folder(&state, "Perc"),
        Err(LibraryRefusal::NotEmpty),
        "a folder holding only a folder is not empty either"
    );

    place(&state, deep, Some(""), None).unwrap();
    assert_eq!(remove_folder(&state, "Perc/Kit"), Ok(()));
    assert_eq!(remove_folder(&state, "Perc"), Ok(()));
    assert!(!memory.is_dir(&at("Perc")));
    assert!(super::folders(&state).is_empty());

    assert_eq!(create_folder(&state, "Notes"), Ok(()));
    memory.write(&at("Notes/notes.txt"), b"mine").unwrap();
    assert_eq!(
        remove_folder(&state, "Notes"),
        Err(LibraryRefusal::NotEmpty)
    );
    assert_eq!(memory.read(&at("Notes/notes.txt")).unwrap(), b"mine");
}

/// **The once-only move onto the disk** files and names every recording as
/// the Library showed it, carries a removed one's mark along, and leaves
/// alone -- and answers -- one whose place is taken, one whose name the disk
/// cannot hold, and one whose file is not there.
#[test]
fn the_move_onto_the_disk_leaves_what_it_cannot_do_and_says_so() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let set = |id, folder: &str, name: &str| {
        let key = |field: api::ConfigField| field.key();
        state.set_recording_config(
            id,
            key(api::ConfigField::Folder),
            api::Value::from(folder.to_owned()),
        );
        state.set_recording_config(
            id,
            key(api::ConfigField::Name),
            api::Value::from(name.to_owned()),
        );
    };

    let filed = recording(&shared, &memory, 1_000);
    set(filed, "Drums", "Kick");

    let taken = recording(&shared, &memory, 2_000);
    set(taken, "Drums", "Kick");

    let refused = recording(&shared, &memory, 3_000);
    set(refused, "", "a: b");

    let gone = recording(&shared, &memory, 4_000);
    set(gone, "Old", "Gone");
    memory
        .remove(&at(&state.recording(gone).unwrap().file))
        .unwrap();

    let removed = recording(&shared, &memory, 5_000);
    set(removed, "Out", "");
    let removed_file = state.recording(removed).unwrap().file;
    retired::retire(
        &*memory,
        Path::new(TRACKS),
        &at(&removed_file),
        api::RetiredPass::LibraryRemoved,
        retired::Recorded::No,
    )
    .unwrap();
    state.set_recording_removed(removed, true);

    let untouched = recording(&shared, &memory, 6_000);
    let untouched_file = state.recording(untouched).unwrap().file;

    let taken_file = state.recording(taken).unwrap().file;
    let refused_file = state.recording(refused).unwrap().file;

    let mut unmoved = migrate(&state);
    unmoved.sort_by(|a, b| a.file.cmp(&b.file));

    assert_eq!(state.recording(filed).unwrap().file, "Drums/Kick.wav");
    assert!(memory.exists(&state.track_files().peaks_path(filed).unwrap()));

    let moved = state.recording(removed).unwrap().file;
    assert_eq!(moved, format!("Out/{removed_file}"));
    assert!(memory.exists(&retired::note_path(&at(&moved))));
    assert_eq!(
        retired::list(
            &*memory,
            Path::new(TRACKS),
            &crate::tracks::retired::Known::new()
        )
        .unwrap()[0]
            .file,
        moved,
        "still marked removed, where it went"
    );

    assert_eq!(state.recording(untouched).unwrap().file, untouched_file);
    assert_eq!(state.recording(taken).unwrap().file, taken_file);
    assert_eq!(state.recording(refused).unwrap().file, refused_file);
    assert!(memory.exists(&at(&taken_file)));
    assert!(memory.exists(&at(&refused_file)));

    let mut expected = vec![
        (
            taken_file.clone(),
            "Drums/Kick.wav".to_owned(),
            LibraryRefusal::Exists,
        ),
        (
            refused_file.clone(),
            "a: b.wav".to_owned(),
            LibraryRefusal::Reserved,
        ),
        (
            state.recording(gone).unwrap().file,
            "Old/Gone.wav".to_owned(),
            LibraryRefusal::Missing,
        ),
    ];
    expected.sort();

    let mut got = unmoved
        .into_iter()
        .map(|unmoved| (unmoved.file, unmoved.wanted, unmoved.refusal))
        .collect::<Vec<_>>();
    got.sort();

    assert_eq!(got, expected);
}

/// A desk with a database of its own in memory, its takes in `memory`, and one
/// recording already written to the database.
async fn desk_with_db(memory: &Arc<Memory>) -> (Shared, crate::Db, RecordingId) {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);

    let db = crate::Db::open(format!("file:library-files-{id}?mode=memory&cache=shared"))
        .expect("a database")
        .without_default_desk();
    let config = db.load().await.expect("a load");
    let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
    shared.set_db(db.clone());
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));

    let client = shared.notify_client();
    let recording_id = recording(&shared, memory, 1_000);

    assert!(db.drain(&client));
    db.flush(&client).await.expect("a flush");

    (shared, db, recording_id)
}

/// Where the database, read afresh, says a recording's file is.
async fn stored_file(db: &crate::Db, memory: &Arc<Memory>, id: RecordingId) -> String {
    let config = db.load().await.expect("a load");
    let reloaded = Shared::from_config(&config, memory.clone()).expect("a desk");
    let file = reloaded.shared().recording(id).expect("the row").file;
    file
}

/// **A move is in the database the moment it is on the disk**, not whenever
/// the next write of the desk's state comes round.
#[tokio::test]
async fn a_move_is_written_with_the_rename() {
    let memory = Arc::new(Memory::new());
    let (shared, db, id) = desk_with_db(&memory).await;

    let moving = shared.clone();
    let placed = blocking::spawn("test-place", move || {
        place(&moving.shared(), id, Some("Drums"), Some("Kick"))
    })
    .await
    .expect("the task");

    assert_eq!(placed, Ok(true));
    assert!(memory.exists(&at("Drums/Kick.wav")));
    assert_eq!(stored_file(&db, &memory, id).await, "Drums/Kick.wav");
}

/// **A move whose rows will not commit is put back**: the file is where it
/// was, and neither the desk nor the database says otherwise.
#[tokio::test]
async fn a_move_that_will_not_commit_is_put_back() {
    let memory = Arc::new(Memory::new());
    let (shared, db, id) = desk_with_db(&memory).await;
    let before = shared.shared().recording(id).unwrap().file;

    db.fail_next_commit();

    let moving = shared.clone();
    let placed = blocking::spawn("test-place", move || {
        place(&moving.shared(), id, Some("Drums"), Some("Kick"))
    })
    .await
    .expect("the task");

    assert_eq!(placed, Err(LibraryRefusal::Failed));
    assert!(memory.exists(&at(&before)), "the file was not put back");
    assert!(memory.exists(&shared.shared().track_files().peaks_path(id).unwrap()));
    assert!(!memory.exists(&at("Drums/Kick.wav")));
    assert_eq!(shared.shared().recording(id).unwrap().file, before);
    assert_eq!(stored_file(&db, &memory, id).await, before);

    let moving = shared.clone();
    let folder = blocking::spawn("test-folder", move || {
        let state = moving.shared();
        create_folder(&state, "Drums")?;
        place(&state, id, Some("Drums"), None)?;
        state.db().expect("the database").fail_next_commit();
        rename_folder(&state, "Drums", "Perc")
    })
    .await
    .expect("the task");

    assert_eq!(folder, Err(LibraryRefusal::Failed));
    assert!(memory.is_dir(&at("Drums")));
    assert!(!memory.is_dir(&at("Perc")));
    assert_eq!(
        stored_file(&db, &memory, id).await,
        format!("Drums/{before}")
    );
}
