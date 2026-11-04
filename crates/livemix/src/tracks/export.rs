//! Getting takes back out of livemix.

use std::io::{Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use api::{SnippetId, TrackId};

use crate::shared::Shared;
use crate::storage::Storage;

use super::{file, wav};

/// One track, rendered whole into memory. Nothing in the running server calls
/// this anymore -- an HTTP export always renders to a scratch file and
/// streams the response instead ([`render_to_file`]/[`take_to_file`], 5e7edfd8
/// and d97bac75) -- but store.rs's tests still render this way directly, to
/// check what came out without going through storage and a file at all, so
/// it and [`render`]/[`take`] stay for that.
#[cfg(test)]
pub(crate) struct Rendered {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

/// One item of a multi-item export, rendered to a scratch file on real
/// storage rather than into memory -- the file-backed twin of [`Rendered`].
/// [`render_to_file`]/[`take_to_file`] produce these, and [`zip_stream`]
/// consumes them.
pub(crate) struct RenderedFile {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

/// A take, or a whole lane of them, that holds notes where a WAV needs audio.
/// It carries what the person called the thing so that one refusal out of a
/// selection of several says which one it is about.
#[derive(Debug)]
pub(crate) struct MidiTakeUnsupported {
    named: String,
}

impl MidiTakeUnsupported {
    pub(crate) fn new(named: impl Into<String>) -> Self {
        Self {
            named: named.into(),
        }
    }
}

impl std::fmt::Display for MidiTakeUnsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.named.is_empty() {
            return f.write_str("MIDI takes cannot be exported as WAV");
        }

        write!(f, "{}: MIDI takes cannot be exported as WAV", self.named)
    }
}

impl std::error::Error for MidiTakeUnsupported {}

/// Render one track's whole timeline into a WAV, held entirely in memory.
/// [`render_to_file`] is the same render written straight to real storage
/// instead, which is what a long export must use -- see the module docs.
#[cfg(test)]
pub(crate) fn render(shared: &Shared, track_id: TrackId) -> Result<Option<Rendered>> {
    let mut cursor = std::io::Cursor::new(Vec::new());

    let Some(name) = render_into(shared, track_id, &mut cursor)? else {
        return Ok(None);
    };

    Ok(Some(Rendered {
        name,
        bytes: cursor.into_inner(),
    }))
}

/// Render one track's whole timeline straight into a file `storage` creates at
/// `path`, rather than in memory -- so a take long enough to be gigabytes of
/// audio is never one resident allocation on a machine also running a live
/// audio desk. Removes `path` again on anything other than a rendered file --
/// nothing to render, or a refusal -- so a caller that does not get a name
/// back finds nothing left behind.
pub(crate) fn render_to_file(
    shared: &Shared,
    track_id: TrackId,
    storage: &dyn Storage,
    path: &Path,
) -> Result<Option<String>> {
    let mut sink = storage
        .create(path)
        .with_context(|| format!("Creating {}", path.display()))?;

    let result = render_into(shared, track_id, &mut sink);
    drop(sink);

    if !matches!(result, Ok(Some(_))) {
        let _ = storage.remove(path);
    }

    result
}

/// The render loop shared by [`render`] and [`render_to_file`]: write one
/// track's whole timeline into `sink`, whatever `sink` is, and answer the name
/// it should be saved under -- or `None` where the track has nothing to
/// render.
fn render_into<S: Write + Seek>(
    shared: &Shared,
    track_id: TrackId,
    sink: &mut S,
) -> Result<Option<String>> {
    let state = shared.shared();
    let files = state.track_files();

    let (end, snippets) = {
        let tracks = state.tracks().lock();

        let Some(track) = tracks.get(&track_id) else {
            return Ok(None);
        };

        let end = track.end();

        if end == 0 {
            return Ok(None);
        }

        let mut snippets = track
            .snippets
            .values()
            .filter(|s| !s.recording)
            .map(|s| (s.recording_id(), s.at, s.offset(), s.len(), s.ord, s.id))
            .collect::<Vec<_>>();

        snippets.sort_by_key(|&(_, at, _, _, ord, id)| (ord, at, id));

        (end, snippets)
    };

    let named = state.track_name(track_id).unwrap_or_default();
    let name = sanitize(&named);

    let mut notes = 0usize;

    let snippets: Vec<(String, u64, u64, u64, api::SampleFormat)> = {
        let recordings = state.recordings().lock();

        snippets
            .into_iter()
            .filter_map(|(recording_id, at, offset, len, _, _)| {
                let recording = recordings.get(&recording_id).filter(|r| !r.removed)?;

                // A lane may hold a take of each kind, and a `.lmid` is not a
                // WAV. Left in, it would decide the rate and width of the whole
                // render and then be skipped a block at a time as unreadable.
                if recording.signal.is_midi() {
                    notes += 1;
                    return None;
                }

                Some((recording.file.clone(), at, offset, len, recording.format))
            })
            .collect()
    };

    // **A lane of nothing but notes is refused, not answered empty.** Dropping
    // the MIDI is right where audio remains to render beside it, and is the
    // whole of the lane where none does - and "nothing recorded" is then a
    // false thing to say about a lane somebody has recorded onto.
    if snippets.is_empty() && notes > 0 {
        return Err(MidiTakeUnsupported::new(named).into());
    }

    let Some((rate, channels)) = state
        .recordings()
        .lock()
        .values()
        .find(|r| snippets.iter().any(|(file, ..)| *file == r.file))
        .map(|r| (r.rate, r.channels.max(1)))
    else {
        return Ok(None);
    };

    if rate == 0 {
        return Ok(None);
    }

    {
        let mut writer = wav::Writer::new(&mut *sink, file::spec(rate, channels))
            .context("Opening the rendered take")?;

        let width = usize::from(channels);

        const BLOCK: u64 = 4096;

        let mut block = vec![0.0f32; BLOCK as usize * width];
        let mut at = 0u64;

        while at < end {
            let frames = BLOCK.min(end - at);
            let len = frames as usize * width;

            block[..len].fill(0.0);

            for (name, snippet_at, offset, snippet_len, format) in &snippets {
                let from = (*snippet_at).max(at);
                let to = (snippet_at + snippet_len).min(at + frames);

                if from >= to {
                    continue;
                }

                let path = files.directory().join(name);

                if !within(files.directory(), &path) {
                    tracing::warn!(?path, "Skipping a take outside the tracks directory");
                    continue;
                }

                let mut reader = match file::open(files.storage(), &path) {
                    Ok(reader) => reader,
                    Err(error) => {
                        tracing::warn!(?path, ?error, "Skipping a take with no file");
                        continue;
                    }
                };

                let into = ((from - at) as usize) * width;
                let count = ((to - from) as usize) * width;
                let seek = offset + (from - snippet_at);

                if let Some(out) = block.get_mut(into..into + count)
                    && let Err(error) = file::read_frames(&mut reader, seek, *format, out)
                {
                    tracing::warn!(?path, ?error, "Skipping an unreadable take");
                }
            }

            for &sample in &block[..len] {
                writer.write_sample(sample)?;
            }

            at += frames;
        }

        writer.finalize().context("Finishing the rendered take")?;
    }

    Ok(Some(format!("{name}.{}", file::WAV)))
}

/// One take, as the stretch of the recording it plays, held entirely in
/// memory. [`take_to_file`] is the same render written straight to real
/// storage instead.
#[cfg(test)]
pub(crate) fn take(shared: &Shared, snippet_id: SnippetId) -> Result<Option<Rendered>> {
    let mut cursor = std::io::Cursor::new(Vec::new());

    let Some(name) = take_into(shared, snippet_id, &mut cursor)? else {
        return Ok(None);
    };

    Ok(Some(Rendered {
        name,
        bytes: cursor.into_inner(),
    }))
}

/// One take, as the stretch of the recording it plays, written straight into
/// a file `storage` creates at `path` rather than into memory -- see
/// [`render_to_file`], its counterpart for a whole track, including for what
/// happens to `path` when there is nothing to render.
pub(crate) fn take_to_file(
    shared: &Shared,
    snippet_id: SnippetId,
    storage: &dyn Storage,
    path: &Path,
) -> Result<Option<String>> {
    let mut sink = storage
        .create(path)
        .with_context(|| format!("Creating {}", path.display()))?;

    let result = take_into(shared, snippet_id, &mut sink);
    drop(sink);

    if !matches!(result, Ok(Some(_))) {
        let _ = storage.remove(path);
    }

    result
}

/// The render loop shared by [`take`] and [`take_to_file`].
fn take_into<S: Write + Seek>(
    shared: &Shared,
    snippet_id: SnippetId,
    sink: &mut S,
) -> Result<Option<String>> {
    let state = shared.shared();
    let files = state.track_files();

    let Some((name, file, offset, len, rate, channels, format, signal)) =
        state.snippet_export(snippet_id)
    else {
        return Ok(None);
    };

    if signal.is_midi() {
        return Err(MidiTakeUnsupported::new(name).into());
    }

    let name = sanitize(&name);

    if len == 0 || rate == 0 {
        return Ok(None);
    }

    let width = usize::from(channels.max(1));
    let path = files.directory().join(&file);

    if !within(files.directory(), &path) {
        tracing::warn!(?path, "Take's file is outside the tracks directory");
        return Ok(None);
    }

    let mut reader = match file::open(files.storage(), &path) {
        Ok(reader) => reader,
        Err(error) => {
            tracing::warn!(?path, ?error, "Take has no file to export");
            return Ok(None);
        }
    };

    {
        let mut writer = wav::Writer::new(&mut *sink, file::spec(rate, channels.max(1)))
            .context("Opening the exported take")?;

        const BLOCK: u64 = 4096;

        let mut block = vec![0.0f32; BLOCK as usize * width];
        let mut at = 0u64;

        while at < len {
            let frames = BLOCK.min(len - at);
            let count = frames as usize * width;

            block[..count].fill(0.0);

            if let Some(out) = block.get_mut(..count) {
                file::read_frames(&mut reader, offset + at, format, out)
                    .with_context(|| format!("Reading {}", path.display()))?;
            }

            for &sample in &block[..count] {
                writer.write_sample(sample)?;
            }

            at += frames;
        }

        writer.finalize().context("Finishing the exported take")?;
    }

    Ok(Some(format!("{name}.{}", file::WAV)))
}

/// Stream several already-rendered files into `sink` as one zip archive,
/// reading each file's bytes back through `storage` a block at a time -- so
/// at most one block of one file, never a whole file or the whole archive, is
/// ever resident in memory at once. This is the file-backed twin of a
/// straightforward in-memory zip writer: a stored (uncompressed) entry's size
/// and CRC-32 here are only known once its bytes have gone by, so each entry
/// writes its local header with the sizes and checksum zeroed and a trailing
/// zip data descriptor instead -- the standard mechanism for exactly that,
/// and read by any ordinary zip reader.
///
/// **Every entry carries zip64 fields, unconditionally.** RF64 lifted the
/// 4 GiB cap on a single take (1457cef8, df2d95ff), so a take -- and an
/// archive of several -- past 4 GiB is now ordinary, and a plain zip's 32-bit
/// sizes and offsets wrap silently past that point. Zip64 fixes it: a local
/// header's and central directory entry's size fields hold the sentinel
/// `0xFFFF_FFFF` and the real 64-bit value moves into a zip64 extra field
/// (APPNOTE 4.5.3), the streamed data descriptor's sizes widen from 4 bytes to
/// 8, and the archive gets a zip64 end-of-central-directory record and
/// locator alongside the ordinary one. The format only requires any of this
/// once a value stops fitting in 32 bits, entry by entry -- but tracking that
/// per entry means a header written before an entry's bytes are known could
/// need to be rewritten after the fact, which a streamed sink cannot do.
/// Writing every entry's fields as zip64 from the start avoids that
/// entirely, at the cost of a few dozen extra bytes per entry, and the
/// format explicitly allows it. See `zip_stream`'s tests for what an
/// ordinary zip reader makes of the result.
pub(crate) fn zip_stream<W: Write>(
    storage: &dyn Storage,
    files: &[RenderedFile],
    sink: W,
) -> Result<()> {
    /// Bytes written so far, since `sink` -- an HTTP response body's writing
    /// end -- cannot itself be asked to seek or report a position. A `u64`:
    /// the archive itself, not just one entry, can now pass 4 GiB.
    struct Counting<W> {
        inner: W,
        at: u64,
    }

    impl<W: Write> Write for Counting<W> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let n = self.inner.write(buf)?;
            self.at += n as u64;
            Ok(n)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.inner.flush()
        }
    }

    /// zip64's marker for "the real 64-bit value is in the extra field
    /// instead" -- every size and offset this writer emits is one of these,
    /// per the module docs above.
    const ZIP64_MARKER: u32 = 0xFFFF_FFFF;

    let mut out = Counting { inner: sink, at: 0 };
    let mut directory = Vec::with_capacity(files.len());
    let mut block = vec![0u8; 64 * 1024];

    for file in files {
        let offset = out.at;
        let name = file.name.as_bytes();

        out.write_all(b"PK\x03\x04")?;
        out.write_all(&45u16.to_le_bytes())?; // version needed: zip64
        out.write_all(&0x0008u16.to_le_bytes())?; // sizes follow in a data descriptor
        out.write_all(&0u16.to_le_bytes())?; // stored, not deflated
        out.write_all(&0u16.to_le_bytes())?; // mod time
        out.write_all(&0u16.to_le_bytes())?; // mod date
        out.write_all(&0u32.to_le_bytes())?; // crc-32: in the data descriptor
        out.write_all(&ZIP64_MARKER.to_le_bytes())?; // compressed size: in the zip64 extra
        out.write_all(&ZIP64_MARKER.to_le_bytes())?; // uncompressed size: ditto
        out.write_all(&(name.len() as u16).to_le_bytes())?;
        out.write_all(&20u16.to_le_bytes())?; // extra field length: one zip64 record
        out.write_all(name)?;
        out.write_all(&0x0001u16.to_le_bytes())?; // zip64 extended information
        out.write_all(&16u16.to_le_bytes())?; // two 8-byte sizes follow
        out.write_all(&0u64.to_le_bytes())?; // uncompressed size: not known yet either
        out.write_all(&0u64.to_le_bytes())?; // compressed size: ditto

        let mut reader = storage
            .open(&file.path)
            .with_context(|| format!("Opening {}", file.path.display()))?;

        let mut crc = crc32_init();
        let mut size = 0u64;

        loop {
            let n = reader.read(&mut block)?;

            if n == 0 {
                break;
            }

            crc = crc32_update(crc, &block[..n]);
            out.write_all(&block[..n])?;
            size += n as u64;
        }

        let crc = crc32_finish(crc);

        out.write_all(b"PK\x07\x08")?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?; // compressed size: 8 bytes, zip64's data descriptor
        out.write_all(&size.to_le_bytes())?; // uncompressed size: ditto

        directory.push((offset, crc, size, file.name.clone()));
    }

    let start = out.at;

    for (offset, crc, size, name) in &directory {
        let name = name.as_bytes();

        out.write_all(b"PK\x01\x02")?;
        out.write_all(&45u16.to_le_bytes())?; // version made by: zip64
        out.write_all(&45u16.to_le_bytes())?; // version needed: zip64
        out.write_all(&0x0008u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&ZIP64_MARKER.to_le_bytes())?; // compressed size: in the zip64 extra
        out.write_all(&ZIP64_MARKER.to_le_bytes())?; // uncompressed size: ditto
        out.write_all(&(name.len() as u16).to_le_bytes())?;
        out.write_all(&28u16.to_le_bytes())?; // extra field length: two sizes plus the offset
        out.write_all(&0u16.to_le_bytes())?; // file comment length
        out.write_all(&0u16.to_le_bytes())?; // disk number start
        out.write_all(&0u16.to_le_bytes())?; // internal file attributes
        out.write_all(&0u32.to_le_bytes())?; // external file attributes
        out.write_all(&ZIP64_MARKER.to_le_bytes())?; // local header offset: in the zip64 extra
        out.write_all(name)?;
        out.write_all(&0x0001u16.to_le_bytes())?; // zip64 extended information
        out.write_all(&24u16.to_le_bytes())?; // uncompressed size, compressed size, offset
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&offset.to_le_bytes())?;
    }

    let end = out.at;
    let count = directory.len() as u64;

    out.write_all(b"PK\x06\x06")?; // zip64 end of central directory record
    out.write_all(&44u64.to_le_bytes())?; // size of the fixed fields that follow
    out.write_all(&45u16.to_le_bytes())?; // version made by
    out.write_all(&45u16.to_le_bytes())?; // version needed
    out.write_all(&0u32.to_le_bytes())?; // number of this disk
    out.write_all(&0u32.to_le_bytes())?; // disk with the central directory's start
    out.write_all(&count.to_le_bytes())?; // entries on this disk
    out.write_all(&count.to_le_bytes())?; // entries in total
    out.write_all(&(end - start).to_le_bytes())?; // size of the central directory
    out.write_all(&start.to_le_bytes())?; // offset of the central directory's start

    out.write_all(b"PK\x06\x07")?; // zip64 end of central directory locator
    out.write_all(&0u32.to_le_bytes())?; // disk with the zip64 record's start
    out.write_all(&end.to_le_bytes())?; // that record's offset
    out.write_all(&1u32.to_le_bytes())?; // total number of disks

    out.write_all(b"PK\x05\x06")?; // end of central directory record
    out.write_all(&0u16.to_le_bytes())?; // number of this disk
    out.write_all(&0u16.to_le_bytes())?; // disk with the central directory's start
    out.write_all(&0xFFFFu16.to_le_bytes())?; // entries on this disk: see the zip64 record
    out.write_all(&0xFFFFu16.to_le_bytes())?; // entries in total: ditto
    out.write_all(&ZIP64_MARKER.to_le_bytes())?; // size of the central directory: ditto
    out.write_all(&ZIP64_MARKER.to_le_bytes())?; // offset of the central directory: ditto
    out.write_all(&0u16.to_le_bytes())?; // comment length

    Ok(())
}

/// The starting state of a CRC-32 accumulation -- [`crc32_update`] folds bytes
/// into it as they arrive, block by block, and [`crc32_finish`] is what turns
/// the running state into the checksum a zip entry actually carries.
fn crc32_init() -> u32 {
    !0u32
}

/// Fold `bytes` into a CRC-32 accumulation started by [`crc32_init`].
fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        crc ^= u32::from(byte);

        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }

    crc
}

/// Turn a running CRC-32 accumulation into the checksum a zip entry carries.
fn crc32_finish(crc: u32) -> u32 {
    !crc
}

/// The CRC-32 a zip entry carries, all at once.
#[cfg(test)]
fn crc32(bytes: &[u8]) -> u32 {
    crc32_finish(crc32_update(crc32_init(), bytes))
}

/// A name for one export's scratch file on real storage -- unique enough that
/// two exports arriving at once never collide, and prefixed with a dot so a
/// directory listing does not show it as a take. Nobody sees this name: the
/// file it names is streamed out and removed again before the request that
/// asked for it returns.
pub(crate) fn temp_export_name() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);

    format!(".export-{}-{n}.tmp", file::now_millis())
}

/// A track's name, as a filename.
fn sanitize(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | ' ' => c,
            _ => '_',
        })
        .collect();

    let out = out.trim().to_owned();

    if out.is_empty() {
        String::from("track")
    } else {
        out
    }
}

/// Whether `path` is inside `directory`, which is what stops a stored filename
/// from naming something outside the tracks directory.
pub(crate) fn within(directory: &Path, path: &Path) -> bool {
    normalize(path).starts_with(normalize(directory))
}

/// Resolve `.` and `..` components lexically, without touching the filesystem.
///
/// `Path::starts_with` compares components literally, so a joined path still
/// carrying `..` reads as a prefix match even once it has walked back out of
/// `directory`; normalizing first is what lets the comparison in [`within`]
/// catch that.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();

    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::path::Path;

    use super::{RenderedFile, crc32, sanitize, within, zip_stream};

    /// The standard check value for CRC-32.
    #[test]
    fn the_checksum_is_the_one_zip_expects() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_name_becomes_a_filename() {
        assert_eq!(sanitize("Lead Vox"), "Lead Vox");
        assert_eq!(sanitize("kick/snare"), "kick_snare");
        assert_eq!(sanitize("../etc"), "___etc");
        assert_eq!(sanitize(""), "track");
        assert_eq!(sanitize("   "), "track");
    }

    /// Enough of the container to be recognisable: the signature at the
    /// front, a data descriptor per entry (since a streamed entry's size and
    /// checksum are only known after its bytes have gone by), each entry's
    /// bytes present verbatim (stored, not compressed), the zip64
    /// end-of-central-directory record and locator that every entry's
    /// unconditional zip64 fields require, and the ordinary
    /// end-of-directory record at the very back -- with the placeholder
    /// `0xFFFF` count a zip64 archive carries there, the real count having
    /// moved to the zip64 record. Reads each entry back through
    /// [`crate::storage::Memory`], never a filesystem, the same as the
    /// streaming zip build itself does through whatever `Storage` it is
    /// handed.
    #[test]
    fn a_streamed_zip_has_its_signatures_descriptors_and_bytes() -> anyhow::Result<()> {
        use crate::storage::{Memory, Storage};

        let memory = Memory::new();
        let a = std::path::Path::new("/takes/a.wav");
        let b = std::path::Path::new("/takes/b.wav");
        memory.write(a, &[1, 2, 3])?;
        memory.write(b, &[4, 5])?;

        let files = vec![
            RenderedFile {
                name: String::from("a.wav"),
                path: a.to_owned(),
            },
            RenderedFile {
                name: String::from("b.wav"),
                path: b.to_owned(),
            },
        ];

        let mut out = Vec::new();
        zip_stream(&memory, &files, &mut out)?;

        assert_eq!(&out[..4], b"PK\x03\x04");
        assert!(out.windows(4).any(|w| w == b"PK\x01\x02"));
        assert_eq!(out.windows(4).filter(|w| *w == b"PK\x07\x08").count(), 2);
        assert!(out.windows(3).any(|w| w == [1, 2, 3]));
        assert!(out.windows(2).any(|w| w == [4, 5]));
        assert!(
            out.windows(4).any(|w| w == b"PK\x06\x06"),
            "zip64 eocd record"
        );
        assert!(
            out.windows(4).any(|w| w == b"PK\x06\x07"),
            "zip64 eocd locator"
        );

        let end = out.len() - 22;
        assert_eq!(&out[end..end + 4], b"PK\x05\x06");
        assert_eq!(
            u16::from_le_bytes([out[end + 10], out[end + 11]]),
            0xFFFF,
            "the real count is in the zip64 record, not here"
        );

        Ok(())
    }

    /// The proof that matters more than picking apart bytes by hand: a real
    /// zip reader -- the same `zip` crate `crates/e2e` uses to check a
    /// downloaded export -- opens the archive, sees both entries by name, and
    /// reads back exactly what went in. Nothing here writes a 4 GiB take to
    /// force the zip64 path; there is no separate path to force, since every
    /// entry always carries zip64 fields (see the module docs on
    /// [`zip_stream`]), so an archive this small already exercises the same
    /// zip64 records and 8-byte data descriptor a multi-gigabyte take would.
    #[test]
    fn a_streamed_zip_reads_back_through_a_real_zip_reader() -> anyhow::Result<()> {
        use crate::storage::{Memory, Storage};

        let memory = Memory::new();
        let a = std::path::Path::new("/takes/a.wav");
        let b = std::path::Path::new("/takes/b.wav");
        memory.write(a, &[1, 2, 3, 4, 5])?;
        memory.write(b, &[6, 7])?;

        let files = vec![
            RenderedFile {
                name: String::from("a.wav"),
                path: a.to_owned(),
            },
            RenderedFile {
                name: String::from("b.wav"),
                path: b.to_owned(),
            },
        ];

        let mut out = Vec::new();
        zip_stream(&memory, &files, &mut out)?;

        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(out))?;
        assert_eq!(archive.len(), 2);

        let mut a_read = Vec::new();
        archive.by_name("a.wav")?.read_to_end(&mut a_read)?;
        assert_eq!(a_read, [1, 2, 3, 4, 5]);

        let mut b_read = Vec::new();
        archive.by_name("b.wav")?.read_to_end(&mut b_read)?;
        assert_eq!(b_read, [6, 7]);

        Ok(())
    }

    #[test]
    fn a_name_inside_the_directory_is_within_it() {
        let dir = Path::new("/tracks");
        assert!(within(dir, &dir.join("foo.wav")));
        assert!(within(dir, &dir.join("sub/foo.wav")));
        assert!(within(dir, &dir.join("sub/../foo.wav")));
    }

    #[test]
    fn a_dotdot_that_walks_out_is_not_within_it() {
        let dir = Path::new("/tracks");
        assert!(!within(dir, &dir.join("../etc/passwd")));
        assert!(!within(dir, &dir.join("../../etc/passwd")));
        assert!(!within(dir, &dir.join("sub/../../etc/passwd")));
    }

    #[test]
    fn an_absolute_override_is_not_within_it() {
        let dir = Path::new("/tracks");
        assert!(!within(dir, &dir.join("/etc/passwd")));
    }

    /// **A file-backed render leaves nothing behind when there is nothing to
    /// render** -- the scratch file `render_to_file` creates up front, before
    /// it knows that, must not survive an answer of `None`. This is what a
    /// long export actually relies on now that it writes to real storage
    /// instead of a `Vec<u8>`: see 5e7edfd8.
    #[test]
    fn a_file_backed_render_of_nothing_leaves_no_file_behind() -> anyhow::Result<()> {
        use std::path::PathBuf;
        use std::sync::Arc;

        use super::render_to_file;
        use crate::storage::{Memory, Storage};

        let config = crate::config::Config::new();
        let memory = Arc::new(Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone())?;

        shared
            .shared()
            .set_tracks_directory(PathBuf::from("/takes"));

        let scratch = Path::new("/takes/.export-test.tmp");

        let result = render_to_file(&shared, api::TrackId::new(1), &*memory, scratch)?;

        assert!(
            result.is_none(),
            "a track nobody created has nothing to render"
        );
        assert!(
            memory.open(scratch).is_err(),
            "the scratch file created up front must be cleaned up, not left behind"
        );

        Ok(())
    }

    /// **A take kept as FLAC exports the very same WAV as the take kept as a
    /// WAV**, alone and as part of its whole lane.
    #[test]
    fn a_flac_take_exports_the_same_wav_as_its_wav() -> anyhow::Result<()> {
        use std::path::PathBuf;
        use std::sync::Arc;

        use super::{render, take};
        use crate::storage::Memory;
        use crate::tracks::{flac, wav};

        const FRAMES: u64 = 10_000;

        let config = crate::config::Config::new();
        let memory = Arc::new(Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone())?;
        let state = shared.shared();
        state.set_tracks_directory(PathBuf::from("/takes"));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a track");
        state
            .tracks()
            .lock()
            .get_mut(&track_id)
            .expect("the track")
            .name = String::from("Lane");
        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
            .expect("a recording");
        state.finish_recording(recording_id, snippet_id, FRAMES);

        let samples = flac::testing::noise(FRAMES as usize * 2, 24);
        flac::testing::write_pair(
            &*memory,
            Path::new("/takes/take.wav"),
            Path::new("/takes/take.flac"),
            &samples,
            2,
            24,
        );

        let export = |file: &str| -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
            {
                let mut recordings = state.recordings().lock();
                let recording = recordings.get_mut(&recording_id).expect("the recording");
                recording.file = file.to_string();
                recording.format = api::SampleFormat::Int24;
            }

            let one = take(&shared, snippet_id)?.expect("an audio take");
            let lane = render(&shared, track_id)?.expect("a lane with audio");
            Ok((one.bytes, lane.bytes))
        };

        let (from_wav, lane_from_wav) = export("take.wav")?;
        let (from_flac, lane_from_flac) = export("take.flac")?;

        let mut reader = wav::Reader::new(std::io::Cursor::new(&from_flac))?;
        assert_eq!(reader.duration(), FRAMES);
        let first = reader.samples::<f32>().next().expect("a sample")?;
        assert_eq!(first, samples[0] as f32 / 8_388_608.0);

        assert!(from_wav == from_flac, "the single take exports differ");
        assert!(lane_from_wav == lane_from_flac, "the lane exports differ");

        Ok(())
    }
}
