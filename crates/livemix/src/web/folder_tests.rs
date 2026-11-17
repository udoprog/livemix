use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::{FolderContents, LibraryRefusal, RecordingId};

use crate::storage::{Memory, Storage};
use crate::tracks::import::Imported;
use crate::tracks::library_files::{create_folder, place};
use crate::tracks::peaks::Cache;

const TRACKS: &str = "/takes";

const IMPORTED: Imported = Imported {
    rate: 48_000,
    channels: 1,
    format: api::SampleFormat::Float32,
    frames: 5,
    signal: api::Signal::Audio,
    container: crate::tracks::file::Container::Wav,
};

fn desk(memory: &Arc<Memory>) -> crate::Shared {
    let config = crate::config::Config::new();
    let shared = crate::Shared::from_config(&config, memory.clone()).expect("a desk");
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    shared
}

/// A recording filed in `folder`, its file on `memory`.
fn filed(shared: &crate::Shared, memory: &Memory, folder: &str) -> (RecordingId, PathBuf) {
    let id = RecordingId::random();
    let state = shared.shared();
    state.add_library_recording(id, &IMPORTED, 1_000);
    let path = Path::new(TRACKS).join(state.recording(id).unwrap().file);
    memory.write(&path, b"audio").unwrap();
    assert_eq!(place(&state, id, Some(folder), None), Ok(true));
    (id, path)
}

async fn remove(
    shared: &crate::Shared,
    folder: &str,
    contents: FolderContents,
) -> Option<LibraryRefusal> {
    super::remove_library_folder(&shared.shared(), &Cache::default(), folder, contents).await
}

/// **Removing a folder sends what it holds to Trash** and drops it with
/// every folder inside it, leaving the folders beside it and the audio.
#[tokio::test]
async fn removing_a_folder_sends_its_recordings_to_trash() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (top, top_path) = filed(&shared, &memory, "Gig");
    let (deep, deep_path) = filed(&shared, &memory, "Gig/Set/Late");
    let (beside, _) = filed(&shared, &memory, "Gigs");
    assert_eq!(create_folder(&state, None, "Gig/Empty"), Ok(()));

    assert_eq!(remove(&shared, "Gig", FolderContents::Trash).await, None);

    assert!(state.recording(top).is_some_and(|r| r.removed));
    assert!(state.recording(deep).is_some_and(|r| r.removed));
    assert!(state.recording(beside).is_some_and(|r| !r.removed));
    assert!(memory.exists(&top_path) && memory.exists(&deep_path));
    assert_eq!(state.listed_library_folders(None), ["Gigs"]);
}

/// **Deleting a folder from the disk deletes what it holds for good**, but
/// keeps a file a recording outside it still plays.
#[tokio::test]
async fn deleting_a_folder_deletes_its_audio_but_keeps_a_shared_file() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (own, own_path) = filed(&shared, &memory, "Gig");
    let (shared_one, shared_path) = filed(&shared, &memory, "Gig/Set");
    let outside = state.copy_recording(shared_one, None).unwrap();
    assert_eq!(place(&state, outside, Some(""), None), Ok(true));

    assert_eq!(remove(&shared, "Gig", FolderContents::Delete).await, None);

    assert!(state.recording(own).is_none());
    assert!(!memory.exists(&own_path));
    assert!(state.recording(shared_one).is_none());
    assert!(
        memory.exists(&shared_path),
        "the copy outside still plays it"
    );
    assert!(state.recording(outside).is_some_and(|r| !r.removed));
    assert!(state.listed_library_folders(None).is_empty());
}

/// **A folder holding a take still being recorded is kept whole**: nothing
/// in it goes, so the folder is refused as busy rather than half removed.
#[tokio::test]
async fn a_folder_being_recorded_into_is_refused_and_kept() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (done, _) = filed(&shared, &memory, "Gig");

    let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
    let (live, _) = state
        .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
        .unwrap();
    state.name_recording(
        live,
        crate::tracks::recording_file(live, api::Signal::Audio),
    );
    assert_eq!(place(&state, live, Some("Gig/Set"), None), Ok(true));

    for contents in [FolderContents::Trash, FolderContents::Delete] {
        assert_eq!(
            remove(&shared, "Gig", contents).await,
            Some(LibraryRefusal::Busy)
        );
    }

    assert!(state.recording(done).is_some_and(|r| !r.removed));
    assert_eq!(state.listed_library_folders(None), ["Gig", "Gig/Set"]);
}

/// **Only the open project's folder is removed**: another Library's folder
/// of the same name, and what it holds, stay.
#[tokio::test]
async fn removing_a_folder_leaves_another_librarys_folder_of_that_name() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (unowned, _) = filed(&shared, &memory, "Gig");
    let project = state.save_project("Song", 1).unwrap();
    let (owned, _) = filed(&shared, &memory, "Gig");
    assert_eq!(state.recording(owned).unwrap().project, Some(project));

    assert_eq!(remove(&shared, "Gig", FolderContents::Trash).await, None);
    assert_eq!(
        remove(&shared, "Gig", FolderContents::Trash).await,
        Some(LibraryRefusal::Missing)
    );

    assert!(state.recording(owned).is_some_and(|r| r.removed));
    assert!(state.recording(unowned).is_some_and(|r| !r.removed));
    assert_eq!(state.listed_library_folders(None), ["Gig"]);
}
