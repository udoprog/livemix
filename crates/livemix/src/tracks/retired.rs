//! **Takes that have been set aside, and why.**

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use musli::{Decode, Encode};

use crate::Db;
use crate::storage::Storage;
use crate::tracks::file;

/// The directory, under the tracks directory, that set-aside takes are kept in.
pub(crate) const DIRECTORY: &str = "removed";

/// The extension of the note written beside a retired take.
const NOTE: &str = "removed.json";

/// What used to be written beside a retired take, and is now read from there
/// only as a fallback: a fresh retirement is recorded in the database (see
/// [`Db::retire_take`]), which survives the take's own file being pruned in a
/// way a sidecar note next to that same file never could. Kept as its own type
/// rather than [`api::RetiredTake`], which carries what a *reader* needs: the
/// size comes off the file and the name comes off the path, so neither is
/// stored where it could disagree with the thing it describes.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Note {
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

/// **Set one file aside**, moving it out of the tracks directory and recording
/// why and when in the database, on `db` — the row that answers
/// [`retired::list`](list) once the file itself is gone.
///
/// `db` is `None` only where a `Shared` was built without one, which is every
/// test but this module's own: there the deletion is instead written to a
/// sidecar note beside the file, exactly as it always was, so nothing is lost
/// for want of a database.
pub(crate) fn retire(
    storage: &dyn Storage,
    tracks: &Path,
    path: &Path,
    pass: api::RetiredPass,
    db: Option<&Db>,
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
        ?pass,
        "Set a recording aside; it is kept and can be read in Settings"
    );

    let at = now();

    let recorded = db.is_some_and(|db| {
        match tokio::runtime::Handle::current().block_on(db.retire_take(name.to_owned(), pass, at))
        {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(
                    ?error,
                    file = name,
                    "Could not record a retirement in the database"
                );
                false
            }
        }
    });

    if !recorded {
        let note = Note { pass, at };

        let encoded = musli::json::to_vec(&note).context("Encoding a retirement note")?;

        storage
            .write(&note_path(&into), &encoded)
            .with_context(|| anyhow::anyhow!("Writing the note for {name}"))?;
    }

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

/// **Every take that has been set aside**, newest first. A take on disk with
/// no database row and no sidecar note either — the note was never written,
/// or the write did not survive a crash between the two — is still listed,
/// with its pass and time unknown: the audio is the thing being kept, and
/// losing track of *why* is not a reason to lose track of *that*.
pub(crate) fn list(
    storage: &dyn Storage,
    tracks: &Path,
    db: Option<&Db>,
) -> Result<Vec<api::RetiredTake>> {
    let directory = directory(tracks);

    let entries = storage
        .list(&directory)
        .with_context(|| anyhow::anyhow!("Reading {}", directory.display()))?;

    let known = read_known(db);

    let wav_suffix = format!(".{}", file::WAV);
    let midi_suffix = format!(".{}", super::midi::MIDI);
    let mut takes = Vec::new();

    for path in entries {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        if is_note(name) || !(name.ends_with(&wav_suffix) || name.ends_with(&midi_suffix)) {
            continue;
        }

        let (pass, at) = resolved(storage, &path, &known, name);

        let bytes = storage.read(&path).map(|bytes| bytes.len() as u64);

        takes.push(api::RetiredTake {
            file: name.to_owned(),
            pass,
            at,
            bytes: bytes.unwrap_or(0),
        });
    }

    takes.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.file.cmp(&b.file)));

    Ok(takes)
}

/// One entry's pass and retirement time, resolved the database's own way
/// first and a sidecar note beside `path` otherwise — the fallback [`list`]
/// and [`pass_of`] both need for a file the database never recorded, or
/// cannot be reached.
fn resolved(
    storage: &dyn Storage,
    path: &Path,
    known: &HashMap<String, (api::RetiredPass, u64)>,
    name: &str,
) -> (api::RetiredPass, u64) {
    known.get(name).copied().unwrap_or_else(|| {
        let note = storage
            .read(&note_path(path))
            .ok()
            .and_then(|bytes| musli::json::from_slice::<Note>(&bytes).ok());

        (
            note.as_ref().map(|n| n.pass).unwrap_or_default(),
            note.as_ref().map(|n| n.at).unwrap_or(0),
        )
    })
}

/// **The pass one set-aside file was retired under**, resolved the same way
/// [`list`] resolves every entry. Used to tell a recording
/// [`api::RetiredPass::LibraryRemoved`] restores straight back into the
/// library apart from an ordinary retired take, which restores onto a fresh
/// lane instead.
pub(crate) fn pass_of(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    db: Option<&Db>,
) -> api::RetiredPass {
    let known = read_known(db);
    let path = directory(tracks).join(file_name);
    resolved(storage, &path, &known, file_name).0
}

/// Every retirement the database already knows about, by file name. Empty
/// where there is no database, or reading it failed — either way `list`
/// falls back to a sidecar note per file rather than failing outright.
fn read_known(db: Option<&Db>) -> HashMap<String, (api::RetiredPass, u64)> {
    let Some(db) = db else {
        return HashMap::new();
    };

    match tokio::runtime::Handle::current().block_on(db.retired_takes()) {
        Ok(known) => known,
        Err(error) => {
            tracing::warn!(
                ?error,
                "Could not read retirement records from the database"
            );
            HashMap::new()
        }
    }
}

/// **Remove one set-aside take for good**, and the sidecar note beside it, if
/// there was ever one. Its database row, if it has one, is left standing: the
/// desk keeps a permanent record that the take existed and was deleted even
/// once the audio is gone, and [`list`] simply stops finding a file to pair it
/// with.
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

    if path
        .extension()
        .is_some_and(|extension| extension == file::WAV)
    {
        let _ = storage.remove(&path.with_extension(file::PEAKS));
    }
    let _ = storage.remove(&note_path(&path));

    tracing::info!(file = name, "Removed a set-aside recording for good");
    Ok(())
}

/// **Take one back out of the list**, answering the audio it held. The file and
/// everything beside it leave `removed/` - what comes back onto a lane is
/// written afresh under a name of its own, so a restore that fails part way
/// cannot leave the same audio in both places. Its database row, if it had
/// one, goes with it: a take taken back was not deleted after all.
pub(crate) fn take_back(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    db: Option<&Db>,
) -> Result<Vec<u8>> {
    let directory = directory(tracks);

    let bare = Path::new(file_name);

    let Some(name) = bare.file_name().and_then(|name| name.to_str()) else {
        anyhow::bail!("a set-aside take has to be named");
    };

    if name != file_name {
        anyhow::bail!("{file_name} is not the name of a set-aside take");
    }

    let path = directory.join(name);

    let bytes = storage
        .read(&path)
        .with_context(|| anyhow::anyhow!("Reading {}", path.display()))?;

    storage
        .remove(&path)
        .with_context(|| anyhow::anyhow!("Removing {}", path.display()))?;

    if path
        .extension()
        .is_some_and(|extension| extension == file::WAV)
    {
        let _ = storage.remove(&path.with_extension(file::PEAKS));
    }
    let _ = storage.remove(&note_path(&path));

    if let Some(db) = db
        && let Err(error) = tokio::runtime::Handle::current().block_on(db.forget_retired_take(name))
    {
        tracing::warn!(
            ?error,
            file = name,
            "Could not forget a retirement record after taking the take back"
        );
    }

    tracing::info!(file = name, "Took a set-aside recording back");
    Ok(bytes)
}

/// Remove every one of them. Their database rows are untouched, exactly as a
/// single [`remove`] leaves them — see its own doc comment.
pub(crate) fn remove_all(storage: &dyn Storage, tracks: &Path) -> Result<()> {
    for take in list(storage, tracks, None)? {
        remove(storage, tracks, &take.file)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Memory;

    const TRACKS: &str = "/takes";

    /// A database of this test's own, living only in memory.
    fn memory_db() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        format!("file:retired-test-{id}?mode=memory&cache=shared")
    }

    /// **A retirement lands in the database, not beside the file** — and
    /// survives the file itself being removed for good, per the reporter's
    /// decision that a pruned take keeps its row.
    #[tokio::test]
    async fn a_retirement_is_recorded_in_the_database() {
        let db = crate::Db::open(memory_db()).expect("a database");
        let tracks = Path::new(TRACKS);

        let memory = Memory::new();
        memory
            .write(&tracks.join("one.wav"), b"audio")
            .expect("a write");

        let db_for_retire = db.clone();
        let memory = blocking::spawn("test-retire", move || {
            retire(
                &memory,
                tracks,
                &tracks.join("one.wav"),
                api::RetiredPass::AfterRecording,
                Some(&db_for_retire),
            )
            .expect("a retirement");
            memory
        })
        .await
        .expect("the retiring task");

        assert!(
            memory
                .open(&note_path(&directory(tracks).join("one.wav")))
                .is_err(),
            "a retirement the database took does not also get a sidecar note"
        );

        let db_for_list = db.clone();
        let (memory, takes) = blocking::spawn("test-list", move || {
            let takes = list(&memory, tracks, Some(&db_for_list)).expect("a listing");
            (memory, takes)
        })
        .await
        .expect("the listing task");

        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].pass, api::RetiredPass::AfterRecording);

        blocking::spawn("test-remove", move || {
            remove(&memory, tracks, "one.wav").expect("a removal");
        })
        .await
        .expect("the removing task");

        let survived = db.retired_takes().await.expect("a read back");
        assert!(
            survived.contains_key("one.wav"),
            "a pruned take's deletion record must outlive the file"
        );
    }

    #[test]
    fn restoring_or_deleting_retired_midi_preserves_audio_companions() {
        for restore in [false, true] {
            let memory = Memory::new();
            let tracks = Path::new(TRACKS);
            let path = tracks.join("one.lmid");
            memory.write(&path, b"midi marker").unwrap();
            retire(&memory, tracks, &path, api::RetiredPass::Forgotten, None).unwrap();
            let removed = directory(tracks);
            let peaks = removed.join("one.peaks");
            let audio = removed.join("one.wav");
            memory.write(&peaks, b"audio peaks").unwrap();
            memory.write(&audio, b"audio marker").unwrap();
            if restore {
                assert_eq!(
                    take_back(&memory, tracks, "one.lmid", None).unwrap(),
                    b"midi marker"
                );
            } else {
                remove(&memory, tracks, "one.lmid").unwrap();
            }
            assert_eq!(memory.read(&peaks).unwrap(), b"audio peaks");
            assert_eq!(memory.read(&audio).unwrap(), b"audio marker");
            assert!(memory.open(&removed.join("one.lmid")).is_err());
            assert!(memory.open(&note_path(&removed.join("one.lmid"))).is_err());
            let remaining = list(&memory, tracks, None).unwrap();
            assert_eq!(remaining.len(), 1);
            assert_eq!(remaining[0].file, "one.wav");
        }
    }

    /// **The audio survives the pass that used to unlink it**, and what took it
    /// is written down where it can be read afterwards.
    #[test]
    fn a_retired_take_is_kept_and_says_what_took_it() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);
        let path = tracks.join("one.wav");

        memory.write(&path, b"audio").expect("a write");

        retire(&memory, tracks, &path, api::RetiredPass::Startup, None).expect("a retirement");

        assert!(memory.list(tracks).expect("a listing").is_empty());

        let kept = directory(tracks).join("one.wav");
        assert_eq!(memory.read(&kept).expect("the audio"), b"audio");

        let takes = list(&memory, tracks, None).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "one.wav");
        assert_eq!(takes[0].pass, api::RetiredPass::Startup);
        assert_eq!(takes[0].bytes, 5);
    }

    /// **What comes back leaves nothing behind.** A restore hands the audio to
    /// the caller and empties the set-aside copy in the same breath, so the same
    /// recording is never in the list and on a lane at once.
    #[test]
    fn a_take_taken_back_leaves_the_list() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);
        let path = tracks.join("one.wav");

        memory.write(&path, b"audio").expect("a write");

        retire(&memory, tracks, &path, api::RetiredPass::Startup, None).expect("a retirement");

        let bytes = take_back(&memory, tracks, "one.wav", None).expect("the audio back");

        assert_eq!(bytes, b"audio");
        assert!(
            list(&memory, tracks, None).expect("a listing").is_empty(),
            "the take is on a lane and still in the list"
        );

        assert!(
            take_back(&memory, tracks, "one.wav", None).is_err(),
            "a take can be taken back twice"
        );
    }

    /// A restore may only name a take, never a path out of the directory it is
    /// kept in.
    #[test]
    fn a_take_taken_back_cannot_name_a_path() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);

        memory
            .write(&directory(tracks).join("one.wav"), b"audio")
            .expect("a write");

        assert!(take_back(&memory, tracks, "../one.wav", None).is_err());
        assert!(take_back(&memory, tracks, "/etc/passwd", None).is_err());
    }

    /// A take with no note is still a take: the audio is the thing being kept.
    #[test]
    fn a_take_whose_note_is_gone_is_still_listed() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);

        memory
            .write(&directory(tracks).join("orphan.wav"), b"x")
            .expect("a write");

        let takes = list(&memory, tracks, None).expect("a listing");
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

        let takes = list(&memory, tracks, None).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "two.wav");
        assert!(memory.open(&retired.join("one.peaks")).is_err());

        remove_all(&memory, tracks).expect("a removal");
        assert!(list(&memory, tracks, None).expect("a listing").is_empty());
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
