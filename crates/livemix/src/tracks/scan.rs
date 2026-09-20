//! **Finding recordings in the takes folder that nothing names**: files put
//! there by hand, or left behind by a database that was lost. Each one becomes
//! a Library recording where it lies -- nothing is copied, moved, renamed or
//! deleted.
//!
//! Everything goes through the desk's own [`Storage`] and its configured
//! takes folder, so a test desk looks at its memory and a confined one never
//! reaches past its sandbox.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result};
use parking_lot::Mutex;

use crate::shared::{Shared, SharedState};
use crate::storage::Storage;

use super::{file, import, midi, retired, tree};

/// The look through the takes folder, and how the last one went.
#[derive(Default)]
pub(crate) struct Scanner {
    state: Mutex<api::LibraryScanEvent>,
}

impl Scanner {
    /// Where the look stands, as the pages are told it.
    pub(crate) fn snapshot(&self) -> api::LibraryScanEvent {
        self.state.lock().clone()
    }

    /// Bumped on every change, so a connection sends only what moved.
    pub(crate) fn revision(&self) -> u64 {
        self.state.lock().revision
    }

    /// Start a look, unless one is already running.
    fn begin(&self) -> bool {
        let mut state = self.state.lock();

        if state.running {
            return false;
        }

        *state = api::LibraryScanEvent {
            revision: state.revision + 1,
            running: true,
            unmoved: std::mem::take(&mut state.unmoved),
            ..api::LibraryScanEvent::default()
        };

        true
    }

    fn update(&self, update: impl FnOnce(&mut api::LibraryScanEvent)) {
        let mut state = self.state.lock();
        update(&mut state);
        state.revision += 1;
    }
}

/// The one-off job that moves recordings onto the disk as the Library shows
/// them; see [`super::library_files::migrate`].
const MIGRATION: &str = "library-on-disk";

/// **Look through the takes folder in the background**, unless a look is
/// already running -- a second request joins that one, since it is already
/// telling every page how it goes. Answers whether this call started one.
pub(crate) fn start(shared: &Shared) -> bool {
    start_with(shared, false)
}

/// The same, at startup: first moving every recording onto the disk as the
/// Library shows it, the once this desk has not done so yet.
pub(crate) fn start_at_startup(shared: &Shared) -> bool {
    start_with(shared, true)
}

fn start_with(shared: &Shared, migrating: bool) -> bool {
    let scanner = shared.shared().library_scan().clone();

    if !scanner.begin() {
        return false;
    }

    let shared = shared.clone();

    tokio::spawn(async move {
        if migrating {
            if let Some(unmoved) = migrate_once(&shared).await {
                scanner.update(|state| state.unmoved = unmoved);
            }
        }

        let scanning = scanner.clone();
        let db = shared.shared().db();
        let known = retired::known(db.as_ref()).await;

        let result = blocking::spawn("library-scan", move || {
            scan(&shared.shared(), &scanning, &known)
        })
        .await;

        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(?error, "Looking through the takes folder"),
            Err(error) => tracing::warn!(?error, "Looking through the takes folder"),
        }

        scanner.update(|state| state.running = false);
    });

    true
}

/// **Move every recording onto the disk as the Library shows it, unless this
/// desk already has**, answering what could not be moved -- or `None` when
/// there was nothing to do.
pub(crate) async fn migrate_once(shared: &Shared) -> Option<Vec<api::LibraryUnmoved>> {
    let db = shared.shared().db()?;

    match db.is_done(MIGRATION).await {
        Ok(false) => {}
        Ok(true) => return None,
        Err(error) => {
            tracing::warn!(
                ?error,
                "Could not tell whether recordings were moved onto the disk"
            );
            return None;
        }
    }

    let moving = shared.clone();

    let unmoved = match super::library_files::run("library-on-disk", move || {
        super::library_files::migrate(&moving.shared())
    })
    .await
    {
        Ok(unmoved) => unmoved,
        Err(error) => {
            tracing::warn!(?error, "Moving recordings onto the disk");
            return None;
        }
    };

    if let Err(error) = db.set_done(MIGRATION).await {
        tracing::warn!(
            ?error,
            "Could not write down that recordings were moved onto the disk"
        );
    }

    if !unmoved.is_empty() {
        tracing::warn!(
            count = unmoved.len(),
            "Some recordings could not be moved onto the disk as the Library shows them"
        );
    }

    Some(unmoved)
}

/// What looking at one file came to.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// A new Library recording.
    Found,
    /// Something a row already names, or a take being written right now.
    Known,
    Skipped(api::LibraryScanProblem),
}

/// Look through the takes folder once, telling `scanner` how it goes. The
/// retirements come in already read, because this runs on a blocking thread;
/// see [`retired::known`].
fn scan(state: &SharedState<'_>, scanner: &Scanner, known: &retired::Known) -> Result<()> {
    let files = state.track_files();

    if files.is_unset() {
        return Ok(());
    }

    let storage = files.storage();
    let tracks = files.directory();

    let removed = retired::list(storage, tracks, known)
        .context("Reading the removed recordings")?
        .into_iter()
        .map(|take| take.file)
        .collect::<HashSet<_>>();

    let mut candidates = Vec::new();

    tree::walk(
        storage,
        tracks,
        &mut |path, relative| {
            if is_candidate(tree::file_name_of(&relative)) && !removed.contains(&relative) {
                candidates.push((path.to_owned(), relative));
            }
        },
        &mut |_, _| {},
    )?;

    scanner.update(|scan| scan.total = candidates.len() as u64);

    for (path, relative) in candidates {
        let outcome = consider(state, storage, &path, &relative);

        scanner.update(|scan| {
            scan.checked += 1;

            match outcome {
                Outcome::Found => scan.found += 1,
                Outcome::Known => {}
                Outcome::Skipped(problem) => scan.skipped.push(api::LibraryScanSkipped {
                    file: relative,
                    problem,
                }),
            }
        });
    }

    Ok(())
}

/// Whether a name is a take's audio or notes, rather than a waveform summary,
/// a note, a temporary or anything else.
fn is_candidate(name: &str) -> bool {
    if name.starts_with('.') {
        return false;
    }

    let Some((_, extension)) = name.rsplit_once('.') else {
        return false;
    };

    extension.eq_ignore_ascii_case(file::WAV) || extension.eq_ignore_ascii_case(midi::MIDI)
}

/// Look at one file, and add it to the Library if nothing names it yet.
fn consider(
    state: &SharedState<'_>,
    storage: &dyn Storage,
    path: &Path,
    relative: &str,
) -> Outcome {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(relative);

    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);

    let written = file::stem_recording_id(stem);

    if known(state, relative, written) {
        return Outcome::Known;
    }

    let described = if name
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case(midi::MIDI))
    {
        match storage.read(path) {
            Ok(bytes) => import::describe(&bytes).map_err(|_| api::LibraryScanProblem::NotAudio),
            Err(_) => Err(api::LibraryScanProblem::Unreadable),
        }
    } else {
        match storage.open(path) {
            Ok(handle) => {
                import::describe_wav_from(handle).map_err(|_| api::LibraryScanProblem::NotAudio)
            }
            Err(_) => Err(api::LibraryScanProblem::Unreadable),
        }
    };

    let imported = match described {
        Ok(imported) => imported,
        Err(problem) => return Outcome::Skipped(problem),
    };

    let recording_id = written.unwrap_or_else(api::RecordingId::random);

    let started = file::stem_started(stem)
        .filter(|_| written.is_some())
        .unwrap_or_else(file::now_millis);

    let title = match written {
        Some(_) => String::new(),
        None => stem.to_owned(),
    };

    let folder = relative
        .rsplit_once('/')
        .map_or_else(String::new, |(folder, _)| folder.to_owned());

    match state.add_found_recording(
        recording_id,
        relative.to_owned(),
        title,
        folder,
        &imported,
        started,
    ) {
        true => {
            tracing::info!(file = relative, "Found a recording in the takes folder");
            Outcome::Found
        }
        false => Outcome::Known,
    }
}

/// Whether a row already names this file, or the recording its name says it
/// is -- which is also how a take being recorded right now is told apart: its
/// row exists from the moment it starts, before its file has a name.
fn known(state: &SharedState<'_>, relative: &str, written: Option<api::RecordingId>) -> bool {
    let recordings = state.recordings().lock();

    written.is_some_and(|id| recordings.contains_key(&id))
        || recordings
            .values()
            .any(|recording| recording.file == relative)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::{Scanner, scan};
    use crate::storage::{Memory, Storage};
    use crate::tracks::{file, retired, wav};

    const TRACKS: &str = "/takes";

    /// A short WAV livemix can read.
    fn wav() -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());

        {
            let mut writer = wav::Writer::new(
                &mut cursor,
                wav::WavSpec {
                    channels: 1,
                    sample_rate: 48_000,
                    bits_per_sample: 32,
                    sample_format: wav::SampleFormat::Float,
                },
            )
            .expect("a writer");

            for _ in 0..10 {
                writer.write_sample(0.0f32).expect("a sample");
            }

            writer.finalize().expect("a finished wav");
        }

        cursor.into_inner()
    }

    /// **What is picked up, and what is left alone.** Audio nothing names is
    /// added where it lies, subfolders included; what is marked removed, the
    /// folder earlier desks moved removed takes into, waveform summaries,
    /// hidden files, what a row already names and a take being recorded right
    /// now are all left out; a file livemix cannot read is reported rather
    /// than failing the look. Nothing is moved.
    #[test]
    fn a_look_adds_only_what_nothing_names() {
        let config = crate::config::Config::new();
        let memory = Arc::new(Memory::new());
        let shared = crate::shared::Shared::from_config(&config, memory.clone()).expect("a desk");
        let state = shared.shared();
        let tracks = Path::new(TRACKS);
        state.set_tracks_directory(tracks.to_path_buf());

        let audio = wav();
        let put = |name: &str, bytes: &[u8]| {
            memory.write(&tracks.join(name), bytes).expect("a write");
        };

        put("found.wav", &audio);
        put("found.peaks", b"summary");
        put("sub/deep.wav", &audio);
        put("broken.wav", b"not a wav at all");
        put("removed/legacy.wav", &audio);
        put(".hidden.wav", &audio);
        put("gone.wav", &audio);
        retired::retire(
            &*memory,
            tracks,
            &tracks.join("gone.wav"),
            api::RetiredPass::LibraryRemoved,
            retired::Recorded::No,
        )
        .expect("a retirement");

        let imported = crate::tracks::import::describe(&audio).expect("a wav");

        let named = api::RecordingId::random();
        state.add_library_recording(named, &imported, 1_000);
        put(&file::wav_name(&file::stem(1_000, named)), &audio);

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");
        let (live, _) = state
            .begin_recording(track_id, 0, 48_000, api::Signal::Audio, 1, 2_000)
            .expect("a take being recorded");
        put(&file::wav_name(&file::stem(2_000, live)), &audio);

        let lost = api::RecordingId::random();
        let stamp = 1_789_000_000_000;
        let lost_name = file::wav_name(&file::stem(stamp, lost));
        put(&lost_name, &audio);

        let scanner = Scanner::default();
        scan(&state, &scanner, &retired::Known::new()).expect("a look");
        let event = scanner.snapshot();

        assert_eq!(event.total, 6, "{event:?}");
        assert_eq!(event.checked, 6);
        assert_eq!(event.found, 3);
        assert_eq!(
            event.skipped,
            [api::LibraryScanSkipped {
                file: "broken.wav".to_owned(),
                problem: api::LibraryScanProblem::NotAudio,
            }]
        );

        let recordings = state.recordings().lock();
        let by_file = |file: &str| recordings.values().find(|r| r.file == file).cloned();

        let found = by_file("found.wav").expect("the file dropped in");
        assert_eq!(found.name, "found");
        assert_eq!(found.folder, "");

        let deep = by_file("sub/deep.wav").expect("the file in a subfolder");
        assert_eq!(deep.folder, "sub");

        let back = by_file(&lost_name).expect("the take a lost database named");
        assert_eq!(back.id, lost, "a take livemix wrote keeps its own id");
        assert_eq!(back.started, stamp);

        for left in [
            "gone.wav",
            "removed/legacy.wav",
            ".hidden.wav",
            "found.peaks",
        ] {
            assert!(by_file(left).is_none(), "{left} was picked up");
        }

        assert_eq!(recordings.len(), 5, "two there before, three found");
        drop(recordings);

        for kept in [
            "found.wav",
            "sub/deep.wav",
            "broken.wav",
            "removed/legacy.wav",
            "gone.wav",
        ] {
            assert!(memory.open(&tracks.join(kept)).is_ok(), "{kept} moved");
        }
    }

    /// **A second look run while one is going joins it** rather than starting
    /// over.
    #[test]
    fn a_second_look_joins_the_first() {
        let scanner = Scanner::default();
        assert!(scanner.begin());
        assert!(!scanner.begin());
        scanner.update(|state| state.running = false);
        assert!(scanner.begin());
    }

    /// The stamp a take is named with reads back as when it started.
    #[test]
    fn a_stamp_reads_back_as_when_it_started() {
        let id = api::RecordingId::new(0xf800_0000_0000_0000);

        for started in [0, 1_789_000_000_000, 951_782_400_000] {
            assert_eq!(file::stem_started(&file::stem(started, id)), Some(started));
        }

        assert_eq!(file::stem_started("my song"), None);
    }
}
