use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::{LibraryRefusal, RecordingId};

use super::{
    create_folder, file_import, move_folder, place, remove_folder, rename_folder, upload_name,
};
use crate::shared::Shared;
use crate::storage::{Memory, Storage};
use crate::tracks::import::Imported;

const TRACKS: &str = "/takes";

const IMPORTED: Imported = Imported {
    rate: 48_000,
    channels: 1,
    format: api::SampleFormat::Float32,
    frames: 5,
    signal: api::Signal::Audio,
    container: crate::tracks::file::Container::Wav,
};

/// A desk keeping its takes in `storage`, under [`TRACKS`].
fn desk(storage: Arc<dyn Storage>) -> Shared {
    let config = crate::config::Config::new();
    let shared = Shared::from_config(&config, storage).expect("a desk");
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    shared
}

/// A recording in the Library, its file on `memory`.
fn recording(shared: &Shared, memory: &Memory, started: u64) -> RecordingId {
    let id = RecordingId::random();
    let state = shared.shared();
    state.add_library_recording(id, &IMPORTED, started);

    let file = state.recording(id).expect("the row").file;
    memory.write(&at(&file), b"audio").expect("a write");
    id
}

fn at(relative: &str) -> PathBuf {
    Path::new(TRACKS).join(relative)
}

/// Every file on `memory`, which nothing here may change.
fn on_disk(memory: &Memory) -> Vec<PathBuf> {
    let mut files = Vec::new();

    crate::tracks::tree::walk(
        memory,
        Path::new(TRACKS),
        &mut |path, _| files.push(path.to_owned()),
        &mut |_, _| {},
    )
    .expect("a walk");

    files
}

/// **A recording is kept by its identifier**, and naming or filing it changes
/// its row and nothing on the disk.
#[test]
fn naming_and_filing_change_only_the_row() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);

    let row = state.recording(id).expect("the row");
    assert_eq!(
        row.file,
        crate::tracks::recording_file(id, api::Signal::Audio)
    );
    assert_eq!(row.library_name(), crate::tracks::file::stem(1_000, id));
    let before = on_disk(&memory);

    assert_eq!(place(&state, id, Some("Drums/Kit"), Some("Kick")), Ok(true));
    assert_eq!(
        place(&state, id, Some("Drums/Kit"), Some("Kick")),
        Ok(false)
    );

    let row = state.recording(id).expect("the row");
    assert_eq!(
        row.file,
        crate::tracks::recording_file(id, api::Signal::Audio)
    );
    assert_eq!(row.library_name(), "Kick");
    assert_eq!(row.library_folder(), "Drums/Kit");
    assert_eq!(state.listed_library_folders(None), ["Drums", "Drums/Kit"]);

    assert_eq!(place(&state, id, Some(""), None), Ok(true));
    let row = state.recording(id).expect("the row");
    assert_eq!(row.library_name(), "Kick");
    assert_eq!(row.library_folder(), "");
    assert_eq!(
        state.listed_library_folders(None),
        ["Drums", "Drums/Kit"],
        "a folder filed into is kept once emptied"
    );

    assert_eq!(on_disk(&memory), before, "the disk changed");
}

/// **Two recordings in one folder are never called the same**, and names that
/// cannot be one are refused; neither changes the row.
#[test]
fn a_taken_or_reserved_name_is_refused() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let first = recording(&shared, &memory, 1_000);
    let second = recording(&shared, &memory, 2_000);

    assert_eq!(place(&state, first, None, Some("Take")), Ok(true));
    assert_eq!(
        place(&state, second, None, Some("Take")),
        Err(LibraryRefusal::Exists)
    );
    assert_eq!(place(&state, second, Some("Other"), Some("Take")), Ok(true));
    assert_eq!(
        place(&state, second, Some(""), None),
        Err(LibraryRefusal::Exists)
    );

    for (name, refusal) in [
        ("", LibraryRefusal::Empty),
        ("   ", LibraryRefusal::Empty),
        ("two\nlines", LibraryRefusal::Reserved),
        ("tab\there", LibraryRefusal::Reserved),
    ] {
        assert_eq!(
            place(&state, first, None, Some(name)),
            Err(refusal),
            "{name:?}"
        );
    }

    let long = "x".repeat(300);

    for name in [
        ".hidden",
        "a/b",
        "What? <live> \\ \"take\" | 1:2 *",
        long.as_str(),
    ] {
        assert_eq!(place(&state, first, None, Some(name)), Ok(true), "{name:?}");
        assert_eq!(state.recording(first).unwrap().library_name(), name);
    }

    assert_eq!(place(&state, first, None, Some("Take")), Ok(true));

    assert_eq!(
        place(&state, first, Some("a//b"), None),
        Err(LibraryRefusal::Empty)
    );
    assert_eq!(state.recording(first).unwrap().library_name(), "Take");
    assert_eq!(state.recording(second).unwrap().library_folder(), "Other");
}

/// **Folders are rows**: made with the folders above them, renamed with
/// everything in them, and removed only once nothing is in them.
#[test]
fn a_folder_is_made_renamed_and_removed_in_the_rows() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);
    let before = on_disk(&memory);

    assert_eq!(create_folder(&state, None, "Drums/Kit"), Ok(()));
    assert_eq!(create_folder(&state, None, "What? <live>"), Ok(()));
    assert_eq!(
        create_folder(&state, None, "Two\nlines"),
        Err(LibraryRefusal::Reserved)
    );
    assert_eq!(
        rename_folder(&state, None, "What? <live>", "a/b"),
        Err(LibraryRefusal::Reserved)
    );
    assert_eq!(remove_folder(&state, None, "What? <live>"), Ok(()));
    assert_eq!(
        create_folder(&state, None, "Drums"),
        Err(LibraryRefusal::Exists)
    );
    assert_eq!(create_folder(&state, None, "Empty"), Ok(()));
    assert_eq!(
        state.listed_library_folders(None),
        ["Drums", "Drums/Kit", "Empty"]
    );

    assert_eq!(place(&state, id, Some("Drums/Kit"), None), Ok(true));

    assert_eq!(
        rename_folder(&state, None, "Drums", "Empty"),
        Err(LibraryRefusal::Exists)
    );
    assert_eq!(
        rename_folder(&state, None, "Nowhere", "Else"),
        Err(LibraryRefusal::Missing)
    );
    assert_eq!(rename_folder(&state, None, "Drums", "Perc"), Ok(()));
    assert_eq!(
        state.listed_library_folders(None),
        ["Empty", "Perc", "Perc/Kit"]
    );
    assert_eq!(state.recording(id).unwrap().library_folder(), "Perc/Kit");

    assert_eq!(
        remove_folder(&state, None, "Perc"),
        Err(LibraryRefusal::NotEmpty),
        "a folder holding a folder"
    );
    assert_eq!(
        remove_folder(&state, None, "Perc/Kit"),
        Err(LibraryRefusal::NotEmpty),
        "a folder holding a recording"
    );
    assert_eq!(place(&state, id, Some(""), None), Ok(true));
    assert_eq!(remove_folder(&state, None, "Perc/Kit"), Ok(()));
    assert_eq!(remove_folder(&state, None, "Perc"), Ok(()));
    assert_eq!(
        remove_folder(&state, None, "Perc"),
        Err(LibraryRefusal::Missing)
    );
    assert_eq!(state.listed_library_folders(None), ["Empty"]);

    assert_eq!(on_disk(&memory), before, "the disk changed");
}

/// **Library folders and names outlive a restart**: they are written to the
/// database, an empty folder included.
#[tokio::test]
async fn folders_and_names_survive_a_restart() {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);

    let memory = Arc::new(Memory::new());
    let db = crate::Db::open(format!("file:library-files-{n}?mode=memory&cache=shared"))
        .expect("a database")
        .without_default_desk();
    let config = db.load().await.expect("a load");
    let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
    shared.set_db(db.clone());
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    let client = shared.notify_client();

    let id = recording(&shared, &memory, 1_000);
    let state = shared.shared();
    assert_eq!(create_folder(&state, None, "Empty"), Ok(()));
    assert_eq!(place(&state, id, Some("Drums/Kit"), Some("Kick")), Ok(true));

    db.drain(&client);
    db.flush(&client).await.expect("a flush");

    let config = db.load().await.expect("a load");
    let reloaded = Shared::from_config(&config, memory.clone()).expect("a desk");
    let state = reloaded.shared();
    let row = state.recording(id).expect("the row");

    assert_eq!(row.library_name(), "Kick");
    assert_eq!(row.library_folder(), "Drums/Kit");
    assert_eq!(
        state.listed_library_folders(None),
        ["Drums", "Drums/Kit", "Empty"]
    );
}

/// **An imported recording is named after the file it came from**, without
/// the file's ending; a name taken in its folder gets the next free number,
/// and a file whose name is no name keeps the one the desk gave it.
#[test]
fn an_import_is_named_after_its_file() {
    assert_eq!(upload_name("Kick.wav"), Some("Kick"));
    assert_eq!(upload_name("Take.one.wav"), Some("Take.one"));
    assert_eq!(upload_name("C:\\takes\\Snare.wav"), Some("Snare"));
    assert_eq!(upload_name(".wav"), Some(".wav"));
    assert_eq!(upload_name("   "), None);
    assert_eq!(upload_name(""), None);

    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let first = recording(&shared, &memory, 1_000);
    let second = recording(&shared, &memory, 2_000);
    let third = recording(&shared, &memory, 3_000);
    let unnamed = recording(&shared, &memory, 4_000);
    let stamped = state.recording(unnamed).unwrap().library_name().to_owned();

    file_import(&state, first, "Drums", Some("Kick"));
    file_import(&state, second, "Drums", Some("Kick"));
    file_import(&state, third, "", Some("Kick"));
    file_import(&state, unnamed, "Bad\nFolder", None);

    let placed = |id| {
        let recording = state.recording(id).unwrap();
        (
            recording.library_folder().to_owned(),
            recording.library_name().to_owned(),
        )
    };

    assert_eq!(placed(first), ("Drums".to_owned(), "Kick".to_owned()));
    assert_eq!(placed(second), ("Drums".to_owned(), "Kick 2".to_owned()));
    assert_eq!(placed(third), (String::new(), "Kick".to_owned()));
    assert_eq!(placed(unnamed), (String::new(), stamped));
    assert!(
        state
            .listed_library_folders(None)
            .contains(&"Drums".to_owned())
    );
}

/// **A folder moves into another with what it holds**, and never into itself
/// or a folder inside it, nor where its name is taken.
#[test]
fn a_folder_moves_into_another_but_not_into_itself() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = recording(&shared, &memory, 1_000);

    assert_eq!(create_folder(&state, None, "Gig/Set"), Ok(()));
    assert_eq!(create_folder(&state, None, "Old"), Ok(()));
    assert_eq!(create_folder(&state, None, "Old/Set"), Ok(()));
    assert_eq!(place(&state, id, Some("Gig/Set"), None), Ok(true));

    assert_eq!(
        move_folder(&state, None, "Gig", "Gig"),
        Err(LibraryRefusal::Inside)
    );
    assert_eq!(
        move_folder(&state, None, "Gig", "Gig/Set"),
        Err(LibraryRefusal::Inside)
    );
    assert_eq!(
        move_folder(&state, None, "Gig/Set", "Old"),
        Err(LibraryRefusal::Exists)
    );
    assert_eq!(
        move_folder(&state, None, "Gig", "Nowhere"),
        Err(LibraryRefusal::Missing)
    );

    assert_eq!(move_folder(&state, None, "Gig", "Old"), Ok(()));
    assert_eq!(
        state.listed_library_folders(None),
        ["Old", "Old/Gig", "Old/Gig/Set", "Old/Set"]
    );
    assert_eq!(state.recording(id).unwrap().library_folder(), "Old/Gig/Set");

    assert_eq!(move_folder(&state, None, "Old/Gig", ""), Ok(()));
    assert_eq!(state.recording(id).unwrap().library_folder(), "Gig/Set");
}
