use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::storage::{Memory, Storage};
use crate::tracks::file;
use crate::tracks::import::Imported;

const TRACKS: &str = "/takes";

const IMPORTED: Imported = Imported {
    rate: 48_000,
    channels: 1,
    format: api::SampleFormat::Float32,
    frames: 5,
    signal: api::Signal::Audio,
};

fn desk(memory: &Arc<Memory>) -> crate::Shared {
    let config = crate::config::Config::new();
    let shared = crate::Shared::from_config(&config, memory.clone()).expect("a desk");
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    shared
}

/// A recording in the Library with its file and summary on `memory`.
fn recording(shared: &crate::Shared, memory: &Memory) -> (api::RecordingId, PathBuf) {
    let id = api::RecordingId::random();
    let state = shared.shared();
    state.add_library_recording(id, &IMPORTED, 1_000);
    let path = Path::new(TRACKS).join(state.recording(id).unwrap().file);
    memory.write(&path, b"audio").unwrap();
    memory
        .write(&path.with_extension(file::PEAKS), b"summary")
        .unwrap();
    (id, path)
}

/// **Deleting from the Library deletes the file and forgets the recording**
/// straight away, without it first going through the removed list.
#[tokio::test]
async fn a_recording_is_deleted_from_the_library_straight_to_the_disk() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);

    assert_eq!(super::delete_recording(&state, id).await, None);

    assert!(!memory.exists(&path));
    assert!(!memory.exists(&path.with_extension(file::PEAKS)));
    assert!(state.recording(id).is_none());
}

/// **A recording a take still plays is deleted too, and its row kept** so
/// the take says what it lost; one already removed is deleted the same way.
#[tokio::test]
async fn a_recording_still_played_keeps_its_row_when_deleted() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);

    let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
    state.place_library_recording(id, track_id, 0).unwrap();

    assert_eq!(super::remove_recording(&state, id).await.refusal, None);
    assert!(memory.exists(&path), "removing keeps the file where it is");

    assert_eq!(super::delete_recording(&state, id).await, None);

    assert!(!memory.exists(&path));
    assert!(state.recording(id).is_some_and(|r| r.removed));
}
