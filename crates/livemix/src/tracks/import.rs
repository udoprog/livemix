//! Taking a take livemix did not record into a lane: a WAV, or a `.lmid` of
//! MIDI messages.

use std::io::{Read, Seek};
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::{Files, file, midi, wav};

/// What a file turned out to be, once it was read well enough to be sure it is
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Imported {
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) signal: api::Signal,
}

/// What the file holds, or an error saying it is not one livemix reads.
///
/// **The magic decides, not the name.** A browser sends bytes and a lane asks
/// what they are; a MIDI take begins `LMID` and everything else is offered to
/// the WAV reader, which says for itself whether it is one.
pub(crate) fn describe(bytes: &[u8]) -> Result<Imported> {
    if bytes.starts_with(b"LMID") {
        return describe_midi(bytes);
    }

    describe_wav(bytes)
}

/// What a MIDI take holds. Its length is where its last message fell, which is
/// the same answer the disk side gives a take it has just finished writing.
fn describe_midi(bytes: &[u8]) -> Result<Imported> {
    let take = midi::decode(bytes).context("Reading a MIDI take")?;
    let frames = take.end();

    if take.rate == 0 || frames == 0 {
        bail!(
            "A MIDI take with nothing in it: {} messages at {} Hz",
            take.len(),
            take.rate
        );
    }

    Ok(Imported {
        rate: take.rate,
        channels: 1,
        format: api::SampleFormat::Float32,
        frames,
        signal: api::Signal::Midi,
    })
}

/// What a WAV header says it holds, or an error saying it is not one.
fn describe_wav(bytes: &[u8]) -> Result<Imported> {
    describe_wav_from(std::io::Cursor::new(bytes))
}

/// What the WAV `from` reads holds, from its header alone -- a file somebody
/// relinks a recording to can be hours long, and is never read whole.
pub(crate) fn describe_wav_from(from: impl Read + Seek) -> Result<Imported> {
    let reader = wav::Reader::new(from).context("Reading the WAV header")?;

    let spec = reader.spec();
    let frames = u64::from(reader.duration());

    let channels = u8::try_from(spec.channels).unwrap_or(u8::MAX);

    if channels == 0 || spec.sample_rate == 0 || frames == 0 {
        bail!(
            "A WAV with nothing in it: {} channels at {} Hz, {frames} frames",
            spec.channels,
            spec.sample_rate
        );
    }

    if usize::from(channels) > api::MAX_CHANNELS {
        bail!(
            "{channels} channels is wider than the {} livemix mixes",
            api::MAX_CHANNELS
        );
    }

    let format = match (spec.sample_format, spec.bits_per_sample) {
        (wav::SampleFormat::Float, 32) => api::SampleFormat::Float32,
        (wav::SampleFormat::Int, 16) => api::SampleFormat::Int16,
        (wav::SampleFormat::Int, 24) => api::SampleFormat::Int24,
        (wav::SampleFormat::Int, 32) => api::SampleFormat::Int32,
        (format, bits) => bail!("livemix cannot read {bits}-bit {format:?} samples"),
    };

    Ok(Imported {
        rate: spec.sample_rate,
        channels,
        format,
        frames,
        signal: api::Signal::Audio,
    })
}

/// Read the file, then write it into the tracks directory under `stem`.
pub(crate) fn store(
    files: &Files,
    recording_id: api::RecordingId,
    stem: &str,
    bytes: &[u8],
) -> Result<Imported> {
    let imported = describe(bytes)?;

    let path = match imported.signal {
        api::Signal::Midi => midi::path(files.directory(), stem),
        api::Signal::Audio => file::wav_path(files.directory(), stem),
    };

    files
        .storage()
        .write(&path, bytes)
        .with_context(|| anyhow::anyhow!("Writing {}", path.display()))?;

    if imported.signal == api::Signal::Audio {
        let cached = (|| -> Result<()> {
            let summary = files
                .peaks_path(recording_id)
                .context("No waveform summary directory")?;
            let peaks =
                file::rebuild_peaks(files.storage(), &path, imported.format, |_, _, _, _| {})?;
            file::store_peaks(files.storage(), &summary, &peaks)
        })();
        if let Err(error) = cached {
            tracing::warn!(
                ?error,
                ?recording_id,
                "Caching an imported waveform; audio remains available"
            );
        }
    }

    Ok(imported)
}

/// **Copy the file at `from` into the takes folder as `file`**, streamed
/// rather than read whole, through a temporary beside it so a copy that fails
/// partway never leaves half a file under the recording's name. Refuses when
/// `file` is already there: a relink only ever fills a gap.
pub(crate) fn copy_in(files: &Files, from: &Path, file: &str) -> Result<()> {
    let storage = files.storage();
    let target = files.directory().join(file);

    if storage.exists(&target) {
        bail!("{} is already in the takes folder", target.display());
    }

    let partial = files.directory().join(format!("{file}.relink"));

    let copied = (|| -> Result<()> {
        let mut source = storage
            .open(from)
            .with_context(|| anyhow::anyhow!("Opening {}", from.display()))?;
        let mut sink = storage
            .create(&partial)
            .with_context(|| anyhow::anyhow!("Creating {}", partial.display()))?;
        std::io::copy(&mut source, &mut sink)
            .with_context(|| anyhow::anyhow!("Copying {}", from.display()))?;
        std::io::Write::flush(&mut sink)?;
        drop(sink);
        storage
            .rename(&partial, &target)
            .with_context(|| anyhow::anyhow!("Moving {} into place", target.display()))?;
        Ok(())
    })();

    if copied.is_err() {
        _ = storage.remove(&partial);
    }

    copied
}

#[cfg(test)]
mod tests {
    use super::{Files, describe, store};
    use crate::storage::Storage;

    /// A WAV of `frames` frames.
    fn wav(spec: super::wav::WavSpec, frames: usize) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());

        {
            let mut writer = super::wav::Writer::new(&mut cursor, spec).expect("a writer");

            for n in 0..frames * usize::from(spec.channels) {
                match spec.sample_format {
                    super::wav::SampleFormat::Float => {
                        writer.write_sample(n as f32 / 1000.0).expect("a sample")
                    }
                    super::wav::SampleFormat::Int => {
                        writer.write_sample(n as i32).expect("a sample")
                    }
                }
            }

            writer.finalize().expect("a finished wav");
        }

        cursor.into_inner()
    }

    /// **The header is what a recording row is built from**, and each of the
    /// formats livemix can read has to come back as itself: a file described as
    /// the wrong one is not slightly wrong audio, it is noise.
    #[test]
    fn a_header_says_what_the_file_holds() {
        let float = wav(
            super::wav::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: super::wav::SampleFormat::Float,
            },
            100,
        );

        let described = describe(&float).expect("a readable wav");

        assert_eq!(described.rate, 48_000);
        assert_eq!(described.channels, 2);
        assert_eq!(described.format, api::SampleFormat::Float32);
        assert_eq!(described.frames, 100);

        let int = wav(
            super::wav::WavSpec {
                channels: 1,
                sample_rate: 44_100,
                bits_per_sample: 16,
                sample_format: super::wav::SampleFormat::Int,
            },
            50,
        );

        let described = describe(&int).expect("a readable wav");

        assert_eq!(described.rate, 44_100);
        assert_eq!(described.channels, 1);
        assert_eq!(described.format, api::SampleFormat::Int16);
        assert_eq!(described.frames, 50);
    }

    #[test]
    fn audio_imports_write_distinct_identifier_summaries_outside_the_audio_folder() {
        let files = Files {
            directory: "/custom-audio".into(),
            peaks_directory: crate::testing::PEAKS.into(),
            storage: std::sync::Arc::new(crate::storage::Memory::new()),
        };
        let spec = super::wav::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: super::wav::SampleFormat::Float,
        };
        for (id, frames) in [
            (api::RecordingId::new(1), 100),
            (api::RecordingId::new(2), 200),
        ] {
            store(&files, id, "same-name", &wav(spec, frames)).unwrap();
        }
        let first = files
            .storage()
            .read(&files.peaks_path(api::RecordingId::new(1)).unwrap())
            .unwrap();
        let second = files
            .storage()
            .read(&files.peaks_path(api::RecordingId::new(2)).unwrap())
            .unwrap();
        assert_ne!(first, second);
        assert!(
            !files
                .storage()
                .exists(&files.directory.join("same-name.peaks"))
        );
    }

    #[test]
    fn a_failed_summary_write_preserves_imported_audio() {
        let root = tempfile::tempdir().unwrap();
        let peaks_directory = root.path().join("peaks");
        std::fs::write(&peaks_directory, b"a file blocks cache directories").unwrap();
        let files = Files {
            directory: root.path().join("takes"),
            peaks_directory,
            storage: std::sync::Arc::new(crate::storage::Disk),
        };
        let bytes = wav(
            super::wav::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: super::wav::SampleFormat::Float,
            },
            100,
        );
        let imported = store(&files, api::RecordingId::new(1), "kept", &bytes).unwrap();
        assert_eq!(imported.frames, 100);
        assert_eq!(
            std::fs::read(files.directory.join("kept.wav")).unwrap(),
            bytes
        );
        assert!(!files.peaks_path(api::RecordingId::new(1)).unwrap().exists());
    }

    /// **Refused rather than stored and found unplayable later.** A file livemix
    /// has no branch to read is a take that would be silent for a reason nothing
    /// on screen could name.
    #[test]
    fn something_that_is_not_a_wav_leaves_nothing_behind() {
        let files = Files {
            directory: std::path::PathBuf::from("/takes"),
            peaks_directory: crate::testing::PEAKS.into(),
            storage: std::sync::Arc::new(crate::storage::Memory::new()),
        };

        assert!(describe(b"this is not a wav at all").is_err());
        assert!(store(&files, api::RecordingId::new(1), "nope", b"not a wav").is_err());

        let eight = wav(
            super::wav::WavSpec {
                channels: 1,
                sample_rate: 44_100,
                bits_per_sample: 8,
                sample_format: super::wav::SampleFormat::Int,
            },
            10,
        );

        assert!(describe(&eight).is_err());

        assert!(
            files
                .storage()
                .list(files.directory())
                .expect("a listing")
                .is_empty(),
            "a refused import wrote a file anyway"
        );
    }

    /// **A MIDI take is told from a WAV by what the file starts with**, and it
    /// lands under the name a MIDI take is read back by rather than a WAV's.
    #[test]
    fn a_midi_take_can_be_brought_onto_a_lane() {
        let files = Files {
            directory: std::path::PathBuf::from("/takes"),
            peaks_directory: crate::testing::PEAKS.into(),
            storage: std::sync::Arc::new(crate::storage::Memory::new()),
        };

        let take = {
            let storage = crate::storage::Memory::new();
            let path = std::path::PathBuf::from("/seed.lmid");

            let mut writer = super::midi::create(&storage, &path, 48_000).expect("a take");
            writer.push(0, 2, &[0x90, 60, 100]).expect("a strike");
            writer.push(240, 2, &[0x80, 60, 0]).expect("a release");
            writer.finalize().expect("a finished take");

            storage.read(&path).expect("the bytes")
        };

        let described = describe(&take).expect("a readable take");

        assert_eq!(described.signal, api::Signal::Midi);
        assert_eq!(described.rate, 48_000);
        assert_eq!(described.frames, 240);

        store(&files, api::RecordingId::new(1), "seeded", &take).expect("a stored take");

        let listed = files
            .storage()
            .list(files.directory())
            .expect("a listing")
            .iter()
            .filter_map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .collect::<Vec<_>>();

        assert_eq!(listed, ["seeded.lmid"]);

        let header = {
            let storage = crate::storage::Memory::new();
            let path = std::path::PathBuf::from("/empty.lmid");
            let writer = super::midi::create(&storage, &path, 48_000).expect("a take");
            writer.finalize().expect("a finished take");
            storage.read(&path).expect("the bytes")
        };

        assert!(describe(&header).is_err(), "a take with nothing in it");
    }
}
