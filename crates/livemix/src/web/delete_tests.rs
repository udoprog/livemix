use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::storage::{Memory, Storage};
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
        .write(&state.track_files().peaks_path(id).unwrap(), b"summary")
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
    assert!(!memory.exists(&state.track_files().peaks_path(id).unwrap()));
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

#[tokio::test]
async fn deleting_missing_audio_also_removes_its_identifier_summary() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);
    memory.remove(&path).unwrap();
    assert_eq!(super::delete_recording(&state, id).await, None);
    assert!(!memory.exists(&state.track_files().peaks_path(id).unwrap()));
}

#[tokio::test]
async fn deleting_retired_audio_removes_only_its_identifier_summary_and_note() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (removed, path) = recording(&shared, &memory);
    let (kept, kept_path) = recording(&shared, &memory);
    assert_eq!(super::remove_recording(&state, removed).await.refusal, None);
    let name = state.recording(removed).unwrap().file;
    crate::tracks::retired::remove_for_good(&state, Some(name))
        .await
        .unwrap();
    assert!(!memory.exists(&path));
    assert!(!memory.exists(&crate::tracks::retired::note_path(&path)));
    assert!(!memory.exists(&state.track_files().peaks_path(removed).unwrap()));
    assert!(memory.exists(&kept_path));
    assert!(memory.exists(&state.track_files().peaks_path(kept).unwrap()));
}

#[tokio::test]
async fn deleting_an_orphan_with_a_live_identifier_preserves_the_live_summary() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, original) = recording(&shared, &memory);
    let name = state.recording(id).unwrap().file;
    let renamed = Path::new(TRACKS).join("renamed.wav");
    memory.rename(&original, &renamed).unwrap();
    state.relocate_recording(id, "renamed.wav".into());
    let orphan = crate::tracks::retired::directory(Path::new(TRACKS)).join(&name);
    memory.write(&orphan, b"older orphan").unwrap();
    crate::tracks::retired::remove_for_good(&state, Some(name))
        .await
        .unwrap();
    assert!(!memory.exists(&orphan));
    assert!(memory.exists(&renamed));
    assert!(memory.exists(&state.track_files().peaks_path(id).unwrap()));
    assert!(state.recording(id).is_some());
}

#[tokio::test]
async fn restoring_an_orphan_with_a_live_identifier_preserves_the_live_summary() {
    use crate::tracks::{retired, wav};
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, original) = recording(&shared, &memory);
    let name = state.recording(id).unwrap().file;
    let renamed = Path::new(TRACKS).join("renamed.wav");
    memory.rename(&original, &renamed).unwrap();
    state.relocate_recording(id, "renamed.wav".into());
    let orphan = retired::directory(Path::new(TRACKS)).join(&name);
    let mut writer = wav::Writer::new(
        memory.create(&orphan).unwrap(),
        wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        },
    )
    .unwrap();
    for _ in 0..5 {
        writer.write_sample(0.25f32).unwrap();
    }
    writer.finalize().unwrap();
    let restored = super::restore_retired_take(&state, name).await.unwrap();
    assert_ne!(restored, id);
    assert_eq!(
        memory
            .read(&state.track_files().peaks_path(id).unwrap())
            .unwrap(),
        b"summary"
    );
    assert!(memory.exists(&state.track_files().peaks_path(restored).unwrap()));
    assert!(memory.exists(&renamed));
}
