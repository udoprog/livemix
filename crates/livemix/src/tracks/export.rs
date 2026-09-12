//! Getting takes back out of livemix.

use std::io::{Seek, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use api::{SnippetId, TrackId};

use crate::shared::Shared;
use crate::storage::Storage;

use super::{file, wav};

/// One track, rendered.
pub(crate) struct Rendered {
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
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
                let recording = recordings.get(&recording_id)?;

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

/// Bundle several rendered tracks into a stored zip.
pub(crate) fn zip(files: Vec<Rendered>) -> Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut directory = Vec::new();

    for file in files {
        let offset = out.stream_position()? as u32;
        let crc = crc32(&file.bytes);
        let size = file.bytes.len() as u32;
        let name = file.name.as_bytes();

        out.write_all(b"PK\x03\x04")?;
        out.write_all(&20u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&(name.len() as u16).to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(name)?;
        out.write_all(&file.bytes)?;

        directory.push((offset, crc, size, file.name));
    }

    let start = out.stream_position()? as u32;

    for (offset, crc, size, name) in &directory {
        let name = name.as_bytes();

        out.write_all(b"PK\x01\x02")?;
        out.write_all(&20u16.to_le_bytes())?;
        out.write_all(&20u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&size.to_le_bytes())?;
        out.write_all(&(name.len() as u16).to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u16.to_le_bytes())?;
        out.write_all(&0u32.to_le_bytes())?;
        out.write_all(&offset.to_le_bytes())?;
        out.write_all(name)?;
    }

    let end = out.stream_position()? as u32;
    let count = directory.len() as u16;

    out.write_all(b"PK\x05\x06")?;
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&(end - start).to_le_bytes())?;
    out.write_all(&start.to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?;

    Ok(out.into_inner())
}

/// The CRC-32 a zip entry carries.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;

    for &byte in bytes {
        crc ^= u32::from(byte);

        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }

    !crc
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
    use std::path::Path;

    use super::{Rendered, crc32, sanitize, within, zip};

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

    /// Enough of the container to be recognisable: the signature at the front,
    /// and the end-of-directory record at the back with the right count.
    #[test]
    fn a_zip_has_its_signatures_and_its_count() {
        let files = vec![
            Rendered {
                name: String::from("a.wav"),
                bytes: vec![1, 2, 3],
            },
            Rendered {
                name: String::from("b.wav"),
                bytes: vec![4, 5],
            },
        ];

        let out = zip(files).unwrap();

        assert_eq!(&out[..4], b"PK\x03\x04");
        assert!(out.windows(4).any(|w| w == b"PK\x01\x02"));

        let end = out.len() - 22;
        assert_eq!(&out[end..end + 4], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([out[end + 10], out[end + 11]]), 2);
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
}
