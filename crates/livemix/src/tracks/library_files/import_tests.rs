use std::path::PathBuf;
use std::sync::Arc;

use api::{ImportFromProjectRefusal, Insertion, ProjectId, RecordingId};

use super::import_from_project;
use crate::shared::{Shared, SharedState};
use crate::storage::Memory;

fn desk() -> Shared {
    let config = crate::config::Config::new();
    let shared = Shared::from_config(&config, Arc::new(Memory::new())).expect("a desk");
    shared
        .shared()
        .set_tracks_directory(PathBuf::from("/takes"));
    shared
}

/// A finished take on a new lane, owned by whatever project is open.
fn take(state: &SharedState<'_>) -> RecordingId {
    let track_id = state.add_track(None, Insertion::PostFader).unwrap();
    let (recording_id, snippet_id) = state
        .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 2, 0)
        .unwrap();
    state.name_recording(
        recording_id,
        crate::tracks::recording_file(recording_id, api::Signal::Audio),
    );
    state.finish_recording(recording_id, snippet_id, 4_800);
    recording_id
}

fn listed(library: &api::LibraryRecordingsResponse) -> Vec<RecordingId> {
    let mut ids = library
        .recordings
        .iter()
        .map(|r| r.recording_id)
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

fn sorted(mut ids: Vec<RecordingId>) -> Vec<RecordingId> {
    ids.sort();
    ids
}

/// An unowned take `loose`, and project A owning `a_take`, with A open.
fn two_libraries(state: &SharedState<'_>) -> (RecordingId, ProjectId, RecordingId) {
    let loose = take(state);
    state.new_project(false).unwrap();
    let a_take = take(state);
    let a = state.save_project("A", 1).unwrap();
    (loose, a, a_take)
}

/// **The Library lists the open project's recordings, or the unowned ones
/// with none open**, and each project's can be listed for the picker.
#[test]
fn the_library_is_the_open_projects() {
    let shared = desk();
    let state = shared.shared();
    let (loose, a, a_take) = two_libraries(&state);

    assert_eq!(state.recording(a_take).unwrap().project, Some(a));
    assert_eq!(state.open_library().project, Some(a));
    assert_eq!(listed(&state.open_library()), [a_take]);
    assert_eq!(listed(&state.library_of(None)), [loose]);

    state.new_project(false).unwrap();
    assert_eq!(state.open_library().project, None);
    assert_eq!(listed(&state.open_library()), [loose]);

    let fresh = take(&state);
    assert_eq!(state.recording(fresh).unwrap().project, None);
    assert_eq!(listed(&state.open_library()), sorted(vec![loose, fresh]));

    state.open_project(a).unwrap();
    assert_eq!(listed(&state.open_library()), [a_take]);
}

/// **Folders are listed per Library**: one made with A open is not in the
/// unowned recordings' Library.
#[test]
fn folders_follow_the_open_project() {
    let shared = desk();
    let state = shared.shared();
    let (_, a, _) = two_libraries(&state);

    super::create_folder(&state, state.open_project_id(), "Drums").unwrap();
    assert_eq!(state.open_library().folders, ["Drums"]);
    assert!(state.library_of(None).folders.is_empty());

    state.new_project(false).unwrap();
    assert!(state.open_library().folders.is_empty());
    assert_eq!(state.library_of(Some(a)).folders, ["Drums"]);
}

/// **Importing makes the open project its own copy** on the same file, at the
/// top of its Library under a free name, and leaves the source as it was.
#[test]
fn importing_copies_into_the_open_project() {
    let shared = desk();
    let state = shared.shared();
    let (loose, a, a_take) = two_libraries(&state);
    crate::tracks::library_files::place(&state, loose, Some("Kit"), Some("Snare")).unwrap();
    crate::tracks::library_files::place(&state, a_take, None, Some("Snare")).unwrap();

    let copy = import_from_project(&state, None, loose).expect("imported");

    let source = state.recording(loose).unwrap();
    let copied = state.recording(copy).unwrap();
    assert_ne!(copy, loose);
    assert_eq!(copied.project, Some(a));
    assert_eq!(copied.file, source.file);
    assert_eq!(copied.library_folder(), "");
    assert_eq!(copied.library_name(), "Snare 2");
    assert_eq!(source.project, None);
    assert_eq!(source.library_folder(), "Kit");
    assert_eq!(listed(&state.open_library()), sorted(vec![a_take, copy]));
    assert_eq!(listed(&state.library_of(None)), [loose]);
}

/// **Importing is refused** with no project open, from the open project
/// itself, and for a recording not in the named Library.
#[test]
fn importing_is_refused_where_it_cannot_be_made() {
    let shared = desk();
    let state = shared.shared();
    let (loose, a, a_take) = two_libraries(&state);

    assert_eq!(
        import_from_project(&state, Some(a), a_take),
        Err(ImportFromProjectRefusal::Same)
    );
    assert_eq!(
        import_from_project(&state, Some(a), loose),
        Err(ImportFromProjectRefusal::Missing)
    );
    assert_eq!(
        import_from_project(&state, None, RecordingId::random()),
        Err(ImportFromProjectRefusal::Missing)
    );

    state.set_recording_removed(loose, true);
    assert_eq!(
        import_from_project(&state, None, loose),
        Err(ImportFromProjectRefusal::Missing)
    );

    state.new_project(false).unwrap();
    assert_eq!(
        import_from_project(&state, Some(a), a_take),
        Err(ImportFromProjectRefusal::NoProject)
    );
}

/// **A project file imported gives the new project its recordings**: an
/// unowned one becomes its, and one another project owns is copied for it
/// with its takes pointed at the copy.
#[test]
fn importing_a_project_file_sets_owners() {
    let shared = desk();
    let state = shared.shared();
    let (loose, a, a_take) = two_libraries(&state);
    let track_id = state.add_track(None, Insertion::PostFader).unwrap();
    state.place_library_recording(loose, track_id, 0).unwrap();

    let file = state.export_project();
    let imported = state.import_project(&file, "Imported", 2);

    let plays = {
        let projects = state.projects().lock();
        let mut plays = projects[&imported]
            .tracks
            .iter()
            .flat_map(|t| t.to_track().snippets.into_values())
            .map(|s| s.recording_id())
            .collect::<Vec<_>>();
        plays.sort();
        plays
    };

    assert_eq!(state.recording(loose).unwrap().project, Some(imported));
    assert_eq!(state.recording(a_take).unwrap().project, Some(a));
    assert!(plays.contains(&loose));
    assert!(!plays.contains(&a_take));

    let copies = plays
        .iter()
        .filter(|&&id| id != loose)
        .map(|&id| state.recording(id).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].project, Some(imported));
    assert_eq!(copies[0].file, state.recording(a_take).unwrap().file);
}
