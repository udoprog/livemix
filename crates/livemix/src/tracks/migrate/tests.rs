use std::path::{Path, PathBuf};
use std::sync::Arc;

use api::RecordingId;

use super::run;
use crate::shared::Shared;
use crate::storage::{Memory, Storage};
use crate::tracks::import::Imported;
use crate::tracks::{recording_file, retired};

const TRACKS: &str = "/takes";

const IMPORTED: Imported = Imported {
    rate: 48_000,
    channels: 1,
    format: api::SampleFormat::Float32,
    frames: 5,
    signal: api::Signal::Audio,
    container: crate::tracks::file::Container::Wav,
};

fn at(relative: &str) -> PathBuf {
    Path::new(TRACKS).join(relative)
}

/// A desk keeping its takes in `storage`, under [`TRACKS`].
fn desk(storage: Arc<dyn Storage>) -> Shared {
    let config = crate::config::Config::new();
    let shared = Shared::from_config(&config, storage).expect("a desk");
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    shared
}

/// A recording a desk kept at `file` before recordings were stored by
/// identifier, its file holding `bytes` there when there are any.
fn old(shared: &Shared, memory: &Memory, file: &str, bytes: Option<&[u8]>) -> RecordingId {
    let id = RecordingId::random();
    let state = shared.shared();
    state.add_library_recording(id, &IMPORTED, 1);
    state.relocate_recording(id, file.to_owned(), String::new(), String::new());

    if let Some(bytes) = bytes {
        memory.write(&at(file), bytes).expect("a write");
    }

    id
}

fn audio(id: RecordingId) -> String {
    recording_file(id, api::Signal::Audio)
}

/// **Every recording moves to its identifier**, keeping the name and folder
/// its old path gave it, from subfolders and the folder earlier desks moved
/// removed takes into alike; the directories become Library folders, an empty
/// one included, and those moving empties are removed. A file nothing names
/// is left where it is, and a second run changes nothing.
#[test]
fn recordings_move_to_their_identifier_keeping_their_names_and_folders() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let top = old(&shared, &memory, "Take 1.wav", Some(b"top"));
    let deep = old(&shared, &memory, "Drums/Kit/Kick.wav", Some(b"deep"));
    let stamped = format!("20260921T052646-{}-Vocals.wav", RecordingId::random());
    let written = old(&shared, &memory, &stamped, Some(b"written"));
    let aside = old(&shared, &memory, "gone.wav", None);
    memory
        .write(
            &retired::directory(Path::new(TRACKS)).join("gone.wav"),
            b"aside",
        )
        .expect("a write");
    state.set_recording_removed(aside, true);
    memory.create_dir(&at("Empty/Inner")).expect("a folder");
    memory
        .write(&at("Drums/stray.wav"), b"stray")
        .expect("a write");

    assert!(run(&state, true, &retired::Known::new()));

    for (id, bytes, name, folder) in [
        (top, &b"top"[..], "Take 1", ""),
        (deep, b"deep", "Kick", "Drums/Kit"),
        (written, b"written", stamped.trim_end_matches(".wav"), ""),
        (aside, b"aside", "gone", ""),
    ] {
        let row = state.recording(id).expect("the row");
        assert_eq!(row.file, audio(id));
        assert_eq!(row.library_name(), name);
        assert_eq!(row.library_folder(), folder);
        assert_eq!(memory.read(&at(&audio(id))).unwrap(), bytes, "{name}");
    }

    assert!(state.recording(aside).unwrap().removed);
    assert!(
        retired::list(&*memory, Path::new(TRACKS), &retired::Known::new())
            .unwrap()
            .iter()
            .any(|take| take.file == audio(aside)),
        "a removed recording is still in Trash where it went"
    );

    assert_eq!(
        state.listed_library_folders(None),
        ["Drums", "Drums/Kit", "Empty", "Empty/Inner"]
    );
    assert!(!memory.exists(&at("Take 1.wav")));
    assert!(!memory.is_dir(&at("Drums/Kit")), "an emptied folder stays");
    assert!(
        memory.is_dir(&at("Empty/Inner")),
        "a folder nothing moved out of is gone"
    );
    assert_eq!(memory.read(&at("Drums/stray.wav")).unwrap(), b"stray");

    let mut files = Vec::new();
    crate::tracks::tree::walk(
        &*memory,
        Path::new(TRACKS),
        &mut |_, relative| files.push(relative),
        &mut |_, _| {},
    )
    .unwrap();

    assert!(run(&state, false, &retired::Known::new()));

    let mut again = Vec::new();
    crate::tracks::tree::walk(
        &*memory,
        Path::new(TRACKS),
        &mut |_, relative| again.push(relative),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(again, files, "a second run changed the disk");
}

/// **A start stopped halfway is finished by the next one**: a file already
/// at its identifier whose row still names the old path has only its row
/// finished. A recording whose file is nowhere, and one whose place is
/// already taken, are left exactly as they were.
#[test]
fn a_half_finished_move_is_finished_and_what_cannot_move_stays() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let moved = old(&shared, &memory, "Bass/Line.wav", None);
    memory.write(&at(&audio(moved)), b"moved").unwrap();

    let lost = old(&shared, &memory, "Lost.wav", None);

    let blocked = old(&shared, &memory, "Blocked.wav", Some(b"mine"));
    memory.write(&at(&audio(blocked)), b"theirs").unwrap();

    memory
        .write(&at("keep.txt"), b"so the folder is there")
        .unwrap();

    assert!(run(&state, false, &retired::Known::new()));

    let row = state.recording(moved).unwrap();
    assert_eq!(row.file, audio(moved));
    assert_eq!(row.library_name(), "Line");
    assert_eq!(row.library_folder(), "Bass");
    assert_eq!(memory.read(&at(&audio(moved))).unwrap(), b"moved");

    assert_eq!(state.recording(lost).unwrap().file, "Lost.wav");

    assert_eq!(state.recording(blocked).unwrap().file, "Blocked.wav");
    assert_eq!(memory.read(&at("Blocked.wav")).unwrap(), b"mine");
    assert_eq!(memory.read(&at(&audio(blocked))).unwrap(), b"theirs");
}

/// **A takes folder that is not there moves nothing**, since that cannot be
/// told apart from a disk that is not plugged in.
#[test]
fn a_missing_takes_folder_moves_nothing() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let id = old(&shared, &memory, "Take.wav", None);

    assert!(!run(&state, true, &retired::Known::new()));
    assert_eq!(state.recording(id).unwrap().file, "Take.wav");
    assert!(state.listed_library_folders(None).is_empty());
}

/// **The move is in the database with the rename**, a removed recording's
/// retirement moving with it, so a reload finds every row where its file is
/// and the Trash still lists it.
#[tokio::test(flavor = "multi_thread")]
async fn the_move_is_written_with_the_rename() {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);

    let memory = Arc::new(Memory::new());
    let db = crate::Db::open(format!("file:migrate-{n}?mode=memory&cache=shared"))
        .expect("a database")
        .without_default_desk();
    let config = db.load().await.expect("a load");
    let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
    shared.set_db(db.clone());
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));
    let client = shared.notify_client();

    let kept = old(&shared, &memory, "Keys/Pad.wav", Some(b"pad"));
    let removed = old(&shared, &memory, "Out.wav", Some(b"out"));
    let tracks = PathBuf::from(TRACKS);
    let recorded = retired::record(
        Some(&db),
        &tracks,
        &at("Out.wav"),
        api::RetiredPass::LibraryRemoved,
    )
    .await;
    assert_eq!(recorded, retired::Recorded::Yes);
    shared.shared().set_recording_removed(removed, true);
    db.drain(&client);
    db.flush(&client).await.expect("a flush");

    super::at_startup(&shared).await;
    db.drain(&client);
    db.flush(&client).await.expect("a flush");

    let config = db.load().await.expect("a load");
    let reloaded = Shared::from_config(&config, memory.clone()).expect("a desk");
    let state = reloaded.shared();

    let row = state.recording(kept).unwrap();
    assert_eq!(row.file, audio(kept));
    assert_eq!((row.library_name(), row.library_folder()), ("Pad", "Keys"));
    assert_eq!(state.kept_library_folders(), [(None, "Keys".to_owned())]);

    let row = state.recording(removed).unwrap();
    assert_eq!(row.file, audio(removed));
    assert!(row.removed);

    let known = retired::known(Some(&db)).await;
    assert!(known.contains_key(&audio(removed)));
    assert!(!known.contains_key("Out.wav"));
    assert!(
        !memory.exists(&retired::note_path(&at(&audio(removed)))),
        "a retirement in the database needs no note"
    );
}

/// **A move whose row will not commit is put back**, and the next start
/// makes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_move_that_will_not_commit_is_put_back() {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);

    let memory = Arc::new(Memory::new());
    let db = crate::Db::open(format!("file:migrate-commit-{n}?mode=memory&cache=shared"))
        .expect("a database")
        .without_default_desk();
    let config = db.load().await.expect("a load");
    let shared = Shared::from_config(&config, memory.clone()).expect("a desk");
    shared.set_db(db.clone());
    shared.shared().set_tracks_directory(PathBuf::from(TRACKS));

    let id = old(&shared, &memory, "Take.wav", Some(b"take"));

    db.fail_next_commit();
    super::at_startup(&shared).await;

    assert_eq!(shared.shared().recording(id).unwrap().file, "Take.wav");
    assert_eq!(memory.read(&at("Take.wav")).unwrap(), b"take");
    assert!(!memory.exists(&at(&audio(id))));

    super::at_startup(&shared).await;

    assert_eq!(shared.shared().recording(id).unwrap().file, audio(id));
    assert_eq!(memory.read(&at(&audio(id))).unwrap(), b"take");
}

/// **The Library keeps calling a recording what it called it before.** Before
/// the move the Library read a recording's name off its file, so the file's
/// old stem is what it becomes, whatever the take once stored as its name.
#[test]
fn a_moved_recording_is_named_after_its_old_file() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let named = RecordingId::random();
    let stamped = format!("20260921T163524-{named}-tts at Pre-fader.wav");
    state.add_library_recording(named, &IMPORTED, 1);
    state.relocate_recording(
        named,
        stamped.clone(),
        String::new(),
        "tts at Pre-fader".to_owned(),
    );
    memory.write(&at(&stamped), b"named").unwrap();

    let unnamed = old(&shared, &memory, "Take 2.wav", Some(b"unnamed"));

    assert!(run(&state, false, &retired::Known::new()));

    let row = state.recording(named).unwrap();
    assert_eq!(row.file, audio(named));
    assert_eq!(
        row.library_name(),
        format!("20260921T163524-{named}-tts at Pre-fader")
    );
    assert_eq!(state.recording(unnamed).unwrap().library_name(), "Take 2");
}

/// Log lines, captured as text.
#[derive(Clone, Default)]
struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// **A recording whose file is missing is warned about on the first run
/// only**, not again on every start after it.
#[test]
fn a_missing_file_is_warned_about_once() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    old(&shared, &memory, "Lost.wav", None);
    memory
        .write(&at("keep.txt"), b"so the folder is there")
        .unwrap();

    let warned = |first: bool| {
        let capture = Capture::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(capture.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert!(run(&state, first, &retired::Known::new()));
        });
        let text = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        text.contains("Lost.wav")
    };

    assert!(warned(true), "the first run says the file is missing");
    assert!(!warned(false), "a later start says it again");
}

/// **The waveform summary an earlier desk wrote beside a take goes with the
/// move**, whether this run moved the file or an earlier one did; a summary
/// beside nothing that moves, and the one kept by identifier, stay.
#[test]
fn a_summary_beside_moved_audio_is_removed() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let moving = old(&shared, &memory, "Drums/Kick.wav", Some(b"kick"));
    memory
        .write(&at("Drums/Kick.peaks"), b"old summary")
        .unwrap();
    let kept = state.track_files().peaks_path(moving).unwrap();
    memory.write(&kept, b"summary").unwrap();

    let halfway = old(&shared, &memory, "Snare.wav", None);
    memory.write(&at(&audio(halfway)), b"snare").unwrap();
    memory.write(&at("Snare.peaks"), b"old summary").unwrap();

    memory.write(&at("Other.peaks"), b"nobody's").unwrap();

    assert!(run(&state, false, &retired::Known::new()));

    assert!(!memory.exists(&at("Drums/Kick.peaks")));
    assert!(!memory.exists(&at("Snare.peaks")));
    assert!(!memory.is_dir(&at("Drums")), "the summary kept its folder");
    assert!(memory.exists(&at("Other.peaks")));
    assert_eq!(memory.read(&kept).unwrap(), b"summary");
}

/// **A FLAC take keeps its container.** One already at its identifier is
/// left alone rather than moved to the WAV name, and one from an older
/// layout moves to its identifier as a FLAC.
#[test]
fn a_flac_take_stays_a_flac() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();

    let placed = RecordingId::random();
    let placed_file = crate::tracks::flac_file(placed);
    state.add_library_recording(placed, &IMPORTED, 1);
    state.relocate_recording(placed, placed_file.clone(), String::new(), String::new());
    memory.write(&at(&placed_file), b"placed").expect("a write");

    let older = old(&shared, &memory, "Drums/Kick.flac", Some(b"older"));

    assert!(run(&state, true, &retired::Known::new()));

    assert_eq!(state.recording(placed).unwrap().file, placed_file);
    assert_eq!(memory.read(&at(&placed_file)).unwrap(), b"placed");
    assert!(!memory.exists(&at(&audio(placed))));

    let moved = crate::tracks::flac_file(older);
    assert_eq!(state.recording(older).unwrap().file, moved);
    assert_eq!(state.recording(older).unwrap().library_name(), "Kick");
    assert_eq!(memory.read(&at(&moved)).unwrap(), b"older");
}

/// **A file several recordings name stays where it is**: it can be in place
/// for one of them only, so moving it would leave the other naming nothing.
#[test]
fn a_shared_file_is_not_moved() {
    let memory = Arc::new(Memory::new());
    let shared = desk(memory.clone());
    let state = shared.shared();
    let first = old(&shared, &memory, "Take.wav", Some(b"audio"));
    let second = old(&shared, &memory, "Take.wav", None);

    assert!(run(&state, false, &retired::Known::new()));

    assert_eq!(state.recording(first).unwrap().file, "Take.wav");
    assert_eq!(state.recording(second).unwrap().file, "Take.wav");
    assert!(memory.exists(&at("Take.wav")));
}
