//! **What the desk will take as a recording's or a folder's name**, checked
//! here first so the obvious cases never make the trip, though the desk has
//! the last word, and put in plain words when it refuses. Names are the
//! desk's own rows rather than files, so almost anything goes.

use wasm_bindgen::JsValue;
use yew::AttrValue;

use crate::l10n::{Phrases, args};

/// Why `name` cannot be a recording's name, or `None` when it can.
pub(crate) fn name_refusal(name: &str) -> Option<api::LibraryRefusal> {
    if name.trim().is_empty() {
        return Some(api::LibraryRefusal::Empty);
    }

    name.chars()
        .any(char::is_control)
        .then_some(api::LibraryRefusal::Reserved)
}

/// Why `name` cannot be one folder's own name: a recording's rules, and no
/// `/`, which separates a folder from the ones it is in.
pub(crate) fn folder_name_refusal(name: &str) -> Option<api::LibraryRefusal> {
    name_refusal(name).or_else(|| name.contains('/').then_some(api::LibraryRefusal::Reserved))
}

/// Why `folder`, a path of names joined by `/`, cannot be a folder.
pub(crate) fn folder_refusal(folder: &str) -> Option<api::LibraryRefusal> {
    folder.split('/').find_map(folder_name_refusal)
}

/// The folder beside `folder` called `name`: what renaming it makes.
pub(crate) fn sibling_folder(folder: &str, name: &str) -> String {
    match folder.rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/{name}"),
        None => name.to_owned(),
    }
}

/// A refusal in the words somebody mixing reads.
pub(crate) fn library_refusal(l10n: &Phrases, refusal: api::LibraryRefusal) -> AttrValue {
    l10n.text(match refusal {
        api::LibraryRefusal::Empty => "library-refusal-empty",
        api::LibraryRefusal::Reserved => "library-refusal-reserved",
        api::LibraryRefusal::TooLong => "library-refusal-too-long",
        api::LibraryRefusal::Exists => "library-refusal-exists",
        api::LibraryRefusal::Missing => "library-refusal-missing",
        api::LibraryRefusal::NotEmpty => "library-refusal-not-empty",
        api::LibraryRefusal::Inside => "library-refusal-inside",
        api::LibraryRefusal::Busy => "library-refusal-busy",
        api::LibraryRefusal::PermissionDenied => "library-refusal-permission",
        api::LibraryRefusal::ReadOnly => "library-refusal-read-only",
        api::LibraryRefusal::Failed => "library-refusal-failed",
    })
    .into()
}

/// The taps an older recording's file name ends with, as it spelled them.
const WRITTEN_TAPS: [(&str, api::Insertion); 4] = [
    (" at Pre-fader", api::Insertion::PreFader),
    (" at Post-fader", api::Insertion::PostFader),
    (" at Pre-fader + FX", api::Insertion::PreFaderEffects),
    (" at Post-fader + FX", api::Insertion::PostFaderEffects),
];

/// A moment on the reader's own clock, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Clock {
    pub(crate) year: u32,
    pub(crate) month: u32,
    pub(crate) day: u32,
    pub(crate) hour: u32,
    pub(crate) minute: u32,
    pub(crate) second: u32,
}

impl Clock {
    /// `epoch_ms` in the reader's own zone.
    fn local(epoch_ms: u64) -> Self {
        let date = js_sys::Date::new(&JsValue::from_f64(epoch_ms as f64));

        Self {
            year: date.get_full_year(),
            month: date.get_month() + 1,
            day: date.get_date(),
            hour: date.get_hours(),
            minute: date.get_minutes(),
            second: date.get_seconds(),
        }
    }

    /// `YYYY-MM-DD HH:MM:SS`, the same in every language.
    fn iso(self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// **What a recording is called where somebody reads it.** A recording is
/// unnamed while its file keeps the name the desk wrote for it: the stamp, its
/// own identifier and the strip it came from. It then reads as that strip and
/// when it was started. Anything else was named by somebody and reads as is.
///
/// An empty `name` reads as the file's own name without its folder or ending,
/// which is what the desk lists as the name: a sync of the recording may carry
/// no name where the listing carried one.
pub(crate) fn recording_name(l10n: &Phrases, recording: &api::LibraryRecording) -> String {
    named(
        l10n,
        recording.recording_id,
        &recording.file,
        &recording.name,
        recording.started,
    )
}

/// [`recording_name`] for a recording as the desk last synced it.
pub(crate) fn synced_recording_name(l10n: &Phrases, recording: &crate::state::Recording) -> String {
    named(
        l10n,
        recording.id,
        &recording.file,
        &recording.name,
        recording.started,
    )
}

fn named(l10n: &Phrases, id: api::RecordingId, file: &str, name: &str, started: u64) -> String {
    let name = if name.is_empty() {
        file_stem(file)
    } else {
        name
    };

    reading(
        l10n,
        name,
        id,
        (started != 0).then(|| Clock::local(started)),
    )
}

/// The name of the file at `file`, a path under the takes folder, without its
/// folder or its ending.
pub(crate) fn file_stem(file: &str) -> &str {
    let name = file.rsplit_once('/').map_or(file, |(_, name)| name);

    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

/// [`recording_name`] for the file `name` of recording `id`, started at
/// `started` on the reader's clock.
pub(crate) fn reading(
    l10n: &Phrases,
    name: &str,
    id: api::RecordingId,
    started: Option<Clock>,
) -> String {
    let (Some((written, source)), Some(started)) = (api::written_stem(name), started) else {
        return name.to_owned();
    };

    if written != id {
        return name.to_owned();
    }

    let when = started.iso();

    if source.is_empty() {
        return when;
    }

    let source = WRITTEN_TAPS
        .iter()
        .find_map(|&(written, insertion)| {
            let strip = source.strip_suffix(written)?;
            Some(l10n.msg(
                "library-recording-tapped",
                &args([
                    ("source", strip.to_owned()),
                    ("tap", l10n.text(insertion.label()).to_string()),
                ]),
            ))
        })
        .unwrap_or_else(|| source.to_owned());

    l10n.msg(
        "library-recording-reading",
        &args([("source", source), ("when", when)]),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        Clock, folder_name_refusal, folder_refusal, name_refusal, reading, recording_name,
        sibling_folder,
    };
    use crate::l10n::Locale;

    /// **Only an empty name or a control character is refused**, and a `/`
    /// in one folder's own name; everything a file name could not hold is
    /// fine now that names are not files.
    #[test]
    fn only_an_empty_name_or_a_control_character_is_refused() {
        assert_eq!(name_refusal("Take 3"), None);
        assert_eq!(name_refusal(""), Some(api::LibraryRefusal::Empty));
        assert_eq!(name_refusal("  "), Some(api::LibraryRefusal::Empty));
        assert_eq!(name_refusal("a\nb"), Some(api::LibraryRefusal::Reserved));

        for fine in [
            "a/b",
            ".x",
            "a?",
            "What: <live> | \"take\" *",
            &"x".repeat(300),
        ] {
            assert_eq!(name_refusal(fine), None, "{fine:?}");
        }

        assert_eq!(folder_name_refusal("a?"), None);
        assert_eq!(
            folder_name_refusal("a/b"),
            Some(api::LibraryRefusal::Reserved)
        );
        assert_eq!(folder_refusal("Drums/Kit"), None);
        assert_eq!(folder_refusal("removed"), None);
        assert_eq!(folder_refusal(".x/What?"), None);
        assert_eq!(
            folder_refusal("Drums//Kit"),
            Some(api::LibraryRefusal::Empty)
        );
        assert_eq!(sibling_folder("a/b", "c"), "a/c");
        assert_eq!(sibling_folder("a", "c"), "c");
    }

    const CLOCK: Clock = Clock {
        year: 2026,
        month: 9,
        day: 21,
        hour: 5,
        minute: 6,
        second: 7,
    };

    /// **An unnamed recording reads as its strip and when it was started**,
    /// the moment written `YYYY-MM-DD HH:MM:SS`, and one somebody renamed
    /// keeps its name.
    #[test]
    fn an_unnamed_recording_reads_as_its_strip_and_start() {
        let l10n = crate::l10n::phrases(Locale::EN_US);
        let id = api::RecordingId::new(7);
        let stem = format!("20260921T052646-{id}");

        assert_eq!(
            reading(&l10n, &format!("{stem}-Vocals"), id, Some(CLOCK)),
            "Vocals - 2026-09-21 05:06:07"
        );
        assert_eq!(
            reading(
                &l10n,
                &format!("{stem}-to discord at Post-fader + FX"),
                id,
                Some(CLOCK)
            ),
            "to discord - Post-fader + FX - 2026-09-21 05:06:07"
        );
        assert_eq!(
            reading(&l10n, &stem, id, Some(CLOCK)),
            "2026-09-21 05:06:07"
        );
        assert_eq!(
            reading(&l10n, "Chorus take", id, Some(CLOCK)),
            "Chorus take"
        );
        assert_eq!(
            reading(
                &l10n,
                &format!("{stem}-Vocals"),
                api::RecordingId::new(8),
                Some(CLOCK)
            ),
            format!("{stem}-Vocals"),
            "a file carrying another recording's stamp was named by somebody"
        );
        assert_eq!(
            reading(&l10n, &format!("{stem}-Vocals"), id, None),
            format!("{stem}-Vocals"),
            "with no start to read, the file name is all there is"
        );
    }

    /// **A recording synced with no name reads as its file's name**, without
    /// the folder it is filed in or the file's ending.
    #[test]
    fn an_unset_name_reads_as_the_file_without_folder_or_ending() {
        let l10n = crate::l10n::phrases(Locale::EN_US);

        let recording = |file: &str, name: &str| api::LibraryRecording {
            recording_id: api::RecordingId::new(7),
            file: file.to_owned(),
            name: name.to_owned(),
            folder: String::new(),
            rate: 44_100,
            signal: api::Signal::default(),
            channels: 1,
            format: api::SampleFormat::default(),
            frames: 0,
            started: 0,
            modified: 0,
            uses: Vec::new(),
            too_loud: false,
            clipped: false,
        };

        assert_eq!(
            recording_name(&l10n, &recording("Drums/Take 3.wav", "")),
            "Take 3"
        );
        assert_eq!(recording_name(&l10n, &recording("Take.3", "")), "Take");
        assert_eq!(recording_name(&l10n, &recording(".wav", "")), ".wav");
        assert_eq!(
            recording_name(&l10n, &recording("Drums/Take 3.wav", "Chorus")),
            "Chorus"
        );
    }
}
