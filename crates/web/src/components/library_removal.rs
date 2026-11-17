//! **What a removal from the Library takes with it**, counted from what the
//! Library shows and worded for the warning that asks first, so nobody
//! removes or deletes more than they were told.

use std::collections::BTreeSet;

use api::RecordingId;

use super::library_names::recording_name;
use crate::l10n::{Phrases, args};

/// How many recordings are named before the rest are only counted.
const NAMED: usize = 5;

/// Folders and recordings a removal takes, beyond what its prompt names.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Going {
    pub(crate) folders: usize,
    /// The recordings' names, in alphabetical order.
    pub(crate) names: Vec<String>,
    /// The takes on the lanes still playing those recordings.
    pub(crate) takes: usize,
    /// How many folders the removal was asked for.
    pub(crate) asked: usize,
}

impl Going {
    /// What removing the folders `picked` takes: every folder inside them,
    /// and every recording filed anywhere under them, with the recordings
    /// `alongside` that are removed with them.
    pub(crate) fn of_folders(
        l10n: &Phrases,
        picked: &[&str],
        alongside: &[RecordingId],
        folders: &[String],
        recordings: &[api::LibraryRecording],
    ) -> Self {
        let under = |folder: &str| {
            picked.iter().any(|p| {
                folder != *p
                    && folder
                        .strip_prefix(*p)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        };
        let filed = |folder: &str| picked.contains(&folder) || under(folder);

        let inside = folders
            .iter()
            .filter(|f| under(f) && !picked.contains(&f.as_str()))
            .collect::<BTreeSet<_>>();

        let going = recordings
            .iter()
            .filter(|r| filed(&r.folder) || alongside.contains(&r.recording_id))
            .map(|r| r.recording_id)
            .collect::<Vec<RecordingId>>();

        let mut going = Self::of(l10n, inside.len(), &going, recordings);
        going.asked = picked.len();
        going
    }

    fn of(
        l10n: &Phrases,
        folders: usize,
        going: &[RecordingId],
        recordings: &[api::LibraryRecording],
    ) -> Self {
        let going = recordings
            .iter()
            .filter(|r| going.contains(&r.recording_id))
            .collect::<Vec<_>>();

        let mut names = going
            .iter()
            .map(|r| recording_name(l10n, r))
            .collect::<Vec<_>>();
        names.sort_by_key(|name| name.to_lowercase());

        Self {
            folders,
            names,
            takes: going.iter().map(|r| r.uses.len()).sum(),
            asked: 1,
        }
    }

    pub(crate) fn has_recordings(&self) -> bool {
        !self.names.is_empty()
    }

    /// **The warning's words** for sending these to Trash, or for deleting
    /// their audio from the disk.
    pub(crate) fn cost(&self, l10n: &Phrases, contents: api::FolderContents) -> String {
        let delete = contents == api::FolderContents::Delete;

        if self.folders == 0 && self.names.is_empty() {
            return l10n
                .text(if self.asked > 1 {
                    "folders-remove-cost"
                } else {
                    "folder-remove-cost"
                })
                .to_string();
        }

        let folders = l10n.msg("folder-going-folders", &args([("count", self.folders)]));
        let recordings = l10n.msg(
            "folder-going-recordings",
            &args([("count", self.names.len())]),
        );

        let what = match (self.folders, self.names.len()) {
            (_, 0) => folders,
            (0, _) => recordings,
            _ => l10n.msg(
                "folder-going-both",
                &args([("folders", folders), ("recordings", recordings)]),
            ),
        };

        let mut cost = if self.names.is_empty() {
            l10n.msg(
                if delete {
                    "folder-going-deleted"
                } else {
                    "folder-going-removed"
                },
                &args([("what", what)]),
            )
        } else {
            let mut names = self
                .names
                .iter()
                .take(NAMED)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");

            if self.names.len() > NAMED {
                names = l10n.msg(
                    "folder-going-more",
                    &args([
                        ("names", names),
                        ("count", (self.names.len() - NAMED).to_string()),
                    ]),
                );
            }

            l10n.msg(
                if delete {
                    "folder-going-deleted-named"
                } else {
                    "folder-going-removed-named"
                },
                &args([("what", what), ("names", names)]),
            )
        };

        if !self.names.is_empty() {
            cost.push(' ');
            cost.push_str(&l10n.msg(
                if delete {
                    "folder-delete-cost"
                } else {
                    "folder-remove-trash-cost"
                },
                &args([("count", self.names.len())]),
            ));
        }

        if self.takes > 0 {
            cost.push(' ');
            cost.push_str(&l10n.msg(
                if delete {
                    "folder-delete-takes"
                } else {
                    "folder-remove-takes"
                },
                &args([("count", self.takes)]),
            ));
        }

        cost
    }
}

#[cfg(test)]
mod tests;
