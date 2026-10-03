use super::*;
use axum::body::Body;
use axum::http::StatusCode;
use std::collections::VecDeque;

struct Chunks {
    chunks: VecDeque<std::io::Result<Bytes>>,
    before_end: Option<Box<dyn FnOnce() + Send>>,
}

impl Stream for Chunks {
    type Item = std::io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, _: &mut PollContext<'_>) -> Poll<Option<Self::Item>> {
        let chunk = self.chunks.pop_front();
        if chunk.is_none() {
            if let Some(f) = self.before_end.take() {
                f();
            }
        }
        Poll::Ready(chunk)
    }
}

fn fixture() -> (Shared, Arc<crate::storage::Memory>) {
    let memory = Arc::new(crate::storage::Memory::new());
    let shared = Shared::from_config(&crate::config::Config::new(), memory.clone()).unwrap();
    shared
        .shared()
        .set_tracks_directory(crate::testing::TRACKS.into());
    (shared, memory)
}

fn wav() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let mut writer = crate::tracks::wav::Writer::new(
        &mut bytes,
        crate::tracks::wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: crate::tracks::wav::SampleFormat::Float,
        },
    )
    .unwrap();
    for _ in 0..100 {
        writer.write_sample(0.25f32).unwrap();
    }
    writer.finalize().unwrap();
    bytes.into_inner()
}

fn body(bytes: &[u8], before_end: Option<Box<dyn FnOnce() + Send>>) -> Body {
    Body::from_stream(Chunks {
        chunks: bytes
            .chunks(7)
            .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
            .collect(),
        before_end,
    })
}

fn no_files(memory: &crate::storage::Memory) {
    crate::tracks::tree::walk(
        memory,
        std::path::Path::new("/"),
        &mut |path, _| panic!("orphan {}", path.display()),
        &mut |_, _| {},
    )
    .unwrap();
}

#[tokio::test]
async fn missing_import_lane_returns_404_without_reading_or_storing_body() {
    let (shared, memory) = fixture();
    let mut import = Import::parse(None);
    import.track = Some(api::TrackId::new(999));
    let response = receive_import(
        shared.clone(),
        import,
        body(&wav(), Some(Box::new(|| panic!("read a rejected upload")))),
        IMPORT_LIMIT,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(shared.shared().recordings().lock().is_empty());
    no_files(&memory);
}

#[tokio::test]
async fn disappearing_import_lane_removes_final_audio_and_peaks() {
    let (shared, memory) = fixture();
    let track = shared
        .shared()
        .add_track(None, api::Insertion::PostFader)
        .unwrap();
    let mut import = Import::parse(None);
    import.track = Some(track);
    let removing = shared.clone();
    let response = receive_import(
        shared.clone(),
        import,
        body(
            &wav(),
            Some(Box::new(move || removing.shared().remove_track(track))),
        ),
        IMPORT_LIMIT,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(shared.shared().recordings().lock().is_empty());
    no_files(&memory);
}

#[tokio::test]
async fn import_body_error_removes_partial_file() {
    refused_body(false).await;
}

#[tokio::test]
async fn import_limit_removes_partial_file() {
    refused_body(true).await;
}

async fn refused_body(oversized: bool) {
    let (shared, memory) = fixture();
    let body = Body::from_stream(Chunks {
        chunks: [
            Ok(Bytes::from(wav())),
            if oversized {
                Ok(Bytes::from_static(b"over limit"))
            } else {
                Err(std::io::Error::other("disconnected"))
            },
        ]
        .into(),
        before_end: None,
    });
    let response = receive_import(
        shared.clone(),
        Import::parse(None),
        body,
        wav().len() as u64,
    )
    .await;
    assert_eq!(
        response.status(),
        if oversized {
            StatusCode::PAYLOAD_TOO_LARGE
        } else {
            StatusCode::BAD_REQUEST
        }
    );
    assert!(shared.shared().recordings().lock().is_empty());
    no_files(&memory);
}

#[tokio::test]
async fn cancelled_import_producer_removes_partial_file() {
    let (shared, memory) = fixture();
    let files = shared.shared().track_files();
    let (send, chunks) = tokio::sync::mpsc::channel(2);
    let written = blocking::spawn("test-import", move || {
        crate::tracks::import::prepare(
            &files,
            api::RecordingId::new(1),
            Upload {
                chunks,
                current: std::io::Cursor::new(Bytes::new()),
                finished: false,
            },
        )
        .map(|pending| pending.commit())
    });
    send.send(Some(Bytes::from(wav()))).await.unwrap();
    drop(send);
    assert!(written.await.unwrap().is_err());
    no_files(&memory);
}

#[tokio::test]
async fn streamed_import_registers_complete_audio_and_midi() {
    for bytes in [
        wav(),
        crate::testing::midi_take(48_000, &[(240, 2, &[0x80, 60, 0])]).unwrap(),
    ] {
        let (shared, memory) = fixture();
        let response = receive_import(
            shared.clone(),
            Import::parse(None),
            body(&bytes, None),
            IMPORT_LIMIT,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let state = shared.shared();
        let rows = state.recordings().lock();
        assert_eq!(rows.len(), 1);
        let row = rows.values().next().unwrap();
        assert_eq!(row.rate, 48_000);
        assert_eq!(row.channels, 1);
        assert_eq!(row.format, api::SampleFormat::Float32);
        let midi = bytes.starts_with(b"LMID");
        assert_eq!(
            row.signal,
            if midi {
                api::Signal::Midi
            } else {
                api::Signal::Audio
            }
        );
        assert_eq!(row.frames, if midi { 240 } else { 100 });
        assert_eq!(
            memory
                .read(&std::path::Path::new(crate::testing::TRACKS).join(&row.file))
                .unwrap(),
            bytes
        );
    }
}

#[tokio::test]
async fn invalid_import_removes_staged_files() {
    let midi = crate::testing::midi_take(48_000, &[(240, 2, &[0x80, 60, 0])]).unwrap();
    for bytes in [b"not a wav".to_vec(), midi[..midi.len() - 1].to_vec()] {
        let (shared, memory) = fixture();
        let response = receive_import(
            shared.clone(),
            Import::parse(None),
            body(&bytes, None),
            IMPORT_LIMIT,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(shared.shared().recordings().lock().is_empty());
        no_files(&memory);
    }
}

#[tokio::test]
async fn import_disk_failure_does_not_wait_for_idle_client() {
    struct Idle;
    impl Stream for Idle {
        type Item = std::io::Result<Bytes>;
        fn poll_next(self: Pin<&mut Self>, _: &mut PollContext<'_>) -> Poll<Option<Self::Item>> {
            Poll::Pending
        }
    }
    let root = tempfile::tempdir().unwrap();
    let takes = root.path().join("takes");
    std::fs::write(&takes, b"blocks directory creation").unwrap();
    let shared = Shared::for_fixture(
        &crate::config::Config::new(),
        Arc::new(crate::storage::Disk),
        root.path().join("peaks"),
    )
    .unwrap();
    shared.shared().set_tracks_directory(takes);
    let response = tokio::time::timeout(
        Duration::from_secs(5),
        receive_import(
            shared.clone(),
            Import::parse(None),
            Body::from_stream(Idle),
            IMPORT_LIMIT,
        ),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(shared.shared().recordings().lock().is_empty());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}
