//! Read a sequentially written take without sharing or changing its writer.

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use hound::Sample;

use crate::storage::{Handle, Storage};

/// Complete frames copied into the caller's buffer, and whether the final
/// frame has been consumed. Zero frames without `finished` means poll again.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReadResult {
    pub(crate) frames: usize,
    pub(crate) finished: bool,
}

struct Header {
    spec: hound::WavSpec,
    sample_bytes: u16,
    data: u64,
}

/// A disk-side reader. `Storage::open` gives it an independent read-only handle;
/// it never writes, flushes, truncates, or locks the recording file.
pub(crate) struct Reader {
    file: Box<dyn Handle>,
    header: Option<Header>,
    position: u64,
    final_frames: Option<u64>,
}

impl Reader {
    pub(crate) fn open(storage: &dyn Storage, path: &Path) -> Result<Self> {
        Ok(Self {
            file: storage
                .open(path)
                .with_context(|| format!("Opening {}", path.display()))?,
            header: None,
            position: 0,
            final_frames: None,
        })
    }

    /// Available after the first poll that sees a complete header.
    pub(crate) fn spec(&self) -> Option<hound::WavSpec> {
        self.header.as_ref().map(|header| header.spec)
    }

    pub(crate) fn seek(&mut self, frame: u64) {
        self.position = frame;
    }

    /// Read up to the buffer's whole-frame capacity, interleaved and normalized
    /// like `file::read_frames`. Repeated calls consume all currently visible
    /// frames. Bytes still buffered by the writer are not visible yet.
    ///
    /// Pass `recording = false` only after the recorder has finalized and
    /// published completion, or for an already completed take. Hound patches
    /// lengths on every flush, not just finalize; neither a valid header nor a
    /// stalled file distinguishes a paused writer from a finished recording.
    /// Completion latches the final length. File IO belongs on the disk worker,
    /// outside model locks and the processing callback.
    pub(crate) fn read_available(
        &mut self,
        out: &mut [f32],
        recording: bool,
    ) -> Result<ReadResult> {
        // Seeking this independent handle to EOF observes its current length
        // on both Disk and Memory, without adding a path-based metadata race.
        let size = self.file.seek(SeekFrom::End(0))?;
        if self.header.is_none() {
            self.header = read_header(&mut *self.file, size)?;
        }
        let Some(header) = &self.header else {
            ensure!(recording, "Recording ended with an incomplete WAV header");
            return Ok(ReadResult {
                frames: 0,
                finished: false,
            });
        };
        let width = usize::from(header.spec.channels);
        let frame_bytes = u64::from(header.sample_bytes) * width as u64;
        let available_bytes = size.saturating_sub(header.data);
        if !recording && self.final_frames.is_none() {
            self.file.seek(SeekFrom::Start(header.data - 4))?;
            let mut bytes = [0; 4];
            self.file.read_exact(&mut bytes)?;
            let declared = u32::from_le_bytes(bytes);
            // A recorder that leaves a placeholder still has a usable prefix.
            // For finalized WAVs, exclude padding and any following chunks.
            let bytes = match declared {
                0 | u32::MAX => available_bytes,
                declared => available_bytes.min(u64::from(declared)),
            };
            self.final_frames = Some(bytes / frame_bytes);
        }
        let available = self.final_frames.unwrap_or(available_bytes / frame_bytes);
        let frames = available
            .saturating_sub(self.position)
            .min((out.len() / width) as u64) as usize;
        if frames > 0 {
            self.file
                .seek(SeekFrom::Start(header.data + self.position * frame_bytes))?;
            // Bound read-ahead to the observed complete prefix. A later append
            // belongs to the next poll, even if it arrives during this read.
            let mut input = io::BufReader::new((&mut self.file).take(frames as u64 * frame_bytes));
            for sample in &mut out[..frames * width] {
                *sample = match header.spec.sample_format {
                    hound::SampleFormat::Float => f32::read(
                        &mut input,
                        header.spec.sample_format,
                        header.sample_bytes,
                        header.spec.bits_per_sample,
                    )?,
                    hound::SampleFormat::Int => {
                        let value = i32::read(
                            &mut input,
                            header.spec.sample_format,
                            header.sample_bytes,
                            header.spec.bits_per_sample,
                        )?;
                        value as f32 / (1u64 << (header.spec.bits_per_sample - 1)) as f32
                    }
                };
            }
            self.position += frames as u64;
        }
        Ok(ReadResult {
            frames,
            finished: self.final_frames.is_some_and(|end| self.position >= end),
        })
    }
}

/// Locate the data prefix without trusting its mutable size field. Decode only
/// the immutable format through hound, with a synthetic empty data chunk, so a
/// placeholder or half-written frame count cannot make header decoding fail.
fn read_header(mut file: &mut dyn Handle, size: u64) -> Result<Option<Header>> {
    if size < 12 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))?;
    hound::read_wave_header(&mut file)?;
    let mut at = 12;
    let mut format = None;
    while size.saturating_sub(at) >= 8 {
        file.seek(SeekFrom::Start(at))?;
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk)?;
        let len = u64::from(u32::from_le_bytes(chunk[4..].try_into()?));
        at += 8;
        if &chunk[..4] == b"data" {
            let (spec, sample_bytes) = format.context("WAV data precedes its format")?;
            return Ok(Some(Header {
                spec,
                sample_bytes,
                data: at,
            }));
        }
        if size.saturating_sub(at) < len {
            return Ok(None);
        }
        if &chunk[..4] == b"fmt " {
            ensure!(
                (16..=4096).contains(&len),
                "Unsupported WAV format chunk length {len}"
            );
            let mut bytes = vec![0; len as usize];
            file.read_exact(&mut bytes)?;
            let channels = u16::from_le_bytes([bytes[2], bytes[3]]);
            let align = u16::from_le_bytes([bytes[12], bytes[13]]);
            ensure!(channels > 0, "Invalid WAV channel count");
            ensure!(
                align > 0 && align % channels == 0,
                "Invalid WAV block alignment"
            );
            let mut wav = b"RIFF\0\0\0\0WAVE".to_vec();
            wav.extend_from_slice(&chunk);
            wav.extend_from_slice(&bytes);
            wav.extend_from_slice(b"data\0\0\0\0");
            let spec = hound::WavReader::new(Cursor::new(wav))?.spec();
            ensure!(
                spec.channels > 0 && spec.sample_rate > 0,
                "Invalid WAV channel count or rate"
            );
            let sample_bytes = align / spec.channels;
            ensure!(
                matches!(
                    (spec.sample_format, spec.bits_per_sample, sample_bytes),
                    (hound::SampleFormat::Float, 32, 4)
                        | (hound::SampleFormat::Int, 8, 1)
                        | (hound::SampleFormat::Int, 16, 2)
                        | (hound::SampleFormat::Int, 24, 3 | 4)
                        | (hound::SampleFormat::Int, 32, 4)
                ),
                "Unsupported WAV sample format"
            );
            format = Some((spec, sample_bytes));
        }
        at += len + (len & 1);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::storage::{Disk, Memory};

    fn empty_wav(spec: hound::WavSpec) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        hound::WavWriter::new(&mut bytes, spec)
            .unwrap()
            .finalize()
            .unwrap();
        bytes.into_inner()
    }

    fn poll(reader: &mut Reader, out: &mut [f32], recording: bool, frames: usize, finished: bool) {
        assert_eq!(
            reader.read_available(out, recording).unwrap(),
            ReadResult { frames, finished }
        );
    }

    #[test]
    fn a_disk_reader_follows_the_writer_and_stops_after_finalization() {
        let path = std::env::temp_dir().join(format!(
            "livemix-incremental-{}.wav",
            api::RecordingId::random()
        ));
        struct Remove(std::path::PathBuf);
        impl Drop for Remove {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let _remove = Remove(path.clone());
        let mut writer = super::super::create(&Disk, &path, 48_000, 2).unwrap();
        let mut reader = Reader::open(&Disk, &path).unwrap();
        let mut out = [99.0; 5];
        poll(&mut reader, &mut out, true, 0, false);
        for samples in [[0.25, -0.5, 0.75, -1.0], [0.125, -0.25, 0.5, -0.75]] {
            for sample in samples {
                writer.write_sample(sample).unwrap();
            }
            writer.flush().unwrap();
            let before = std::fs::read(&path).unwrap();
            poll(&mut reader, &mut out, true, 2, false);
            assert_eq!(out[..4], samples);
            assert_eq!(out[4], 99.0, "incomplete output frame is untouched");
            assert_eq!(
                std::fs::read(&path).unwrap(),
                before,
                "reader changed the file"
            );
            for _ in 0..3 {
                poll(&mut reader, &mut out, true, 0, false);
            }
        }
        assert_eq!(reader.spec(), Some(super::super::spec(48_000, 2)));
        writer.write_sample(0.5f32).unwrap();
        writer.write_sample(-0.5f32).unwrap();
        writer.finalize().unwrap();
        poll(&mut reader, &mut out, false, 1, true);
        assert_eq!(out[..2], [0.5, -0.5]);
        poll(&mut reader, &mut out, false, 0, true);
        reader.seek(0);
        poll(&mut reader, &mut out, false, 2, false);
        assert_eq!(out[..4], [0.25, -0.5, 0.75, -1.0]);
        let mut finished = super::super::open(&Disk, &path).unwrap();
        assert_eq!(finished.duration(), 5);
        assert_eq!(finished.samples::<f32>().count(), 10);
    }

    #[test]
    fn every_partial_header_and_frame_waits_for_complete_bytes() {
        for placeholder in [0u32, u32::MAX] {
            let storage = Memory::new();
            let path = Path::new("/growing.wav");
            let mut writer = storage.create(path).unwrap();
            let mut reader = Reader::open(&storage, path).unwrap();
            let mut header = empty_wav(super::super::spec(48_000, 2));
            let end = header.len();
            header[end - 4..].copy_from_slice(&placeholder.to_le_bytes());
            let mut out = [99.0; 4];
            for byte in header {
                writer.write_all(&[byte]).unwrap();
                poll(&mut reader, &mut out, true, 0, false);
            }
            let samples = [0.25f32, -0.5, 0.75, -1.0];
            let bytes: Vec<_> = samples.into_iter().flat_map(f32::to_le_bytes).collect();
            for (index, byte) in bytes.into_iter().enumerate() {
                writer.write_all(&[byte]).unwrap();
                let complete = (index + 1) % 8 == 0;
                poll(&mut reader, &mut out, true, usize::from(complete), false);
                if complete {
                    assert_eq!(out[..2], samples[index / 8 * 2..index / 8 * 2 + 2]);
                }
            }
            // A broken writer can leave part of a frame; it is never decoded.
            writer.write_all(&[1, 2, 3]).unwrap();
            poll(&mut reader, &mut out, false, 0, true);
        }
    }

    #[test]
    fn stale_live_lengths_do_not_hide_appended_samples() {
        let storage = Memory::new();
        let path = Path::new("/stale.wav");
        let mut wav = Cursor::new(Vec::new());
        {
            let mut writer =
                hound::WavWriter::new(&mut wav, super::super::spec(48_000, 1)).unwrap();
            writer.write_sample(0.25f32).unwrap();
            writer.finalize().unwrap();
        }
        let mut writer = storage.create(path).unwrap();
        writer.write_all(wav.get_ref()).unwrap();
        let mut reader = Reader::open(&storage, path).unwrap();
        let mut out = [0.0; 4];
        poll(&mut reader, &mut out, true, 1, false);
        writer.write_all(&0.5f32.to_le_bytes()).unwrap();
        poll(&mut reader, &mut out, true, 1, false);
        assert_eq!(out[0], 0.5);
    }

    #[test]
    fn a_finalized_data_length_excludes_following_chunks() {
        let storage = Memory::new();
        let path = Path::new("/final.wav");
        let mut wav = Cursor::new(Vec::new());
        {
            let mut writer =
                hound::WavWriter::new(&mut wav, super::super::spec(48_000, 1)).unwrap();
            for sample in [0.25f32, -0.5, 0.75] {
                writer.write_sample(sample).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = wav.into_inner();
        bytes.extend_from_slice(b"JUNK\x04\0\0\0abcd");
        storage.write(path, &bytes).unwrap();
        let mut reader = Reader::open(&storage, path).unwrap();
        let mut out = [0.0; 2];
        poll(&mut reader, &mut out, false, 2, false);
        assert_eq!(out, [0.25, -0.5]);
        poll(&mut reader, &mut out, false, 1, true);
        assert_eq!(out[0], 0.75);
        poll(&mut reader, &mut out, false, 0, true);
        assert_eq!(storage.read(path).unwrap(), bytes);
    }

    #[test]
    fn integer_formats_match_the_normal_wav_decoder() {
        for bits in [8, 16, 24, 32] {
            let storage = Memory::new();
            let path = Path::new("/pcm.wav");
            let spec = hound::WavSpec {
                sample_format: hound::SampleFormat::Int,
                bits_per_sample: bits,
                ..super::super::spec(48_000, 1)
            };
            let mut bytes = Cursor::new(Vec::new());
            {
                let mut writer = hound::WavWriter::new(&mut bytes, spec).unwrap();
                for sample in [-100i32, 0, 100] {
                    writer.write_sample(sample).unwrap();
                }
                writer.finalize().unwrap();
            }
            storage.write(path, bytes.get_ref()).unwrap();
            let mut reader = Reader::open(&storage, path).unwrap();
            let mut out = [0.0; 4];
            poll(&mut reader, &mut out, false, 3, true);
            let expected: Vec<_> = hound::WavReader::new(Cursor::new(bytes.into_inner()))
                .unwrap()
                .samples::<i32>()
                .map(|s| s.unwrap() as f32 / (1u64 << (bits - 1)) as f32)
                .collect();
            assert_eq!(out[..3], expected);
        }
    }

    #[test]
    fn empty_completion_and_invalid_headers_are_distinct() {
        let storage = Memory::new();
        let path = Path::new("/empty.wav");
        storage
            .write(path, &empty_wav(super::super::spec(48_000, 2)))
            .unwrap();
        let mut reader = Reader::open(&storage, path).unwrap();
        poll(&mut reader, &mut [], false, 0, true);
        storage.write(path, b"RIFF").unwrap();
        let mut reader = Reader::open(&storage, path).unwrap();
        poll(&mut reader, &mut [], true, 0, false);
        assert!(reader.read_available(&mut [], false).is_err());
        storage.write(path, b"not a wav header").unwrap();
        let mut reader = Reader::open(&storage, path).unwrap();
        assert!(reader.read_available(&mut [], true).is_err());
    }

    #[test]
    fn padded_metadata_before_the_data_is_skipped() {
        let storage = Memory::new();
        let path = Path::new("/metadata.wav");
        let header = empty_wav(super::super::spec(48_000, 1));
        let mut bytes = header[..12].to_vec();
        bytes.extend_from_slice(b"JUNK\x03\0\0\0abc\0");
        bytes.extend_from_slice(&header[12..]);
        bytes.extend_from_slice(&0.5f32.to_le_bytes());
        storage.write(path, &bytes).unwrap();
        let mut reader = Reader::open(&storage, path).unwrap();
        poll(&mut reader, &mut [], true, 0, false);
        let mut out = [0.0];
        poll(&mut reader, &mut out, true, 1, false);
        assert_eq!(out, [0.5]);
        poll(&mut reader, &mut out, false, 0, true);
    }

    #[test]
    fn invalid_alignment_is_an_error() {
        let storage = Memory::new();
        let path = Path::new("/invalid.wav");
        for align in [0u16, 7] {
            let mut header = empty_wav(super::super::spec(48_000, 2));
            header[32..34].copy_from_slice(&align.to_le_bytes());
            storage.write(path, &header).unwrap();
            let mut reader = Reader::open(&storage, path).unwrap();
            assert!(reader.read_available(&mut [0.0; 2], true).is_err());
        }
    }
}
