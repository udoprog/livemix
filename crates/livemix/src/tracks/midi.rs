//! What a MIDI take is on disk: the messages that came through the point, each
//! stamped with the frame of the take it fell on.
//!
//! ```text
//! 20260815T142305-<RecordingId>.lmid
//! ```
//!
//! One file rather than two. A take's waveform needs a summary because a minute
//! of audio is twenty megabytes and two thousand pixels of lane; a minute of
//! MIDI is a few kilobytes, so the editor is handed the messages themselves and
//! there is nothing to precompute.
//!
//! The timeline is frames, not ticks, which is what makes a MIDI take and an
//! audio take the same thing to everything above this module: `at`, `offset` and
//! `len` mean frames on both, so a move, a cut and a crossfade are arithmetic
//! that already works. It is also why this is not a standard MIDI file - one is
//! measured in ticks against a tempo map, cannot be appended to while it is
//! being written, and would put a tempo between what arrived and what plays
//! back.

use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::storage::{Handle, Storage};

/// The extension a MIDI take is written under.
pub(crate) const MIDI: &str = "lmid";

/// What every file of this kind starts with.
const MAGIC: [u8; 4] = *b"LMID";

/// Bumped when the record layout changes. A file written by an older build
/// fails to open rather than being read as something else.
const VERSION: u32 = 1;

/// The header: the magic, the version, and the rate the frames are counted at.
const HEADER: usize = 4 + 4 + 4;

/// The fixed part of one record: the frame, the kind, and how many bytes follow.
const RECORD: usize = 8 + 4 + 4;

/// The longest message this will write or read back, which is the same bound the
/// mixer's own per-cycle buffer carries.
const MAX_MESSAGE: usize = crate::mixer::EVENT_BYTES;

/// One message of a take, and where in it the message falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Message<'a> {
    pub(crate) frame: u64,
    pub(crate) kind: u32,
    pub(crate) data: &'a [u8],
}

/// A MIDI take being written, message by message, as it is recorded.
pub(crate) struct Writer {
    file: BufWriter<Box<dyn Handle>>,
    record: Vec<u8>,
}

impl Writer {
    /// Append one message at `frame` frames from the start of the take.
    pub(crate) fn push(&mut self, frame: u64, kind: u32, data: &[u8]) -> Result<()> {
        if data.len() > MAX_MESSAGE {
            bail!("A message of {} bytes is not one to store", data.len());
        }

        self.record.clear();
        write_record(&mut self.record, frame, kind, data);
        self.file.write_all(&self.record)?;
        Ok(())
    }

    /// Push everything written so far down to the storage, so a take being
    /// recorded can be read back while it grows.
    pub(crate) fn flush(&mut self) -> Result<()> {
        self.file.flush()?;
        Ok(())
    }

    /// Finish the file.
    pub(crate) fn finalize(mut self) -> Result<()> {
        self.flush()
    }
}

/// What a stem's MIDI take is *called*, which is what a recording row stores.
#[inline]
pub(crate) fn name(stem: &str) -> String {
    format!("{stem}.{MIDI}")
}

/// The MIDI take for a stem, within `directory`.
#[inline]
pub(crate) fn path(directory: &Path, stem: &str) -> std::path::PathBuf {
    directory.join(name(stem))
}

/// Open a fresh MIDI take for writing, at the rate its frames are counted in.
pub(crate) fn create(storage: &dyn Storage, path: &Path, rate: u32) -> Result<Writer> {
    let file = storage
        .create(path)
        .with_context(|| anyhow::anyhow!("Creating {}", path.display()))?;

    let mut file = BufWriter::new(file);

    file.write_all(&MAGIC)?;
    file.write_all(&VERSION.to_le_bytes())?;
    file.write_all(&rate.to_le_bytes())?;

    let mut writer = Writer {
        file,
        record: Vec::new(),
    };

    writer.flush()?;
    Ok(writer)
}

/// Where one message sits in a [`Take`].
#[derive(Debug, Clone, Copy)]
struct Record {
    frame: u64,
    kind: u32,
    start: u32,
    len: u32,
}

/// A whole MIDI take, read back. Small enough to hold: a busy minute of playing
/// is a few thousand messages of three bytes each.
#[derive(Debug, Default)]
pub(crate) struct Take {
    #[allow(
        dead_code,
        reason = "the header carries it and only the tests read it back"
    )]
    pub(crate) rate: u32,
    records: Vec<Record>,
    bytes: Vec<u8>,
}

impl Take {
    /// How many messages the take holds.
    #[allow(dead_code, reason = "what a take holds is only ever asked in a test")]
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    /// Every message, in the order it was recorded.
    #[allow(dead_code, reason = "the whole of a take is only ever asked in a test")]
    #[inline]
    pub(crate) fn iter(&self) -> impl Iterator<Item = Message<'_>> {
        self.records.iter().filter_map(|r| self.message(r))
    }

    /// Every message falling in `from..to` frames of the take.
    #[inline]
    pub(crate) fn range(&self, from: u64, to: u64) -> impl Iterator<Item = Message<'_>> {
        self.records
            .iter()
            .filter(move |r| r.frame >= from && r.frame < to)
            .filter_map(|r| self.message(r))
    }

    /// Take every whole record in a run of bytes, keeping what is already here.
    pub(crate) fn absorb(&mut self, bytes: &[u8]) {
        for message in records(bytes) {
            let start = self.bytes.len();
            self.bytes.extend_from_slice(message.data);

            let (Ok(start), Ok(len)) = (u32::try_from(start), u32::try_from(message.data.len()))
            else {
                self.bytes.truncate(start);
                return;
            };

            self.records.push(Record {
                frame: message.frame,
                kind: message.kind,
                start,
                len,
            });
        }
    }

    #[inline]
    fn message(&self, record: &Record) -> Option<Message<'_>> {
        let start = record.start as usize;
        let end = start.checked_add(record.len as usize)?;

        Some(Message {
            frame: record.frame,
            kind: record.kind,
            data: self.bytes.get(start..end)?,
        })
    }
}

/// Read a whole MIDI take back.
///
/// **A trailing record that is not whole is dropped, and that is not an error**:
/// a take being read while it is still being recorded ends wherever the writer's
/// last flush landed, which can be the middle of a message.
pub(crate) fn open(storage: &dyn Storage, path: &Path) -> Result<Take> {
    let bytes = storage
        .read(path)
        .with_context(|| anyhow::anyhow!("Reading {}", path.display()))?;

    decode(&bytes).with_context(|| anyhow::anyhow!("Reading {}", path.display()))
}

/// Read a take out of the bytes a file holds.
pub(crate) fn decode(bytes: &[u8]) -> Result<Take> {
    let Some(header) = bytes.get(..HEADER) else {
        bail!(
            "A MIDI take is at least {HEADER} bytes, and this is {}",
            bytes.len()
        );
    };

    if header.get(..4) != Some(&MAGIC[..]) {
        bail!("Not a MIDI take livemix wrote");
    }

    let version = read_u32(header, 4).unwrap_or_default();

    if version != VERSION {
        bail!("A MIDI take of version {version}, and this build writes {VERSION}");
    }

    let mut take = Take {
        rate: read_u32(header, 8).unwrap_or_default(),
        records: Vec::new(),
        bytes: Vec::new(),
    };

    take.absorb(bytes.get(HEADER..).unwrap_or_default());
    Ok(take)
}

/// **Walk the records in a run of bytes**, which is the same layout wherever it
/// is: the body of a take on the disk, and what the audio thread hands the disk
/// side through a ring. It stops at the first record that is not whole rather
/// than failing, because both of those can end mid-message.
#[inline]
pub(crate) fn records(bytes: &[u8]) -> Records<'_> {
    Records { bytes, at: 0 }
}

/// Every whole record in a run of bytes; see [`records`].
pub(crate) struct Records<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Records<'_> {
    /// How many bytes of whole records this has walked past.
    #[inline]
    pub(crate) fn consumed(&self) -> usize {
        self.at
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = Message<'a>;

    fn next(&mut self) -> Option<Message<'a>> {
        let record = self.bytes.get(self.at..self.at.saturating_add(RECORD))?;

        let frame = read_u64(record, 0)?;
        let kind = read_u32(record, 8)?;
        let len = read_u32(record, 12)? as usize;

        if len > MAX_MESSAGE {
            return None;
        }

        let from = self.at.saturating_add(RECORD);
        let data = self.bytes.get(from..from.saturating_add(len))?;

        self.at = from.saturating_add(len);

        Some(Message { frame, kind, data })
    }
}

/// **How much of a run of bytes is whole records**, which is where a reader
/// taking a bounded bite of a ring has to stop.
#[inline]
pub(crate) fn whole_records(bytes: &[u8]) -> usize {
    let mut records = records(bytes);
    while records.next().is_some() {}
    records.at
}

/// Lay one record down the way both the file and the ring carry it.
#[inline]
pub(crate) fn write_record(out: &mut Vec<u8>, frame: u64, kind: u32, data: &[u8]) {
    out.extend_from_slice(&frame.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

#[inline]
fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at.saturating_add(4))?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

#[inline]
fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    let slice = bytes.get(at..at.saturating_add(8))?;
    Some(u64::from_le_bytes(slice.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::storage::Memory;

    const MIDI_1_0: u32 = 2;

    fn path() -> PathBuf {
        PathBuf::from("/tracks/20260815T142305-take.lmid")
    }

    fn written(messages: &[(u64, u32, &[u8])]) -> Memory {
        let storage = Memory::default();
        let mut writer = create(&storage, &path(), 48_000).expect("a take to write");

        for &(frame, kind, data) in messages {
            writer.push(frame, kind, data).expect("a message to write");
        }

        writer.finalize().expect("a take to finish");
        storage
    }

    /// What went in comes back, in order and byte for byte.
    #[test]
    fn a_take_survives_the_round_trip() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0xb0, 7, 90]),
            (480, MIDI_1_0, &[0x80, 60, 0]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");

        assert_eq!(take.rate, 48_000);
        assert_eq!(take.len(), 3);

        let read = take
            .iter()
            .map(|m| (m.frame, m.kind, m.data.to_vec()))
            .collect::<Vec<_>>();

        assert_eq!(
            read,
            [
                (0, MIDI_1_0, vec![0x90, 60, 100]),
                (240, MIDI_1_0, vec![0xb0, 7, 90]),
                (480, MIDI_1_0, vec![0x80, 60, 0]),
            ]
        );
    }

    /// **A message leaves as the kind it arrived as**, which is the same rule
    /// the mixer's own buffers hold: a kind this build has never heard of is
    /// carried rather than matched on, so a sysex dump and a UMP packet survive
    /// a round trip through the disk.
    #[test]
    fn a_kind_this_build_does_not_read_survives() {
        const UMP: u32 = 4;
        const UNHEARD_OF: u32 = 9999;

        let dump = vec![0xf7u8; 4096];

        let storage = written(&[
            (0, UMP, &[0x20, 0x90, 0x3c, 0x64]),
            (12, UNHEARD_OF, &[0x01]),
            (24, MIDI_1_0, &dump),
        ]);

        let take = open(&storage, &path()).expect("a take to read");

        let kinds = take.iter().map(|m| m.kind).collect::<Vec<_>>();
        assert_eq!(kinds, [UMP, UNHEARD_OF, MIDI_1_0]);

        assert_eq!(take.iter().nth(2).map(|m| m.data.len()), Some(4096));
    }

    /// Only what falls inside the stretch is answered, which is what a lane
    /// asking for the part of a take it plays wants.
    #[test]
    fn a_stretch_answers_only_what_falls_in_it() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0x90, 62, 100]),
            (480, MIDI_1_0, &[0x90, 64, 100]),
            (720, MIDI_1_0, &[0x90, 65, 100]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");

        let frames = take.range(240, 720).map(|m| m.frame).collect::<Vec<_>>();
        assert_eq!(frames, [240, 480], "the far edge is not included");

        assert_eq!(take.range(0, 0).count(), 0);
        assert_eq!(take.range(1_000, 2_000).count(), 0);
    }

    /// **A take still being written ends mid-message and that is not an error.**
    /// The disk side flushes on a clock, so a reader opening a take under a
    /// rolling tape sees whatever the last flush landed - which can be four
    /// bytes of a record whose header says twelve.
    #[test]
    fn a_take_cut_off_mid_message_reads_up_to_the_cut() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0x80, 60, 0]),
        ]);

        let whole = storage.read(&path()).expect("the bytes");

        for cut in HEADER..whole.len() {
            let take = decode(whole.get(..cut).unwrap_or_default()).expect("a partial take reads");
            assert!(take.len() <= 2, "{cut}");
        }

        let take = decode(&whole).expect("the whole take reads");
        assert_eq!(take.len(), 2);
    }

    /// **A file this build cannot read fails at the open**, rather than one
    /// record at a time or as a take that is silently empty.
    #[test]
    fn a_file_this_build_cannot_read_is_refused() {
        assert!(decode(&[]).is_err(), "nothing at all");
        assert!(decode(b"RIFF\0\0\0\0\0\0\0\0").is_err(), "another format");

        let mut ahead = Vec::new();
        ahead.extend_from_slice(&MAGIC);
        ahead.extend_from_slice(&(VERSION + 1).to_le_bytes());
        ahead.extend_from_slice(&48_000u32.to_le_bytes());

        assert!(decode(&ahead).is_err(), "a version this does not write");
    }
}
