//! **Moving recordings into the identifier layout**, at startup. Each file a
//! recording row names that is not yet at [`super::recording_file`] is moved
//! there, and the name and folder its old path gave it stay behind as the
//! row's own. Afterwards only the one layout exists.
//!
//! It is run on every start and is idempotent: a row already in place costs
//! nothing, and one whose file already moved while its row did not -- a start
//! stopped halfway -- has only its row finished. A file no row can be matched
//! with is left where it is, with a log line.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::db::{FileMove, MoveFailure};
use crate::shared::{Shared, SharedState};
use crate::storage::Storage;

use super::{retired, tree};

/// The ending of the waveform summary earlier desks wrote beside a take,
/// before summaries were kept by identifier in the application's data. Only
/// the one beside a file being moved is removed.
const STALE_SUMMARY: &str = "peaks";

/// The one-off part: the takes folder's directories becoming Library folders,
/// and what is left over being said.
const FOLDERS: &str = "library-folders-from-disk";

/// **Move every recording into the identifier layout**, waiting for it to be
/// done before anything reads or writes a take.
pub(crate) async fn at_startup(shared: &Shared) {
    let db = shared.shared().db();

    let folders = match &db {
        Some(db) => match db.is_done(FOLDERS).await {
            Ok(done) => !done,
            Err(error) => {
                tracing::warn!(?error, "Could not tell whether Library folders were read");
                false
            }
        },
        None => true,
    };

    let known = retired::known(db.as_ref()).await;
    let moving = shared.clone();

    let work = shared.shared().library_work();

    let ran = work
        .run("flat-recordings", move || {
            run(&moving.shared(), folders, &known)
        })
        .await;

    match ran {
        Ok(true) if folders => {
            if let Some(db) = db
                && let Err(error) = db.set_done(FOLDERS).await
            {
                tracing::warn!(
                    ?error,
                    "Could not write down that Library folders were read"
                );
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(?error, "Moving recordings into the identifier layout"),
    }
}

/// Move every recording into place, answering whether the takes folder was
/// there to do it in. With `folders`, which is the first complete run, its
/// directories also become Library folders, and what is left in them and
/// every recording whose file is missing are said.
pub(crate) fn run(state: &SharedState<'_>, folders: bool, known: &retired::Known) -> bool {
    let files = state.track_files();

    if files.is_unset() {
        return false;
    }

    let storage = files.storage();
    let tracks = files.directory();

    // A file several recordings share stays where it is: it can be in place
    // for one of them only.
    let rows = {
        let recordings = state.recordings().lock();
        let mut naming = std::collections::HashMap::<&str, usize>::new();

        for r in recordings.values() {
            *naming.entry(r.file.as_str()).or_default() += 1;
        }

        recordings
            .values()
            .filter(|r| {
                !r.file.is_empty()
                    && naming.get(r.file.as_str()) == Some(&1)
                    && r.file != super::canonical_file(r.id, r.signal, &r.file)
            })
            .map(|r| (r.id, r.signal, r.file.clone(), r.removed))
            .collect::<Vec<_>>()
    };

    if !storage.is_dir(tracks) {
        if !rows.is_empty() {
            tracing::warn!(
                tracks = %tracks.display(),
                count = rows.len(),
                "The takes folder is not there; its recordings are moved once it is"
            );
        }

        return false;
    }

    if folders {
        read_folders(state, storage, tracks);
    }

    let mut emptied = Vec::new();

    for (id, signal, old, removed) in rows {
        let target = super::canonical_file(id, signal, &old);

        let row = FileMove {
            id,
            file: target.clone(),
            folder: tree::folder_of(&old).to_owned(),
            name: tree::stem_of(tree::file_name_of(&old)).to_owned(),
        };

        match move_one(state, storage, tracks, &old, row, removed, known, folders) {
            Ok(Some(from)) => emptied.extend(
                from.ancestors()
                    .skip(1)
                    .take_while(|folder| *folder != tracks && folder.starts_with(tracks))
                    .map(Path::to_owned),
            ),
            Ok(None) => {}
            Err(error) => tracing::warn!(
                file = old,
                to = target,
                %error,
                "Could not move a recording into place; it is left where it is"
            ),
        }
    }

    prune(storage, emptied);

    if folders {
        report_leftovers(state, storage, tracks, known);
    }

    true
}

/// Whether a directory right under the takes folder is one the layout itself
/// makes: two lowercase hexadecimal digits.
fn is_shard(relative: &str) -> bool {
    relative.len() == 2
        && relative
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Keep every directory under the takes folder as a Library folder.
fn read_folders(state: &SharedState<'_>, storage: &dyn Storage, tracks: &Path) {
    let walked = tree::walk(storage, tracks, &mut |_, _| {}, &mut |_, relative| {
        if !relative.split('/').next().is_some_and(is_shard) {
            state.keep_library_folder(None, &relative);
        }
    });

    if let Err(error) = walked {
        tracing::warn!(?error, "Reading the folders in the takes folder");
    }
}

/// Move one recording's file from `old` to where `row` says, both under
/// `tracks`, and write the row, answering where the file was moved from.
/// `Ok(None)` when only the row was left to write, or there was nothing to
/// move. A file that is nowhere is said on the `first` run only, since every
/// later start finds it missing again.
#[allow(clippy::too_many_arguments)]
fn move_one(
    state: &SharedState<'_>,
    storage: &dyn Storage,
    tracks: &Path,
    old: &str,
    row: FileMove,
    removed: bool,
    known: &retired::Known,
    first: bool,
) -> anyhow::Result<Option<PathBuf>> {
    let target = row.file.as_str();
    let to = tracks.join(target);

    let from = tree::resolve(tracks, old)
        .into_iter()
        .chain(removed.then(|| retired::directory(tracks).join(tree::file_name_of(old))))
        .find(|path| storage.exists(path));

    let moving = match (from, storage.exists(&to)) {
        (Some(_), true) => anyhow::bail!("something is already where it would go"),
        (None, false) => {
            match first {
                true => tracing::warn!(
                    file = old,
                    "A recording's file is not in the takes folder; its row is left as it is"
                ),
                false => tracing::debug!(file = old, "A recording's file is still missing"),
            }

            return Ok(None);
        }
        (from, false) => from,
        (None, true) => None,
    };

    let retired = match removed {
        true => vec![(old.to_owned(), target.to_owned())],
        false => Vec::new(),
    };

    commit(
        state,
        &row,
        &retired,
        || match &moving {
            Some(from) => storage.rename(from, &to),
            None => Ok(()),
        },
        || {
            if let Some(from) = &moving
                && let Err(error) = storage.rename(&to, from)
            {
                tracing::error!(?error, file = old, "Could not put a moved recording back");
            }
        },
    )?;

    let note = moving
        .iter()
        .cloned()
        .chain(tree::resolve(tracks, old))
        .map(|from| retired::note_path(&from))
        .find(|note| storage.exists(note));

    if let Some(note) = note {
        _ = storage.rename(&note, &retired::note_path(&to));
    } else if removed && !known.contains_key(old) && !storage.exists(&retired::note_path(&to)) {
        retired::retire(
            storage,
            tracks,
            &to,
            api::RetiredPass::LibraryRemoved,
            retired::Recorded::No,
        )?;
    }

    for from in moving.iter().cloned().chain(tree::resolve(tracks, old)) {
        let summary = from.with_extension(STALE_SUMMARY);

        if storage.exists(&summary) && storage.remove(&summary).is_ok() {
            tracing::info!(file = %summary.display(), "Removed a waveform summary kept beside its audio");
        }
    }

    tracing::info!(from = old, to = target, "Moved a recording into place");
    state.relocate_recording(row.id, row.file, row.folder, row.name);

    Ok(moving)
}

/// Run `moving` and write `row` in one transaction (see
/// [`crate::Db::move_files`]), with `undo` putting the file back when the rows
/// will not commit. A desk with no database makes the move alone.
fn commit(
    state: &SharedState<'_>,
    row: &FileMove,
    retired: &[(String, String)],
    moving: impl FnOnce() -> io::Result<()>,
    undo: impl FnOnce(),
) -> anyhow::Result<()> {
    let Some(db) = state.db() else {
        return Ok(moving()?);
    };

    match db.move_files(std::slice::from_ref(row), retired, moving) {
        Ok(()) => Ok(()),
        Err(MoveFailure::Moving(error)) => Err(error.into()),
        Err(MoveFailure::Database(error)) => Err(error),
        Err(MoveFailure::Commit(error)) => {
            undo();
            Err(error)
        }
    }
}

/// Say every take file in the takes folder that no recording names, which
/// stays where it is.
fn report_leftovers(
    state: &SharedState<'_>,
    storage: &dyn Storage,
    tracks: &Path,
    known: &retired::Known,
) {
    let named = state
        .recordings()
        .lock()
        .values()
        .map(|r| r.file.clone())
        .collect::<HashSet<_>>();

    let walked = tree::walk(
        storage,
        tracks,
        &mut |path, relative| {
            let name = tree::file_name_of(&relative);
            if super::is_take_name(name)
                && !named.contains(&relative)
                && !known.contains_key(&relative)
                && !storage.exists(&retired::note_path(path))
            {
                tracing::warn!(
                    file = relative,
                    "A file in the takes folder is not in the Library; it is left where it is"
                );
            }
        },
        &mut |_, _| {},
    );

    if let Err(error) = walked {
        tracing::warn!(?error, "Reading the takes folder");
    }
}

/// Remove the directories that moving files out of left empty, deepest
/// first. One that still holds anything stays.
fn prune(storage: &dyn Storage, mut emptied: Vec<PathBuf>) {
    emptied.sort_by(|a, b| (b.components().count(), b).cmp(&(a.components().count(), a)));
    emptied.dedup();

    for folder in emptied {
        _ = storage.remove_dir(&folder);
    }
}

#[cfg(test)]
mod tests;
