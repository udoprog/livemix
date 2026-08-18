//! Taking a WAV that livemix did not record into a lane.
//!
//! **The bytes are kept as they arrived.** No transcoding, no resampling and no
//! rewriting: what the header says the file holds is recorded beside it
//! (`api::SampleFormat`) and is what every reader is handed afterwards. That is
//! the same rule the rest of this module follows for the files livemix *did*
//! write — no recorded file is ever rewritten — applied to one it did not.
//!
//! It is also why an import is cheap and cannot half-succeed: one write, and the
//! rows that name it go down afterwards.

use anyhow::{Context, Result, bail};

use super::{Files, file};

/// What a file turned out to be, once it was read well enough to be sure it is
/// one.
///
/// Everything a recording row needs and nothing else. The name is the caller's,
/// because the stem is built from an identifier the caller drew before any of
/// this ran; see the `/tracks/import` route for why the file has to exist before
/// anything names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Imported {
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    /// How long it is, in frames. **What bounds a resize**, and the reason the
    /// header is read at all rather than the bytes simply being stored.
    pub(crate) frames: u64,
}

/// What a WAV header says it holds, or an error saying it is not one.
///
/// Read from the bytes in memory before anything is written, so a file that is
/// not audio leaves nothing behind on the disk to collect.
pub(crate) fn describe(bytes: &[u8]) -> Result<Imported> {
    let reader =
        hound::WavReader::new(std::io::Cursor::new(bytes)).context("Reading the WAV header")?;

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

    // **Matched against what livemix can actually read**, rather than stored and
    // discovered to be unplayable later. A format with no variant here is one
    // `file::read_frames` has no branch for, and a take that is silent for a
    // reason nothing on screen can name is the worst answer available.
    let format = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => api::SampleFormat::Float32,
        (hound::SampleFormat::Int, 16) => api::SampleFormat::Int16,
        (hound::SampleFormat::Int, 24) => api::SampleFormat::Int24,
        (hound::SampleFormat::Int, 32) => api::SampleFormat::Int32,
        (format, bits) => bail!("livemix cannot read {bits}-bit {format:?} samples"),
    };

    Ok(Imported {
        rate: spec.sample_rate,
        channels,
        format,
        frames,
    })
}

/// Read a WAV, then write it into the tracks directory under `stem`.
///
/// **Described before it is written**, so a body that is not a WAV is refused
/// without leaving a file nobody named — which `tracks::store::reap` would
/// collect, but only after a round of it, and only because it happened to be
/// unreferenced rather than because it was never wanted.
pub(crate) fn store(files: &Files, stem: &str, bytes: &[u8]) -> Result<Imported> {
    let imported = describe(bytes)?;
    let path = file::wav_path(files.directory(), stem);

    files
        .storage()
        .write(&path, bytes)
        .with_context(|| anyhow::anyhow!("Writing {}", path.display()))?;

    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::{Files, describe, store};

    /// A WAV of `frames` frames, written the way hound writes one.
    fn wav(spec: hound::WavSpec, frames: usize) -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());

        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("a writer");

            for n in 0..frames * usize::from(spec.channels) {
                match spec.sample_format {
                    hound::SampleFormat::Float => {
                        writer.write_sample(n as f32 / 1000.0).expect("a sample")
                    }
                    hound::SampleFormat::Int => writer.write_sample(n as i32).expect("a sample"),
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
            hound::WavSpec {
                channels: 2,
                sample_rate: 48_000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
            100,
        );

        let described = describe(&float).expect("a readable wav");

        assert_eq!(described.rate, 48_000);
        assert_eq!(described.channels, 2);
        assert_eq!(described.format, api::SampleFormat::Float32);
        assert_eq!(described.frames, 100);

        // The ordinary imported WAV, which is the whole reason any of this
        // exists: livemix never writes one of these.
        let int = wav(
            hound::WavSpec {
                channels: 1,
                sample_rate: 44_100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
            50,
        );

        let described = describe(&int).expect("a readable wav");

        assert_eq!(described.rate, 44_100);
        assert_eq!(described.channels, 1);
        assert_eq!(described.format, api::SampleFormat::Int16);
        assert_eq!(described.frames, 50);
    }

    /// **Refused rather than stored and found unplayable later.** A file livemix
    /// has no branch to read is a take that would be silent for a reason nothing
    /// on screen could name.
    #[test]
    fn something_that_is_not_a_wav_leaves_nothing_behind() {
        // Kept in memory rather than in a temporary directory: what is being
        // asserted is that *nothing was written*, and a backend that can be
        // asked what it holds says that outright where a directory has to be
        // walked and then removed. See `crate::storage`.
        let files = Files {
            directory: std::path::PathBuf::from("/takes"),
            storage: std::sync::Arc::new(crate::storage::Memory::new()),
        };

        assert!(describe(b"this is not a wav at all").is_err());
        assert!(store(&files, "nope", b"not a wav").is_err());

        // Eight-bit is a real WAV and one livemix cannot read; it is refused for
        // that reason rather than for not being audio.
        let eight = wav(
            hound::WavSpec {
                channels: 1,
                sample_rate: 44_100,
                bits_per_sample: 8,
                sample_format: hound::SampleFormat::Int,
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
}
