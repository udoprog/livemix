//! The once-only move of recordings onto the disk as the Library showed them,
//! run against real files in a takes folder on the disk. Its own binary, and
//! confined like `tests/sandbox.rs`, so that it can only ever touch the
//! temporary folder it makes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use livemix::storage::Disk;
use livemix::testing::Library;

/// A WAV of four silent frames, as a real take is laid out.
fn wav() -> Vec<u8> {
    let frames = 4u32;
    let bytes = frames * 4;

    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&3u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&32u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    wav.extend(std::iter::repeat_n(0u8, bytes as usize));
    wav
}

/// Every file under `root`, by its path under it, with what it holds.
fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_owned()];

    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("a folder to read") {
            let path = entry.expect("an entry").path();

            if path.is_dir() {
                pending.push(path);
                continue;
            }

            let relative = path
                .strip_prefix(root)
                .expect("under the root")
                .to_string_lossy()
                .replace('\\', "/");

            found.insert(relative, std::fs::read(&path).expect("a file to read"));
        }
    }

    found
}

/// **The move onto the disk, on the disk**: each take goes into the folder it
/// was filed under and takes the name it was given, its identifier-keyed waveform summary
/// staying in the peaks directory; one removed from the Library moves too and stays removed where it
/// went; one whose place is taken and one whose name no file can have stay
/// exactly where they were and are answered; one never filed or named is not
/// touched. What moved is in the database straight away, and a second start
/// does nothing at all.
#[tokio::test(flavor = "multi_thread")]
async fn recordings_move_onto_the_disk_once_and_only_as_far_as_they_can() {
    let root = tempfile::tempdir().expect("a folder to confine to");
    livemix::sandbox::confine(root.path()).expect("confining this process");

    let tracks: PathBuf = root.path().join("takes");
    std::fs::create_dir_all(&tracks).unwrap();

    for name in ["filed", "taken", "refused", "removed", "left"] {
        std::fs::write(tracks.join(format!("{name}.wav")), wav()).unwrap();
    }

    let database = root.path().join("desk.db");
    let storage: Arc<dyn livemix::Storage> = Arc::new(Disk);

    let (filed, taken, refused, removed, left) = {
        let db = livemix::Db::open(&database).expect("a database on the disk");
        let library = Library::open(db, storage.clone(), &tracks, &root.path().join("peaks"))
            .await
            .expect("a desk");

        let filed = library.add("filed.wav", "Drums", "Kick");
        let taken = library.add("taken.wav", "Drums", "Kick");
        let refused = library.add("refused.wav", "", "a: b");
        let removed = library.add("removed.wav", "Out", "Gone take");
        let left = library.add("left.wav", "", "");

        for (id, marker) in [
            (filed, "filed"),
            (taken, "taken"),
            (refused, "refused"),
            (removed, "removed"),
            (left, "left"),
        ] {
            let path = library.peaks_path(id).expect("a summary path");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, marker.as_bytes()).unwrap();
        }

        library.remove_in_place(removed).await.expect("a removal");
        library.flush().await.expect("a flush");

        (filed, taken, refused, removed, left)
    };

    let before = snapshot(&tracks);
    let summaries = snapshot(&root.path().join("peaks"));

    {
        let db = livemix::Db::open(&database).expect("the database again");
        let library = Library::open(db, storage.clone(), &tracks, &root.path().join("peaks"))
            .await
            .expect("the desk again");

        let mut unmoved = library
            .move_onto_disk()
            .await
            .expect("the first start moves");

        unmoved.sort_by(|a, b| a.file.cmp(&b.file));

        let unmoved = unmoved
            .into_iter()
            .map(|unmoved| (unmoved.file, unmoved.wanted, unmoved.refusal))
            .collect::<Vec<_>>();

        assert_eq!(
            unmoved,
            [
                (
                    "refused.wav".to_owned(),
                    "a: b.wav".to_owned(),
                    api::LibraryRefusal::Reserved
                ),
                (
                    "taken.wav".to_owned(),
                    "Drums/Kick.wav".to_owned(),
                    api::LibraryRefusal::Exists
                ),
            ]
        );
    }

    let after = snapshot(&tracks);

    let expected = BTreeMap::from([
        ("Drums/Kick.wav".to_owned(), before["filed.wav"].clone()),
        ("taken.wav".to_owned(), before["taken.wav"].clone()),
        ("refused.wav".to_owned(), before["refused.wav"].clone()),
        (
            "Out/Gone take.wav".to_owned(),
            before["removed.wav"].clone(),
        ),
        ("left.wav".to_owned(), before["left.wav"].clone()),
    ]);

    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    assert_eq!(after, expected, "a file changed as well as moving");
    assert_eq!(snapshot(&root.path().join("peaks")), summaries);

    let db = livemix::Db::open(&database).expect("the database a third time");
    let library = Library::open(db, storage.clone(), &tracks, &root.path().join("peaks"))
        .await
        .expect("the desk a third time");

    let file = |id| library.row(id).expect("the row").file;

    assert_eq!(file(filed), "Drums/Kick.wav");
    assert_eq!(file(taken), "taken.wav");
    assert_eq!(file(refused), "refused.wav");
    assert_eq!(file(left), "left.wav");

    let gone = library.row(removed).expect("the removed row");
    assert_eq!(gone.file, "Out/Gone take.wav");
    assert!(gone.removed);
    assert_eq!(
        library.removed().await.expect("the removed list"),
        ["Out/Gone take.wav"],
        "still removed, where it went"
    );

    assert_eq!(
        library.move_onto_disk().await,
        None,
        "a second start moves nothing"
    );
    assert_eq!(snapshot(&tracks), after, "a second start changed the disk");
    assert_eq!(file(filed), "Drums/Kick.wav");
    assert_eq!(file(taken), "taken.wav");

    assert!(livemix::sandbox::take_escapes().is_empty());
}
