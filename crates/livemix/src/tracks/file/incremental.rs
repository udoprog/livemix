//! Read a sequentially written take without sharing or changing its writer.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::storage::{Handle, Storage};
use crate::tracks::wav::{self, Sample};

/// Complete frames copied into the caller's buffer, and whether the final
/// frame has been consumed. Zero frames without `finished` means poll again.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReadResult {
    pub(crate) frames: usize,
    pub(crate) finished: bool,
}

struct Header {
    spec: wav::WavSpec,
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
    pub(crate) fn spec(&self) -> Option<wav::WavSpec> {
        self.header.as_ref().map(|header| header.spec)
    }

    /// The take's total frame count, latched by the first non-recording poll.
    /// `None` before that -- callers that need it up front should poll once
    /// first, which costs nothing extra since the header must be read anyway.
    pub(crate) fn final_frames(&self) -> Option<u64> {
        self.final_frames
    }

    pub(crate) fn seek(&mut self, frame: u64) {
        self.position = frame;
    }

    /// Read up to the buffer's whole-frame capacity, interleaved and normalized
    /// like `file::read_frames`. Repeated calls consume all currently visible
    /// frames. Bytes still buffered by the writer are not visible yet.
    ///
    /// Pass `recording = false` only after the recorder has finalized and
    /// published completion, or for an already completed take. A writer
    /// patches lengths on every flush, not just finalize; neither a valid
    /// header nor a stalled file distinguishes a paused writer from a finished
    /// recording.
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
            // A recorder that leaves a placeholder still has a usable prefix,
            // and an RF64 take's data chunk always carries this placeholder --
            // its real size lives in `ds64`, further up the file, which is not
            // worth re-parsing here since the bytes actually present are
            // exactly as correct for a finished take. Otherwise recover the
            // same way a whole-file `wav::Reader` does: a declared size
            // smaller than what is really there, in a whole number of frames,
            // is what a wrapped 32-bit counter looks like.
            let bytes = match declared {
                0 | u32::MAX => available_bytes,
                declared => wav::recover_data_len(
                    &mut *self.file,
                    u64::from(declared),
                    header.data,
                    size,
                    frame_bytes,
                )?,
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
            let out = &mut out[..frames * width];
            if header.spec.sample_format == wav::SampleFormat::Float {
                // Every take this app records is written this way (see
                // `file::create`), so this is the common path, not a special
                // case: read the whole span's bytes in one call and fix them
                // up in place, rather than a per-sample `Sample::read` through
                // a fresh `BufReader` -- `parse_fmt_chunk` guarantees `Float`
                // only ever means 32-bit (4-byte) samples, matching `f32`
                // itself, so this is a bulk copy rather than a reinterpretation.
                // SAFETY: `out` is a `&mut [f32]` of the same element count as
                // the byte slice constructed here; `f32` has no padding and
                // every bit pattern is a valid (if not always finite) `f32`,
                // and the two views are never used at once.
                let bytes = unsafe {
                    std::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), out.len() * 4)
                };
                self.file.read_exact(bytes)?;
                if cfg!(target_endian = "big") {
                    for sample in out.iter_mut() {
                        *sample = f32::from_bits(sample.to_bits().swap_bytes());
                    }
                }
            } else {
                // Bound read-ahead to the observed complete prefix. A later
                // append belongs to the next poll, even if it arrives during
                // this read. Kept general for formats this app only ever
                // reads (an imported recording), never writes.
                let mut input =
                    io::BufReader::new((&mut self.file).take(frames as u64 * frame_bytes));
                for sample in out.iter_mut() {
                    let value = i32::read(
                        &mut input,
                        header.spec.sample_format,
                        header.sample_bytes,
                        header.spec.bits_per_sample,
                    )?;
                    *sample = value as f32 / (1u64 << (header.spec.bits_per_sample - 1)) as f32;
                }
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
/// the immutable format ourselves, from a chunk that has arrived in full, so a
/// placeholder or half-written frame count cannot make header decoding fail.
/// `RF64` is accepted as well as `RIFF`: its `ds64` chunk is just another
/// chunk this loop does not recognize and skips, which is fine here since the
/// only field this reader ever trusts is `data`'s own -- see the placeholder
/// handling in [`Reader::read_available`].
fn read_header(file: &mut dyn Handle, size: u64) -> Result<Option<Header>> {
    if size < 12 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut riff = [0; 12];
    file.read_exact(&mut riff)?;
    ensure!(
        matches!(&riff[0..4], b"RIFF" | b"RF64") && &riff[8..12] == b"WAVE",
        "Not a WAV: does not start with a RIFF or RF64 WAVE header"
    );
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
            let (spec, sample_bytes) = wav::parse_fmt_chunk(&bytes)?;
            ensure!(spec.sample_rate > 0, "Invalid WAV sample rate");
            format = Some((spec, sample_bytes));
        }
        at += len + (len & 1);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;
    use crate::storage::{Disk, Memory};

    fn empty_wav(spec: wav::WavSpec) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        wav::Writer::new(&mut bytes, spec)
            .unwrap()
            .finalize()
            .unwrap();
        bytes.into_inner()
    }

    /// Where a chunk with this id starts, for a test that needs to reach into
    /// a header without hard-coding an offset the writer's own layout owns.
    fn chunk_at(bytes: &[u8], id: &[u8; 4]) -> usize {
        bytes
            .windows(4)
            .position(|window| window == id)
            .unwrap_or_else(|| panic!("no {:?} chunk", std::str::from_utf8(id)))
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
        let mut finished = super::super::open_wav(&Disk, &path).unwrap();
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
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = wav::Writer::new(&mut cursor, super::super::spec(48_000, 1)).unwrap();
            writer.write_sample(0.25f32).unwrap();
            writer.finalize().unwrap();
        }
        let mut writer = storage.create(path).unwrap();
        writer.write_all(cursor.get_ref()).unwrap();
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
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = wav::Writer::new(&mut cursor, super::super::spec(48_000, 1)).unwrap();
            for sample in [0.25f32, -0.5, 0.75] {
                writer.write_sample(sample).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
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
            let spec = wav::WavSpec {
                sample_format: wav::SampleFormat::Int,
                bits_per_sample: bits,
                ..super::super::spec(48_000, 1)
            };
            let mut cursor = Cursor::new(Vec::new());
            {
                let mut writer = wav::Writer::new(&mut cursor, spec).unwrap();
                for sample in [-100i32, 0, 100] {
                    writer.write_sample(sample).unwrap();
                }
                writer.finalize().unwrap();
            }
            storage.write(path, cursor.get_ref()).unwrap();
            let mut reader = Reader::open(&storage, path).unwrap();
            let mut out = [0.0; 4];
            poll(&mut reader, &mut out, false, 3, true);
            let expected: Vec<_> = wav::Reader::new(Cursor::new(cursor.into_inner()))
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
            // block_align sits 12 bytes into fmt's content, right after the
            // format tag, channel count, sample rate and byte rate.
            let block_align_at = chunk_at(&header, b"fmt ") + 8 + 12;
            header[block_align_at..block_align_at + 2].copy_from_slice(&align.to_le_bytes());
            storage.write(path, &header).unwrap();
            let mut reader = Reader::open(&storage, path).unwrap();
            assert!(reader.read_available(&mut [0.0; 2], true).is_err());
        }
    }
}
