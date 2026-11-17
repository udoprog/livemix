use api::{FolderContents, LibraryUse, RecordingId, SnippetId, TrackId};

use super::Going;
use crate::l10n::Locale;

fn recording(id: u64, name: &str, folder: &str, uses: usize) -> api::LibraryRecording {
    api::LibraryRecording {
        recording_id: RecordingId::new(id),
        file: format!("{id}.wav"),
        name: name.to_owned(),
        folder: folder.to_owned(),
        rate: 48_000,
        signal: api::Signal::default(),
        channels: 1,
        format: api::SampleFormat::default(),
        frames: 0,
        started: 0,
        modified: 0,
        uses: (0..uses)
            .map(|n| LibraryUse {
                track_id: TrackId::new(n as _),
                snippet_id: SnippetId::new(n as _),
            })
            .collect(),
        too_loud: false,
        clipped: false,
    }
}

fn folders(names: &[&str]) -> Vec<String> {
    names.iter().map(|f| (*f).to_owned()).collect()
}

/// **A folder's warning says exactly what goes**: the folders inside it, the
/// recordings filed anywhere under it by name, and the takes still playing
/// them, the names in alphabetical order, and nothing from a folder beside
/// it of a longer name.
#[test]
fn a_folder_warning_names_every_folder_and_recording_inside_it() {
    let l10n = crate::l10n::phrases(Locale::EN_US);
    let all = folders(&["Gig", "Gig/Set", "Gig/Set/Late", "Gigs"]);
    let recordings = [
        recording(2, "Snare", "Gig/Set/Late", 1),
        recording(1, "Kick", "Gig", 2),
        recording(3, "Elsewhere", "Gigs", 4),
    ];

    let going = Going::of_folders(&l10n, &["Gig"], &[], &all, &recordings);
    assert_eq!(going.folders, 2);
    assert_eq!(going.names, ["Kick", "Snare"]);
    assert_eq!(going.takes, 3);

    assert_eq!(
        going.cost(&l10n, FolderContents::Trash),
        "Also removed: 2 folders and 2 recordings: Kick, Snare. The recordings go to Trash, \
         where their audio files stay until you delete them, and they can be restored from \
         there. 3 takes on the lanes still play this audio. They will show as broken until it \
         is restored from Trash."
    );
    assert_eq!(
        going.cost(&l10n, FolderContents::Delete),
        "Also deleted: 2 folders and 2 recordings: Kick, Snare. Their audio is deleted for \
         good and cannot be brought back. 3 takes on the lanes still play this audio. They \
         will show as broken for good."
    );
}

/// **Many recordings are counted past the first few names**, and a folder
/// holding only folders or nothing says so.
#[test]
fn a_long_list_is_cut_short_and_an_empty_folder_says_nothing_else_goes() {
    let l10n = crate::l10n::phrases(Locale::EN_US);
    let all = folders(&["Gig", "Gig/Set", "Empty"]);
    let recordings = (1..=7)
        .map(|n| recording(n, &format!("Take {n}"), "Gig", 0))
        .collect::<Vec<_>>();

    assert_eq!(
        Going::of_folders(&l10n, &["Gig"], &[], &all, &recordings)
            .cost(&l10n, FolderContents::Trash),
        "Also removed: 1 folder and 7 recordings: Take 1, Take 2, Take 3, Take 4, Take 5 and \
         2 more. The recordings go to Trash, where their audio files stay until you delete \
         them, and they can be restored from there."
    );

    let only_folders = Going::of_folders(&l10n, &["Gig"], &[], &all, &[]);
    assert!(!only_folders.has_recordings());
    assert_eq!(
        only_folders.cost(&l10n, FolderContents::Trash),
        "Also removed: 1 folder."
    );
    let one = [recording(9, "Bass", "Old", 1)];
    assert_eq!(
        Going::of_folders(&l10n, &["Old"], &[], &all, &one).cost(&l10n, FolderContents::Trash),
        "Also removed: 1 recording: Bass. The recording goes to Trash, where its audio file \
         stays until you delete it, and it can be restored from there. 1 take on the lanes \
         still plays this audio. It will show as broken until it is restored from Trash."
    );
    assert_eq!(
        Going::of_folders(&l10n, &["Old"], &[], &all, &one).cost(&l10n, FolderContents::Delete),
        "Also deleted: 1 recording: Bass. Its audio is deleted for good and cannot be brought \
         back. 1 take on the lanes still plays this audio. It will show as broken for good."
    );
    assert_eq!(
        Going::of_folders(&l10n, &["Empty"], &[], &all, &recordings)
            .cost(&l10n, FolderContents::Trash),
        "The folder is empty, so nothing else is removed."
    );
}

/// **Several folders and recordings picked together are warned about as
/// one**: a folder inside another picked one is counted once, and a picked
/// recording is named beside what the folders hold.
#[test]
fn a_selection_of_folders_and_recordings_is_warned_about_as_one() {
    let l10n = crate::l10n::phrases(Locale::EN_US);
    let all = folders(&["Gig", "Gig/Set", "Old", "Empty"]);
    let recordings = [
        recording(1, "Kick", "Gig/Set", 0),
        recording(2, "Loose", "", 0),
        recording(3, "Old one", "Old", 0),
    ];

    let going = Going::of_folders(
        &l10n,
        &["Gig", "Old"],
        &[recordings[1].recording_id],
        &all,
        &recordings,
    );
    assert_eq!(going.folders, 1);
    assert_eq!(going.names, ["Kick", "Loose", "Old one"]);

    let going = Going::of_folders(&l10n, &["Empty", "Old/None"], &[], &all, &[]);
    assert_eq!(
        going.cost(&l10n, FolderContents::Trash),
        "The folders are empty, so nothing else is removed."
    );
}
