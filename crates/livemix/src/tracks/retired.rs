//! **Takes that have been set aside, and why.**

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use musli::{Decode, Encode};

use crate::Db;
use crate::shared::SharedState;
use crate::storage::Storage;
use crate::tracks::file;

/// The directory, under the tracks directory, that set-aside takes used to be
/// moved into. Nothing is moved there any more -- a take is marked removed and
/// left where it is -- but files an earlier desk moved there are still listed,
/// restored and removed from where they are.
pub(crate) const DIRECTORY: &str = "removed";

/// The extension of the note written beside a retired take.
const NOTE: &str = "removed.json";

/// What is written beside a retired take where there is no database to record
/// it in, and read from there as a fallback: a retirement is recorded in the
/// database (see [`Db::retire_take`]), which survives the take's own file
/// being pruned in a way a sidecar note next to that same file never could.
/// Kept as its own type rather than [`api::RetiredTake`], which carries what a
/// *reader* needs: the size comes off the file and the name comes off the
/// path, so neither is stored where it could disagree with the thing it
/// describes.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Note {
    pass: api::RetiredPass,
    at: u64,
}

/// The retirements the database holds, by file name: the pass that set each
/// take aside and when. Read once by [`known`] and handed to everything that
/// reads or changes the set-aside list.
pub(crate) type Known = HashMap<String, (api::RetiredPass, u64)>;

/// Unix seconds, or zero where the clock cannot be read — which is drawn as
/// unknown rather than as 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

/// Where an earlier desk moved set-aside takes, given the tracks directory.
pub(crate) fn directory(tracks: &Path) -> PathBuf {
    tracks.join(DIRECTORY)
}

/// Whether the database already holds a retirement's row, which is what
/// decides whether the mark also goes beside the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recorded {
    /// The row is in the database, where it outlives the file itself.
    Yes,
    /// It is not: there was no database, or the write failed. The mark goes
    /// beside the file instead, so nothing is lost for want of a database.
    No,
}

/// **Record a retirement in the database**, answering what [`retire`] then
/// marks the file with.
///
/// Awaited before the blocking work for the reason [`known`] gives, and more
/// sharply: this write is itself run on a blocking thread, so a blocking
/// thread waiting on it waits on the pool it is holding a place in.
pub(crate) async fn record(
    db: Option<&Db>,
    tracks: &Path,
    path: &Path,
    pass: api::RetiredPass,
) -> Recorded {
    let (Some(db), Some(name)) = (db, super::tree::relative(tracks, path)) else {
        return Recorded::No;
    };

    match db.retire_take(name.clone(), pass, now()).await {
        Ok(()) => Recorded::Yes,
        Err(error) => {
            tracing::warn!(
                ?error,
                file = name,
                "Could not record a retirement in the database"
            );
            Recorded::No
        }
    }
}

/// **Set one file aside**, by marking it removed and leaving it exactly where
/// it is: why and when go in the database, through [`record`] -- the row
/// [`list`] finds it by -- so getting it back is clearing that mark, and the
/// audio is never touched on the way out.
///
/// `recorded` is [`Recorded::No`] where there was no database to take the row,
/// which is every test but this module's own, or where that write failed:
/// there the mark is instead a sidecar note beside the file. The note carries
/// a time of its own because the two marks are never both written.
pub(crate) fn retire(
    storage: &dyn Storage,
    tracks: &Path,
    path: &Path,
    pass: api::RetiredPass,
    recorded: Recorded,
) -> Result<()> {
    let Some(relative) = super::tree::relative(tracks, path) else {
        return Ok(());
    };

    let name = relative.as_str();

    if recorded == Recorded::No {
        let note = Note { pass, at: now() };

        let encoded = musli::json::to_vec(&note).context("Encoding a retirement note")?;

        storage
            .write(&note_path(path), &encoded)
            .with_context(|| anyhow::anyhow!("Writing the note for {name}"))?;
    }

    tracing::info!(
        file = name,
        ?pass,
        "Marked a recording removed; its audio stays where it is and can be restored in Settings"
    );

    Ok(())
}

/// The note that belongs beside one retired file.
pub(crate) fn note_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{NOTE}"));
    path.with_file_name(name)
}

/// Whether a name is a note rather than something retired.
fn is_note(name: &str) -> bool {
    name.ends_with(&format!(".{NOTE}"))
}

/// Whether a name is a take's audio or notes, rather than a summary or a note.
fn is_take(name: &str) -> bool {
    !is_note(name) && super::is_take_name(name)
}

/// Whether the file at `path`, in the takes folder itself, is marked removed:
/// by a database row, or by a note beside it.
fn marked(storage: &dyn Storage, path: &Path, name: &str, known: &Known) -> bool {
    known.contains_key(name) || storage.exists(&note_path(path))
}

/// **Where the set-aside take `name` is**: in the takes folder, when it is
/// there and marked removed, or in the folder an earlier desk moved them into.
/// `None` for a name that is neither -- which a take still in use always is,
/// so nothing here can reach one.
fn locate(storage: &dyn Storage, tracks: &Path, name: &str, known: &Known) -> Option<PathBuf> {
    let here = super::tree::resolve(tracks, name)?;

    if storage.exists(&here) && marked(storage, &here, name, known) {
        return Some(here);
    }

    if name.contains('/') {
        return None;
    }

    let moved = directory(tracks).join(name);

    storage.exists(&moved).then_some(moved)
}

/// A name from a request, refused unless it is a plain path down from the
/// takes folder.
fn bare(file_name: &str) -> Result<&str> {
    if super::tree::resolve(Path::new("/"), file_name).is_none() {
        anyhow::bail!("{file_name} is not the name of a set-aside take");
    }

    Ok(file_name)
}

/// **Every take that has been set aside**, newest first: those marked removed
/// where they are, and those an earlier desk moved aside. One of the latter
/// with no database row and no sidecar note either — the note was never
/// written, or the write did not survive a crash between the two — is still
/// listed, with its pass and time unknown: the audio is the thing being kept,
/// and losing track of *why* is not a reason to lose track of *that*.
pub(crate) fn list(
    storage: &dyn Storage,
    tracks: &Path,
    known: &Known,
) -> Result<Vec<api::RetiredTake>> {
    let mut here = Vec::new();

    super::tree::walk(
        storage,
        tracks,
        &mut |path, relative| here.push((path.to_owned(), relative)),
        &mut |_, _| {},
    )?;

    let moved = directory(tracks);

    let aside = storage
        .list(&moved)
        .with_context(|| anyhow::anyhow!("Reading {}", moved.display()))?
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_owned();
            Some((path, name))
        });

    let mut seen = HashSet::new();
    let mut takes = Vec::new();

    for ((path, name), in_place) in here
        .into_iter()
        .map(|entry| (entry, true))
        .chain(aside.map(|entry| (entry, false)))
    {
        let name = name.as_str();

        if !is_take(super::tree::file_name_of(name))
            || (in_place && !marked(storage, &path, name, known))
        {
            continue;
        }

        if !seen.insert(name.to_owned()) {
            continue;
        }

        let (pass, at) = resolved(storage, &path, known, name);

        let bytes = size(storage, &path);

        takes.push(api::RetiredTake {
            file: name.to_owned(),
            recording_id: None,
            path: path.display().to_string(),
            pass,
            at,
            bytes: bytes.unwrap_or(0),
            missing: false,
        });
    }

    takes.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.file.cmp(&b.file)));

    Ok(takes)
}

/// One recording taken out of the Library: read from the desk by
/// [`removed_rows`] and handed to what runs on a blocking thread.
pub(crate) struct RemovedRow {
    pub(crate) recording_id: api::RecordingId,
    pub(crate) file: String,
    /// When it was taken out, in Unix seconds.
    pub(crate) at: u64,
    /// Whether a recording outside Trash still plays the same file.
    pub(crate) in_use: bool,
}

pub(crate) type Removed = Vec<RemovedRow>;

impl RemovedRow {
    /// Whether this row names the Trash file `name`, which for a take an
    /// earlier desk moved aside is its bare file name.
    fn names(&self, name: &str) -> bool {
        self.file == name || (!name.contains('/') && super::tree::file_name_of(&self.file) == name)
    }
}

/// **Every recording marked removed**, and when it last was.
pub(crate) fn removed_rows(shared: &SharedState<'_>) -> Removed {
    let recordings = shared.recordings().lock();
    let in_use = recordings
        .values()
        .filter(|r| !r.removed)
        .map(|r| r.file.as_str())
        .collect::<HashSet<_>>();

    recordings
        .values()
        .filter(|r| r.removed && !r.file.is_empty())
        .map(|r| {
            let at = r
                .history
                .iter()
                .filter(|entry| {
                    entry.action == api::RecordingHistoryAction::Retired
                        && entry.outcome == api::RecordingHistoryOutcome::Succeeded
                })
                .map(|entry| entry.at / 1000)
                .max()
                .unwrap_or(0);

            RemovedRow {
                recording_id: r.id,
                file: r.file.clone(),
                at,
                in_use: in_use.contains(r.file.as_str()),
            }
        })
        .collect()
}

/// **Removed recordings whose audio was already gone when they were taken
/// out**: nothing was set aside, so [`list`] finds no file for them, yet
/// they are in Trash all the same and are listed from their rows. One whose
/// retirement is recorded, in the database or beside the file, is not: that
/// is a take already deleted for good whose row something still names.
fn without_audio(
    storage: &dyn Storage,
    tracks: &Path,
    known: &Known,
    removed: &[RemovedRow],
) -> Vec<api::RetiredTake> {
    removed
        .iter()
        .filter(|row| !row.in_use)
        .filter_map(|row| {
            let name = &row.file;
            let here = super::tree::resolve(tracks, name)?;

            let kept = storage.exists(&here)
                || storage.exists(&directory(tracks).join(super::tree::file_name_of(name)))
                || marked(storage, &here, name, known);

            (!kept).then(|| api::RetiredTake {
                file: name.clone(),
                recording_id: Some(row.recording_id),
                path: here.display().to_string(),
                pass: api::RetiredPass::LibraryRemoved,
                at: row.at,
                bytes: 0,
                missing: true,
            })
        })
        .collect()
}

/// **Everything in Trash**, newest first, one entry per removed recording:
/// every take [`list`] finds (an entry for each removed recording naming it,
/// or one with no recording), every removed recording whose audio was
/// already gone, and every removed recording whose file another recording
/// still plays, which is never set aside.
pub(crate) fn trash(
    storage: &dyn Storage,
    tracks: &Path,
    known: &Known,
    removed: &[RemovedRow],
) -> Result<Vec<api::RetiredTake>> {
    let found = list(storage, tracks, known)?;
    let listed = found
        .iter()
        .map(|take| take.file.clone())
        .collect::<HashSet<_>>();

    let mut takes = Vec::new();

    for take in found {
        let mut naming = removed
            .iter()
            .filter(|row| row.names(&take.file))
            .peekable();

        if naming.peek().is_none() {
            takes.push(take);
            continue;
        }

        for row in naming {
            takes.push(api::RetiredTake {
                recording_id: Some(row.recording_id),
                ..take.clone()
            });
        }
    }

    takes.extend(
        without_audio(storage, tracks, known, removed)
            .into_iter()
            .filter(|take| !listed.contains(&take.file)),
    );

    for row in removed {
        if !row.in_use || listed.contains(&row.file) {
            continue;
        }

        let Some(path) = super::tree::resolve(tracks, &row.file) else {
            continue;
        };

        takes.push(api::RetiredTake {
            file: row.file.clone(),
            recording_id: Some(row.recording_id),
            path: path.display().to_string(),
            pass: api::RetiredPass::LibraryRemoved,
            at: row.at,
            bytes: size(storage, &path).unwrap_or(0),
            missing: !storage.exists(&path),
        });
    }

    takes.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.recording_id.cmp(&b.recording_id))
    });
    Ok(takes)
}

/// Whether `file_name` names a take set aside on the disk, in the takes
/// folder or the one an earlier desk moved them into.
pub(crate) fn is_set_aside(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    known: &Known,
) -> bool {
    bare(file_name).is_ok() && locate(storage, tracks, file_name, known).is_some()
}

/// How long the file at `path` is, from its end rather than its contents:
/// a set-aside take can be gigabytes, and the list is read on every look.
fn size(storage: &dyn Storage, path: &Path) -> std::io::Result<u64> {
    use std::io::{Seek, SeekFrom};

    storage.open(path)?.seek(SeekFrom::End(0))
}

/// One entry's pass and retirement time, resolved the database's own way
/// first and a sidecar note beside `path` otherwise — the fallback [`list`]
/// and [`pass_of`] both need for a file the database never recorded, or
/// cannot be reached.
fn resolved(
    storage: &dyn Storage,
    path: &Path,
    known: &Known,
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

/// Resolve a file's retirement pass as [`list`] does, including the
/// LibraryRemoved marker used when restoring an existing identity.
pub(crate) fn pass_of(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    known: &Known,
) -> api::RetiredPass {
    let path = locate(storage, tracks, file_name, known)
        .unwrap_or_else(|| directory(tracks).join(file_name));
    resolved(storage, &path, known, file_name).0
}

/// **Every retirement the database already knows about**, by file name, read
/// before any of the reading below is entered. Empty where there is no
/// database, or reading it failed — either way [`list`] falls back to a
/// sidecar note per file rather than failing outright.
///
/// This is awaited by the caller rather than read where it is wanted, because
/// everything that wants it runs on a blocking thread: a desk that read it
/// down there held every one of the 512 of them inside one `block_on` and
/// stopped answering at all.
pub(crate) async fn known(db: Option<&Db>) -> Known {
    let Some(db) = db else {
        return Known::new();
    };

    match db.retired_takes().await {
        Ok(known) => known,
        Err(error) => {
            tracing::warn!(
                ?error,
                "Could not read retirement records from the database"
            );
            Known::new()
        }
    }
}

/// Delete one set-aside file at `path` and its removed note.
fn delete(storage: &dyn Storage, path: &Path) -> Result<()> {
    storage
        .remove(path)
        .with_context(|| anyhow::anyhow!("Removing {}", path.display()))?;

    let _ = storage.remove(&note_path(path));
    Ok(())
}

/// **Remove one set-aside take for good**, wherever it is kept, and the
/// sidecar note beside it, if there was ever one. Its database row, if it has
/// one, is left standing: the desk keeps a permanent record that the take
/// existed and was deleted even once the audio is gone, and [`list`] simply
/// stops finding a file to pair it with.
pub(crate) fn remove(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    known: &Known,
) -> Result<()> {
    let name = bare(file_name)?;

    let Some(path) = locate(storage, tracks, name, known) else {
        anyhow::bail!("{name} is not a set-aside take");
    };

    delete(storage, &path)?;

    tracing::info!(file = name, "Removed a set-aside recording for good");
    Ok(())
}

/// **Clear the mark on a take set aside where it is**, answering whether
/// there was one: the file never moved, so this is the whole of bringing it
/// back. A take an earlier desk moved aside is not touched, and answers
/// `false`; [`take_back_with`] is how that one comes back.
///
/// The sidecar note is the only half of the mark this clears. Answering
/// `true` leaves the database's own row standing, and the caller owes it a
/// [`forget`]: the row alone keeps the take listed.
pub(crate) fn unmark(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    known: &Known,
) -> Result<bool> {
    let name = bare(file_name)?;

    let Some(here) = super::tree::resolve(tracks, name) else {
        return Ok(false);
    };

    if locate(storage, tracks, name, known).as_deref() != Some(here.as_path()) {
        return Ok(false);
    }

    let _ = storage.remove(&note_path(&here));

    tracing::info!(file = name, "Cleared the removed mark on a recording");
    Ok(true)
}

/// Forget a retirement after successful unmarking or import. Run outside the
/// blocking worker, as with [`known`].
pub(crate) async fn forget(db: Option<&Db>, name: &str) {
    if let Some(db) = db
        && let Err(error) = db.forget_retired_take(name).await
    {
        tracing::warn!(
            ?error,
            file = name,
            "Could not forget a retirement record after taking the take back"
        );
    }
}

/// Import a retired file before removing its original copy and retirement mark.
/// The caller cleans any new output if importing or removal fails.
pub(crate) fn take_back_with<T>(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    known: &Known,
    import: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    let name = bare(file_name)?;

    let Some(path) = locate(storage, tracks, name, known) else {
        anyhow::bail!("{name} is not a set-aside take");
    };

    let bytes = storage
        .read(&path)
        .with_context(|| anyhow::anyhow!("Reading {}", path.display()))?;

    let imported = import(&bytes)?;
    delete(storage, &path)?;

    tracing::info!(file = name, "Took a set-aside recording back");
    Ok(imported)
}

#[cfg(test)]
fn take_back(
    storage: &dyn Storage,
    tracks: &Path,
    file_name: &str,
    known: &Known,
) -> Result<Vec<u8>> {
    take_back_with(
        storage,
        tracks,
        file_name,
        known,
        |bytes| Ok(bytes.to_vec()),
    )
}

/// Remove every one of them, answering the names removed. Their database
/// rows are untouched, exactly as a single [`remove`] leaves them — see its
/// own doc comment.
#[cfg(test)]
fn remove_all(storage: &dyn Storage, tracks: &Path, known: &Known) -> Result<Vec<String>> {
    let mut removed = Vec::new();

    for take in list(storage, tracks, known)? {
        remove(storage, tracks, &take.file, known)?;
        removed.push(take.file);
    }

    Ok(removed)
}

/// **Delete set-aside files for good, and forget the recordings they were
/// the audio of** — `file` names one, `None` every one of them. A recording
/// whose file is also still in the takes folder keeps its row, and so does
/// one a take, an undo step or a saved project still names; see
/// [`SharedState::forget_recordings`]. A file a recording outside Trash
/// still plays is not deleted; only the removed recordings naming it are
/// forgotten.
pub(crate) async fn remove_for_good(
    shared: &SharedState<'_>,
    file: Option<String>,
) -> Result<Vec<api::RecordingId>> {
    let _working = shared.library_work().lock().await;
    remove_for_good_locked(shared, file).await
}

/// Caller owns the library file gate for the entire delete operation.
pub(crate) async fn remove_for_good_locked(
    shared: &SharedState<'_>,
    file: Option<String>,
) -> Result<Vec<api::RecordingId>> {
    let files = shared.track_files();
    let db = shared.db();
    let known = known(db.as_ref()).await;
    let removed = removed_rows(shared);
    let recordings = shared
        .recordings()
        .lock()
        .values()
        .map(|r| (r.id, r.file.clone()))
        .collect::<Vec<_>>();
    let in_use = removed
        .iter()
        .filter(|row| row.in_use)
        .map(|row| row.file.clone())
        .collect::<HashSet<_>>();

    let tracks = files.directory().to_owned();

    let (gone, without, released) = blocking::spawn(
        "remove-retired-takes",
        move || -> Result<(HashSet<String>, Vec<String>, HashSet<String>)> {
            let directory = files.directory();
            let storage = files.storage();
            let names = match file {
                Some(file) => vec![file],
                None => {
                    let mut seen = HashSet::new();
                    trash(storage, directory, &known, &removed)?
                        .into_iter()
                        .map(|take| take.file)
                        .filter(|file| seen.insert(file.clone()))
                        .collect()
                }
            };
            let without_audio = without_audio(storage, directory, &known, &removed)
                .into_iter()
                .map(|take| take.file)
                .collect::<HashSet<_>>();
            let mut gone = HashSet::new();
            let mut without = Vec::new();
            let mut released = HashSet::new();
            for name in names {
                if in_use.contains(&name) {
                    released.insert(name);
                    continue;
                }

                let name = bare(&name)?;
                let Some(path) = locate(storage, directory, name, &known) else {
                    if !without_audio.contains(name) {
                        anyhow::bail!("{name} is not a set-aside take");
                    }

                    for (id, _) in recordings.iter().filter(|(_, file)| file == name) {
                        files.remove_peaks(*id)?;
                    }

                    gone.insert(name.to_owned());
                    without.push(name.to_owned());
                    continue;
                };
                let current = directory.join(name);
                if path == current || !storage.exists(&current) {
                    let mut ids = recordings
                        .iter()
                        .filter(|(_, file)| file == name)
                        .map(|(id, _)| *id)
                        .collect::<Vec<_>>();
                    if ids.is_empty()
                        && let Some(id) = file::stem_recording_id(super::tree::stem_of(
                            super::tree::file_name_of(name),
                        ))
                        && !recordings.iter().any(|(held, _)| *held == id)
                    {
                        ids.push(id);
                    }
                    for id in ids {
                        files.remove_peaks(id)?;
                    }
                }
                remove(storage, directory, name, &known)?;
                if !storage.exists(&current) {
                    gone.insert(name.to_owned());
                }
            }
            Ok((gone, without, released))
        },
    )
    .await??;

    // A file another recording still plays stays on the disk: only the
    // removed recordings naming it go.
    let mut forgotten = shared.forget_recordings(|r| r.removed && released.contains(&r.file));

    for &id in &forgotten {
        if let Err(error) = shared.track_files().remove_peaks(id) {
            tracing::warn!(
                ?error,
                ?id,
                "Removing a deleted recording's waveform summary"
            );
        }
    }

    forgotten.extend(shared.forget_recordings(|r| gone.contains(&r.file)));

    // A row something still names outlives the delete; recording its
    // retirement keeps it from being listed in Trash again, as the row left
    // behind by a deleted file is.
    for name in without {
        let kept = shared.recordings().lock().values().any(|r| r.file == name);

        if kept {
            record(
                db.as_ref(),
                &tracks,
                &tracks.join(&name),
                api::RetiredPass::LibraryRemoved,
            )
            .await;
        }
    }

    Ok(forgotten)
}

/// **Forget recordings left behind by earlier desks**: removed from the
/// Library, with a file in neither the takes folder nor the set-aside one,
/// not in Trash, and named by nothing. One removed while its audio was
/// already gone is in Trash until it is emptied or deleted from there, so it
/// is kept. Nothing is forgotten while both folders list empty, since that
/// cannot be told apart from a takes folder on a disk that is not there.
pub(crate) async fn forget_leftovers(shared: &SharedState<'_>) -> Result<Vec<api::RecordingId>> {
    let files = shared.track_files();

    if files.is_unset() {
        return Ok(Vec::new());
    }

    let tracks = files.directory().to_owned();
    let storage = files.storage.clone();
    let known = known(shared.db().as_ref()).await;
    let in_trash = removed_rows(shared);

    let removed = shared
        .recordings()
        .lock()
        .values()
        .filter(|r| r.removed)
        .map(|r| r.file.clone())
        .collect::<Vec<_>>();

    let kept = blocking::spawn("forget-leftover-recordings", move || -> Result<_> {
        let mut any = false;

        super::tree::walk(&*storage, &tracks, &mut |_, _| any = true, &mut |_, _| {})?;

        any |= !storage
            .list(&directory(&tracks))
            .with_context(|| anyhow::anyhow!("Reading {}", tracks.display()))?
            .is_empty();

        if !any {
            return Ok(None);
        }

        let mut kept = removed
            .into_iter()
            .filter(|file| {
                super::tree::resolve(&tracks, file).is_some_and(|path| storage.exists(&path))
                    || storage.exists(&directory(&tracks).join(super::tree::file_name_of(file)))
            })
            .collect::<HashSet<_>>();

        kept.extend(
            without_audio(&*storage, &tracks, &known, &in_trash)
                .into_iter()
                .map(|take| take.file),
        );

        Ok(Some(kept))
    })
    .await??;

    let Some(kept) = kept else {
        return Ok(Vec::new());
    };

    Ok(shared.forget_recordings(|r| r.removed && !kept.contains(&r.file)))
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

        let recorded = record(
            Some(&db),
            tracks,
            &tracks.join("one.wav"),
            api::RetiredPass::AfterRecording,
        )
        .await;

        let memory = blocking::spawn("test-retire", move || {
            retire(
                &memory,
                tracks,
                &tracks.join("one.wav"),
                api::RetiredPass::AfterRecording,
                recorded,
            )
            .expect("a retirement");
            memory
        })
        .await
        .expect("the retiring task");

        assert!(
            memory.open(&note_path(&tracks.join("one.wav"))).is_err(),
            "a retirement the database took does not also get a sidecar note"
        );

        let listing = known(Some(&db)).await;
        let (memory, takes) = blocking::spawn("test-list", move || {
            let takes = list(&memory, tracks, &listing).expect("a listing");
            (memory, takes)
        })
        .await
        .expect("the listing task");

        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].pass, api::RetiredPass::AfterRecording);
        assert_eq!(takes[0].path, "/takes/one.wav");

        let removing = known(Some(&db)).await;
        let memory = blocking::spawn("test-remove", move || {
            remove(&memory, tracks, "one.wav", &removing).expect("a removal");
            memory
        })
        .await
        .expect("the removing task");

        assert!(memory.open(&tracks.join("one.wav")).is_err());

        let survived = db.retired_takes().await.expect("a read back");
        assert!(
            survived.contains_key("one.wav"),
            "a pruned take's deletion record must outlive the file"
        );
    }

    /// **Restoring a take removed where it is clears the mark and nothing
    /// else**: the file is where it always was, and no longer listed.
    #[tokio::test]
    async fn restoring_a_take_removed_in_place_only_clears_its_mark() {
        let db = crate::Db::open(memory_db()).expect("a database");
        let tracks = Path::new(TRACKS);

        let memory = Memory::new();
        memory
            .write(&tracks.join("one.wav"), b"audio")
            .expect("a write");

        let recorded = record(
            Some(&db),
            tracks,
            &tracks.join("one.wav"),
            api::RetiredPass::LibraryRemoved,
        )
        .await;

        let memory = blocking::spawn("test-retire", move || {
            retire(
                &memory,
                tracks,
                &tracks.join("one.wav"),
                api::RetiredPass::LibraryRemoved,
                recorded,
            )
            .expect("a retirement");
            memory
        })
        .await
        .expect("the retiring task");

        let unmarking = known(Some(&db)).await;
        let (memory, unmarked) = blocking::spawn("test-unmark", move || {
            let unmarked = unmark(&memory, tracks, "one.wav", &unmarking).expect("an unmark");
            (memory, unmarked)
        })
        .await
        .expect("the unmarking task");

        assert!(unmarked);

        forget(Some(&db), "one.wav").await;

        let listing = known(Some(&db)).await;
        let (memory, takes) = blocking::spawn("test-list", move || {
            let takes = list(&memory, tracks, &listing).expect("a listing");
            (memory, takes)
        })
        .await
        .expect("the listing task");

        assert!(takes.is_empty(), "restored, so no longer listed");
        assert_eq!(memory.read(&tracks.join("one.wav")).unwrap(), b"audio");
    }

    #[test]
    fn restoring_or_deleting_retired_midi_preserves_audio_companions() {
        for restore in [false, true] {
            let memory = Memory::new();
            let tracks = Path::new(TRACKS);
            let path = tracks.join("one.lmid");
            memory.write(&path, b"midi marker").unwrap();
            retire(
                &memory,
                tracks,
                &path,
                api::RetiredPass::Forgotten,
                Recorded::No,
            )
            .unwrap();
            let peaks = crate::testing::peaks_path(api::RecordingId::new(1));
            let audio = tracks.join("one.wav");
            memory.write(&peaks, b"audio peaks").unwrap();
            memory.write(&audio, b"audio marker").unwrap();
            if restore {
                assert_eq!(
                    take_back(&memory, tracks, "one.lmid", &Known::new()).unwrap(),
                    b"midi marker"
                );
            } else {
                remove(&memory, tracks, "one.lmid", &Known::new()).unwrap();
            }
            assert_eq!(memory.read(&peaks).unwrap(), b"audio peaks");
            assert_eq!(memory.read(&audio).unwrap(), b"audio marker");
            assert!(memory.open(&path).is_err());
            assert!(memory.open(&note_path(&path)).is_err());
            assert!(list(&memory, tracks, &Known::new()).unwrap().is_empty());
        }
    }

    /// **A retired take stays exactly where it was**, and what took it is
    /// written down where it can be read afterwards. Nothing is moved into the
    /// folder earlier desks set takes aside in.
    #[test]
    fn a_retired_take_is_kept_where_it_is_and_says_what_took_it() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);
        let path = tracks.join("one.wav");

        memory.write(&path, b"audio").expect("a write");

        retire(
            &memory,
            tracks,
            &path,
            api::RetiredPass::Startup,
            Recorded::No,
        )
        .expect("a retirement");

        assert_eq!(memory.read(&path).expect("the audio"), b"audio");
        assert!(
            memory
                .list(&directory(tracks))
                .expect("a listing")
                .is_empty(),
            "nothing is moved aside any more"
        );

        let takes = list(&memory, tracks, &Known::new()).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "one.wav");
        assert_eq!(takes[0].path, "/takes/one.wav");
        assert_eq!(takes[0].pass, api::RetiredPass::Startup);
        assert_eq!(takes[0].bytes, 5);
    }

    /// **A take nobody set aside is not in reach**: it is not listed, and
    /// neither removing nor taking it back by name touches it.
    #[test]
    fn a_take_in_use_cannot_be_reached_by_name() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);
        let path = tracks.join("live.wav");

        memory.write(&path, b"audio").expect("a write");

        assert!(
            list(&memory, tracks, &Known::new())
                .expect("a listing")
                .is_empty()
        );
        assert!(remove(&memory, tracks, "live.wav", &Known::new()).is_err());
        assert!(take_back(&memory, tracks, "live.wav", &Known::new()).is_err());
        assert!(!unmark(&memory, tracks, "live.wav", &Known::new()).expect("an answer"));
        assert_eq!(memory.read(&path).expect("the audio"), b"audio");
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

        retire(
            &memory,
            tracks,
            &path,
            api::RetiredPass::Startup,
            Recorded::No,
        )
        .expect("a retirement");

        let bytes = take_back(&memory, tracks, "one.wav", &Known::new()).expect("the audio back");

        assert_eq!(bytes, b"audio");
        assert!(
            list(&memory, tracks, &Known::new())
                .expect("a listing")
                .is_empty(),
            "the take is on a lane and still in the list"
        );

        assert!(
            take_back(&memory, tracks, "one.wav", &Known::new()).is_err(),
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

        assert!(take_back(&memory, tracks, "../one.wav", &Known::new()).is_err());
        assert!(take_back(&memory, tracks, "/etc/passwd", &Known::new()).is_err());
    }

    /// **A take an earlier desk moved aside is still a take**, listed where
    /// it is, with no note: the audio is the thing being kept. Restoring it
    /// in place is not how it comes back, so that answers no.
    #[test]
    fn a_take_moved_aside_by_an_earlier_desk_is_still_listed() {
        let memory = Memory::new();
        let tracks = Path::new(TRACKS);

        memory
            .write(&directory(tracks).join("orphan.wav"), b"x")
            .expect("a write");

        let takes = list(&memory, tracks, &Known::new()).expect("a listing");
        assert_eq!(takes.len(), 1);
        assert_eq!(takes[0].file, "orphan.wav");
        assert_eq!(takes[0].path, "/takes/removed/orphan.wav");
        assert_eq!(takes[0].at, 0);

        assert!(!unmark(&memory, tracks, "orphan.wav", &Known::new()).expect("an answer"));

        assert_eq!(
            take_back(&memory, tracks, "orphan.wav", &Known::new()).expect("the audio"),
            b"x"
        );
        assert!(
            list(&memory, tracks, &Known::new())
                .expect("a listing")
                .is_empty()
        );
    }

    /// Removing one takes its removed note with it, and leaves the rest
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
            .write(&tracks.join("three.wav"), b"x")
            .expect("a write");
        retire(
            &memory,
            tracks,
            &tracks.join("three.wav"),
            api::RetiredPass::LibraryRemoved,
            Recorded::No,
        )
        .expect("a retirement");

        remove(&memory, tracks, "one.wav", &Known::new()).expect("a removal");

        let takes = list(&memory, tracks, &Known::new()).expect("a listing");
        assert_eq!(takes.len(), 2);

        remove_all(&memory, tracks, &Known::new()).expect("a removal");
        assert!(
            list(&memory, tracks, &Known::new())
                .expect("a listing")
                .is_empty()
        );
        assert!(memory.open(&tracks.join("three.wav")).is_err());
        assert!(
            memory.list(tracks).expect("a listing").is_empty(),
            "nothing of the removed take is left beside the others"
        );
    }

    /// **A leftover row goes on startup only when its audio is gone from both
    /// folders**, it was removed from the Library, it is not in Trash, and
    /// nothing names it. Two empty folders forget nothing, since they look the
    /// same as a takes folder on a disk that is not there.
    #[tokio::test]
    async fn only_removed_rows_whose_audio_is_gone_are_forgotten_on_startup() {
        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();
        let tracks = Path::new(TRACKS);
        state.set_tracks_directory(tracks.to_path_buf());

        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 5,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let row = |removed: bool| {
            let id = api::RecordingId::random();
            state.add_library_recording(id, &imported, 1);
            state.set_recording_removed(id, removed);
            id
        };
        let name = |id| crate::tracks::recording_file(id, api::Signal::Audio);

        let gone = row(true);
        let set_aside = row(true);
        let in_takes = row(true);
        let listed = row(false);

        let on_lane = api::RecordingId::random();
        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");
        state
            .import_recording(on_lane, track_id, 0, &imported, 1)
            .expect("a take");
        state.set_recording_removed(on_lane, true);

        assert!(
            forget_leftovers(&state).await.expect("a pass").is_empty(),
            "two empty folders forget nothing"
        );

        memory
            .write(&note_path(&tracks.join(name(gone))), b"")
            .expect("a retirement beside where its audio was");
        memory
            .write(
                &directory(tracks).join(super::super::tree::file_name_of(&name(set_aside))),
                b"x",
            )
            .expect("a write");
        memory
            .write(&tracks.join(name(in_takes)), b"x")
            .expect("a write");

        let forgotten = forget_leftovers(&state).await.expect("a pass");
        assert_eq!(forgotten, [gone]);

        for kept in [set_aside, in_takes, listed, on_lane] {
            assert!(state.recording(kept).is_some());
        }
        assert!(state.recording(gone).is_none());
    }

    /// A desk with a database whose takes folder holds one unrelated take, so
    /// [`forget_leftovers`] has a disk to look at, and a way to add recordings
    /// removed from the Library whose audio was never there.
    fn desk_with_a_disk() -> (crate::shared::Shared, std::sync::Arc<Memory>) {
        let config = crate::config::Config::new();
        let memory = std::sync::Arc::new(Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).expect("a desk");
        shared.set_db(crate::Db::open(memory_db()).expect("a database"));
        let tracks = Path::new(TRACKS);
        shared.shared().set_tracks_directory(tracks.to_path_buf());
        memory
            .write(&tracks.join("other.wav"), b"x")
            .expect("a write");
        (shared, memory)
    }

    const IMPORTED: crate::tracks::import::Imported = crate::tracks::import::Imported {
        rate: 48_000,
        channels: 1,
        format: api::SampleFormat::Float32,
        frames: 5,
        signal: api::Signal::Audio,
        container: crate::tracks::file::Container::Wav,
    };

    fn removed_without_audio(state: &SharedState<'_>) -> api::RecordingId {
        let id = api::RecordingId::random();
        state.add_library_recording(id, &IMPORTED, 1);
        state.set_recording_removed(id, true);
        id
    }

    async fn in_trash(state: &SharedState<'_>, memory: &Memory) -> Vec<api::RetiredTake> {
        let known = known(state.db().as_ref()).await;
        trash(memory, Path::new(TRACKS), &known, &removed_rows(state)).expect("a listing")
    }

    /// **A recording removed while its audio was already gone stays in Trash
    /// across a restart**, marked as missing its audio. It is not a leftover
    /// of an earlier desk: nothing recorded its retirement, and Trash lists
    /// it until it is emptied or deleted from there.
    #[tokio::test]
    async fn a_trash_entry_without_audio_survives_a_restart() {
        let (shared, memory) = desk_with_a_disk();
        let state = shared.shared();
        let id = removed_without_audio(&state);
        let file = state.recording(id).expect("a row").file;

        assert!(
            forget_leftovers(&state).await.expect("a pass").is_empty(),
            "nothing is forgotten"
        );
        assert!(state.recording(id).is_some());

        let listed = in_trash(&state, &memory).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].file, file);
        assert!(listed[0].missing, "Trash says its audio is missing");
    }

    /// **Emptying Trash or deleting from it still removes a recording that
    /// had no audio**, and a restart does not bring it back. One a take still
    /// names keeps its row with its retirement recorded, and once nothing
    /// names such a row any more, a restart forgets it.
    #[tokio::test]
    async fn a_trash_entry_without_audio_goes_when_deleted_or_emptied() {
        let (shared, memory) = desk_with_a_disk();
        let state = shared.shared();

        let deleted = removed_without_audio(&state);
        let emptied = removed_without_audio(&state);
        let named = api::RecordingId::random();
        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");
        state
            .import_recording(named, track_id, 0, &IMPORTED, 1)
            .expect("a take");
        state.set_recording_removed(named, true);
        let left = removed_without_audio(&state);
        let left_file = state.recording(left).expect("a row").file;

        record(
            state.db().as_ref(),
            Path::new(TRACKS),
            &Path::new(TRACKS).join(&left_file),
            api::RetiredPass::LibraryRemoved,
        )
        .await;

        assert_eq!(in_trash(&state, &memory).await.len(), 3);

        let file = state.recording(deleted).expect("a row").file;
        remove_for_good(&state, Some(file)).await.expect("a delete");
        assert!(state.recording(deleted).is_none());

        remove_for_good(&state, None).await.expect("an empty");
        assert!(state.recording(emptied).is_none());
        assert!(state.recording(named).is_some(), "the take still names it");

        assert_eq!(forget_leftovers(&state).await.expect("a pass"), [left]);
        assert!(state.recording(named).is_some());
        assert!(
            in_trash(&state, &memory).await.is_empty(),
            "nothing comes back to Trash"
        );
    }

    /// **More readers at once than the blocking pool has threads still all
    /// answer.** Reading the set-aside list runs on a blocking thread, and the
    /// retirement rows it wants are read on a blocking thread too. While the
    /// reader waited for those rows from inside its own blocking task, the two
    /// needed one more thread than they were ever going to get: with readers
    /// enough to take every thread in the pool, none of them could be given
    /// the one it was waiting for, and the desk stopped answering at all.
    ///
    /// Eight readers against a pool of two, so the shape deadlocks rather than
    /// queues if it ever comes back.
    #[test]
    fn readers_outnumbering_the_blocking_pool_still_answer() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");

        runtime.block_on(async {
            let db = crate::Db::open(memory_db()).expect("a database");
            let tracks = Path::new(TRACKS);
            let memory = std::sync::Arc::new(Memory::new());

            memory
                .write(&tracks.join("one.wav"), b"audio")
                .expect("a write");

            let recorded = record(
                Some(&db),
                tracks,
                &tracks.join("one.wav"),
                api::RetiredPass::Startup,
            )
            .await;

            {
                let memory = memory.clone();

                blocking::spawn("test-retire", move || {
                    retire(
                        &*memory,
                        tracks,
                        &tracks.join("one.wav"),
                        api::RetiredPass::Startup,
                        recorded,
                    )
                })
                .await
                .expect("the retiring task")
                .expect("a retirement");
            }

            let readers = (0..8)
                .map(|_| {
                    let db = db.clone();
                    let memory = memory.clone();

                    tokio::spawn(async move {
                        let known = known(Some(&db)).await;

                        blocking::spawn("test-list", move || list(&*memory, tracks, &known))
                            .await
                            .expect("the listing task")
                            .expect("a listing")
                    })
                })
                .collect::<Vec<_>>();

            for reader in readers {
                let takes = tokio::time::timeout(std::time::Duration::from_secs(30), reader)
                    .await
                    .expect("a reader never came back: the blocking pool is waiting on itself")
                    .expect("the reading task");

                assert_eq!(takes.len(), 1);
            }
        });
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

        assert!(remove(&memory, tracks, "../kept.wav", &Known::new()).is_err());
        assert!(memory.open(&tracks.join("kept.wav")).is_ok());
    }
}
