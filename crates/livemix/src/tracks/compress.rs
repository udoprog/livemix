//! **Compressing a finished take to FLAC**, after Stop.
//!
//! The take is recorded as a WAV exactly as always, so a crash while it
//! records loses nothing new. Once it has stopped, it is encoded to a FLAC
//! beside the WAV, the FLAC is read back and checked against the WAV sample
//! for sample, the recording is pointed at the FLAC, and only then is the
//! WAV removed. A crash anywhere before that last step leaves the WAV in
//! place and named, and one after it leaves the FLAC.
//!
//! A take converted from the Library goes the same way, except that its WAV
//! is put in Trash rather than removed. Restoring it from there brings it
//! back as a recording of its own beside the FLAC one, which keeps playing.

use std::path::Path;

use anyhow::{Context, Result};
use api::RecordingId;

use crate::db::FileMove;
use crate::shared::Shared;

use super::{file, flac};

/// One compression at a time across the desk: each is a whole take's worth
/// of reading and encoding, and several lanes stopping together should not
/// take every core from the rest of the desk.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What becomes of a take's WAV once the recording reads from its FLAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Replaced {
    /// Removed: it was only ever the take being recorded.
    Removed,
    /// Put in Trash, where it can be restored.
    Trashed,
}

/// What became of a take asked to be compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compressed {
    /// The recording now reads from its new file, and its WAV is gone.
    Converted,
    /// Nothing to do: not an audio take kept as WAV, removed, or changed
    /// while it was being encoded.
    Skipped,
}

/// Compress every take the track worker has finished since it last looked,
/// each in the background.
pub(crate) fn spawn_owed(shared: &Shared) {
    for recording_id in shared.shared().take_owed_compressions() {
        let shared = shared.clone();

        tokio::spawn(async move {
            if let Err(error) = after_stop(&shared, recording_id).await {
                tracing::warn!(
                    ?error,
                    ?recording_id,
                    "Could not compress a take to FLAC; it stays a WAV"
                );
            }
        });
    }
}

/// **Compress one finished take to FLAC.** On any failure the FLAC is
/// removed and the WAV take stays exactly as it was.
///
/// It runs as an operation on the recording, so every page shows how far
/// it has got. A take too loud for a FLAC says so in its history, which the
/// Library shows as a note on it.
pub(crate) async fn after_stop(shared: &Shared, recording_id: RecordingId) -> Result<Compressed> {
    let state = shared.shared();
    let operation = state
        .recording(recording_id)
        .filter(convertible)
        .and_then(|recording| {
            let after = recording.history.first().map_or(0, |entry| entry.at);
            state.recording_operations().begin_after(
                recording_id,
                api::RecordingHistoryAction::Converted,
                after,
            )
        });

    let progress: Box<dyn FnMut(u64, u64) + Send> = match &operation {
        Some(operation) => Box::new(operation.reporter()),
        None => Box::new(|_, _| {}),
    };

    let compressed = to_flac(shared, recording_id, Replaced::Removed, progress).await;
    let too_loud = matches!(&compressed, Err(error) if flac::is_too_loud(error));
    let detail = too_loud.then_some(api::RecordingHistoryDetail::TooLoud);

    if too_loud {
        state.add_recording_history_at(
            recording_id,
            0,
            api::RecordingHistoryAction::Converted,
            api::RecordingHistoryOutcome::Failed,
            detail.clone(),
        );
    }

    if let Some(operation) = operation {
        let outcome = match &compressed {
            Ok(_) => api::RecordingHistoryOutcome::Succeeded,
            Err(_) => api::RecordingHistoryOutcome::Failed,
        };
        operation.finish_with_detail(outcome, detail);
    }

    compressed
}

/// Whether a recording is an audio take kept as WAV, which is all that can
/// be converted.
fn convertible(recording: &crate::shared::Recording) -> bool {
    !(recording.signal.is_midi()
        || recording.removed
        || recording.file.is_empty()
        || file::is_flac(Path::new(&recording.file)))
}

/// **Convert a WAV take in the Library to `format`**, putting its WAV in
/// Trash. `progress` is told the frames done and the frames there are, across
/// writing the new file and checking it.
pub(crate) async fn convert(
    shared: &Shared,
    recording_id: RecordingId,
    format: api::RecordingFormat,
    progress: impl FnMut(u64, u64) + Send + 'static,
) -> Result<Compressed> {
    match format {
        api::RecordingFormat::Flac => {
            to_flac(shared, recording_id, Replaced::Trashed, progress).await
        }
    }
}

async fn to_flac(
    shared: &Shared,
    recording_id: RecordingId,
    replaced: Replaced,
    mut progress: impl FnMut(u64, u64) + Send + 'static,
) -> Result<Compressed> {
    let _one = ONE_AT_A_TIME.lock().await;

    let state = shared.shared();
    let files = state.track_files();

    let Some(recording) = state.recording(recording_id) else {
        return Ok(Compressed::Skipped);
    };

    if !convertible(&recording) {
        return Ok(Compressed::Skipped);
    }

    let wav_file = recording.file.clone();
    let flac_file = super::flac_file(recording_id);
    let wav = files.directory().join(&wav_file);
    let flac = files.directory().join(&flac_file);

    let storage = files.storage.clone();
    let (from, to) = (wav.clone(), flac.clone());

    let encoded = blocking::spawn("take-compress", move || {
        let result = flac::encode(&*storage, &from, &to, &mut |done, total| {
            progress(done, total.saturating_mul(2));
        })
        .and_then(|_| {
            flac::verify(&*storage, &from, &to, &mut |done, total| {
                progress(total.saturating_add(done), total.saturating_mul(2));
            })
        });

        if result.is_err() {
            remove_quietly(&*storage, &to);
        }

        result
    })
    .await
    .context("The compression task did not finish")?;

    encoded.with_context(|| format!("Compressing {}", wav.display()))?;

    let moving = shared.clone();
    let switched = wav_file.clone();

    let compressed = state
        .library_work()
        .run("take-compress-switch", move || {
            switch(&moving, recording_id, &switched, &flac_file, replaced)
        })
        .await
        .context("The switch to FLAC did not finish")??;

    if compressed == Compressed::Converted && replaced == Replaced::Trashed {
        let pass = api::RetiredPass::Converted;
        let directory = files.directory().to_owned();
        let recorded = super::retired::record(state.db().as_ref(), &directory, &wav, pass).await;
        let storage = files.storage.clone();

        blocking::spawn("take-compress-trash", move || {
            super::retired::retire(&*storage, &directory, &wav, pass, recorded)
        })
        .await
        .context("Putting the converted WAV in Trash did not finish")?
        .with_context(|| format!("Putting {wav_file} in Trash"))?;
    }

    Ok(compressed)
}

/// Point the recording at its FLAC, removing the WAV when that is what
/// becomes of it, under the Library's admission so no move, removal or
/// relink runs at the same time.
fn switch(
    shared: &Shared,
    recording_id: RecordingId,
    wav_file: &str,
    flac_file: &str,
    replaced: Replaced,
) -> Result<Compressed> {
    let state = shared.shared();
    let files = state.track_files();
    let storage = files.storage();
    let wav = files.directory().join(wav_file);
    let flac = files.directory().join(flac_file);

    if state.recording(recording_id).is_none() {
        remove_quietly(storage, &flac);
        return Ok(Compressed::Skipped);
    }

    if !storage.exists(&wav) {
        remove_quietly(storage, &flac);
        return Ok(Compressed::Skipped);
    }

    let switched = state.switch_recording_file(recording_id, wav_file, flac_file);

    if switched.is_empty() {
        remove_quietly(storage, &flac);
        return Ok(Compressed::Skipped);
    }

    if let Some(db) = state.db() {
        let rows = switched
            .iter()
            .filter_map(|&id| {
                let recording = state.recording(id)?;
                Some(FileMove {
                    id,
                    file: flac_file.to_owned(),
                    folder: recording.folder,
                    name: recording.name,
                })
            })
            .collect::<Vec<_>>();

        if let Err(error) = db.move_files(&rows, &[], || Ok(())) {
            // The FLAC stays: a periodic write may already have recorded it.
            state.switch_recording_file(recording_id, flac_file, wav_file);
            anyhow::bail!("Could not record the switch to FLAC: {error:?}");
        }
    }

    if replaced == Replaced::Trashed {
        return Ok(Compressed::Converted);
    }

    if let Err(error) = storage.remove(&wav) {
        tracing::warn!(?error, path = %wav.display(), "Could not remove a compressed take's WAV");
    }

    Ok(Compressed::Converted)
}

fn remove_quietly(storage: &dyn crate::Storage, path: &Path) {
    if storage.exists(path)
        && let Err(error) = storage.remove(path)
    {
        tracing::warn!(?error, path = %path.display(), "Could not remove a FLAC that was not used");
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use api::RecordingId;

    use super::{Compressed, after_stop};
    use crate::shared::Shared;
    use crate::storage::{Memory, Storage};
    use crate::tracks::{file, flac, wav};

    const FRAMES: usize = 9_000;

    /// A finished stereo take of `samples` at `file`, the way a desk records
    /// one: 32-bit float.
    fn take(shared: &Shared, memory: &Memory, samples: &[f32]) -> RecordingId {
        let state = shared.shared();
        let id = RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            format: api::SampleFormat::Float32,
            frames: (samples.len() / 2) as u64,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };
        let file = crate::tracks::recording_file(id, api::Signal::Audio);
        state.add_library_recording(id, &imported, 1);
        state.relocate_recording(
            id,
            file.clone(),
            String::from("Drums"),
            String::from("Kick"),
        );

        let path = Path::new("/takes").join(&file);
        let mut writer =
            wav::Writer::new(memory.create(&path).unwrap(), file::spec(48_000, 2)).unwrap();

        for &sample in samples {
            writer.write_sample(sample).unwrap();
        }

        writer.finalize().unwrap();
        id
    }

    /// Something a take might hold, with full scale itself in it.
    fn signal() -> Vec<f32> {
        let mut samples: Vec<f32> = flac::testing::noise(FRAMES * 2, 24)
            .into_iter()
            .map(|n| n as f32 / 8_388_608.0 * 0.9 + 1e-7)
            .collect();
        samples[10] = 1.0;
        samples[11] = -1.0;
        samples
    }

    fn desk(memory: &Arc<Memory>) -> Shared {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, memory.clone()).unwrap();
        shared
            .shared()
            .set_tracks_directory(PathBuf::from("/takes"));
        shared
    }

    /// **Compressing after Stop runs as an operation on the take**, which
    /// counts its frames up to the total and ends as succeeded.
    #[tokio::test]
    async fn compressing_after_stop_shows_its_progress() {
        let memory = Arc::new(Memory::new());
        let shared = desk(&memory);
        let id = take(&shared, &memory, &signal());

        assert_eq!(
            after_stop(&shared, id).await.unwrap(),
            Compressed::Converted
        );

        let operations = shared.shared().recording_operations().snapshot();
        let operation = operations
            .operations
            .iter()
            .find(|op| op.recording_id == id)
            .expect("the compression ran as an operation");
        assert_eq!(operation.action, api::RecordingHistoryAction::Converted);
        assert_eq!(
            operation.progress,
            Some(api::RecordingOperationProgress {
                frames: 2 * FRAMES as u64,
                total_frames: 2 * FRAMES as u64,
            })
        );
        assert_eq!(
            operation.outcome,
            Some(api::RecordingHistoryOutcome::Succeeded)
        );
    }

    /// **A take ends as a verified FLAC with its WAV gone**, reading back as
    /// the same audio to within the 24-bit step, with its Library name and
    /// folder as they were.
    #[tokio::test]
    async fn a_take_ends_as_a_flac_and_its_wav_is_gone() {
        let memory = Arc::new(Memory::new());
        let shared = desk(&memory);
        let samples = signal();
        let id = take(&shared, &memory, &samples);
        let wav = Path::new("/takes").join(crate::tracks::recording_file(id, api::Signal::Audio));

        assert_eq!(
            after_stop(&shared, id).await.unwrap(),
            Compressed::Converted
        );

        let recording = shared.shared().recording(id).unwrap();
        assert_eq!(recording.file, crate::tracks::flac_file(id));
        assert_eq!(
            (recording.name.as_str(), recording.folder.as_str()),
            ("Kick", "Drums")
        );
        assert!(
            !memory.exists(&wav),
            "the WAV is removed once the FLAC is in"
        );

        let flac = Path::new("/takes").join(&recording.file);
        let mut reader = file::open(&*memory, &flac).unwrap();
        assert!(matches!(reader, file::Reader::Flac(_)));
        assert_eq!(reader.duration(), FRAMES as u64);

        let mut read = vec![0.0; samples.len()];
        let frames = file::read_frames(&mut reader, 0, recording.format, &mut read).unwrap();
        assert_eq!(frames, FRAMES);

        for (n, (a, b)) in samples.iter().zip(&read).enumerate() {
            let step = match *a == 1.0 {
                true => 1.0,
                false => 0.5,
            };
            assert!(
                (a - b).abs() <= step / 8_388_608.0,
                "sample {n}: {a} became {b}"
            );
        }

        assert_eq!(after_stop(&shared, id).await.unwrap(), Compressed::Skipped);
    }

    /// **A take a FLAC cannot hold stays a WAV**: one louder than full scale
    /// is refused rather than clipped, and no FLAC is left behind.
    #[tokio::test]
    async fn a_take_that_cannot_be_encoded_stays_a_wav() {
        let memory = Arc::new(Memory::new());
        let shared = desk(&memory);
        let mut samples = signal();
        samples[4_000] = 1.5;
        let id = take(&shared, &memory, &samples);
        let file = crate::tracks::recording_file(id, api::Signal::Audio);

        let error = after_stop(&shared, id).await.unwrap_err();
        assert!(
            format!("{error:#}").contains("louder than full scale"),
            "{error:#}"
        );

        assert_eq!(shared.shared().recording(id).unwrap().file, file);
        assert!(memory.exists(&Path::new("/takes").join(&file)));
        assert!(
            !memory.exists(&Path::new("/takes").join(crate::tracks::flac_file(id))),
            "a failed FLAC is removed"
        );
    }

    /// **A take too loud for a FLAC says so in its history**, which the
    /// Library reads as a note on it, until a later conversion succeeds.
    #[tokio::test]
    async fn a_take_too_loud_for_flac_is_noted_until_it_converts() {
        let memory = Arc::new(Memory::new());
        let shared = desk(&memory);
        let mut samples = signal();
        samples[4_000] = 1.5;
        let id = take(&shared, &memory, &samples);
        let state = shared.shared();

        let listed = |state: &crate::shared::SharedState<'_>| {
            state
                .library_recordings()
                .into_iter()
                .find(|recording| recording.recording_id == id)
                .expect("the recording is listed")
        };

        assert!(!listed(&state).too_loud);
        assert!(after_stop(&shared, id).await.is_err());

        let recording = state.recording(id).unwrap();
        let entry = recording.history.first().expect("a history entry");
        assert_eq!(entry.action, api::RecordingHistoryAction::Converted);
        assert_eq!(entry.outcome, api::RecordingHistoryOutcome::Failed);
        assert_eq!(entry.detail, Some(api::RecordingHistoryDetail::TooLoud));
        assert!(listed(&state).too_loud);

        samples[4_000] = 0.5;
        let path = Path::new("/takes").join(&recording.file);
        let mut writer =
            wav::Writer::new(memory.create(&path).unwrap(), file::spec(48_000, 2)).unwrap();

        for &sample in &samples {
            writer.write_sample(sample).unwrap();
        }

        writer.finalize().unwrap();

        assert_eq!(
            after_stop(&shared, id).await.unwrap(),
            Compressed::Converted
        );
        assert!(!listed(&state).too_loud, "a converted take has no note");
    }

    /// **The switch is in the database before the WAV goes**: a desk opened
    /// from it straight after, without anything else written, names the FLAC.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_switch_is_committed_before_the_wav_is_removed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("desk.db");
        let db = crate::Db::open(&path).unwrap();
        let config = db.load().await.unwrap();
        let memory = Arc::new(Memory::new());
        let shared = Shared::for_fixture(&config, memory.clone(), "/peaks".into()).unwrap();
        shared.set_db(db.clone());
        shared
            .shared()
            .set_tracks_directory(PathBuf::from("/takes"));
        let client = shared.notify_client();

        let id = take(&shared, &memory, &signal());
        db.drain(&client);
        db.flush(&client).await.unwrap();

        assert_eq!(
            after_stop(&shared, id).await.unwrap(),
            Compressed::Converted
        );

        let reloaded = crate::Db::open(&path).unwrap().load().await.unwrap();
        assert_eq!(reloaded.recordings[&id].file, crate::tracks::flac_file(id));
    }
}
