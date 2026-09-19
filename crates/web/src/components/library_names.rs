//! **What the desk will take as a recording's or a folder's name**, now that
//! both are the takes folder's own files and folders: checked here first so
//! the obvious cases never make the trip, though the desk has the last word,
//! and put in plain words when it refuses.

use yew::AttrValue;

use crate::l10n::L10n;

/// How long a file name may be, in bytes.
const LONGEST: usize = 250;

/// Characters a file name cannot hold on at least one filesystem.
const RESERVED: [char; 9] = ['/', '\\', '<', '>', ':', '"', '|', '?', '*'];

/// Why `name` cannot be a recording's name, or `None` when it can.
pub(crate) fn name_refusal(name: &str) -> Option<api::LibraryRefusal> {
    if name.trim().is_empty() {
        return Some(api::LibraryRefusal::Empty);
    }

    if name == "."
        || name == ".."
        || name.starts_with('.')
        || name != name.trim()
        || name.contains(RESERVED)
        || name.chars().any(char::is_control)
    {
        return Some(api::LibraryRefusal::Reserved);
    }

    (name.len() > LONGEST).then_some(api::LibraryRefusal::TooLong)
}

/// Why `folder`, a path of names joined by `/`, cannot be a folder.
pub(crate) fn folder_refusal(folder: &str) -> Option<api::LibraryRefusal> {
    if folder.split('/').next() == Some("removed") {
        return Some(api::LibraryRefusal::Reserved);
    }

    folder.split('/').find_map(name_refusal)
}

/// The folder beside `folder` called `name`: what renaming it makes.
pub(crate) fn sibling_folder(folder: &str, name: &str) -> String {
    match folder.rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/{name}"),
        None => name.to_owned(),
    }
}

/// A refusal in the words somebody mixing reads.
pub(crate) fn library_refusal(l10n: &L10n, refusal: api::LibraryRefusal) -> AttrValue {
    l10n.text(match refusal {
        api::LibraryRefusal::Empty => "library-refusal-empty",
        api::LibraryRefusal::Reserved => "library-refusal-reserved",
        api::LibraryRefusal::TooLong => "library-refusal-too-long",
        api::LibraryRefusal::Exists => "library-refusal-exists",
        api::LibraryRefusal::Missing => "library-refusal-missing",
        api::LibraryRefusal::NotEmpty => "library-refusal-not-empty",
        api::LibraryRefusal::Busy => "library-refusal-busy",
        api::LibraryRefusal::PermissionDenied => "library-refusal-permission",
        api::LibraryRefusal::ReadOnly => "library-refusal-read-only",
        api::LibraryRefusal::Failed => "library-refusal-failed",
    })
}

#[cfg(test)]
mod tests {
    use super::{folder_refusal, name_refusal, sibling_folder};

    #[test]
    fn a_name_the_disk_cannot_hold_is_caught_before_sending() {
        assert_eq!(name_refusal("Take 3"), None);
        assert_eq!(name_refusal(""), Some(api::LibraryRefusal::Empty));
        assert_eq!(name_refusal("a/b"), Some(api::LibraryRefusal::Reserved));
        assert_eq!(name_refusal(".x"), Some(api::LibraryRefusal::Reserved));
        assert_eq!(name_refusal("a?"), Some(api::LibraryRefusal::Reserved));
        assert_eq!(
            name_refusal(&"x".repeat(300)),
            Some(api::LibraryRefusal::TooLong)
        );
        assert_eq!(folder_refusal("Drums/Kit"), None);
        assert_eq!(
            folder_refusal("Drums//Kit"),
            Some(api::LibraryRefusal::Empty)
        );
        assert_eq!(
            folder_refusal("removed"),
            Some(api::LibraryRefusal::Reserved)
        );
        assert_eq!(sibling_folder("a/b", "c"), "a/c");
        assert_eq!(sibling_folder("a", "c"), "c");
    }
}
