use std::path::PathBuf;
use std::sync::Arc;

use api::{Insertion, ProjectId, RecordingId, TrackId};

use crate::shared::{Shared, SharedState};
use crate::storage::Memory;

fn desk_on(config: &crate::config::Config) -> Shared {
    let shared = Shared::from_config(config, Arc::new(Memory::new())).expect("a desk");
    shared
        .shared()
        .set_tracks_directory(PathBuf::from("/takes"));
    shared
}

fn take_on(state: &SharedState<'_>, track_id: TrackId) -> RecordingId {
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

fn lane(state: &SharedState<'_>) -> TrackId {
    state.add_track(None, Insertion::PostFader).unwrap()
}

/// What a desk from before owners looked like: no recording or folder has
/// one.
fn forget_owners(state: &SharedState<'_>) {
    let rows = state
        .recordings()
        .lock()
        .values_mut()
        .map(|recording| {
            recording.project = None;
            (
                recording.id,
                recording.folder.clone(),
                recording.name.clone(),
            )
        })
        .collect::<Vec<_>>();

    for (id, folder, name) in rows {
        state.file_recording(id, &folder, &name);
    }

    let folders = state.kept_library_folders();

    for (owner, folder) in folders {
        state.forget_library_folder(owner, &folder);
        state.keep_library_folder(None, &folder);
    }
}

fn plays(state: &SharedState<'_>, project_id: ProjectId) -> Vec<RecordingId> {
    let projects = state.projects().lock();
    let mut named = projects[&project_id]
        .tracks
        .iter()
        .flat_map(|t| t.to_track().snippets.into_values())
        .map(|s| s.recording_id())
        .collect::<Vec<_>>();
    named.sort();
    named
}

/// Two saved projects play `shared_take`, project A also plays `only_a`, the
/// unsaved timeline on no project plays `loose`, and nothing plays `spare`.
struct OldDesk {
    a: ProjectId,
    b: ProjectId,
    shared_take: RecordingId,
    only_a: RecordingId,
    loose: RecordingId,
    spare: RecordingId,
}

fn old_desk(state: &SharedState<'_>) -> OldDesk {
    let track_id = lane(state);
    let shared_take = take_on(state, track_id);
    let only_a = take_on(state, track_id);
    let a = state.save_project("A", 1).expect("a project");

    state.new_project(false).expect("a new project");
    let track_id = lane(state);
    state
        .place_library_recording(shared_take, track_id, 0)
        .expect("placed");
    let b = state.save_project("B", 2).expect("a project");

    state.new_project(false).expect("a new project");
    let spare_lane = lane(state);
    let spare = take_on(state, spare_lane);
    state.new_project(false).expect("a new project");
    let track_id = lane(state);
    let loose = take_on(state, track_id);

    crate::tracks::library_files::place(state, shared_take, Some("Drums/Kit"), None).unwrap();
    crate::tracks::library_files::place(state, loose, Some("Loose"), None).unwrap();
    state.keep_library_folder(None, "Empty");
    forget_owners(state);

    OldDesk {
        a,
        b,
        shared_take,
        only_a,
        loose,
        spare,
    }
}

/// **Each recording goes to the projects that play it**: the first keeps it,
/// each further one gets a copy naming the same file with its saved takes
/// pointed at the copy, the timeline's stays with the desk's open project,
/// and the rest go to Unsorted. Folders follow their recordings.
#[test]
fn each_recording_goes_to_the_projects_that_play_it() {
    let shared = desk_on(&crate::config::Config::new());
    let state = shared.shared();
    let desk = old_desk(&state);

    super::run(&state);

    let original = state.recording(desk.shared_take).unwrap();
    let copy = state
        .recordings()
        .lock()
        .values()
        .find(|r| r.id != desk.shared_take && r.file == original.file)
        .cloned()
        .expect("a copy naming the same file");

    let mut owners = [original.project, copy.project];
    owners.sort();
    let mut expected = [Some(desk.a), Some(desk.b)];
    expected.sort();
    assert_eq!(owners, expected);
    assert_eq!(copy.folder, "Drums/Kit");
    assert_eq!(copy.library_name(), original.library_name());

    let copy_owner = copy.project.unwrap();
    assert!(plays(&state, copy_owner).contains(&copy.id));
    assert!(!plays(&state, copy_owner).contains(&desk.shared_take));
    assert!(plays(&state, original.project.unwrap()).contains(&desk.shared_take));

    assert_eq!(state.recording(desk.only_a).unwrap().project, Some(desk.a));
    assert_eq!(state.recording(desk.loose).unwrap().project, None);

    let unsorted = state
        .recording(desk.spare)
        .unwrap()
        .project
        .expect("Unsorted");
    let projects = state.projects().lock();
    assert_eq!(projects[&unsorted].name, "Unsorted");
    assert!(projects[&unsorted].tracks.is_empty());
    drop(projects);

    let mut kept = state.kept_library_folders();
    kept.sort();
    let mut expected = vec![
        (Some(desk.a), "Drums".to_owned()),
        (Some(desk.a), "Drums/Kit".to_owned()),
        (Some(desk.b), "Drums".to_owned()),
        (Some(desk.b), "Drums/Kit".to_owned()),
        (Some(unsorted), "Empty".to_owned()),
        (None, "Loose".to_owned()),
    ];
    expected.sort();
    assert_eq!(kept, expected);
}

/// **The timeline's recordings are the open project's**, even before it
/// saves them.
#[test]
fn the_timeline_counts_for_the_open_project() {
    let shared = desk_on(&crate::config::Config::new());
    let state = shared.shared();
    let open = state.save_project("Open", 1).expect("a project");
    let track_id = lane(&state);
    let unsaved = take_on(&state, track_id);
    forget_owners(&state);

    super::run(&state);

    assert_eq!(state.recording(unsaved).unwrap().project, Some(open));
    assert!(
        state
            .projects()
            .lock()
            .values()
            .all(|p| p.name != "Unsorted"),
        "nothing was left over"
    );
}

/// **The assignment is written down and runs once**: after a restart the
/// copies, the repointed takes and the folders are there, and a second start
/// leaves a recording made unowned since then alone.
#[tokio::test]
async fn the_assignment_survives_a_restart_and_runs_once() {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);

    let db = crate::Db::open(format!("file:owners-{n}?mode=memory&cache=shared"))
        .expect("a database")
        .without_default_desk();

    let shared = desk_on(&db.load().await.unwrap());
    shared.set_db(db.clone());
    let client = shared.notify_client();
    let desk = old_desk(&client.shared());
    db.drain(&client);
    db.flush(&client).await.unwrap();

    let shared = desk_on(&db.load().await.unwrap());
    shared.set_db(db.clone());
    let client = shared.notify_client();
    assert_eq!(
        shared.shared().recording(desk.only_a).unwrap().project,
        None
    );

    super::at_startup(&shared).await;
    db.drain(&client);
    db.flush(&client).await.unwrap();

    let shared = desk_on(&db.load().await.unwrap());
    shared.set_db(db.clone());
    let state = shared.shared();

    assert_eq!(state.recording(desk.only_a).unwrap().project, Some(desk.a));
    let file = state.recording(desk.shared_take).unwrap().file;
    let copies = state
        .recordings()
        .lock()
        .values()
        .filter(|r| r.file == file)
        .count();
    assert_eq!(copies, 2);
    assert!([desk.a, desk.b].iter().any(|&p| {
        plays(&state, p).iter().any(|&id| {
            id != desk.shared_take && state.recording(id).is_some_and(|r| r.file == file)
        })
    }));
    assert!(
        state
            .kept_library_folders()
            .contains(&(Some(desk.b), "Drums/Kit".to_owned()))
    );

    state
        .recordings()
        .lock()
        .get_mut(&desk.only_a)
        .unwrap()
        .project = None;
    super::at_startup(&shared).await;
    assert_eq!(state.recording(desk.only_a).unwrap().project, None);
}
