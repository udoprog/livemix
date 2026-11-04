use std::io::BufWriter;
use std::path::Path;

use crate::storage::{Memory, Storage};
use crate::tracks::file;
use crate::tracks::file::incremental::ReadResult;

use super::{BLOCK, FLOAT_BITS, Growing, Reader, Writer, recover};

const CHANNELS: usize = 2;

/// Float noise across the whole of full scale, so frames do not compress
/// down to nothing and a cut lands inside real audio.
fn noise(frames: usize) -> Vec<f32> {
    let half = (1i64 << (FLOAT_BITS - 1)) as f32;

    super::testing::noise(frames * CHANNELS, u32::from(FLOAT_BITS))
        .into_iter()
        .map(|sample| sample as f32 / half)
        .collect()
}

fn read_all(storage: &dyn Storage, path: &Path) -> Vec<f32> {
    let mut reader = Reader::new(storage.open(path).unwrap()).unwrap();
    let mut out = vec![0.0; reader.duration() as usize * CHANNELS];
    assert_eq!(reader.read(&mut out).unwrap(), out.len());
    out
}

/// Record `samples` as a live take does, a small block and a flush at a
/// time.
fn record(
    storage: &dyn Storage,
    path: &Path,
    samples: &[f32],
) -> Writer<BufWriter<Box<dyn crate::storage::Handle>>> {
    let out = BufWriter::new(storage.create(path).unwrap());
    let mut writer = Writer::new(out, 48_000, CHANNELS, FLOAT_BITS).unwrap();

    for chunk in samples.chunks(300 * CHANNELS) {
        writer.write_float(chunk).unwrap();
        writer.flush().unwrap();
    }

    writer
}

/// **A take recorded to FLAC plays back sample for sample**, and before it
/// is finished it already plays up to its last whole frame.
#[test]
fn a_recorded_flac_take_reads_back_what_was_recorded() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    let samples = noise(10_000);

    let writer = record(&memory, path, &samples);
    assert!(!writer.clipped());

    let unfinished = Reader::new(memory.open(path).unwrap()).unwrap();
    assert_eq!(unfinished.duration(), 2 * BLOCK as u64, "two whole frames");

    assert_eq!(writer.finalize().unwrap(), 10_000);
    assert_eq!(read_all(&memory, path), samples);
}

/// **Anything past full scale is cut off at it**, and the writer says so.
#[test]
fn a_flac_take_clips_its_overs_at_full_scale() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    let mut samples = noise(1_000);
    samples[10] = 1.5;
    samples[11] = -3.0;

    let writer = record(&memory, path, &samples);
    assert!(writer.clipped());
    writer.finalize().unwrap();

    let read = read_all(&memory, path);
    let full = ((1 << 23) - 1) as f32 / (1 << 23) as f32;
    assert_eq!(read[10], full);
    assert_eq!(read[11], -1.0);
    assert_eq!(read[12..], samples[12..]);
}

/// The take as a crash leaves it: written and flushed, never finished.
fn crashed(memory: &Memory, path: &Path, frames: usize) -> Vec<f32> {
    let samples = noise(frames);
    let writer = record(memory, path, &samples);
    std::mem::forget(writer);
    samples
}

/// **A FLAC cut partway through a frame is put back to its last whole
/// frame**, its stream info counting exactly those, and the bytes dropped
/// are said.
#[test]
fn a_flac_cut_mid_frame_recovers_to_its_last_whole_frame() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    let samples = crashed(&memory, path, 3 * BLOCK + 100);

    let bytes = memory.read(path).unwrap();
    let head = super::frames::read_head(&mut std::io::Cursor::new(&bytes), bytes.len() as u64)
        .unwrap()
        .unwrap();
    let mut found = Vec::new();
    super::frames::Walk::new(&head)
        .advance(
            &mut std::io::Cursor::new(&bytes),
            bytes.len() as u64,
            |frame| found.push(frame),
        )
        .unwrap();
    assert_eq!(found.len(), 3, "three whole frames were written out");

    let cut = (found[2].start + found[2].end) / 2;
    memory.write(path, &bytes[..cut as usize]).unwrap();

    let recovered = recover(&memory, path)
        .unwrap()
        .expect("something to put right");
    assert_eq!(recovered.frames, 2 * BLOCK as u64);
    assert_eq!(recovered.lost_bytes, cut - found[1].end);

    assert_eq!(read_all(&memory, path), samples[..2 * BLOCK * CHANNELS]);
    assert_eq!(
        recover(&memory, path).unwrap(),
        None,
        "a second look finds nothing more to do"
    );
}

/// **A FLAC whose stream info a crash left behind its frames** is brought up
/// to every whole frame, losing nothing.
#[test]
fn a_flac_whose_stream_info_lags_counts_every_whole_frame() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    let samples = noise(2 * BLOCK);
    let out = BufWriter::new(memory.create(path).unwrap());
    let mut writer = Writer::new(out, 48_000, CHANNELS, FLOAT_BITS).unwrap();
    writer.write_float(&samples[..BLOCK * CHANNELS]).unwrap();
    writer.flush().unwrap();
    writer.write_float(&samples[BLOCK * CHANNELS..]).unwrap();
    drop(writer);

    let recovered = recover(&memory, path)
        .unwrap()
        .expect("something to put right");
    assert_eq!(recovered.frames, 2 * BLOCK as u64);
    assert_eq!(recovered.lost_bytes, 0);
    assert_eq!(read_all(&memory, path), samples);
}

/// **A finished FLAC is never touched**, even one that ends in bytes that
/// are not frames.
#[test]
fn a_finished_flac_is_left_alone() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    record(&memory, path, &noise(5_000)).finalize().unwrap();

    let mut bytes = memory.read(path).unwrap();
    bytes.extend_from_slice(b"TAG trailing");
    memory.write(path, &bytes).unwrap();

    assert_eq!(recover(&memory, path).unwrap(), None);
    assert_eq!(memory.read(path).unwrap(), bytes);
}

fn poll(reader: &mut Growing, frames: usize, recording: bool) -> (Vec<f32>, ReadResult) {
    let mut out = vec![0.0; frames * CHANNELS];
    let result = reader.read_available(&mut out, recording).unwrap();
    out.truncate(result.frames * CHANNELS);
    (out, result)
}

/// **A FLAC still being recorded is followed as it grows**, a whole frame
/// at a time, and finishes once its writer has.
#[test]
fn a_growing_flac_is_followed_until_it_finishes() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    let samples = noise(2 * BLOCK + 500);
    let out = BufWriter::new(memory.create(path).unwrap());
    let mut writer = Writer::new(out, 48_000, CHANNELS, FLOAT_BITS).unwrap();
    writer.flush().unwrap();

    let mut reader = Growing::open(&memory, path).unwrap();
    let (_, result) = poll(&mut reader, 100, true);
    assert_eq!(
        result,
        ReadResult {
            frames: 0,
            finished: false
        }
    );
    assert_eq!(reader.spec().unwrap().channels, CHANNELS as u16);

    writer
        .write_float(&samples[..(BLOCK + 10) * CHANNELS])
        .unwrap();
    writer.flush().unwrap();

    let (read, result) = poll(&mut reader, 3 * BLOCK, true);
    assert_eq!(result.frames, BLOCK, "only the whole frame is there");
    assert!(!result.finished);
    assert_eq!(read, samples[..BLOCK * CHANNELS]);

    writer
        .write_float(&samples[(BLOCK + 10) * CHANNELS..])
        .unwrap();
    writer.flush().unwrap();
    let (read, _) = poll(&mut reader, 100, true);
    assert_eq!(read, samples[BLOCK * CHANNELS..(BLOCK + 100) * CHANNELS]);

    writer.finalize().unwrap();
    let (read, result) = poll(&mut reader, 3 * BLOCK, false);
    assert_eq!(read, samples[(BLOCK + 100) * CHANNELS..]);
    assert!(result.finished);
    assert_eq!(reader.final_frames(), Some(2 * BLOCK as u64 + 500));

    reader.seek(BLOCK as u64 - 3);
    let (read, _) = poll(&mut reader, 6, false);
    assert_eq!(
        read,
        samples[(BLOCK - 3) * CHANNELS..(BLOCK + 3) * CHANNELS]
    );
}

/// **A take recorded to FLAC checks clean** once finished: its frame count
/// is its own and nothing needs a repair.
#[test]
fn a_finished_flac_take_checks_its_frames() {
    let memory = Memory::new();
    let path = Path::new("/takes/a.flac");
    record(&memory, path, &noise(5_000)).finalize().unwrap();

    let check = file::check(&memory, path, None, 5_000).unwrap();
    assert_eq!(check.issues, vec![file::FileIssue::Peaks]);
}
