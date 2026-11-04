//! **Putting right the FLAC takes a crash left unfinished**, at startup.
//!
//! A take recorded straight to FLAC is written a frame at a time and only
//! finished at Stop, and its recording is marked unfinished until then. One
//! a crash stopped instead plays up to the last frame its writer counted,
//! but may end in part of a frame and a stream info that counts too few or
//! too many. Each still marked is cut back to its last whole frame before
//! anything reads or writes a take, and the recording's history says what
//! was dropped, the way a repair from the Library does. Nothing else is
//! looked at, so an imported FLAC is never touched.

use std::path::Path;

use api::RecordingId;

use crate::shared::{Shared, SharedState};

use super::{file, flac};

/// **Put right every unfinished FLAC take**, waiting for it to be done
/// before anything reads or writes a take.
pub(crate) async fn at_startup(shared: &Shared) {
    let work = shared.shared().library_work();
    let shared = shared.clone();

    if let Err(error) = work
        .run("unfinished-flac-takes", move || run(&shared.shared()))
        .await
    {
        tracing::warn!(?error, "Putting right unfinished FLAC takes");
    }
}

/// Put right every unfinished FLAC take, answering which were.
pub(crate) fn run(state: &SharedState<'_>) -> Vec<(RecordingId, flac::Recovered)> {
    let files = state.track_files();

    if files.is_unset() {
        return Vec::new();
    }

    let takes = state
        .recordings()
        .lock()
        .values()
        .filter(|r| r.unfinished && !r.removed && r.signal == api::Signal::Audio)
        .filter(|r| file::is_flac(Path::new(&r.file)))
        .map(|r| (r.id, r.file.clone()))
        .collect::<Vec<_>>();

    let mut recovered = Vec::new();

    for (id, name) in takes {
        let path = files.directory().join(&name);

        match flac::recover(files.storage(), &path) {
            Ok(None) => state.set_recording_unfinished(id, false),
            Ok(Some(found)) => {
                state.set_recording_unfinished(id, false);
                tracing::warn!(
                    file = name,
                    frames = found.frames,
                    lost_bytes = found.lost_bytes,
                    "A FLAC take was left unfinished; it was cut back to its last whole frame"
                );

                state.set_recording_frames(id, found.frames);
                state.add_recording_history(
                    id,
                    api::RecordingHistoryAction::Repaired,
                    api::RecordingHistoryOutcome::Succeeded,
                    Some(api::RecordingHistoryDetail::Repair {
                        file: api::FileOutcome::Rewritten,
                        waveform: api::WaveformOutcome::Unchanged,
                        accepted_loss_bytes: (found.lost_bytes > 0).then_some(found.lost_bytes),
                    }),
                );
                recovered.push((id, found));
            }
            Err(error) if file::is_missing(&error) => state.set_recording_unfinished(id, false),
            Err(error) => tracing::warn!(
                file = name,
                %error,
                "Could not put right an unfinished FLAC take; it is left as it is"
            ),
        }
    }

    recovered
}

#[cfg(test)]
mod tests {
    use std::io::BufWriter;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use api::RecordingId;

    use crate::shared::Shared;
    use crate::storage::{Memory, Storage};
    use crate::tracks::{file, flac};

    /// **A FLAC take a crash cut partway through a frame is cut back to its
    /// last whole frame at startup**, its recording counting those frames and
    /// its history saying how much was dropped. A second start finds
    /// nothing more to do.
    #[tokio::test]
    async fn an_unfinished_flac_take_is_put_right_at_startup() {
        let memory = Arc::new(Memory::new());
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(PathBuf::from("/takes"));

        let id = RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            format: api::SampleFormat::Float32,
            frames: 3 * flac::BLOCK as u64,
            signal: api::Signal::Audio,
            container: file::Container::Flac,
        };
        let name = crate::tracks::flac_file(id);
        state.add_library_recording(id, &imported, 1);
        state.relocate_recording(id, name.clone(), String::new(), String::from("Take"));
        state.set_recording_unfinished(id, true);

        let path = Path::new("/takes").join(&name);
        let samples = flac::testing::noise(3 * flac::BLOCK * 2, 20)
            .into_iter()
            .map(|n| n as f32 / (1 << 19) as f32)
            .collect::<Vec<_>>();
        let mut writer = flac::Writer::new(
            BufWriter::new(memory.create(&path).unwrap()),
            48_000,
            2,
            flac::FLOAT_BITS,
        )
        .unwrap();
        writer.write_float(&samples).unwrap();
        writer.flush().unwrap();
        std::mem::forget(writer);

        let bytes = memory.read(&path).unwrap();
        let cut = bytes.len() - 100;
        memory.write(&path, &bytes[..cut]).unwrap();

        let recovered = super::run(&state);
        assert_eq!(recovered.len(), 1);
        let (found, recovery) = recovered[0];
        assert_eq!(found, id);
        assert_eq!(recovery.frames, 2 * flac::BLOCK as u64);
        assert!(recovery.lost_bytes > 100, "{recovery:?}");

        let recording = state.recording(id).unwrap();
        assert!(!recording.unfinished, "put right, it is no longer marked");
        assert_eq!(recording.frames, 2 * flac::BLOCK as u64);
        let entry = recording.history.first().expect("a history entry");
        assert_eq!(entry.action, api::RecordingHistoryAction::Repaired);
        assert_eq!(
            entry.detail,
            Some(api::RecordingHistoryDetail::Repair {
                file: api::FileOutcome::Rewritten,
                waveform: api::WaveformOutcome::Unchanged,
                accepted_loss_bytes: Some(recovery.lost_bytes),
            })
        );

        let mut reader = file::open(&*memory, &path).unwrap();
        assert_eq!(reader.duration(), 2 * flac::BLOCK as u64);
        let mut out = vec![0.0; 2 * flac::BLOCK * 2];
        let read = file::read_frames(&mut reader, 0, api::SampleFormat::Float32, &mut out).unwrap();
        assert_eq!(read, 2 * flac::BLOCK);
        assert_eq!(out, samples[..out.len()]);

        assert!(super::run(&state).is_empty(), "nothing more to do");
    }

    /// **An imported FLAC is never touched**, even one whose encoder wrote
    /// no checksum and which ends in bytes that are not frames, such as a
    /// tag: only a take this desk marked while recording it is put right.
    #[tokio::test]
    async fn an_imported_flac_without_a_checksum_is_left_alone() {
        let memory = Arc::new(Memory::new());
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, memory.clone()).unwrap();
        let state = shared.shared();
        state.set_tracks_directory(PathBuf::from("/takes"));

        let id = RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            format: api::SampleFormat::Int24,
            frames: flac::BLOCK as u64,
            signal: api::Signal::Audio,
            container: file::Container::Flac,
        };
        let name = crate::tracks::flac_file(id);
        state.add_library_recording(id, &imported, 1);
        state.relocate_recording(id, name.clone(), String::new(), String::from("Song"));

        let path = Path::new("/takes").join(&name);
        let samples = vec![0.25f32; flac::BLOCK * 2];
        let mut writer = flac::Writer::new(
            BufWriter::new(memory.create(&path).unwrap()),
            48_000,
            2,
            flac::FLOAT_BITS,
        )
        .unwrap();
        writer.write_float(&samples).unwrap();
        writer.flush().unwrap();
        drop(writer);

        let mut bytes = memory.read(&path).unwrap();
        let mut tag = b"TAG".to_vec();
        tag.resize(128, b' ');
        bytes.extend_from_slice(&tag);
        memory.write(&path, &bytes).unwrap();

        assert!(super::run(&state).is_empty());
        assert_eq!(
            memory.read(&path).unwrap(),
            bytes,
            "byte for byte as it was"
        );
        assert!(state.recording(id).unwrap().history.is_empty());
    }
}
