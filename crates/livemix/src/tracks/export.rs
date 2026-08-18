//! Getting takes back out of livemix.
//!
//! A track is exported as **one continuous WAV of its whole timeline**: takes
//! where they sit, silence in the gaps. That is the file that sounds like the
//! lane, which is what somebody dragging it into an editor is asking for —
//! handing over the raw takes instead would lose every position and every cut,
//! leaving a folder of fragments and the filename timestamps as the only clue to
//! how they went together.
//!
//! Rendering rather than copying also settles what a cut *is* on the way out: a
//! snippet plays a stretch of a file, so what is exported is that stretch, and
//! the recording it came from is never touched.
//!
//! Several tracks come down as a zip, stored rather than deflated: the payload
//! is already uncompressed float audio, so deflate would spend the time and save
//! almost nothing.

use std::io::{Seek, Write};
use std::path::Path;

use anyhow::{Context, Result};
use api::{SnippetId, TrackId};

use crate::shared::Shared;

use super::file;

/// One track, rendered.
pub(crate) struct Rendered {
    /// What the file is called when it is saved.
    pub(crate) name: String,
    pub(crate) bytes: Vec<u8>,
}

/// Render one track's whole timeline into a WAV.
///
/// `None` for a track that has recorded nothing: an empty lane has no file, and
/// a zero-length WAV would be a download that opens to nothing rather than an
/// answer.
pub(crate) fn render(shared: &Shared, track_id: TrackId) -> Result<Option<Rendered>> {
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
            .map(|s| (s.recording_id, s.at, s.offset, s.len, s.ord, s.id))
            .collect::<Vec<_>>();

        // The same order playback uses, and it has to be the same: the walk
        // below writes each take over whatever is already in the block, so where
        // two overlap the one on top covers the ones under it — which is what is
        // heard on the lane, and an export ordered any other way would be a file
        // that does not sound like what it was exported from.
        snippets.sort_by_key(|&(_, at, _, _, ord, id)| (ord, at, id));

        (end, snippets)
    };

    // Asked after the tracks lock is dropped, and through `track_name` because
    // a lane nobody named is called after what it records.
    let name = sanitize(&state.track_name(track_id).unwrap_or_default());

    // What each take plays, put back together with the recording it names. The
    // width and rate are whatever the *takes* were captured at rather than
    // whatever the graph happens to be running now: this is a bounce of what is
    // on the lane, and the lane is what was recorded.
    let snippets: Vec<(String, u64, u64, u64, api::SampleFormat)> = {
        let recordings = state.recordings().lock();

        snippets
            .into_iter()
            .filter_map(|(recording_id, at, offset, len, _, _)| {
                let recording = recordings.get(&recording_id)?;
                Some((recording.file.clone(), at, offset, len, recording.format))
            })
            .collect()
    };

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

    let mut cursor = std::io::Cursor::new(Vec::new());

    {
        let mut writer = hound::WavWriter::new(&mut cursor, file::spec(rate, channels))
            .context("Opening the rendered take")?;

        let width = usize::from(channels);

        // One pass over the timeline in blocks, so a long lane is not
        // materialized whole before any of it is written.
        const BLOCK: u64 = 4096;

        let mut block = vec![0.0f32; BLOCK as usize * width];
        let mut at = 0u64;

        while at < end {
            let frames = BLOCK.min(end - at);
            let len = frames as usize * width;

            // Silence first: the gaps between takes are as much a part of the
            // lane as the takes, and they are most of it.
            block[..len].fill(0.0);

            for (name, snippet_at, offset, snippet_len, format) in &snippets {
                let from = (*snippet_at).max(at);
                let to = (snippet_at + snippet_len).min(at + frames);

                if from >= to {
                    continue;
                }

                let path = files.directory().join(name);

                let mut reader = match file::open(files.storage(), &path) {
                    Ok(reader) => reader,
                    Err(error) => {
                        // A take whose file has gone exports as the silence it
                        // now is, with a line to say so. Refusing the whole
                        // export over one missing file would make the other
                        // takes unrecoverable too.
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

    Ok(Some(Rendered {
        name: format!("{name}.{}", file::WAV),
        bytes: cursor.into_inner(),
    }))
}

/// One take, as the stretch of the recording it plays.
///
/// A lane is *rendered* because a lane is takes and the silence between them, and
/// only a rendering sounds like it. A take is not: it is a run of frames that
/// already exists on the disk, so what comes out is those frames and nothing
/// added — no leading silence for where it happens to sit, because where it sits
/// is a fact about the lane rather than about the take.
///
/// **Its own stretch**, which is what makes this more than a file copy: after a
/// cut two takes name one recording at different offsets, and handing over the
/// whole file would be exporting audio the take does not play.
///
/// `None` for a take still being written, one whose file has gone, and one that
/// plays nothing — all three are "there is no file to hand over" rather than
/// errors, exactly as an empty lane is.
pub(crate) fn take(shared: &Shared, snippet_id: SnippetId) -> Result<Option<Rendered>> {
    let state = shared.shared();
    let files = state.track_files();

    let Some((name, file, offset, len, rate, channels, format)) = state.snippet_export(snippet_id)
    else {
        return Ok(None);
    };

    let name = sanitize(&name);

    if len == 0 || rate == 0 {
        return Ok(None);
    }

    let width = usize::from(channels.max(1));
    let path = files.directory().join(&file);

    let mut reader = match file::open(files.storage(), &path) {
        Ok(reader) => reader,
        Err(error) => {
            tracing::warn!(?path, ?error, "Take has no file to export");
            return Ok(None);
        }
    };

    let mut cursor = std::io::Cursor::new(Vec::new());

    {
        let mut writer = hound::WavWriter::new(&mut cursor, file::spec(rate, channels.max(1)))
            .context("Opening the exported take")?;

        // In blocks for the reason the lane render is: a take can be minutes
        // long, and there is no need to hold all of it at once.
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

    Ok(Some(Rendered {
        name: format!("{name}.{}", file::WAV),
        bytes: cursor.into_inner(),
    }))
}

/// Bundle several rendered tracks into a stored zip.
///
/// Written out rather than pulled in: a stored entry is a local header, the
/// bytes, and a central directory entry, and the payload here is already
/// uncompressed audio that deflate would spend time on to save almost nothing.
///
/// **Consuming, and each rendered take is dropped as it is copied in.** An
/// export is the largest thing livemix ever holds in memory — an hour of eight
/// stereo lanes renders to about eight gigabytes — and taking the takes by
/// reference meant every one of them being alive at once *beside* the finished
/// zip, which is that figure twice. Handed over, what is held at any moment is
/// the part already zipped plus the part not yet zipped, which is the total and
/// not double it.
///
/// It is still the total, and that is a real limit rather than a comfortable
/// one: bounding it properly means streaming the response instead of answering
/// it, which is a zip written with data descriptors and an axum body that is a
/// stream. Worth doing, and not the same change as this.
pub(crate) fn zip(files: Vec<Rendered>) -> Result<Vec<u8>> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut directory = Vec::new();

    for file in files {
        let offset = out.stream_position()? as u32;
        let crc = crc32(&file.bytes);
        let size = file.bytes.len() as u32;
        let name = file.name.as_bytes();

        // Local file header. Version 2.0, no flags, stored, and a zeroed
        // timestamp: a bounce has no date of its own worth claiming, and the
        // takes it was made from carry theirs in their names.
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
            // The reflected polynomial, which is the one zip uses.
            crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }

    !crc
}

/// A track's name, as a filename.
///
/// Everything a filesystem or a zip reader could take badly is replaced rather
/// than removed, so two tracks whose names differ only in punctuation still
/// produce two different files. An empty result falls back to a word, because a
/// track may be named nothing at all.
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
///
/// Not reachable today — a filename is written by livemix and never by a client
/// — but this is the one place a stored string becomes a path, so it is checked
/// here rather than assumed everywhere it is used.
#[allow(dead_code)]
pub(crate) fn within(directory: &Path, path: &Path) -> bool {
    path.starts_with(directory)
}

#[cfg(test)]
mod tests {
    use super::{Rendered, crc32, sanitize, zip};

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
}
