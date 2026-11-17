//! A file several recordings name is written only for the one that asked,
//! and Trash lists, restores and deletes each recording on its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::storage::{Memory, Storage};
use crate::tracks::import::Imported;
use crate::tracks::wav;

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

fn takes(file: &str) -> PathBuf {
    Path::new(TRACKS).join(file)
}

/// A recording of the open project with its file and summary on `memory`.
fn recording(shared: &crate::Shared, memory: &Memory) -> api::RecordingId {
    let id = api::RecordingId::random();
    let state = shared.shared();
    state.add_library_recording(id, &IMPORTED, 1_000);
    memory
        .write(&takes(&state.recording(id).unwrap().file), b"audio")
        .unwrap();
    memory
        .write(&state.track_files().peaks_path(id).unwrap(), b"summary")
        .unwrap();
    id
}

fn wav_bytes(channels: u16, samples: usize) -> Vec<u8> {
    let spec = wav::WavSpec {
        channels,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: wav::SampleFormat::Float,
    };
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
        for n in 0..samples {
            writer.write_sample(n as f32 / samples as f32).unwrap();
        }
        writer.finalize().unwrap();
    }
    cursor.into_inner()
}

fn entries(takes: &[api::RetiredTake]) -> Vec<(String, Option<api::RecordingId>)> {
    let mut entries = takes
        .iter()
        .map(|take| (take.file.clone(), take.recording_id))
        .collect::<Vec<_>>();
    entries.sort();
    entries
}

/// **A note edit on a MIDI take whose file another recording names** gives
/// the edited recording a file of its own and leaves the other on the old
/// one, untouched, through the edit and its undo.
#[tokio::test]
async fn a_note_edit_on_a_shared_take_writes_a_file_of_its_own() {
    use crate::tracks::midi;

    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();

    let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
    let (recording_id, snippet_id) = state
        .begin_recording(track_id, 0, 48_000, api::Signal::Midi, 1, 0)
        .unwrap();
    let stem = crate::tracks::file::stem(0, recording_id);
    state.name_recording(recording_id, midi::name(&stem));
    let path = midi::path(Path::new(TRACKS), &stem);
    let mut writer = midi::create(&*memory, &path, 48_000).unwrap();
    writer.push(0, 2, &[0x90, 60, 100]).unwrap();
    writer.push(240, 2, &[0x80, 60, 0]).unwrap();
    writer.finalize().unwrap();
    state.extend_take(recording_id, snippet_id, 480, false);

    let old = state.recording(recording_id).unwrap().file;
    let before = memory.read(&path).unwrap();
    let copy = state.copy_recording(recording_id, None).unwrap();

    let ask = api::SnippetNotesRequest {
        snippet_id,
        part: 0,
        recording_id,
        offset: 0,
        len: 480,
        from: 0,
        to: 480,
    };
    let was = super::snippet_notes(&state, &ask).await.notes;
    let moved = api::Note {
        at: 120,
        len: 120,
        channel: 0,
        note: 64,
        velocity: 40,
    };

    let edited = super::edit_notes(
        &state,
        &api::EditNotesRequest {
            snippet_id,
            part: 0,
            remove: was.clone(),
            add: vec![moved],
        },
    )
    .await;
    assert!(edited.taken);

    let own = state.recording(recording_id).unwrap().file;
    assert_ne!(own, old, "the edited recording has a file of its own");
    assert_eq!(state.recording(copy).unwrap().file, old);
    assert_eq!(
        memory.read(&path).unwrap(),
        before,
        "the shared file is untouched"
    );
    assert_eq!(super::snippet_notes(&state, &ask).await.notes, [moved]);

    assert!(state.undo().await);
    assert_eq!(super::snippet_notes(&state, &ask).await.notes, was);
    assert_eq!(state.recording(recording_id).unwrap().file, own);
    assert_eq!(memory.read(&path).unwrap(), before);
}

/// **Relinking a recording whose own name another recording plays** copies
/// the found file under a fresh name, so the other still names the missing
/// file and is not relinked with it.
#[tokio::test]
async fn relinking_leaves_a_recording_sharing_the_file_alone() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let id = api::RecordingId::random();
    state.add_library_recording(id, &IMPORTED, 1_000);
    let old = state.recording(id).unwrap().file;
    assert_eq!(old, crate::tracks::recording_file(id, api::Signal::Audio));
    let copy = state.copy_recording(id, None).unwrap();

    memory
        .write(Path::new("/elsewhere/found.wav"), &wav_bytes(1, 5))
        .unwrap();

    let cache = crate::tracks::peaks::Cache::default();
    let relinked = super::relink_recording(
        &state,
        &cache,
        api::RelinkRecordingRequest {
            recording_id: id,
            path: "/elsewhere/found.wav".to_owned(),
            accept_frames: None,
        },
    )
    .await;
    assert!(relinked.relinked, "{:?}", relinked.refusal);

    let own = state.recording(id).unwrap().file;
    assert_ne!(own, old);
    assert!(memory.exists(&takes(&own)));
    assert_eq!(state.recording(copy).unwrap().file, old);
    assert!(!memory.exists(&takes(&old)), "the copy is not relinked");
}

/// **Repairing a file another recording names** rewrites a copy of its own,
/// leaving the shared file as it was for the other.
#[tokio::test]
async fn repairing_a_shared_file_rewrites_a_copy_of_its_own() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();

    let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();
    let (recording_id, snippet_id) = state
        .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
        .unwrap();
    state.finish_recording(recording_id, snippet_id, 50);

    {
        let mut recordings = state.recordings().lock();
        let recording = recordings.get_mut(&recording_id).unwrap();
        recording.file = "wrapped.wav".to_owned();
        recording.format = api::SampleFormat::Float32;
    }

    let mut bytes = wav_bytes(2, 100);
    let data_at = bytes.windows(4).position(|w| w == b"data").unwrap();
    bytes[data_at + 4..data_at + 8].copy_from_slice(&8u32.to_le_bytes());
    memory.write(&takes("wrapped.wav"), &bytes).unwrap();

    let copy = state.copy_recording(recording_id, None).unwrap();

    let cache = crate::tracks::peaks::Cache::default();
    let repaired = super::repair_recording(&state, &cache, recording_id).await;
    assert_eq!(repaired.file, api::FileOutcome::Rewritten);

    let own = state.recording(recording_id).unwrap().file;
    assert_ne!(own, "wrapped.wav");
    assert_eq!(state.recording(copy).unwrap().file, "wrapped.wav");
    assert_eq!(memory.read(&takes("wrapped.wav")).unwrap(), bytes);

    let reader = crate::tracks::file::open_wav(&*memory, &takes(&own)).unwrap();
    assert_eq!(reader.header_mismatch(), None);
}

/// Two recordings on one file, both removed: the second removal sets the
/// file aside.
async fn both_removed(
    shared: &crate::Shared,
    memory: &Memory,
) -> (api::RecordingId, api::RecordingId, String) {
    let state = shared.shared();
    let id = recording(shared, memory);
    let copy = state.copy_recording(id, None).unwrap();
    assert_eq!(super::remove_recording(&state, id).await.refusal, None);
    assert_eq!(super::remove_recording(&state, copy).await.refusal, None);
    let file = state.recording(id).unwrap().file;
    (id, copy, file)
}

/// **Trash has an entry per recording**, and restoring one brings back that
/// one alone; the other stays in Trash.
#[tokio::test]
async fn trash_restores_one_recording_of_a_shared_file() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, copy, file) = both_removed(&shared, &memory).await;

    let listed = super::open_trash(&state).await.unwrap();
    let mut expected = vec![(file.clone(), Some(id)), (file.clone(), Some(copy))];
    expected.sort();
    assert_eq!(entries(&listed), expected);

    super::restore_retired_take_of(&state, file.clone(), Some(copy))
        .await
        .unwrap();

    assert!(!state.recording(copy).unwrap().removed);
    assert!(state.recording(id).unwrap().removed);
    assert!(memory.exists(&takes(&file)));
    assert_eq!(
        entries(&super::open_trash(&state).await.unwrap()),
        [(file, Some(id))]
    );
}

/// **Deleting one Trash entry of a shared file** forgets that recording and
/// keeps the file for the other, still in Trash.
#[tokio::test]
async fn deleting_one_trash_entry_keeps_the_file_for_the_other() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();
    let (id, copy, file) = both_removed(&shared, &memory).await;

    assert_eq!(
        super::remove_trash_entry(&state, file.clone(), Some(id)).await,
        None
    );

    assert!(state.recording(id).is_none());
    assert!(memory.exists(&takes(&file)));
    assert!(state.recording(copy).unwrap().removed);
    assert_eq!(
        entries(&super::open_trash(&state).await.unwrap()),
        [(file.clone(), Some(copy))]
    );

    assert_eq!(
        super::remove_trash_entry(&state, file.clone(), Some(copy)).await,
        None
    );
    assert!(!memory.exists(&takes(&file)), "the last one takes the file");
    assert!(super::open_trash(&state).await.unwrap().is_empty());
}

/// **Trash is the open project's**, or the unowned recordings' with none
/// open, and emptying it empties only that one.
#[tokio::test]
async fn trash_is_the_open_projects() {
    let memory = Arc::new(Memory::new());
    let shared = desk(&memory);
    let state = shared.shared();

    let loose = recording(&shared, &memory);
    let song = state.save_project("Song", 1).unwrap();
    let owned = recording(&shared, &memory);
    assert_eq!(state.recording(owned).unwrap().project, Some(song));

    assert_eq!(super::remove_recording(&state, loose).await.refusal, None);
    assert_eq!(super::remove_recording(&state, owned).await.refusal, None);
    let loose_file = state.recording(loose).unwrap().file;
    let owned_file = state.recording(owned).unwrap().file;

    assert_eq!(
        entries(&super::open_trash(&state).await.unwrap()),
        [(owned_file.clone(), Some(owned))]
    );

    assert_eq!(super::empty_trash(&state).await, None);
    assert!(state.recording(owned).is_none());
    assert!(!memory.exists(&takes(&owned_file)));
    assert!(state.recording(loose).is_some_and(|r| r.removed));
    assert!(memory.exists(&takes(&loose_file)));

    state.new_project(false).unwrap();
    assert_eq!(
        entries(&super::open_trash(&state).await.unwrap()),
        [(loose_file, Some(loose))]
    );
}
