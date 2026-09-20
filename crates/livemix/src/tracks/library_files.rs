//! **The Library's folders and names are the takes folder's own.** A folder is
//! a directory under it and a recording's name is its file's name, so renaming
//! a recording renames its file, filing one moves it, and making, renaming or
//! removing a folder does the same to the directory.
//!
//! Each change is made on the disk first and written to the recording rows
//! only once the disk has taken it; a change the disk refuses leaves both as
//! they were, and says why in [`api::LibraryRefusal`]. Nothing here ever
//! replaces or deletes a file. Everything goes through the desk's own
//! [`Storage`], so a test desk works in memory and a confined one never
//! reaches past its sandbox.

use std::io;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use api::{LibraryRefusal, RecordingId};
use blocking::spawn;
use tokio::task::JoinError;

use crate::db::{FileMove, MoveFailure};
use crate::shared::SharedState;
use crate::storage::Storage;

use super::{file, tree};

/// One change to the takes folder at a time, so two of them never see the
/// same free name.
///
/// Admission happens before a blocking task is submitted. A request waiting
/// for an earlier file operation therefore waits as an async task instead of
/// occupying a Tokio blocking thread while [`crate::Db::move_files`] waits for
/// database permits.
static WORKING: LazyLock<Arc<tokio::sync::Mutex<()>>> =
    LazyLock::new(|| Arc::new(tokio::sync::Mutex::new(())));

/// Run one operation that changes the takes folder.
///
/// Every caller of [`place`], [`create_folder`], [`rename_folder`],
/// [`remove_folder`], or [`migrate`] uses this admission point before it sends
/// the synchronous operation to Tokio's blocking pool.
pub(crate) async fn run<F, R>(name: &'static str, operation: F) -> Result<R, JoinError>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    run_inner(name, || {}, operation).await
}

async fn run_inner<F, R>(
    name: &'static str,
    entered: impl FnOnce(),
    operation: F,
) -> Result<R, JoinError>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    entered();
    let working = WORKING.clone().lock_owned().await;
    spawn(name, move || {
        let _working = working;
        operation()
    })
    .await
}

#[cfg(test)]
pub(crate) async fn run_observed<F, R>(
    name: &'static str,
    entered: impl FnOnce(),
    operation: F,
) -> Result<R, JoinError>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    run_inner(name, entered, operation).await
}

/// How long a file name may be, in bytes, on the filesystems livemix meets.
const LONGEST: usize = 255;

/// Characters a file name cannot hold on at least one of the filesystems a
/// takes folder may be on.
const RESERVED: [char; 9] = ['/', '\\', '<', '>', ':', '"', '|', '?', '*'];

/// What the disk's own error comes to, in the words the Library uses.
pub(crate) fn refusal(error: &io::Error) -> LibraryRefusal {
    match error.kind() {
        io::ErrorKind::AlreadyExists => LibraryRefusal::Exists,
        io::ErrorKind::NotFound => LibraryRefusal::Missing,
        io::ErrorKind::PermissionDenied => LibraryRefusal::PermissionDenied,
        io::ErrorKind::ReadOnlyFilesystem => LibraryRefusal::ReadOnly,
        io::ErrorKind::InvalidFilename => LibraryRefusal::Reserved,
        io::ErrorKind::DirectoryNotEmpty => LibraryRefusal::NotEmpty,
        _ => LibraryRefusal::Failed,
    }
}

/// Whether `name` can be one part of a path in the takes folder.
pub(crate) fn check_name(name: &str) -> Result<(), LibraryRefusal> {
    if name.trim().is_empty() {
        return Err(LibraryRefusal::Empty);
    }

    if name == "."
        || name == ".."
        || name.starts_with('.')
        || name != name.trim()
        || name.contains(RESERVED)
        || name.chars().any(char::is_control)
    {
        return Err(LibraryRefusal::Reserved);
    }

    if name.len() > LONGEST {
        return Err(LibraryRefusal::TooLong);
    }

    Ok(())
}

/// Whether `folder` can be a folder in the takes folder: empty for the takes
/// folder itself, or parts that are each a name, and never the folder earlier
/// desks moved removed takes into.
pub(crate) fn check_folder(folder: &str) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Ok(());
    }

    for part in folder.split('/') {
        check_name(part)?;
    }

    if folder.split('/').next() == Some(super::retired::DIRECTORY) {
        return Err(LibraryRefusal::Reserved);
    }

    Ok(())
}

/// Whether anything is at `path`, file or folder.
fn taken(storage: &dyn Storage, path: &Path) -> bool {
    storage.exists(path) || storage.is_dir(path)
}

/// Whether a take is being recorded into this recording right now.
fn live(state: &SharedState<'_>, recording_id: RecordingId) -> bool {
    state
        .tracks()
        .lock()
        .values()
        .flat_map(|track| track.snippets.values())
        .any(|snippet| snippet.recording && snippet.recording_id() == recording_id)
}

/// **Rename or file one recording**: `folder` to move it into, `name` to call
/// it (without its ending, which it keeps). Answers whether anything changed.
pub(crate) fn place(
    state: &SharedState<'_>,
    recording_id: RecordingId,
    folder: Option<&str>,
    name: Option<&str>,
) -> Result<bool, LibraryRefusal> {
    let recording = state
        .recording(recording_id)
        .filter(|recording| !recording.removed && !recording.file.is_empty())
        .ok_or(LibraryRefusal::Missing)?;

    if live(state, recording_id) {
        return Err(LibraryRefusal::Busy);
    }

    let current = recording.file.as_str();
    let folder = folder.unwrap_or(tree::folder_of(current));

    check_folder(folder)?;

    let file_name = match name {
        Some(name) => {
            check_name(name)?;
            with_ending(name, tree::file_name_of(current))?
        }
        None => tree::file_name_of(current).to_owned(),
    };

    let target = tree::join(folder, &file_name);

    if target == current {
        return Ok(false);
    }

    relocate(state, recording_id, current, &target, false)?;
    Ok(true)
}

/// `name` with the ending `like` has, refused when that is too long.
fn with_ending(name: &str, like: &str) -> Result<String, LibraryRefusal> {
    let named = match like.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() => format!("{name}.{ending}"),
        _ => name.to_owned(),
    };

    if named.len() > LONGEST {
        return Err(LibraryRefusal::TooLong);
    }

    Ok(named)
}

/// Where a recording's row says its file is, once it is at `file`.
fn file_move(recording_id: RecordingId, file: &str) -> FileMove {
    FileMove {
        id: recording_id,
        file: file.to_owned(),
        folder: tree::folder_of(file).to_owned(),
        name: tree::stem_of(tree::file_name_of(file)).to_owned(),
    }
}

/// **Make one change on the disk and write the rows it moves in the same
/// transaction** (see [`crate::Db::move_files`]): a change the disk refuses
/// writes no row, and rows that will not commit after the disk changed have
/// the change put back with `undo`. A desk with no database -- one a test
/// builds -- makes the change alone.
fn commit_move(
    state: &SharedState<'_>,
    moves: &[FileMove],
    retired: &[(String, String)],
    moving: impl FnOnce() -> io::Result<()>,
    undo: impl FnOnce(),
) -> Result<(), LibraryRefusal> {
    let Some(db) = state.db() else {
        return moving().map_err(|error| refusal(&error));
    };

    match db.move_files(moves, retired, moving) {
        Ok(()) => Ok(()),
        Err(MoveFailure::Moving(error)) => Err(refusal(&error)),
        Err(MoveFailure::Database(error)) => {
            tracing::warn!(
                ?error,
                "The database would not take a move of files; nothing moved"
            );
            Err(LibraryRefusal::Failed)
        }
        Err(MoveFailure::Commit(error)) => {
            tracing::error!(
                ?error,
                "The database would not commit a move of files; putting them back"
            );
            undo();
            Err(LibraryRefusal::Failed)
        }
    }
}

/// Move one recording's file from `current` to `target`, both relative to the
/// takes folder, writing its row in the same transaction and carrying a
/// removed-in-place mark along when `removed`; then what sits beside it
/// follows.
fn relocate(
    state: &SharedState<'_>,
    recording_id: RecordingId,
    current: &str,
    target: &str,
    removed: bool,
) -> Result<(), LibraryRefusal> {
    let files = state.track_files();

    if files.is_unset() {
        return Err(LibraryRefusal::Failed);
    }

    let storage = files.storage();
    let tracks = files.directory();

    let from = tree::resolve(tracks, current).ok_or(LibraryRefusal::Missing)?;
    let to = tree::resolve(tracks, target).ok_or(LibraryRefusal::Reserved)?;

    if !storage.exists(&from) {
        return Err(LibraryRefusal::Missing);
    }

    if taken(storage, &to) {
        return Err(LibraryRefusal::Exists);
    }

    let made = to
        .ancestors()
        .skip(1)
        .take_while(|folder| *folder != tracks && !storage.is_dir(folder))
        .collect::<Vec<_>>();

    let retired = match removed {
        true => vec![(current.to_owned(), target.to_owned())],
        false => Vec::new(),
    };

    commit_move(
        state,
        &[file_move(recording_id, target)],
        &retired,
        || {
            if let Some(parent) = made.first() {
                storage.create_dir(parent)?;
            }

            let renamed = storage.rename(&from, &to);

            if renamed.is_err() {
                unmake(storage, &made);
            }

            renamed
        },
        || {
            if let Err(error) = storage.rename(&to, &from) {
                tracing::error!(
                    ?error,
                    from = target,
                    to = current,
                    "Could not put a moved recording back"
                );
            }

            unmake(storage, &made);
        },
    )?;

    move_beside(storage, &from, &to);
    state.relocate_recording(recording_id, target.to_owned());

    tracing::info!(
        from = current,
        to = target,
        "Moved a recording in the takes folder"
    );
    Ok(())
}

/// Remove the folders a move made on its way, deepest first, now that it
/// did not happen.
fn unmake(storage: &dyn Storage, made: &[&Path]) {
    for folder in made {
        _ = storage.remove_dir(folder);
    }
}

/// Move what belongs beside a take -- its waveform summary and its removed
/// note -- after it, where nothing is in the way. A summary left behind is
/// only rebuilt, so this never refuses.
fn move_beside(storage: &dyn Storage, from: &Path, to: &Path) {
    let mut beside = Vec::new();

    if from
        .extension()
        .is_some_and(|extension| extension == file::WAV)
    {
        beside.push((
            from.with_extension(file::PEAKS),
            to.with_extension(file::PEAKS),
        ));
    }

    beside.push((
        super::retired::note_path(from),
        super::retired::note_path(to),
    ));

    for (from, to) in beside {
        if storage.exists(&from) && !taken(storage, &to) {
            _ = storage.rename(&from, &to);
        }
    }
}

/// **Make a folder**, at `folder` under the takes folder.
pub(crate) fn create_folder(state: &SharedState<'_>, folder: &str) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Empty);
    }

    check_folder(folder)?;

    let files = state.track_files();
    let storage = files.storage();
    let path = tree::resolve(files.directory(), folder).ok_or(LibraryRefusal::Reserved)?;

    if taken(storage, &path) {
        return Err(LibraryRefusal::Exists);
    }

    storage.create_dir(&path).map_err(|error| refusal(&error))?;
    state.library_folders_changed();
    Ok(())
}

/// **Give a folder another name**, where it is: the directory is renamed and
/// every recording in it, however deep, follows.
pub(crate) fn rename_folder(
    state: &SharedState<'_>,
    folder: &str,
    name: &str,
) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Missing);
    }

    check_folder(folder)?;
    check_name(name)?;

    let renamed = tree::join(tree::folder_of(folder), name);

    check_folder(&renamed)?;

    if renamed == folder {
        return Ok(());
    }

    move_folder(state, folder, &renamed)?;
    state.library_folders_changed();
    Ok(())
}

/// Move the directory `folder` to `to`, and every row under it with it.
fn move_folder(state: &SharedState<'_>, folder: &str, to: &str) -> Result<(), LibraryRefusal> {
    let files = state.track_files();
    let storage = files.storage();
    let tracks = files.directory();

    let from = tree::resolve(tracks, folder).ok_or(LibraryRefusal::Missing)?;
    let into = tree::resolve(tracks, to).ok_or(LibraryRefusal::Reserved)?;

    if !storage.is_dir(&from) {
        return Err(LibraryRefusal::Missing);
    }

    if taken(storage, &into) {
        return Err(LibraryRefusal::Exists);
    }

    if under(state, folder).into_iter().any(|id| live(state, id)) {
        return Err(LibraryRefusal::Busy);
    }

    let prefix = format!("{folder}/");

    let rows = state
        .recordings()
        .lock()
        .values()
        .filter_map(|recording| {
            let rest = recording.file.strip_prefix(&prefix)?;
            Some((
                recording.id,
                recording.file.clone(),
                format!("{to}/{rest}"),
                recording.removed,
            ))
        })
        .collect::<Vec<_>>();

    let moves = rows
        .iter()
        .map(|(id, _, file, _)| file_move(*id, file))
        .collect::<Vec<_>>();

    let retired = rows
        .iter()
        .filter(|(.., removed)| *removed)
        .map(|(_, from, to, _)| (from.clone(), to.clone()))
        .collect::<Vec<_>>();

    commit_move(
        state,
        &moves,
        &retired,
        || storage.rename_dir(&from, &into),
        || {
            if let Err(error) = storage.rename_dir(&into, &from) {
                tracing::error!(
                    ?error,
                    from = to,
                    to = folder,
                    "Could not put a moved folder back"
                );
            }
        },
    )?;

    state.relocate_folder(folder, to);

    tracing::info!(from = folder, to, "Moved a folder in the takes folder");
    Ok(())
}

/// Every recording whose file is somewhere under `folder`.
fn under(state: &SharedState<'_>, folder: &str) -> Vec<RecordingId> {
    let prefix = format!("{folder}/");

    state
        .recordings()
        .lock()
        .values()
        .filter(|recording| recording.file.starts_with(&prefix))
        .map(|recording| recording.id)
        .collect()
}

/// **Remove an empty folder.** A folder that holds a recording, another
/// folder or any other file is kept and refused as [`LibraryRefusal::NotEmpty`],
/// so removing one never moves or loses anything. A recording removed from
/// the library that was filed here is not in it any more; restoring it makes
/// the folder again.
pub(crate) fn remove_folder(state: &SharedState<'_>, folder: &str) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Missing);
    }

    check_folder(folder)?;

    let files = state.track_files();
    let storage = files.storage();
    let tracks = files.directory();

    let path = tree::resolve(tracks, folder).ok_or(LibraryRefusal::Missing)?;

    if !storage.is_dir(&path) {
        return Err(LibraryRefusal::Missing);
    }

    let prefix = format!("{folder}/");

    let holds_recordings = state
        .recordings()
        .lock()
        .values()
        .any(|recording| !recording.removed && recording.file.starts_with(&prefix));

    if holds_recordings {
        return Err(LibraryRefusal::NotEmpty);
    }

    storage.remove_dir(&path).map_err(|error| refusal(&error))?;
    state.library_folders_changed();
    Ok(())
}

/// Every folder in the takes folder, as paths under it.
pub(crate) fn folders(state: &SharedState<'_>) -> Vec<String> {
    let files = state.track_files();

    if files.is_unset() {
        return Vec::new();
    }

    let mut folders = Vec::new();

    let walked = tree::walk(
        files.storage(),
        files.directory(),
        &mut |_, _| {},
        &mut |_, relative| folders.push(relative),
    );

    if let Err(error) = walked {
        tracing::warn!(?error, "Reading the folders in the takes folder");
    }

    folders
}

/// **Move every recording onto the disk as the Library shows it**, once: each
/// file into the folder it is filed under and to the name it was given. A
/// recording that cannot be moved -- its file is not there, something of that
/// name is already where it would go, or the disk refuses the name -- is left
/// exactly as it is, and answered.
pub(crate) fn migrate(state: &SharedState<'_>) -> Vec<api::LibraryUnmoved> {
    let files = state.track_files();

    if files.is_unset() {
        return Vec::new();
    }

    let storage = files.storage();
    let tracks = files.directory();

    let mut recordings = state
        .recordings()
        .lock()
        .values()
        .filter(|recording| !recording.file.is_empty())
        .map(|recording| {
            (
                recording.id,
                recording.file.clone(),
                recording.folder.trim().to_owned(),
                recording.name.trim().to_owned(),
                recording.removed,
            )
        })
        .collect::<Vec<_>>();

    recordings.sort_by(|a, b| a.1.cmp(&b.1));

    let mut unmoved = Vec::new();

    for (id, file, folder, name, removed) in recordings {
        if live(state, id) {
            continue;
        }

        let file_name = match name.as_str() {
            "" => Ok(tree::file_name_of(&file).to_owned()),
            name => check_name(name).and_then(|()| with_ending(name, tree::file_name_of(&file))),
        };

        let wanted = match file_name.as_deref() {
            Ok(file_name) => tree::join(&folder, file_name),
            Err(_) => tree::join(
                &folder,
                &match tree::file_name_of(&file).rsplit_once('.') {
                    Some((_, ending)) => format!("{name}.{ending}"),
                    None => name.clone(),
                },
            ),
        };

        if wanted == file {
            continue;
        }

        let here = tree::resolve(tracks, &file).is_some_and(|path| storage.exists(&path));

        if removed && !here {
            continue;
        }

        let moved = check_folder(&folder).and(file_name).and_then(|file_name| {
            let target = tree::join(&folder, &file_name);

            relocate(state, id, &file, &target, removed)
        });

        if let Err(refusal) = moved {
            tracing::warn!(
                file,
                wanted,
                ?refusal,
                "Could not move a recording onto the disk as the Library shows it"
            );
            unmoved.push(api::LibraryUnmoved {
                file,
                wanted,
                refusal,
            });
        }
    }

    unmoved
}

#[cfg(test)]
mod tests;
