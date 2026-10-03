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

/// **The control kind a MIDI 1.0 message travels as**, which is the only kind a
/// note is read out of. A record of any other kind - a UMP packet, a kind this
/// build has never heard of - is carried through an edit untouched rather than
/// being matched on.
pub(crate) const MIDI_1_0: u32 = 2;

/// The status nibbles a note is spelled with, and the shortest message either
/// can be.
const NOTE_OFF: u8 = 0x80;
const NOTE_ON: u8 = 0x90;
const NOTE_BYTES: usize = 3;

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

/// A MIDI file named after a stem, as tests lay out takes by hand.
#[cfg(test)]
#[inline]
pub(crate) fn name(stem: &str) -> String {
    format!("{stem}.{MIDI}")
}

/// The MIDI take for a stem, within `directory`.
#[cfg(test)]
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

/// One note, and the records that spell it.
struct Paired {
    note: api::Note,
    on: usize,
    off: Option<usize>,
}

/// **Release the note of this pitch that is sounding**, giving it the length it
/// has just been found to have and the record that ended it.
fn close_note(
    open: &mut Vec<(u8, u8, usize)>,
    notes: &mut [Paired],
    channel: u8,
    note: u8,
    frame: u64,
    off: Option<usize>,
) {
    let Some(at) = open
        .iter()
        .rposition(|&(c, n, _)| c == channel && n == note)
    else {
        return;
    };

    let (_, _, index) = open.remove(at);

    let Some(held) = notes.iter_mut().find(|p| p.on == index) else {
        return;
    };

    held.note.len = frame.saturating_sub(held.note.at);
    held.off = off;
}

/// **Which of two messages on the same frame is written first.** A release goes
/// before a strike, so a note re-struck the instant it ends is two notes rather
/// than one that never stops.
pub(crate) fn rank_of(kind: u32, data: &[u8]) -> u8 {
    if kind != MIDI_1_0 || data.len() < NOTE_BYTES {
        return 1;
    }

    let Some(&status) = data.first() else {
        return 1;
    };

    let velocity = data.get(2).copied().unwrap_or_default();

    match status & 0xf0 {
        NOTE_OFF => 0,
        NOTE_ON if velocity == 0 => 0,
        _ => 1,
    }
}

/// **A note as a file can hold it and a reader can find it again.**
///
/// A pitch or a channel wider than the bits MIDI has for it is masked, and a
/// velocity of zero is a release rather than a strike. A note of no length is
/// the one that bites: its release falls on the frame its own strike does and
/// sorts before it, so the take reads back with a strike nothing closes and the
/// note runs to the end. The browser already clamps to a frame in
/// `piano_roll::Nudge`; this is the same floor on the side that writes the file,
/// and it is applied to a removal as well so a history step naming an
/// out-of-range note still finds what was written for it.
fn playable(note: &api::Note) -> api::Note {
    api::Note {
        at: note.at,
        len: note.len.max(1),
        channel: note.channel & 0x0f,
        note: note.note & 0x7f,
        velocity: note.velocity.clamp(1, 0x7f),
    }
}

/// A whole MIDI take, read back. Small enough to hold: a busy minute of playing
/// is a few thousand messages of three bytes each.
#[derive(Debug, Default)]
pub(crate) struct Take {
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

    /// **Where the take stops**, which is the frame its last message fell on.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.records.last().map(|r| r.frame).unwrap_or_default()
    }

    /// Every message falling in `from..to` frames of the take.
    #[inline]
    pub(crate) fn range(&self, from: u64, to: u64) -> impl Iterator<Item = Message<'_>> {
        self.records
            .iter()
            .filter(move |r| r.frame >= from && r.frame < to)
            .filter_map(|r| self.message(r))
    }

    /// **Every note the take holds, note-on paired to note-off per channel and
    /// pitch.** A note-on nothing released runs to `end`, which is where the
    /// recording stops; a second note-on of a pitch already sounding releases
    /// the first where it struck, because that is what a synth does with it.
    ///
    /// Answered in the order the notes were struck, which is file order.
    pub(crate) fn notes(&self, end: u64) -> Vec<api::Note> {
        self.paired(end).into_iter().map(|p| p.note).collect()
    }

    /// [`Take::notes`], keeping the records each note is spelled by, which is
    /// what an edit has to drop to remove one.
    fn paired(&self, end: u64) -> Vec<Paired> {
        let mut notes: Vec<Paired> = Vec::new();
        let mut open: Vec<(u8, u8, usize)> = Vec::new();

        let close = close_note;

        for (index, record) in self.records.iter().enumerate() {
            if record.kind != MIDI_1_0 {
                continue;
            }

            let Some(data) = self.message(record).map(|m| m.data) else {
                continue;
            };

            let Some(&status) = data.first() else {
                continue;
            };

            if data.len() < NOTE_BYTES {
                continue;
            }

            let channel = status & 0x0f;
            let note = data.get(1).copied().unwrap_or_default() & 0x7f;
            let velocity = data.get(2).copied().unwrap_or_default() & 0x7f;

            match status & 0xf0 {
                NOTE_ON if velocity > 0 => {
                    close(&mut open, &mut notes, channel, note, record.frame, None);

                    notes.push(Paired {
                        note: api::Note {
                            at: record.frame,
                            len: end.saturating_sub(record.frame),
                            channel,
                            note,
                            velocity,
                        },
                        on: index,
                        off: None,
                    });

                    open.push((channel, note, index));
                }
                NOTE_OFF | NOTE_ON => {
                    close(
                        &mut open,
                        &mut notes,
                        channel,
                        note,
                        record.frame,
                        Some(index),
                    );
                }
                _ => {}
            }
        }

        notes
    }

    /// **What the take's file says once an edit has been applied to it**, and
    /// the removals that were actually made.
    ///
    /// The two answers differ where a note named for removal is not there any
    /// more - another browser got to it first - and the second is what the undo
    /// step carries, so stepping back cannot put a note somewhere it never was.
    ///
    /// Records this does not recognise as notes are copied across untouched, so
    /// a controller sweep or a sysex dump survives an edit to the notes over it.
    pub(crate) fn edited(
        &self,
        end: u64,
        remove: &[api::Note],
        add: &[api::Note],
    ) -> (Vec<u8>, Vec<api::Note>) {
        let paired = self.paired(end);

        let mut dropped = std::collections::HashSet::new();
        let mut removed = Vec::new();

        for want in remove {
            let want = playable(want);

            let Some(held) = paired.iter().find(|p| p.note.key() == want.key()) else {
                continue;
            };

            if !dropped.insert(held.on) {
                continue;
            }

            if let Some(off) = held.off {
                dropped.insert(off);
            }

            removed.push(held.note);
        }

        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());

        let mut entries: Vec<(u64, u8, u32, Vec<u8>)> = Vec::new();

        for (index, record) in self.records.iter().enumerate() {
            if dropped.contains(&index) {
                continue;
            }

            let Some(message) = self.message(record) else {
                continue;
            };

            entries.push((
                record.frame,
                rank_of(record.kind, message.data),
                record.kind,
                message.data.to_vec(),
            ));
        }

        for note in add {
            let note = playable(note);

            entries.push((
                note.at,
                1,
                MIDI_1_0,
                vec![NOTE_ON | note.channel, note.note, note.velocity],
            ));

            entries.push((
                note.end(),
                0,
                MIDI_1_0,
                vec![NOTE_OFF | note.channel, note.note, 0],
            ));
        }

        entries.sort_by_key(|&(frame, rank, _, _)| (frame, rank));

        for (frame, _, kind, data) in &entries {
            write_record(&mut out, *frame, *kind, data);
        }

        (out, removed)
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

/// Validate an uploaded take without retaining its messages in memory.
pub(crate) fn describe_from(mut source: impl std::io::Read) -> Result<(u32, u64)> {
    let mut header = [0; HEADER];
    source.read_exact(&mut header)?;
    let take = decode(&header)?;
    let mut frames = 0;
    loop {
        let mut record = [0; RECORD];
        if source.read(&mut record[..1])? == 0 {
            return Ok((take.rate, frames));
        }
        source.read_exact(&mut record[1..])?;
        let len = read_u32(&record, 12).unwrap_or_default();
        let copied = std::io::copy(
            &mut std::io::Read::take(&mut source, u64::from(len)),
            &mut std::io::sink(),
        )?;
        if copied != u64::from(len) {
            bail!("An incomplete MIDI message");
        }
        frames = read_u64(&record, 0).unwrap_or_default();
    }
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
///
/// **A record longer than [`MAX_MESSAGE`] is still whole** if its bytes are all
/// there - only a length whose data has not fully arrived counts as
/// incomplete, and a message this long never will, however much more comes in
/// behind it. `records` hands it back rather than stalling on it forever, and
/// leaves rejecting it to whichever caller has to decide what an oversized
/// message costs - a playback lane discards it and moves on, but a take being
/// written would never have produced one in the first place, since
/// [`Writer::push`] refuses it before it reaches the disk.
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

    fn note(at: u64, len: u64, pitch: u8, velocity: u8) -> api::Note {
        api::Note {
            at,
            len,
            channel: 0,
            note: pitch,
            velocity,
        }
    }

    /// **A note is a note-on and the note-off that answers it**, matched on the
    /// channel and the pitch rather than on being the next message.
    #[test]
    fn a_note_is_an_on_paired_to_its_own_off() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (120, MIDI_1_0, &[0x91, 64, 80]),
            (240, MIDI_1_0, &[0x80, 60, 0]),
            (480, MIDI_1_0, &[0x81, 64, 0]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");
        let notes = take.notes(480);

        assert_eq!(
            notes,
            [
                api::Note {
                    at: 0,
                    len: 240,
                    channel: 0,
                    note: 60,
                    velocity: 100
                },
                api::Note {
                    at: 120,
                    len: 360,
                    channel: 1,
                    note: 64,
                    velocity: 80
                },
            ]
        );
    }

    /// **A note-on of zero velocity is a release**, which is how a great many
    /// keyboards spell one.
    #[test]
    fn a_note_on_of_no_velocity_is_a_release() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0x90, 60, 0]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");
        assert_eq!(take.notes(1_000), [note(0, 240, 60, 100)]);
    }

    /// **A note nothing released runs to the end of the take**, and a pitch
    /// struck a second time releases the first where it was struck.
    #[test]
    fn an_unreleased_note_runs_to_the_end() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0x90, 60, 90]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");

        assert_eq!(
            take.notes(1_000),
            [note(0, 240, 60, 100), note(240, 760, 60, 90)]
        );
    }

    /// **Only MIDI 1.0 records are read as notes.** A UMP packet whose first
    /// byte happens to look like a note-on is not one.
    #[test]
    fn a_kind_that_is_not_midi_1_0_is_not_a_note() {
        const UMP: u32 = 4;

        let storage = written(&[(0, UMP, &[0x90, 60, 100, 0])]);
        let take = open(&storage, &path()).expect("a take to read");

        assert!(take.notes(1_000).is_empty());
    }

    /// **An edit takes notes out and puts notes in, and leaves everything else
    /// alone.** The controller sweep between the two notes survives, and so
    /// does the note the edit did not name.
    #[test]
    fn an_edit_keeps_what_it_did_not_name() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (100, MIDI_1_0, &[0xb0, 7, 90]),
            (240, MIDI_1_0, &[0x80, 60, 0]),
            (240, MIDI_1_0, &[0x90, 62, 70]),
            (480, MIDI_1_0, &[0x80, 62, 0]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");

        let (bytes, removed) =
            take.edited(480, &[note(0, 240, 60, 100)], &[note(600, 120, 67, 40)]);

        assert_eq!(removed, [note(0, 240, 60, 100)]);

        let after = decode(&bytes).expect("the edited take reads");

        assert_eq!(
            after.notes(720),
            [note(240, 240, 62, 70), note(600, 120, 67, 40)]
        );

        let sweep = after
            .iter()
            .filter(|m| m.data.first().is_some_and(|&s| s & 0xf0 == 0xb0))
            .map(|m| (m.frame, m.data.to_vec()))
            .collect::<Vec<_>>();

        assert_eq!(
            sweep,
            [(100, vec![0xb0, 7, 90])],
            "the sweep is still there"
        );
    }

    /// **A removal that names a note which is not there is not made**, and the
    /// answer says so, which is what keeps a history step honest.
    #[test]
    fn a_removal_of_a_note_that_is_gone_is_not_reported() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0x80, 60, 0]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");

        let (bytes, removed) = take.edited(240, &[note(999, 10, 60, 100)], &[]);

        assert!(removed.is_empty());
        assert_eq!(decode(&bytes).expect("reads").notes(240).len(), 1);
    }

    /// **An edit and its opposite leave the take where it started**, which is
    /// what one press of undo is.
    #[test]
    fn an_edit_and_its_opposite_cancel() {
        let storage = written(&[
            (0, MIDI_1_0, &[0x90, 60, 100]),
            (240, MIDI_1_0, &[0x80, 60, 0]),
        ]);

        let take = open(&storage, &path()).expect("a take to read");
        let was = take.notes(240);

        let moved = note(480, 240, 62, 100);
        let (bytes, removed) = take.edited(240, &was, &[moved]);

        let after = decode(&bytes).expect("reads");
        assert_eq!(after.notes(720), [moved]);

        let (back, _) = after.edited(720, &[moved], &removed);
        assert_eq!(decode(&back).expect("reads").notes(240), was);
    }

    /// **A note of no length is a note, not a note that never ends.** Its
    /// release falls on the frame its strike does and sorts before it, so
    /// reading the file back finds a strike nothing closes and gives it the
    /// whole take.
    #[test]
    fn a_note_of_no_length_still_ends() {
        let storage = written(&[]);
        let take = open(&storage, &path()).expect("a take to read");

        let (bytes, _) = take.edited(0, &[], &[note(0, 0, 60, 100)]);
        let after = decode(&bytes).expect("reads");

        assert_eq!(after.notes(48_000), [note(0, 1, 60, 100)]);
    }

    /// **A pitch outside the seven bits MIDI has for it is masked the same way
    /// coming back out as it was going in**, so the history step that names an
    /// added note still finds it.
    #[test]
    fn a_pitch_out_of_range_can_be_taken_back_out() {
        let storage = written(&[]);
        let take = open(&storage, &path()).expect("a take to read");

        let asked = note(0, 240, 200, 100);
        let (bytes, _) = take.edited(0, &[], &[asked]);
        let after = decode(&bytes).expect("reads");

        let (_, removed) = after.edited(240, &[asked], &[]);
        assert_eq!(removed, [note(0, 240, 200 & 0x7f, 100)]);
    }

    /// **A note re-struck the instant the last one ended is two notes.** The
    /// release is written before the strike on that frame, which is the only
    /// thing that keeps them apart.
    #[test]
    fn a_release_is_written_before_a_strike_on_the_same_frame() {
        let storage = written(&[]);
        let take = open(&storage, &path()).expect("a take to read");

        let (bytes, _) = take.edited(0, &[], &[note(0, 240, 60, 100), note(240, 240, 60, 90)]);

        let after = decode(&bytes).expect("reads");

        assert_eq!(
            after.notes(480),
            [note(0, 240, 60, 100), note(240, 240, 60, 90)]
        );
    }
}
