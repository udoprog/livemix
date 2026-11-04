use crate::storage::{Memory, Storage};
use crate::tracks::{import::Imported, peaks::Cache, wav};
use std::sync::Arc;
use std::time::Duration;

fn fixture() -> (
    crate::Shared,
    Arc<Memory>,
    api::RecordingId,
    std::path::PathBuf,
) {
    let storage = Arc::new(Memory::new());
    let shared =
        crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
    let state = shared.shared();
    state.set_tracks_directory("/takes".into());
    let id = api::RecordingId::random();
    state.add_library_recording(
        id,
        &Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 131_072,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        },
        1,
    );
    let path = state
        .track_files()
        .directory()
        .join(state.recording(id).unwrap().file);
    let mut writer = wav::Writer::new(
        storage.create(&path).unwrap(),
        wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: wav::SampleFormat::Float,
        },
    )
    .unwrap();
    for _ in 0..131_072 {
        writer.write_sample(0.25f32).unwrap();
    }
    writer.finalize().unwrap();
    (shared, storage, id, path)
}
fn request(id: api::RecordingId) -> api::SnippetPeaksRequest {
    api::SnippetPeaksRequest {
        snippet_id: api::SnippetId::EMPTY,
        part: 0,
        recording_id: id,
        offset: 0,
        len: 131_072,
        from: 0,
        to: 2048,
        bucket: 64,
    }
}
async fn settled(cache: &Cache) -> api::RecordingOperation {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(op) = cache.operations.snapshot().operations.into_iter().next()
                && op.outcome.is_some()
            {
                return op;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn concurrent_missing_waveform_requests_queue_one_job_and_retry_uses_completed_summary() {
    let (shared, storage, id, path) = fixture();
    let gate = storage.hold_reads(&path, 131_072);
    let cache = Arc::new(Cache::default());
    let mut jobs = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let shared = shared.clone();
        let cache = cache.clone();
        jobs.spawn(
            async move { super::request_snippet_peaks(&shared, &cache, &request(id)).await },
        );
    }
    let replies = tokio::time::timeout(Duration::from_secs(1), jobs.join_all())
        .await
        .unwrap();
    assert!(replies.iter().all(|reply| !reply.answered));
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let ops = cache.operations.snapshot().operations;
            assert_eq!(ops.len(), 1);
            assert!(ops[0].outcome.is_none());
            if ops[0]
                .progress
                .is_some_and(|p| p.frames > 0 && p.frames < p.total_frames)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let operation_id = cache.operations.snapshot().operations[0].id;
    drop(gate);
    assert_eq!(
        settled(&cache).await.outcome,
        Some(api::RecordingHistoryOutcome::Succeeded)
    );
    let answer = super::request_snippet_peaks(&shared, &cache, &request(id)).await;
    assert!(answer.answered && !answer.min.is_empty());
    assert_eq!(cache.operations.snapshot().operations[0].id, operation_id);
    assert!(storage.exists(&shared.shared().track_files().peaks_path(id).unwrap()));
    // A fresh cache reads the completed ID file without starting another operation.
    let fresh = Arc::new(Cache::default());
    assert!(
        super::request_snippet_peaks(&shared, &fresh, &request(id))
            .await
            .answered
    );
    assert!(fresh.operations.snapshot().operations.is_empty());
}

#[tokio::test]
async fn failed_automatic_waveforms_do_not_spin_and_explicit_rebuild_recovers() {
    let (shared, storage, id, path) = fixture();
    let bytes = storage.read(&path).unwrap();
    storage.write(&path, b"unreadable audio").unwrap();
    let cache = Arc::new(Cache::default());
    assert!(
        !super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
    let failed = settled(&cache).await;
    assert_eq!(failed.outcome, Some(api::RecordingHistoryOutcome::Failed));
    for _ in 0..8 {
        assert!(
            !super::request_snippet_peaks(&shared, &cache, &request(id))
                .await
                .answered
        );
    }
    assert_eq!(cache.operations.snapshot().operations[0].id, failed.id);
    storage.write(&path, &bytes).unwrap();
    assert!(
        super::rebuild_peaks(&shared.shared(), &cache, id)
            .await
            .rebuilt
    );
    assert!(
        super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
}

#[tokio::test]
async fn busy_admission_can_retry_but_removed_and_live_recordings_never_queue() {
    let (shared, _storage, id, _path) = fixture();
    let cache = Arc::new(Cache::default());
    let busy = cache
        .operations
        .begin(id, api::RecordingHistoryAction::Checked)
        .unwrap();
    assert!(
        !super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
    busy.finish(api::RecordingHistoryOutcome::Succeeded);
    shared.shared().set_recording_removed(id, true);
    let previous = cache.operations.snapshot().operations[0].id;
    assert!(
        !super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
    assert_eq!(cache.operations.snapshot().operations[0].id, previous);
    shared.shared().set_recording_removed(id, false);
    assert!(
        !super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
    assert_eq!(
        settled(&cache).await.outcome,
        Some(api::RecordingHistoryOutcome::Succeeded)
    );
    assert!(cache.operations.snapshot().operations[0].id > previous);
    let state = shared.shared();
    let track = state.add_track(None, api::Insertion::PostFader).unwrap();
    let (live, _) = state
        .begin_recording(track, 0, 48_000, api::Signal::Audio, 1, 0)
        .unwrap();
    super::request_snippet_peaks(&shared, &cache, &request(live)).await;
    assert!(
        cache
            .operations
            .snapshot()
            .operations
            .iter()
            .all(|op| op.recording_id != live)
    );
}

#[tokio::test]
async fn automatic_rebuild_waits_for_library_admission() {
    let (shared, storage, id, original) = fixture();
    let cache = Arc::new(Cache::default());
    let moving = shared.shared().library_work().lock().await;
    assert!(
        !super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
    crate::tracks::library_files::place(&shared.shared(), id, None, Some("renamed")).unwrap();
    assert!(storage.exists(&original), "a rename moved the file");
    drop(moving);
    assert_eq!(
        settled(&cache).await.outcome,
        Some(api::RecordingHistoryOutcome::Succeeded)
    );
    assert!(
        super::request_snippet_peaks(&shared, &cache, &request(id))
            .await
            .answered
    );
}

#[tokio::test]
async fn deletion_waits_for_automatic_audio_reads_and_removes_the_completed_summary() {
    let (shared, storage, id, path) = fixture();
    let cache = Arc::new(Cache::default());
    let gate = storage.hold_reads(&path, 131_072);
    super::request_snippet_peaks(&shared, &cache, &request(id)).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !cache.operations.snapshot().operations[0]
            .progress
            .is_some_and(|p| p.frames > 0)
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let deleting = shared.clone();
    let delete = tokio::spawn(async move { super::delete_recording(&deleting.shared(), id).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(
        !delete.is_finished(),
        "deletion raced a running waveform read"
    );
    drop(gate);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), delete)
            .await
            .unwrap()
            .unwrap(),
        None
    );
    assert!(!storage.exists(&path));
    assert!(!storage.exists(&shared.shared().track_files().peaks_path(id).unwrap()));
}

#[tokio::test]
async fn missing_audio_is_reported_once_without_requeueing_on_later_waveform_requests() {
    let (shared, storage, id, path) = fixture();
    storage.remove(&path).unwrap();
    let cache = Arc::new(Cache::default());
    super::request_snippet_peaks(&shared, &cache, &request(id)).await;
    let failed = settled(&cache).await;
    assert_eq!(
        failed.outcome,
        Some(api::RecordingHistoryOutcome::Refused(
            api::ActionRefusal::Missing
        ))
    );
    for _ in 0..8 {
        super::request_snippet_peaks(&shared, &cache, &request(id)).await;
    }
    assert_eq!(cache.operations.snapshot().operations[0].id, failed.id);
}
