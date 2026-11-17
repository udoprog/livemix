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
    container: crate::tracks::file::Container::Wav,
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
    let (id, kept) = recording(&shared, &memory);
    let name = crate::tracks::file::wav_name(&crate::tracks::file::stem(1_000, id));
    let orphan = crate::tracks::retired::directory(Path::new(TRACKS)).join(&name);
    memory.write(&orphan, b"older orphan").unwrap();
    crate::tracks::retired::remove_for_good(&state, Some(name))
        .await
        .unwrap();
    assert!(!memory.exists(&orphan));
    assert!(memory.exists(&kept));
    assert!(memory.exists(&state.track_files().peaks_path(id).unwrap()));
    assert!(state.recording(id).is_some());
}

#[tokio::test]
async fn restoring_an_orphan_with_a_live_identifier_preserves_the_live_summary() {
    use crate::tracks::{retired, wav};
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, kept) = recording(&shared, &memory);
    let name = crate::tracks::file::wav_name(&crate::tracks::file::stem(1_000, id));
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
    assert!(memory.exists(&kept));
}

/// A second recording naming `id`'s file, as a project's own copy does.
fn copy_of(shared: &crate::Shared, memory: &Memory, id: api::RecordingId) -> api::RecordingId {
    let state = shared.shared();
    let copy = state
        .copy_recording(id, Some(api::ProjectId::random()))
        .unwrap();
    memory
        .write(&state.track_files().peaks_path(copy).unwrap(), b"summary")
        .unwrap();
    copy
}

fn trash(shared: &crate::Shared) -> Vec<api::RetiredTake> {
    let state = shared.shared();
    crate::tracks::retired::trash(
        &*state.track_files().storage,
        Path::new(TRACKS),
        &crate::tracks::retired::Known::new(),
        &crate::tracks::retired::removed_rows(&state),
    )
    .unwrap()
}

/// **Removing one of two recordings on one file leaves the file alone**: the
/// other still plays it, so nothing is set aside, yet the removed one is in
/// Trash and comes back from there.
#[tokio::test]
async fn removing_a_recording_whose_file_is_shared_sets_nothing_aside() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);
    let copy = copy_of(&shared, &memory, id);

    assert_eq!(super::remove_recording(&state, id).await.refusal, None);
    assert!(state.recording(id).unwrap().removed);
    assert!(!state.recording(copy).unwrap().removed);
    assert!(
        crate::tracks::retired::list(&*memory, Path::new(TRACKS), &Default::default())
            .unwrap()
            .is_empty(),
        "the shared file is not marked"
    );

    let listed = trash(&shared);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file, state.recording(id).unwrap().file);
    assert!(!listed[0].missing);

    super::restore_retired_take(&state, listed[0].file.clone())
        .await
        .unwrap();
    assert!(!state.recording(id).unwrap().removed);
    assert!(memory.exists(&path));
    assert!(trash(&shared).is_empty());
}

/// **Deleting one of two recordings on one file keeps the file** for the
/// other, and forgets only the one deleted; deleting the last deletes it.
#[tokio::test]
async fn deleting_a_recording_whose_file_is_shared_keeps_the_file() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);
    let copy = copy_of(&shared, &memory, id);

    assert_eq!(super::delete_recording(&state, id).await, None);
    assert!(memory.exists(&path));
    assert!(state.recording(id).is_none());
    assert!(!memory.exists(&state.track_files().peaks_path(id).unwrap()));
    assert!(state.recording(copy).is_some_and(|r| !r.removed));
    assert!(memory.exists(&state.track_files().peaks_path(copy).unwrap()));

    assert_eq!(super::delete_recording(&state, copy).await, None);
    assert!(!memory.exists(&path));
    assert!(state.recording(copy).is_none());
}

/// **Emptying Trash keeps a file another recording plays**, forgetting only
/// the removed one; once both are removed the file goes with them.
#[tokio::test]
async fn emptying_trash_keeps_a_file_another_recording_plays() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);
    let copy = copy_of(&shared, &memory, id);

    assert_eq!(super::remove_recording(&state, id).await.refusal, None);
    crate::tracks::retired::remove_for_good(&state, None)
        .await
        .unwrap();
    assert!(memory.exists(&path));
    assert!(state.recording(id).is_none());
    assert!(state.recording(copy).is_some_and(|r| !r.removed));

    let again = copy_of(&shared, &memory, copy);
    assert_eq!(super::remove_recording(&state, copy).await.refusal, None);
    assert_eq!(super::remove_recording(&state, again).await.refusal, None);
    assert_eq!(trash(&shared).len(), 2, "an entry for each recording");

    crate::tracks::retired::remove_for_good(&state, None)
        .await
        .unwrap();
    assert!(!memory.exists(&path));
    assert!(state.recording(copy).is_none());
    assert!(state.recording(again).is_none());
}

/// **Switching a file points every recording on it at the new one**, so a
/// conversion never leaves a copy naming the file it replaced.
#[tokio::test]
async fn switching_a_shared_file_switches_every_recording_on_it() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, _) = recording(&shared, &memory);
    let copy = copy_of(&shared, &memory, id);
    let wav = state.recording(id).unwrap().file;
    let flac = crate::tracks::flac_file(id);

    let mut switched = state.switch_recording_file(id, &wav, &flac);
    switched.sort();
    let mut expected = vec![id, copy];
    expected.sort();
    assert_eq!(switched, expected);
    assert_eq!(state.recording(copy).unwrap().file, flac);
}

/// **Deleting a recording keeps a file a recording in Trash still names**,
/// so that one can still be restored.
#[tokio::test]
async fn deleting_a_recording_keeps_a_file_a_trashed_one_names() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);
    let copy = copy_of(&shared, &memory, id);

    assert_eq!(super::remove_recording(&state, copy).await.refusal, None);
    assert_eq!(super::delete_recording(&state, id).await, None);

    assert!(memory.exists(&path));
    assert!(state.recording(id).is_none());
    assert!(state.recording(copy).is_some_and(|r| r.removed));
    assert_eq!(trash(&shared).len(), 1);
}

/// **Deleting a recording imported from another project keeps the file** the
/// source still plays, and the source keeps playing it.
#[tokio::test]
async fn deleting_an_imported_copy_keeps_the_sources_file() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, path) = recording(&shared, &memory);
    let project = state.save_project("Song", 1).unwrap();

    let copy = crate::tracks::library_files::import_from_project(&state, None, id).unwrap();
    assert_eq!(state.recording(copy).unwrap().project, Some(project));

    assert_eq!(super::delete_recording(&state, copy).await, None);
    assert!(memory.exists(&path));
    assert!(state.recording(copy).is_none());
    assert!(state.recording(id).is_some_and(|r| !r.removed));
    assert!(memory.exists(&state.track_files().peaks_path(id).unwrap()));
}
