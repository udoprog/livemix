use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::storage::{Memory, Storage};
use crate::tracks::{file, flac, retired, wav};

const DIRECTORY: &str = "/takes";

/// A desk with one Library recording: a stereo WAV of `frames` frames.
fn desk(frames: usize) -> (crate::Shared, Arc<Memory>, api::RecordingId, Vec<f32>) {
    let memory = Arc::new(Memory::new());
    let shared = crate::Shared::from_config(&crate::config::Config::new(), memory.clone()).unwrap();
    let state = shared.shared();
    state.set_tracks_directory(PathBuf::from(DIRECTORY));

    let id = api::RecordingId::random();
    let imported = crate::tracks::import::Imported {
        rate: 48_000,
        channels: 2,
        format: api::SampleFormat::Float32,
        frames: frames as u64,
        signal: api::Signal::Audio,
        container: file::Container::Wav,
    };
    state.add_library_recording(id, &imported, 1);

    let samples: Vec<f32> = flac::testing::noise(frames * 2, 24)
        .into_iter()
        .map(|n| n as f32 / 8_388_608.0)
        .collect();
    let path = Path::new(DIRECTORY).join(imported.file(id));
    let mut writer =
        wav::Writer::new(memory.create(&path).unwrap(), file::spec(48_000, 2)).unwrap();

    for &sample in &samples {
        writer.write_sample(sample).unwrap();
    }

    writer.finalize().unwrap();
    (shared, memory, id, samples)
}

/// **Converting puts the WAV in Trash and plays the FLAC**, and restoring
/// that WAV from Trash brings it back as a recording of its own while the
/// converted one keeps its FLAC.
#[tokio::test]
async fn a_converted_wav_goes_to_trash_and_comes_back_as_its_own_recording() {
    let (shared, memory, id, samples) = desk(5_000);
    let state = shared.shared();
    let wav_file = crate::tracks::recording_file(id, api::Signal::Audio);

    let response = super::convert_recording(&shared, &state, id).await;
    assert!(response.converted, "{:?}", response.refusal);
    assert_eq!(response.refusal, None);

    let recording = state.recording(id).unwrap();
    assert_eq!(recording.file, crate::tracks::flac_file(id));
    assert!(!recording.removed);

    let flac_path = Path::new(DIRECTORY).join(&recording.file);
    let mut reader = file::open(&*memory, &flac_path).unwrap();
    let mut read = vec![0.0; samples.len()];
    assert_eq!(
        file::read_frames(&mut reader, 0, recording.format, &mut read).unwrap(),
        5_000
    );
    assert_eq!(read, samples, "the FLAC plays what the WAV held");

    let wav_path = Path::new(DIRECTORY).join(&wav_file);
    let wav_bytes = memory
        .read(&wav_path)
        .expect("the WAV is set aside, not deleted");
    let trash = retired::list(&*memory, Path::new(DIRECTORY), &retired::Known::new()).unwrap();
    assert_eq!(trash.len(), 1, "{trash:?}");
    assert_eq!(trash[0].file, wav_file);
    assert_eq!(trash[0].pass, api::RetiredPass::Converted);

    let restored = super::restore_retired_take(&state, wav_file.clone())
        .await
        .unwrap();
    assert_ne!(restored, id, "the WAV comes back beside the FLAC recording");

    let back = state.recording(restored).unwrap();
    assert!(!back.removed);
    assert_eq!(
        memory.read(&Path::new(DIRECTORY).join(&back.file)).unwrap(),
        wav_bytes
    );
    assert_eq!(
        state.recording(id).unwrap().file,
        crate::tracks::flac_file(id)
    );
    assert!(memory.exists(&flac_path));
    assert!(
        retired::list(&*memory, Path::new(DIRECTORY), &retired::Known::new())
            .unwrap()
            .is_empty()
    );
}

/// **Only a WAV that is there is converted**: a FLAC recording, a removed
/// one and one whose file is gone are each refused, and nothing changes.
#[tokio::test]
async fn a_conversion_is_refused_where_there_is_no_wav_to_convert() {
    let (shared, memory, id, _) = desk(100);
    let state = shared.shared();

    assert!(
        super::convert_recording(&shared, &state, id)
            .await
            .converted
    );

    let again = super::convert_recording(&shared, &state, id).await;
    assert!(!again.converted);
    assert_eq!(again.refusal, Some(api::ActionRefusal::Failed));

    let (shared, memory_two, gone, _) = desk(100);
    let state = shared.shared();
    memory_two
        .remove(&Path::new(DIRECTORY).join(crate::tracks::recording_file(gone, api::Signal::Audio)))
        .unwrap();
    assert_eq!(
        super::convert_recording(&shared, &state, gone)
            .await
            .refusal,
        Some(api::ActionRefusal::Missing)
    );

    state.set_recording_removed(gone, true);
    assert_eq!(
        super::convert_recording(&shared, &state, gone)
            .await
            .refusal,
        Some(api::ActionRefusal::Removed)
    );

    drop(memory);
}
