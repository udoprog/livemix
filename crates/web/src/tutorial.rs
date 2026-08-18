//! The introduction livemix ships, and the notes it puts up when it has grown
//! something worth pointing at.
//!
//! **What is shipped to read lives here; what has been read lives in
//! [`api::TutorialConfig`]**, which is one version and the rule for reading it.
//! A database that has never had that row is somebody who has never been told
//! anything, so everything is owed, starting with the `0.0.0` tutorial.
//!
//! # The sections
//!
//! One markdown file each, in `assets/tutorial`, **listed** in [`SOURCES`]
//! rather than walked: the same rule the desktop extension's files follow, so
//! what is shipped is something a reader of this file can see. The first lines
//! of a file are its metadata — see [`Section::parse`].
//!
//! Pictures are listed the same way in [`IMAGES`] and bundled with the binary.
//! A document names one by the name it is listed under and nothing else, so a
//! tutorial cannot reach off the page for an image, and there is no second place
//! (a directory served beside the frontend) for one to go missing from.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::OnceLock;

use api::{TutorialConfig, Version};
use yew::AttrValue;

/// Every tutorial section, in the order they are shown.
///
/// Listed rather than walked; see this module's own documentation.
const SOURCES: &[&str] = &[include_str!("../assets/tutorial/welcome.md")];

/// Every picture a section may name, as `(name, media type, bytes)`.
///
/// The name is what a document writes in `![alt](name)`, and nothing resolves
/// that is not here.
const IMAGES: &[(&str, &str, &[u8])] = &[(
    "signal-path.svg",
    "image/svg+xml",
    include_bytes!("../assets/tutorial/signal-path.svg"),
)];

/// The sections `config` has not been shown, in order.
pub(crate) fn owed(config: &TutorialConfig) -> Vec<&'static Section> {
    sections()
        .iter()
        .filter(|section| config.cutoff.is_none_or(|cutoff| section.version > cutoff))
        .collect()
}

/// The same settings with everything livemix currently ships marked read.
///
/// The cutoff goes to the highest version *this build knows about* rather than
/// to the highest one owed, so answering one section answers the one below it
/// that had already been read. The two are the same number in every case but
/// one — a build older than the stored cutoff — and there the older build must
/// not quietly lower what a newer one wrote.
pub(crate) fn read_everything(config: &TutorialConfig) -> TutorialConfig {
    let highest = sections().iter().map(|s| s.version).max();

    TutorialConfig {
        cutoff: match (config.cutoff, highest) {
            (Some(cutoff), Some(highest)) => Some(cutoff.max(highest)),
            (cutoff, highest) => cutoff.or(highest),
        },
    }
}

/// What a section is: an introduction, or a note about something new.
///
/// The distinction is what the reader is told they are looking at, and nothing
/// else — both are shown the same way and dismissed by the same press. A hint
/// that opened somewhere quieter would be a second thing to find and a second
/// way of being told, for a difference that is one word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// How livemix works, for somebody who has not seen it before.
    Tutorial,
    /// Something livemix grew, for somebody who has.
    Hint,
}

impl Kind {
    /// The heading this kind of section is shown under, as an l10n key.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Kind::Tutorial => "tutorial-heading",
            Kind::Hint => "tutorial-hint-heading",
        }
    }

    /// The glyph beside that heading.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Kind::Tutorial => "academic-cap",
            Kind::Hint => "sparkles",
        }
    }
}

impl FromStr for Kind {
    type Err = ParseKindError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input {
            "tutorial" => Ok(Kind::Tutorial),
            "hint" => Ok(Kind::Hint),
            _ => Err(ParseKindError),
        }
    }
}

/// A word that is neither `tutorial` nor `hint`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParseKindError;

/// One markdown file, taken apart into what it says about itself and what it
/// says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) title: &'static str,
    pub(crate) kind: Kind,
    pub(crate) version: Version,
    /// Everything past the metadata, still markdown.
    pub(crate) body: &'static str,
}

impl Section {
    /// Take a source file apart.
    ///
    /// The metadata is the lines before the first blank one, each `key: value`.
    /// Not YAML front matter between `---` fences: a fence is two more things to
    /// get wrong for a header that is three lines long, and `---` at the top of
    /// a markdown file is also a perfectly good horizontal rule.
    ///
    /// **A file that is missing any of the three is not a section**, rather than
    /// one shown with a blank title at a version nobody meant. Every source
    /// livemix ships is checked by a test, so `None` here is only ever reachable
    /// by a file nobody built.
    fn parse(source: &'static str) -> Option<Self> {
        let mut title = None;
        let mut kind = None;
        let mut version = None;

        let mut rest = source;

        loop {
            let (line, after) = match rest.split_once('\n') {
                Some((line, after)) => (line.trim_end_matches('\r'), after),
                // A file that is nothing but metadata: no body, and nothing
                // after it to read.
                None => (rest, ""),
            };

            rest = after;

            if line.trim().is_empty() {
                break;
            }

            // A line in the header that is not `key: value` is a file whose
            // header never ended, which is the shape a body run straight on
            // after the metadata takes.
            let (key, value) = line.split_once(':')?;
            let value = value.trim();

            match key.trim() {
                "title" => title = Some(value),
                "kind" => kind = value.parse().ok(),
                "version" => version = value.parse().ok(),
                // A key a later build understands and this one does not. Skipped
                // rather than refused, so a file written for a newer livemix is
                // still readable by this one.
                _ => {}
            }

            if after.is_empty() {
                break;
            }
        }

        Some(Self {
            title: title?,
            kind: kind?,
            version: version?,
            body: rest,
        })
    }
}

/// Every section livemix ships, parsed once and in version order.
///
/// Ordered by version rather than by the order they are listed in, because that
/// is the order they happened in and therefore the order they read in: an
/// introduction first, and whatever livemix grew after it after it.
pub(crate) fn sections() -> &'static [Section] {
    static SECTIONS: OnceLock<Vec<Section>> = OnceLock::new();

    SECTIONS.get_or_init(|| {
        let mut sections = SOURCES
            .iter()
            .filter_map(|source| Section::parse(source))
            .collect::<Vec<_>>();

        sections.sort_by_key(|section| section.version);
        sections
    })
}

/// What a picture named in a document resolves to: a `data:` URL, built once.
///
/// A URL and not a request. Everything a tutorial draws is already in the
/// binary, so fetching it would be asking the server for something this page is
/// holding — and one that failed would be a broken picture in the one document
/// whose whole job is to make a first impression.
/// Thread-local rather than a `OnceLock`, because an [`AttrValue`] is a pointer
/// clone into a reference count that is not atomic — which is the whole reason
/// it is cheap to hand out, and the reason it cannot live in a `static`. There
/// is one thread here in any case: this is a page.
pub(crate) fn image(name: &str) -> Option<AttrValue> {
    thread_local! {
        static URLS: OnceCell<HashMap<&'static str, AttrValue>> = const { OnceCell::new() };
    }

    URLS.with(|urls| {
        urls.get_or_init(|| {
            IMAGES
                .iter()
                .map(|&(name, mime, bytes)| {
                    (
                        name,
                        AttrValue::from(format!("data:{mime};base64,{}", base64(bytes))),
                    )
                })
                .collect()
        })
        .get(name)
        .cloned()
    })
}

/// Standard base64, padded.
///
/// Written out rather than depended on: it is fifteen lines, it runs once per
/// picture for the life of the page, and the browser's own `btoa` takes a
/// string of code points below 256 — which means encoding the bytes into one
/// first, in a language whose strings are UTF-16.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);

    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];

        let packed = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);

        for i in 0..4 {
            // The padding is what a short chunk is missing, said as `=` rather
            // than as the zero byte that stood in for it above.
            if i > chunk.len() {
                out.push('=');
                continue;
            }

            let index = (packed >> (18 - i * 6)) & 0x3f;
            out.push(char::from(ALPHABET[index as usize]));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use api::{TutorialConfig, Version};

    use super::{IMAGES, Kind, SOURCES, Section, base64, image, owed, read_everything, sections};

    /// **Every file livemix ships is a section.** `Section::parse` answers `None`
    /// for a file missing any of the three, which on a running page is a
    /// tutorial that silently is not there.
    #[test]
    fn every_shipped_source_parses() {
        assert_eq!(
            sections().len(),
            SOURCES.len(),
            "a source livemix ships did not parse"
        );

        // And the one that has to be there: an introduction at `0.0.0`, which is
        // what a reader who has never been told anything is shown first.
        let first = sections().first().expect("at least one section");
        assert_eq!(first.version, Version::default());
        assert_eq!(first.kind, Kind::Tutorial);
        assert!(!first.title.is_empty());
        assert!(first.body.contains("livemix"));
    }

    /// **And every picture a section names is one livemix has.** A name that
    /// resolves to nothing draws nothing at all, which is a hole in the page
    /// nobody would notice until somebody read it.
    #[test]
    fn every_picture_a_section_names_is_bundled() {
        for section in sections() {
            for (at, _) in section.body.match_indices("](") {
                let rest = &section.body[at + 2..];

                let Some(end) = rest.find(')') else {
                    continue;
                };

                let name = &rest[..end];

                // Only the names that are meant to be pictures: a link to a URL
                // is not something this list answers for.
                if !IMAGES.iter().any(|&(known, ..)| known == name) {
                    assert!(
                        name.contains("://"),
                        "{} names {name}, which is neither a bundled picture nor a URL",
                        section.title
                    );
                }
            }
        }

        for &(name, ..) in IMAGES {
            assert!(image(name).is_some(), "{name} did not resolve");
        }
    }

    /// The metadata is three lines and the body is everything after the blank
    /// one, including markdown that would otherwise look like more metadata.
    #[test]
    fn a_source_is_its_header_and_then_its_body() {
        let source = "title: A Title\nkind: hint\nversion: 1.2.3\n\n# Head\n\nnot: metadata\n";
        let section = Section::parse(source).expect("it parses");

        assert_eq!(section.title, "A Title");
        assert_eq!(section.kind, Kind::Hint);
        assert_eq!(section.version, Version::new(1, 2, 3));
        assert_eq!(section.body, "# Head\n\nnot: metadata\n");
    }

    /// A key this build has no field for is skipped, so a file written for a
    /// later livemix still reads; one of the three missing is not a section at
    /// all.
    #[test]
    fn a_header_is_forgiving_of_what_it_does_not_need_and_of_nothing_else() {
        let ahead = "title: T\nkind: hint\nversion: 0.1.0\nfuture: yes\n\nbody\n";
        assert!(Section::parse(ahead).is_some());

        assert!(Section::parse("kind: hint\nversion: 0.1.0\n\nbody\n").is_none());
        assert!(Section::parse("title: T\nversion: 0.1.0\n\nbody\n").is_none());
        assert!(Section::parse("title: T\nkind: hint\n\nbody\n").is_none());
        assert!(Section::parse("title: T\nkind: nonsense\nversion: 0.1.0\n\nb").is_none());
        assert!(Section::parse("title: T\nkind: hint\nversion: one\n\nb").is_none());
    }

    /// **An absent cutoff is not a cutoff of `0.0.0`.** One is somebody who has
    /// never been told anything and is owed the introduction; the other is
    /// somebody who has read it. What the envelope makes of that is
    /// `api::TutorialConfig`'s own test; this is what it *costs*, which is only
    /// answerable against the sections livemix actually ships.
    #[test]
    fn never_asked_is_not_the_same_as_done_with_the_first_one() {
        let never = TutorialConfig::default();
        assert!(!owed(&never).is_empty());

        let done = read_everything(&never);
        assert_eq!(done.cutoff, Some(Version::default()));
        assert!(owed(&done).is_empty());
    }

    /// A cutoff written by a newer build is not lowered by an older one reading
    /// it back and pressing the same button.
    #[test]
    fn an_older_build_does_not_lower_a_cutoff_it_found() {
        let ahead = TutorialConfig {
            cutoff: Some(Version::new(9, 0, 0)),
        };

        assert_eq!(read_everything(&ahead).cutoff, Some(Version::new(9, 0, 0)));
        assert!(owed(&ahead).is_empty());
    }

    /// And the value the browser suite writes answers everything, without
    /// knowing which versions this build happens to ship.
    #[test]
    fn nothing_is_owed_to_a_reader_who_has_read_everything() {
        assert!(owed(&TutorialConfig::READ_EVERYTHING).is_empty());
    }

    /// The three chunk lengths and their padding, against the answers every
    /// other implementation gives.
    #[test]
    fn base64_matches_what_a_browser_would_have_said() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xef, 0xbe]), "/+++");
    }
}
