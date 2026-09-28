//! The move of recordings into the identifier layout at startup, run against
//! real files in a takes folder on the disk. Its own binary, and confined like
//! `tests/sandbox.rs`, so that it can only ever touch the temporary folder it
//! makes.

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

/// **The move into the identifier layout, on the disk**: each take goes to
/// its identifier, byte for byte, keeping the name and folder its old path
/// gave it; one removed from the Library moves too and stays removed where it
/// went; one already moved by a start that stopped halfway has its row
/// finished; its identifier-keyed waveform summary is not touched; a file no
/// row names stays where it is; and the directories become Library folders,
/// those moving empties removed. A second start changes nothing at all.
#[tokio::test(flavor = "multi_thread")]
async fn recordings_move_to_their_identifier_once() {
    let root = tempfile::tempdir().expect("a folder to confine to");
    livemix::sandbox::confine(root.path()).expect("confining this process");

    let tracks: PathBuf = root.path().join("takes");

    for file in [
        "Take 1.wav",
        "Drums/Kit/Kick.wav",
        "Out/Gone.wav",
        "stray.wav",
    ] {
        let path = tracks.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, wav()).unwrap();
    }

    std::fs::create_dir_all(tracks.join("Empty")).unwrap();

    let database = root.path().join("desk.db");
    let storage: Arc<dyn livemix::Storage> = Arc::new(Disk);
    let peaks = root.path().join("peaks");

    let (top, kick, gone, halfway) = {
        let db = livemix::Db::open(&database).expect("a database on the disk");
        let library = Library::open(db, storage.clone(), &tracks, &peaks)
            .await
            .expect("a desk");

        let top = library.add("Take 1.wav");
        let kick = library.add("Drums/Kit/Kick.wav");
        let gone = library.add("Out/Gone.wav");
        let halfway = library.add("Bass/Line.wav");

        let moved = tracks.join(Library::recording_file(halfway));
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::write(&moved, wav()).unwrap();

        for id in [top, kick, gone, halfway] {
            let path = library.peaks_path(id).expect("a summary path");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, id.to_string()).unwrap();
        }

        library.remove_in_place(gone).await.expect("a removal");
        library.flush().await.expect("a flush");

        (top, kick, gone, halfway)
    };

    let before = snapshot(&tracks);
    let summaries = snapshot(&peaks);

    {
        let db = livemix::Db::open(&database).expect("the database again");
        let library = Library::open(db, storage.clone(), &tracks, &peaks)
            .await
            .expect("the desk again");

        library.migrate().await;
        library.flush().await.expect("a flush");
    }

    let after = snapshot(&tracks);
    let at = |id| Library::recording_file(id);

    let expected = BTreeMap::from([
        (at(top), before["Take 1.wav"].clone()),
        (at(kick), before["Drums/Kit/Kick.wav"].clone()),
        (at(gone), before["Out/Gone.wav"].clone()),
        (at(halfway), before[&at(halfway)].clone()),
        ("stray.wav".to_owned(), before["stray.wav"].clone()),
    ]);

    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    assert_eq!(after, expected, "a file changed as well as moving");
    assert_eq!(snapshot(&peaks), summaries);
    assert!(!tracks.join("Drums").exists(), "an emptied folder stays");
    assert!(
        tracks.join("Empty").is_dir(),
        "a folder nothing moved out of is gone"
    );

    let db = livemix::Db::open(&database).expect("the database a third time");
    let library = Library::open(db, storage.clone(), &tracks, &peaks)
        .await
        .expect("the desk a third time");

    let row = |id| library.row(id).expect("the row");

    for (id, name, folder) in [
        (top, "Take 1", ""),
        (kick, "Kick", "Drums/Kit"),
        (gone, "Gone", "Out"),
        (halfway, "Line", "Bass"),
    ] {
        let row = row(id);
        assert_eq!(row.file, at(id));
        assert_eq!((row.name.as_str(), row.folder.as_str()), (name, folder));
    }

    assert!(row(gone).removed);
    assert_eq!(
        library.removed().await.expect("the removed list"),
        [at(gone)],
        "still removed, where it went"
    );
    assert_eq!(
        library.folders(),
        ["Bass", "Drums", "Drums/Kit", "Empty", "Out"]
    );

    library.migrate().await;
    assert_eq!(snapshot(&tracks), after, "a second start changed the disk");
    assert_eq!(row(top).file, at(top));

    assert!(livemix::sandbox::take_escapes().is_empty());
}
