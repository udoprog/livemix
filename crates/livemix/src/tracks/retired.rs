//! **Takes that have been set aside, and why.**
//!
//! livemix never unlinks a take's audio. The reaping pass moves it into a
//! directory of its own and writes a note beside it saying what retired it and
//! when, and that pair sits there until somebody asks for it to go. Recordings
//! were disappearing with nothing anywhere to say what had taken them, which is
//! a fault that cannot be chased from the outside: the evidence has to be
//! written at the moment the audio moves.
//!
//! **The note is a file, not a row.** One of the ways a take is lost is the
//! desk coming up against an empty or unexpected database — every recording is
//! then named by nothing and the startup pass collects the lot. A record kept
//! in the database would be destroyed by the very event it exists to explain,
//! so it is kept next to the audio it is about instead.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use musli::{Decode, Encode};

use crate::storage::Storage;
use crate::tracks::file;

/// The directory, under the tracks directory, that set-aside takes are kept in.
///
/// A subdirectory rather than a prefix on the name: a listing is one level deep
/// (see [`Storage::list`]), so what has been retired is out of the reaping
/// pass's sight without the pass needing to know this module exists.
pub(crate) const DIRECTORY: &str = "removed";

/// The extension of the note written beside a retired take.
const NOTE: &str = "removed.json";

/// What is written beside a retired take. Its own type rather than
/// [`api::RetiredTake`], which carries what a *reader* needs: the size comes off
/// the file and the name comes off the path, so neither is stored where they
/// could disagree with the thing they describe.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Note {
    reason: api::RetiredReason,
    pass: api::RetiredPass,
    at: u64,
}

/// Unix seconds, or zero where the clock cannot be read — which is drawn as
/// unknown rather than as 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

/// Where retired takes are kept, given the tracks directory.
pub(crate) fn directory(tracks: &Path) -> PathBuf {
    tracks.join(DIRECTORY)
}

/// **Set one file aside**, moving it out of the tracks directory and leaving a
/// note beside it.
///
/// The note is written after the move: a note beside audio that is still in
/// play would claim something untrue, where audio moved with no note is a take
/// that shows up in the list saying only that it was retired, which is the
/// lesser of the two wrongs and is what a missing note is read as.
pub(crate) fn retire(
    storage: &dyn Storage,
    tracks: &Path,
    path: &Path,
    reason: api::RetiredReason,
    pass: api::RetiredPass,
) -> Result<()> {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Ok(());
    };

    let into = directory(tracks).join(name);

    storage
        .rename(path, &into)
        .with_context(|| anyhow::anyhow!("Setting {} aside", path.display()))?;

    tracing::warn!(
        file = name,
        ?reason,
        ?pass,
        "Set a recording aside; it is kept and can be read in Settings"
    );

    let note = Note {
        reason,
        pass,
        at: now(),
    };

    let encoded = musli::json::to_vec(&note).context("Encoding a retirement note")?;

    storage
        .write(&note_path(&into), &encoded)
        .with_context(|| anyhow::anyhow!("Writing the note for {name}"))?;

    Ok(())
}

/// The note that belongs beside one retired file.
fn note_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{NOTE}"));
    path.with_file_name(name)
}

/// Whether a name is a note rather than something retired.
fn is_note(name: &str) -> bool {
    name.ends_with(&format!(".{NOTE}"))
}

/// **Every take that has been set aside**, newest first.
///
/// Only the audio is listed. A take's summary is retired beside it and is no
/// use to a reader on its own, so it is carried by the audio's row and removed
/// with it, exactly as the pair are kept together everywhere else.
pub(crate) fn list(storage: &dyn Storage, tracks: &Path) -> Result<Vec<api::RetiredTake>> {
    let directory = directory(tracks);

    let entries = storage
        .list(&directory)
        .with_context(|| anyhow::anyhow!("Reading {}", directory.display()))?;

    let wav_suffix = format!(".{}", file::WAV);
    let mut takes = Vec::new();

    for path in entries {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        if is_note(name) || !name.ends_with(&wav_suffix) {
            continue;
        }

        // A note that will not decode is read as a take with nothing said about
        // it, which is what one that was never written is read as too: the
        // audio is the thing being kept, and a row missing its reason is worth
        // more than a row that is not drawn.
        let note = storage
            .read(&note_path(&path))
            .ok()
            .and_then(|bytes| musli::json::from_slice::<Note>(&bytes).ok());

        let bytes = storage.read(&path).map(|bytes| bytes.len() as u64);

        takes.push(api::RetiredTake {
            file: name.to_owned(),
            reason: note.as_ref().map(|n| n.reason).unwrap_or_default(),
            pass: note.as_ref().map(|n| n.pass).unwrap_or_default(),
            at: note.as_ref().map(|n| n.at).unwrap_or(0),
            bytes: bytes.unwrap_or(0),
        });
    }

    // Newest first, and by name where two share a second or neither has a note:
    // the order has to be total or the list reshuffles under the hand between
    // one reading and the next.
    takes.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.file.cmp(&b.file)));

    Ok(takes)
}

/// **Remove one set-aside take for good**, and the summary and note beside it.
///
/// The name is taken as a name and never as a path: it comes from a browser,
/// and one carrying `..` would otherwise reach out of the directory it is
/// supposed to be confined to.
pub(crate) fn remove(storage: &dyn Storage, tracks: &Path, file_name: &str) -> Result<()> {
    let directory = directory(tracks);

    let bare = Path::new(file_name);

    let Some(name) = bare.file_name().and_then(|name| name.to_str()) else {
        return Ok(());
    };

    if name != file_name {
        anyhow::bail!("{file_name} is not the name of a set-aside take");
    }

    let path = directory.join(name);

    storage
        .remove(&path)
        .with_context(|| anyhow::anyhow!("Removing {}", path.display()))?;

    // Both of these may already be gone, and neither is worth failing over: the
    // audio is what was asked about and the audio has gone.
    let peaks = path.with_extension(file::PEAKS);
    let _ = storage.remove(&peaks);
    let _ = storage.remove(&note_path(&path));

    tracing::info!(file = name, "Removed a set-aside recording for good");
    Ok(())
}

/// Remove every one of them.
pub(crate) fn remove_all(storage: &dyn Storage, tracks: &Path) -> Result<()> {
    for take in list(storage, tracks)? {
        remove(storage, tracks, &take.file)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Memory;

    const TRACKS: &str = "/takes";

    /// **The audio survives the pass that used to unlink it**, and what took it
    /// is written down where it can be read afterwards.
    #[test]
    fn a_retired_take_is_kept_and_says_what_took_it() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);
        let path = tracks.join("one.wav");

        memory.write(&path, b"audio").expect("a write");

        retire(
            &memory,
            tracks,
            &path,
            api::RetiredReason::Unnamed,
            api::RetiredPass::Startup,
        )
        .expect("a retirement");

        // Out of the tracks directory, so the next pass does not see it again.
        assert!(memory.list(tracks).expect("a listing").is_empty());

        // And still on disk, byte for byte.
        let kept = directory(tracks).join("one.wav");
        assert_eq!(memory.read(&kept).expect("the audio"), b"audio");

        let takes = list(&memory, tracks).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "one.wav");
        assert_eq!(takes[0].reason, api::RetiredReason::Unnamed);
        assert_eq!(takes[0].pass, api::RetiredPass::Startup);
        assert_eq!(takes[0].bytes, 5);
    }

    /// A take with no note is still a take: the audio is the thing being kept.
    #[test]
    fn a_take_whose_note_is_gone_is_still_listed() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);

        memory
            .write(&directory(tracks).join("orphan.wav"), b"x")
            .expect("a write");

        let takes = list(&memory, tracks).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "orphan.wav");
        assert_eq!(takes[0].at, 0);
    }

    /// Removing one takes its summary and its note with it, and leaves the rest
    /// standing.
    #[test]
    fn removing_one_leaves_the_others() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);
        let retired = directory(tracks);

        for name in ["one.wav", "two.wav"] {
            memory.write(&retired.join(name), b"x").expect("a write");
        }

        memory
            .write(&retired.join("one.peaks"), b"x")
            .expect("a write");

        remove(&memory, tracks, "one.wav").expect("a removal");

        let takes = list(&memory, tracks).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "two.wav");
        assert!(memory.open(&retired.join("one.peaks")).is_err());

        remove_all(&memory, tracks).expect("a removal");
        assert!(list(&memory, tracks).expect("a listing").is_empty());
    }

    /// **A name from a browser is a name.** One reaching out of the directory
    /// is refused rather than followed.
    #[test]
    fn a_name_cannot_climb_out_of_the_directory() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);

        memory
            .write(&tracks.join("kept.wav"), b"x")
            .expect("a write");

        assert!(remove(&memory, tracks, "../kept.wav").is_err());
        assert!(memory.open(&tracks.join("kept.wav")).is_ok());
    }
}
