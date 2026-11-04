//! Taking a take livemix did not record into a lane: a WAV, or a `.lmid` of
//! MIDI messages.

use std::io::{Read, Seek, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::{Files, file, flac, midi, wav};

/// What a file turned out to be, once it was read well enough to be sure it is
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Imported {
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) signal: api::Signal,
    /// How its audio is kept; a MIDI take has none.
    pub(crate) container: file::Container,
}

impl Imported {
    /// Where the recording this becomes keeps its file, under the takes
    /// folder.
    pub(crate) fn file(&self, recording_id: api::RecordingId) -> String {
        super::take_file(recording_id, self.signal, self.container)
    }
}

/// What the file holds, or an error saying it is not one livemix reads.
///
/// **The magic decides, not the name.** A browser sends bytes and a lane asks
/// what they are; a MIDI take begins `LMID`, a FLAC `fLaC`, and everything
/// else is offered to the WAV reader, which says for itself whether it is one.
pub(crate) fn describe(bytes: &[u8]) -> Result<Imported> {
    if bytes.starts_with(&flac::MAGIC) {
        return describe_flac_from(std::io::Cursor::new(bytes.to_vec()));
    }

    describe_from(std::io::Cursor::new(bytes))
}

/// The same, for a file already in storage.
fn describe_file(storage: &dyn crate::storage::Storage, path: &Path) -> Result<Imported> {
    let mut source = storage.open(path)?;
    let mut magic = [0; 4];
    let read = source.read(&mut magic)?;
    source.rewind()?;

    if read == magic.len() && magic == flac::MAGIC {
        return describe_flac_from(source);
    }

    describe_from(std::io::BufReader::new(source))
}

/// What the FLAC `from` reads holds, from its stream header alone.
fn describe_flac_from(from: impl flac::Input) -> Result<Imported> {
    let reader = flac::Reader::new(from).context("Reading the FLAC header")?;
    let spec = reader.spec();
    let frames = reader.duration();

    let channels = checked_shape(spec, frames, "FLAC")?;

    let format = match spec.bits_per_sample {
        16 => api::SampleFormat::Int16,
        24 => api::SampleFormat::Int24,
        32 => api::SampleFormat::Int32,
        bits => bail!("livemix cannot keep {bits}-bit FLAC samples"),
    };

    Ok(Imported {
        rate: spec.sample_rate,
        channels,
        format,
        frames,
        signal: api::Signal::Audio,
        container: file::Container::Flac,
    })
}

/// The channel count of audio that is not empty and not wider than a mixer.
fn checked_shape(spec: wav::WavSpec, frames: u64, kind: &str) -> Result<u8> {
    let channels = u8::try_from(spec.channels).unwrap_or(u8::MAX);

    if channels == 0 || spec.sample_rate == 0 || frames == 0 {
        bail!(
            "A {kind} with nothing in it: {} channels at {} Hz, {frames} frames",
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

    Ok(channels)
}

fn describe_from(mut source: impl Read + Seek) -> Result<Imported> {
    let mut magic = [0; 4];
    source.read_exact(&mut magic)?;
    source.rewind()?;
    if magic != *b"LMID" {
        return describe_wav_from(source);
    }
    let (rate, frames) = midi::describe_from(source)?;
    if rate == 0 || frames == 0 {
        bail!("A MIDI take with nothing in it");
    }
    Ok(Imported {
        rate,
        channels: 1,
        format: api::SampleFormat::Float32,
        frames,
        signal: api::Signal::Midi,
        container: file::Container::Wav,
    })
}

/// What the WAV `from` reads holds, from its header alone -- a file somebody
/// relinks a recording to can be hours long, and is never read whole.
pub(crate) fn describe_wav_from(from: impl Read + Seek) -> Result<Imported> {
    let reader = wav::Reader::new(from).context("Reading the WAV header")?;

    let spec = reader.spec();
    let frames = reader.duration();

    let channels = checked_shape(spec, frames, "WAV")?;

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
        container: file::Container::Wav,
    })
}

/// Files stay owned by the blocking importer until their recording row exists.
pub(crate) struct Pending {
    files: Files,
    recording_id: api::RecordingId,
    path: Option<std::path::PathBuf>,
    pub(crate) imported: Imported,
}

impl Pending {
    pub(crate) fn commit(mut self) -> Imported {
        self.path = None;
        self.imported
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            if let Err(error) = self.files.storage().remove(path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(?error, ?path, "Removing an incomplete import");
            }
            if let Err(error) = self.files.remove_peaks(self.recording_id) {
                tracing::warn!(?error, "Removing an incomplete import waveform");
            }
        }
    }
}

pub(crate) fn prepare(
    files: &Files,
    recording_id: api::RecordingId,
    mut source: impl Read,
) -> Result<Pending> {
    let partial = files.directory().join(format!("{recording_id}.import"));
    let mut pending = Pending {
        files: files.clone(),
        recording_id,
        path: Some(partial.clone()),
        imported: Imported {
            rate: 0,
            channels: 0,
            format: api::SampleFormat::Float32,
            frames: 0,
            signal: api::Signal::Audio,
            container: file::Container::Wav,
        },
    };
    let mut sink = files.storage().create(&partial)?;
    std::io::copy(&mut source, &mut sink)?;
    sink.flush()?;
    drop(sink);
    let imported = describe_file(files.storage(), &partial)?;
    let path = files.directory().join(imported.file(recording_id));
    files.storage().rename(&partial, &path)?;
    pending.path = Some(path.clone());
    pending.imported = imported;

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
            _ = files.remove_peaks(recording_id);
            tracing::warn!(
                ?error,
                ?recording_id,
                "Caching an imported waveform; audio remains available"
            );
        }
    }
    Ok(pending)
}

pub(crate) fn store(
    files: &Files,
    recording_id: api::RecordingId,
    bytes: &[u8],
) -> Result<Imported> {
    describe(bytes)?;
    Ok(prepare(files, recording_id, bytes)?.commit())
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

    struct FailingStorage {
        memory: crate::storage::Memory,
        flush: bool,
    }

    struct FailingFile {
        inner: Box<dyn crate::storage::Handle>,
        remaining: usize,
        flush: bool,
    }

    impl std::io::Read for FailingFile {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.inner.read(out)
        }
    }
    impl std::io::Seek for FailingFile {
        fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(from)
        }
    }
    impl std::io::Write for FailingFile {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.remaining == 0 {
                return Err(std::io::Error::other("disk full"));
            }
            let n = self
                .inner
                .write(&bytes[..bytes.len().min(self.remaining)])?;
            self.remaining -= n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if self.flush {
                return Err(std::io::Error::other("flush failed"));
            }
            self.inner.flush()
        }
    }
    impl Storage for FailingStorage {
        fn open(&self, p: &std::path::Path) -> std::io::Result<Box<dyn crate::storage::Handle>> {
            self.memory.open(p)
        }
        fn create(&self, p: &std::path::Path) -> std::io::Result<Box<dyn crate::storage::Handle>> {
            Ok(Box::new(FailingFile {
                inner: self.memory.create(p)?,
                remaining: if self.flush { usize::MAX } else { 32 },
                flush: self.flush,
            }))
        }
        fn list(&self, p: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
            self.memory.list(p)
        }
        fn directories(&self, p: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
            self.memory.directories(p)
        }
        fn is_dir(&self, p: &std::path::Path) -> bool {
            self.memory.is_dir(p)
        }
        fn create_dir(&self, p: &std::path::Path) -> std::io::Result<()> {
            self.memory.create_dir(p)
        }
        fn remove_dir(&self, p: &std::path::Path) -> std::io::Result<()> {
            self.memory.remove_dir(p)
        }
        fn rename_dir(&self, a: &std::path::Path, b: &std::path::Path) -> std::io::Result<()> {
            self.memory.rename_dir(a, b)
        }
        fn remove(&self, p: &std::path::Path) -> std::io::Result<()> {
            self.memory.remove(p)
        }
        fn rename(&self, a: &std::path::Path, b: &std::path::Path) -> std::io::Result<()> {
            self.memory.rename(a, b)
        }
    }

    #[test]
    fn failed_import_write_removes_partial_file() {
        failed_import_io(false);
    }

    #[test]
    fn failed_import_flush_removes_partial_file() {
        failed_import_io(true);
    }

    fn failed_import_io(flush: bool) {
        let files = Files {
            directory: "/takes".into(),
            peaks_directory: "/peaks".into(),
            storage: std::sync::Arc::new(FailingStorage {
                memory: crate::storage::Memory::new(),
                flush,
            }),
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
        assert!(super::prepare(&files, api::RecordingId::new(1), bytes.as_slice()).is_err());
        crate::tracks::tree::walk(
            files.storage(),
            std::path::Path::new("/"),
            &mut |path, _| panic!("orphan {}", path.display()),
            &mut |_, _| {},
        )
        .unwrap();
    }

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
            store(&files, id, &wav(spec, frames)).unwrap();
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
        let imported = store(&files, api::RecordingId::new(1), &bytes).unwrap();
        assert_eq!(imported.frames, 100);
        assert_eq!(
            std::fs::read(files.directory.join("00/AAAAAAAAAAE.wav")).unwrap(),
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
        assert!(store(&files, api::RecordingId::new(1), b"not a wav").is_err());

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
            !files.storage().is_dir(files.directory()),
            "a refused import wrote a file anyway"
        );
    }

    /// **A MIDI take is told from a WAV by what the file starts with**, and it
    /// lands under the ending a MIDI take is read back by rather than a WAV's.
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

        store(&files, api::RecordingId::new(1), &take).expect("a stored take");

        assert!(
            files
                .storage()
                .exists(&files.directory().join("00/AAAAAAAAAAE.lmid"))
        );

        let header = {
            let storage = crate::storage::Memory::new();
            let path = std::path::PathBuf::from("/empty.lmid");
            let writer = super::midi::create(&storage, &path, 48_000).expect("a take");
            writer.finalize().expect("a finished take");
            storage.read(&path).expect("the bytes")
        };

        assert!(describe(&header).is_err(), "a take with nothing in it");
    }

    /// **A FLAC is imported as a FLAC**: kept under its identifier with its
    /// own ending, described from its stream header, given a waveform, and
    /// played back sample for sample, both through a lane's reader and as a
    /// streamed finished take.
    #[test]
    fn a_flac_is_imported_as_a_flac_and_plays_back() {
        use crate::tracks::{file, flac};

        let memory = crate::storage::Memory::new();
        let files = Files {
            directory: "/takes".into(),
            peaks_directory: "/peaks".into(),
            storage: std::sync::Arc::new(memory),
        };

        let samples = flac::testing::noise(6_000 * 2, 24);
        let bytes = flac::testing::encode(&samples, 2, 24, 44_100);

        let described = describe(&bytes).expect("a readable FLAC");
        assert_eq!(
            (described.rate, described.channels, described.frames),
            (44_100, 2, 6_000)
        );
        assert_eq!(described.format, api::SampleFormat::Int24);
        assert_eq!(described.container, file::Container::Flac);

        let id = api::RecordingId::new(1);
        let imported = super::prepare(&files, id, bytes.as_slice())
            .expect("an import")
            .commit();
        assert_eq!(imported, described);

        let path = files.directory().join(crate::tracks::flac_file(id));
        assert_eq!(imported.file(id), crate::tracks::flac_file(id));
        assert_eq!(
            files.storage().read(&path).unwrap(),
            bytes,
            "kept as it came"
        );
        assert!(
            files
                .storage()
                .exists(&files.peaks_path(id).expect("a summary path")),
            "an imported FLAC has a waveform"
        );

        let expected: Vec<f32> = samples.iter().map(|&n| n as f32 / 8_388_608.0).collect();

        let mut reader = file::open(files.storage(), &path).unwrap();
        let mut read = vec![0.0; expected.len()];
        let frames = file::read_frames(&mut reader, 0, imported.format, &mut read).unwrap();
        assert_eq!(frames, 6_000);
        assert_eq!(read, expected);

        let player = crate::tracks::player::Buffered::completed(
            files.clone(),
            path,
            api::Insertion::PostFaderEffects,
        )
        .expect("a player for the imported take");
        assert_eq!(player.state(44_100, 0).frames, 6_000);
    }
}
