use crate::storage::{Memory, Storage};
use crate::tracks::{file, retired, wav};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DIRECTORY: &str = "/takes";

fn seed(memory: &Memory, pass: api::RetiredPass, valid: bool) -> (api::RecordingId, PathBuf) {
    let id = api::RecordingId::random();
    let path = file::wav_path(Path::new(DIRECTORY), &file::stem(0, id));
    if valid {
        let mut writer = wav::Writer::new(
            memory.create(&path).unwrap(),
            wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: wav::SampleFormat::Float,
            },
        )
        .unwrap();
        writer.write_sample(0.25f32).unwrap();
        writer.finalize().unwrap();
    } else {
        memory.write(&path, b"not a WAV").unwrap();
    }
    retired::retire(
        memory,
        Path::new(DIRECTORY),
        &path,
        pass,
        retired::Recorded::No,
    )
    .unwrap();
    (id, path)
}

async fn unlinked(pass: api::RetiredPass) {
    let memory = Arc::new(Memory::new());
    let shared = crate::Shared::from_config(&crate::config::Config::new(), memory.clone()).unwrap();
    let state = shared.shared();
    state.set_tracks_directory(DIRECTORY.into());
    let lane = state.add_track(None, api::Insertion::PostFader).unwrap();
    let (old, path) = seed(&memory, pass, true);
    let bytes = memory.read(&path).unwrap();
    let id =
        super::restore_retired_take(&state, path.file_name().unwrap().to_str().unwrap().into())
            .await
            .unwrap();
    assert_ne!(id, old);
    assert_eq!(state.tracks().lock().len(), 1);
    assert!(state.tracks().lock()[&lane].snippets.is_empty());
    let row = state.recording(id).unwrap();
    assert!(!row.removed);
    assert!(
        state
            .library_recordings()
            .iter()
            .any(|r| r.recording_id == id)
    );
    assert_eq!(
        memory.read(&Path::new(DIRECTORY).join(row.file)).unwrap(),
        bytes
    );
    assert!(!memory.exists(&path));
    assert!(
        retired::list(&*memory, Path::new(DIRECTORY), &retired::Known::new())
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn startup_restore_is_library_only() {
    unlinked(api::RetiredPass::Startup).await;
}
#[tokio::test]
async fn after_recording_restore_is_library_only() {
    unlinked(api::RetiredPass::AfterRecording).await;
}
#[tokio::test]
async fn forgotten_restore_is_library_only() {
    unlinked(api::RetiredPass::Forgotten).await;
}

#[tokio::test]
async fn corrupt_restore_preserves_trash_without_creating_library_or_track_rows() {
    let memory = Arc::new(Memory::new());
    let shared = crate::Shared::from_config(&crate::config::Config::new(), memory.clone()).unwrap();
    let state = shared.shared();
    state.set_tracks_directory(DIRECTORY.into());
    let (_, path) = seed(&memory, api::RetiredPass::Startup, false);
    let before = memory.list(Path::new(DIRECTORY)).unwrap();
    let cache = crate::tracks::peaks::Cache::default();
    let response = super::restore_with_history(
        &state,
        &cache,
        path.file_name().unwrap().to_str().unwrap().into(),
    )
    .await;
    assert_eq!(response.refusal, Some(api::ActionRefusal::Failed));
    assert_eq!(memory.read(&path).unwrap(), b"not a WAV");
    assert_eq!(memory.list(Path::new(DIRECTORY)).unwrap(), before);
    assert!(state.library_recordings().is_empty());
    assert!(state.tracks().lock().is_empty());
}

#[tokio::test]
async fn restore_refusals_leave_rows_and_original_file_unchanged() {
    let memory = Arc::new(Memory::new());
    let shared = crate::Shared::from_config(&crate::config::Config::new(), memory.clone()).unwrap();
    let state = shared.shared();
    let cache = crate::tracks::peaks::Cache::default();
    assert_eq!(
        super::restore_with_history(&state, &cache, "absent.wav".into())
            .await
            .refusal,
        Some(api::ActionRefusal::Missing)
    );
    state.set_tracks_directory(DIRECTORY.into());
    let (id, path) = seed(&memory, api::RetiredPass::Startup, true);
    let bytes = memory.read(&path).unwrap();
    let operation =
        super::begin_recording_operation(&state, &cache, id, api::RecordingHistoryAction::Restored)
            .unwrap();
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(
        super::restore_with_history(&state, &cache, name)
            .await
            .refusal,
        Some(api::ActionRefusal::Busy)
    );
    drop(operation);
    for invalid in ["../outside.wav", "absent.wav"] {
        assert_eq!(
            super::restore_with_history(&state, &cache, invalid.into())
                .await
                .refusal,
            Some(api::ActionRefusal::Failed)
        );
    }
    assert_eq!(memory.read(&path).unwrap(), bytes);
    assert!(state.library_recordings().is_empty());
    assert!(state.tracks().lock().is_empty());
}

struct FailingStorage {
    memory: Arc<Memory>,
    original: PathBuf,
    fail_write: bool,
}

impl Storage for FailingStorage {
    fn open(&self, p: &Path) -> std::io::Result<Box<dyn crate::storage::Handle>> {
        self.memory.open(p)
    }
    fn create(&self, p: &Path) -> std::io::Result<Box<dyn crate::storage::Handle>> {
        self.memory.create(p)
    }
    fn list(&self, p: &Path) -> std::io::Result<Vec<PathBuf>> {
        self.memory.list(p)
    }
    fn directories(&self, p: &Path) -> std::io::Result<Vec<PathBuf>> {
        self.memory.directories(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.memory.is_dir(p)
    }
    fn create_dir(&self, p: &Path) -> std::io::Result<()> {
        self.memory.create_dir(p)
    }
    fn remove_dir(&self, p: &Path) -> std::io::Result<()> {
        self.memory.remove_dir(p)
    }
    fn rename_dir(&self, a: &Path, b: &Path) -> std::io::Result<()> {
        self.memory.rename_dir(a, b)
    }
    fn rename(&self, a: &Path, b: &Path) -> std::io::Result<()> {
        self.memory.rename(a, b)
    }
    fn remove(&self, p: &Path) -> std::io::Result<()> {
        if !self.fail_write && p == self.original {
            return Err(std::io::Error::other("injected original removal failure"));
        }
        self.memory.remove(p)
    }
    fn write(&self, p: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if self.fail_write && p.extension().is_some_and(|e| e == "wav") {
            self.memory.write(p, &bytes[..bytes.len() / 2])?;
            return Err(std::io::Error::other("injected partial write failure"));
        }
        self.memory.write(p, bytes)
    }
}

async fn failed_storage_restore(fail_write: bool) {
    let memory = Arc::new(Memory::new());
    let (_, path) = seed(&memory, api::RetiredPass::Forgotten, true);
    let bytes = memory.read(&path).unwrap();
    let storage = Arc::new(FailingStorage {
        memory: memory.clone(),
        original: path.clone(),
        fail_write,
    });
    let shared = crate::Shared::from_config(&crate::config::Config::new(), storage).unwrap();
    let state = shared.shared();
    state.set_tracks_directory(DIRECTORY.into());
    let files_before = memory.list(Path::new(DIRECTORY)).unwrap();
    let cache = crate::tracks::peaks::Cache::default();
    let response = super::restore_with_history(
        &state,
        &cache,
        path.file_name().unwrap().to_str().unwrap().into(),
    )
    .await;
    assert_eq!(response.refusal, Some(api::ActionRefusal::Failed));
    assert_eq!(memory.read(&path).unwrap(), bytes);
    assert_eq!(memory.list(Path::new(DIRECTORY)).unwrap(), files_before);
    assert_eq!(
        retired::list(&*memory, Path::new(DIRECTORY), &retired::Known::new())
            .unwrap()
            .len(),
        1
    );
    assert!(state.recordings().lock().is_empty());
    assert!(state.tracks().lock().is_empty());
    let peaks = memory.directories(Path::new(DIRECTORY)).unwrap();
    for directory in peaks {
        assert!(memory.list(&directory).unwrap().is_empty());
    }
}

#[tokio::test]
async fn partial_restore_write_keeps_original_and_cleans_new_output() {
    failed_storage_restore(true).await;
}
#[tokio::test]
async fn failed_retirement_removal_cleans_import_without_creating_rows() {
    failed_storage_restore(false).await;
}

#[tokio::test]
async fn restore_refuses_to_overwrite_an_existing_linked_destination() {
    let memory = Arc::new(Memory::new());
    let shared = crate::Shared::from_config(&crate::config::Config::new(), memory.clone()).unwrap();
    let state = shared.shared();
    state.set_tracks_directory(DIRECTORY.into());
    let (id, path) = seed(&memory, api::RetiredPass::Startup, true);
    let bytes = memory.read(&path).unwrap();
    let aside = retired::directory(Path::new(DIRECTORY)).join(path.file_name().unwrap());
    memory.rename(&path, &aside).unwrap();
    memory
        .rename(&retired::note_path(&path), &retired::note_path(&aside))
        .unwrap();
    memory.write(&path, b"existing destination").unwrap();
    let imported = crate::tracks::import::describe(&bytes).unwrap();
    state.add_library_recording(id, &imported, 0);
    let peaks = state.track_files().peaks_path(id).unwrap();
    memory.write(&peaks, b"existing waveform").unwrap();
    let cache = crate::tracks::peaks::Cache::default();
    let response = super::restore_with_history(
        &state,
        &cache,
        path.file_name().unwrap().to_str().unwrap().into(),
    )
    .await;
    assert_eq!(response.refusal, Some(api::ActionRefusal::Failed));
    assert_eq!(memory.read(&path).unwrap(), b"existing destination");
    assert_eq!(memory.read(&aside).unwrap(), bytes);
    assert_eq!(memory.read(&peaks).unwrap(), b"existing waveform");
    assert_eq!(state.recordings().lock().len(), 1);
    assert!(state.recording(id).is_some());
    assert!(state.tracks().lock().is_empty());
}
