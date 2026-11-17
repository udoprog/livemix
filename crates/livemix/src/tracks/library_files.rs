//! **The Library's folders and names are rows in the database.** A recording's
//! file is kept under its identifier (see [`super::recording_file`]), so naming
//! or filing one, and making, renaming or removing a folder, never touches the
//! disk. A change that cannot be made says why in [`api::LibraryRefusal`].

use std::future::Future;
use std::sync::Arc;

use api::{ImportFromProjectRefusal, LibraryRefusal, ProjectId, RecordingId};
use blocking::spawn;
use tokio::task::JoinError;

use crate::shared::SharedState;

use super::tree;

/// **One change to the Library or the takes folder at a time**, so two of
/// them never see the same free name. Each desk owns one (see
/// [`SharedState::library_work`]), so desks sharing a process never wait on
/// each other.
///
/// Admission happens before a blocking task is submitted. A request waiting
/// for an earlier file operation therefore waits as an async task instead of
/// occupying a Tokio blocking thread while [`crate::Db::move_files`] waits for
/// database permits.
#[derive(Clone, Default)]
pub(crate) struct Work(Arc<tokio::sync::Mutex<()>>);

impl Work {
    /// Hold stable audio paths while a background rebuild reads or deletion
    /// runs. Acquire asynchronously, without holding shared-state locks.
    pub(crate) fn lock(&self) -> impl Future<Output = tokio::sync::OwnedMutexGuard<()>> + 'static {
        let working = self.0.clone();
        async move { working.lock_owned().await }
    }

    /// Run one operation that changes the takes folder.
    ///
    /// Every caller of [`place`], [`create_folder`], [`rename_folder`], or
    /// [`super::migrate::run`] uses this admission point before it sends the
    /// synchronous operation to Tokio's blocking pool. Removing a folder holds
    /// [`Self::lock`] instead, across the recordings it removes.
    pub(crate) fn run<F, R>(
        &self,
        name: &'static str,
        operation: F,
    ) -> impl Future<Output = Result<R, JoinError>> + 'static
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        let lock = self.lock();

        async move {
            let working = lock.await;
            spawn(name, move || {
                let _working = working;
                operation()
            })
            .await
        }
    }
}

/// Whether `name` can be a recording's name. Names are rows, not files, so
/// all that is refused is a name with nothing in it or one holding a control
/// character such as a line break.
pub(crate) fn check_name(name: &str) -> Result<(), LibraryRefusal> {
    if name.trim().is_empty() {
        return Err(LibraryRefusal::Empty);
    }

    if name.chars().any(char::is_control) {
        return Err(LibraryRefusal::Reserved);
    }

    Ok(())
}

/// Whether `name` can be one folder's own name: a recording's rules, and no
/// `/`, which separates a folder from the ones it is in.
pub(crate) fn check_folder_name(name: &str) -> Result<(), LibraryRefusal> {
    check_name(name)?;

    if name.contains('/') {
        return Err(LibraryRefusal::Reserved);
    }

    Ok(())
}

/// Whether `folder` can be a Library folder: empty for the top, or parts that
/// are each a folder's name.
pub(crate) fn check_folder(folder: &str) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Ok(());
    }

    for part in folder.split('/') {
        check_folder_name(part)?;
    }

    Ok(())
}

/// **Rename or file one recording**: `folder` of its owner's Library to file
/// it under, `name` to call it. Answers whether anything changed. Two
/// recordings in one folder of one Library are never called the same.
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

    let folder = folder.unwrap_or(recording.library_folder());

    check_folder(folder)?;

    let name = match name {
        Some(name) => {
            check_name(name)?;
            name
        }
        None => recording.library_name(),
    };

    if folder == recording.library_folder() && name == recording.library_name() {
        return Ok(false);
    }

    let taken = state.recordings().lock().values().any(|other| {
        other.id != recording_id
            && other.project == recording.project
            && !other.removed
            && !other.file.is_empty()
            && other.library_folder() == folder
            && other.library_name() == name
    });

    if taken {
        return Err(LibraryRefusal::Exists);
    }

    state.file_recording(recording_id, folder, name);
    state.keep_library_folder(recording.project, folder);
    Ok(true)
}

/// What a recording imported from the file called `file_name` is named: the
/// file's name without its ending, or nothing where that leaves no name the
/// Library takes.
pub(crate) fn upload_name(file_name: &str) -> Option<&str> {
    let name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);

    let name = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.trim().is_empty() => stem,
        _ => name,
    }
    .trim();

    check_name(name).ok().map(|()| name)
}

/// **File a recording just imported**: into `folder`, or the top where that
/// cannot be a folder, and as `name` where one is given, or else what it is
/// already called. A name another recording there has gets the first free
/// number after it, so an import is never refused for its name.
pub(crate) fn file_import(
    state: &SharedState<'_>,
    recording_id: RecordingId,
    folder: &str,
    name: Option<&str>,
) {
    let Some(recording) = state.recording(recording_id) else {
        return;
    };

    let folder = match check_folder(folder) {
        Ok(()) => folder,
        Err(_) => "",
    };

    let name = name.unwrap_or(recording.library_name());

    let taken = state
        .recordings()
        .lock()
        .values()
        .filter(|other| {
            other.id != recording_id
                && other.project == recording.project
                && !other.removed
                && !other.file.is_empty()
                && other.library_folder() == folder
        })
        .map(|other| other.library_name().to_owned())
        .collect::<std::collections::HashSet<_>>();

    let mut free = name.to_owned();
    let mut n = 2u32;

    while taken.contains(&free) {
        free = format!("{name} {n}");
        n += 1;
    }

    if folder == recording.library_folder() && free == recording.library_name() {
        return;
    }

    state.file_recording(recording_id, folder, &free);
    state.keep_library_folder(recording.project, folder);
}

/// **Give the open project its own copy of a recording of `project`**, filed
/// at the top of its Library under the first free name there. The copy plays
/// the same audio file.
pub(crate) fn import_from_project(
    state: &SharedState<'_>,
    project: Option<ProjectId>,
    recording_id: RecordingId,
) -> Result<RecordingId, ImportFromProjectRefusal> {
    let open = state
        .open_project_id()
        .ok_or(ImportFromProjectRefusal::NoProject)?;

    state
        .recording(recording_id)
        .filter(|r| r.project == project && !r.removed && !r.unfinished && !r.file.is_empty())
        .ok_or(ImportFromProjectRefusal::Missing)?;

    if project == Some(open) {
        return Err(ImportFromProjectRefusal::Same);
    }

    let copy = state
        .copy_recording(recording_id, Some(open))
        .ok_or(ImportFromProjectRefusal::Missing)?;

    file_import(state, copy, "", None);
    Ok(copy)
}

/// **Make a folder in `owner`'s Library**, and every folder above it that is
/// not there yet.
pub(crate) fn create_folder(
    state: &SharedState<'_>,
    owner: Option<ProjectId>,
    folder: &str,
) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Empty);
    }

    check_folder(folder)?;

    if state
        .listed_library_folders(owner)
        .iter()
        .any(|f| f == folder)
    {
        return Err(LibraryRefusal::Exists);
    }

    state.keep_library_folder(owner, folder);
    Ok(())
}

/// **Give a folder another name**, where it is: every folder and recording in
/// it, however deep, follows.
pub(crate) fn rename_folder(
    state: &SharedState<'_>,
    owner: Option<ProjectId>,
    folder: &str,
    name: &str,
) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Missing);
    }

    check_folder(folder)?;
    check_folder_name(name)?;

    let renamed = tree::join(tree::folder_of(folder), name);

    if renamed == folder {
        return Ok(());
    }

    let folders = state.listed_library_folders(owner);

    if !folders.iter().any(|f| f == folder) {
        return Err(LibraryRefusal::Missing);
    }

    if folders.contains(&renamed) {
        return Err(LibraryRefusal::Exists);
    }

    state.move_library_folder(owner, folder, &renamed);
    Ok(())
}

/// **The recordings filed anywhere under `folder` of `owner`'s Library**,
/// which removing the folder takes with it. Refused as
/// [`LibraryRefusal::Missing`] for a folder that is not there.
pub(crate) fn folder_recordings(
    state: &SharedState<'_>,
    owner: Option<ProjectId>,
    folder: &str,
) -> Result<Vec<RecordingId>, LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Missing);
    }

    check_folder(folder)?;

    if !state
        .listed_library_folders(owner)
        .iter()
        .any(|f| f == folder)
    {
        return Err(LibraryRefusal::Missing);
    }

    let inside = format!("{folder}/");

    Ok(state
        .recordings()
        .lock()
        .values()
        .filter(|recording| {
            recording.project == owner
                && !recording.removed
                && !recording.file.is_empty()
                && (recording.folder == folder || recording.folder.starts_with(&inside))
        })
        .map(|recording| recording.id)
        .collect())
}

/// **Move the folder `folder` into `into`**, keeping its name, with all it
/// holds. A folder cannot go into itself or a folder inside it, nor where a
/// folder of its name already is.
pub(crate) fn move_folder(
    state: &SharedState<'_>,
    owner: Option<ProjectId>,
    folder: &str,
    into: &str,
) -> Result<(), LibraryRefusal> {
    if folder.is_empty() {
        return Err(LibraryRefusal::Missing);
    }

    check_folder(folder)?;
    check_folder(into)?;

    if into == folder || into.starts_with(&format!("{folder}/")) {
        return Err(LibraryRefusal::Inside);
    }

    let moved = tree::join(
        into,
        folder.rsplit_once('/').map_or(folder, |(_, name)| name),
    );

    if moved == folder {
        return Ok(());
    }

    let folders = state.listed_library_folders(owner);

    if !folders.iter().any(|f| f == folder)
        || (!into.is_empty() && !folders.iter().any(|f| f == into))
    {
        return Err(LibraryRefusal::Missing);
    }

    if folders.contains(&moved) {
        return Err(LibraryRefusal::Exists);
    }

    state.move_library_folder(owner, folder, &moved);
    Ok(())
}

/// **Remove a folder and every folder inside it.** One still holding a
/// recording is kept and refused as [`LibraryRefusal::NotEmpty`]: the
/// recordings go first, to Trash or for good (see
/// `crate::web::remove_library_folder`). A recording in Trash that was filed
/// here is not in it any more; restoring it makes the folder again.
pub(crate) fn remove_folder(
    state: &SharedState<'_>,
    owner: Option<ProjectId>,
    folder: &str,
) -> Result<(), LibraryRefusal> {
    if !folder_recordings(state, owner, folder)?.is_empty() {
        return Err(LibraryRefusal::NotEmpty);
    }

    let inside = format!("{folder}/");

    for kept in state.listed_library_folders(owner) {
        if kept == folder || kept.starts_with(&inside) {
            state.forget_library_folder(owner, &kept);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod import_tests;
