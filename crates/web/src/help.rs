//! Everything livemix ships to be read: its introduction, the notes it puts up
//! when it has grown something worth pointing at, and the manual behind them.
//!
//! **What is shipped to read lives here; what has been read lives in
//! [`api::TutorialConfig`]**, which is one version and the rule for reading it.
//! A database that has never had that row is somebody who has never been told
//! anything, so everything owed is owed, starting with the `0.0.0` introduction.
//!
//! # The pages
//!
//! One markdown file each in `assets/help`, **embedded whole** by `rust-embed`
//! and taken apart once when the page first asks for them. Adding a page to the
//! manual is adding a file: nothing lists them, so nothing can be added and
//! forgotten. The first lines of a file are its metadata — see [`Page::parse`].
//!
//! **The filename is the order they read in.** `00-introduction`, `10-running`,
//! and so on, sorted as they are named — which is the same rule the migrations
//! follow, and it puts the manual's table of contents in the one place a reader
//! of the directory can see it. The gaps are what make a page insertable between
//! two others without renaming either. The `id` is *not* the filename: a link is
//! written against it, so renumbering must not break one.
//!
//! Their *versions* are a different question — what a reader is owed — and only
//! [`Kind::is_owed`] pages are ever owed. A page of the manual is read when it is
//! looked for and never put up.
//!
//! Pictures live in the same directory and are embedded with it. A document
//! names one by its filename and nothing else, so a page cannot reach off the
//! page for an image, and there is no second place (a directory served beside
//! the frontend) for one to go missing from.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::OnceLock;

use api::{TutorialConfig, Version};
use rust_embed::RustEmbed;
use yew::AttrValue;

/// Everything under `assets/help`: the pages, and the pictures they name.
///
/// One directory rather than two, because a picture belongs beside the page that
/// draws it — and telling them apart is what a `.md` suffix is for.
#[derive(RustEmbed)]
#[folder = "assets/help"]
struct Assets;

/// What marks a file as a page rather than something a page draws.
const PAGE_SUFFIX: &str = ".md";

/// The pages `config` has not been shown, in the order they happened.
///
/// **Only what is owed at all**: a page of the manual is never put up, whatever
/// version it carries; see [`Kind::is_owed`]. Ordered by version rather than by
/// the listing, because these are notes about what livemix grew and the order
/// that happened in is the order they read in.
pub(crate) fn owed(config: &TutorialConfig) -> Vec<&'static Page> {
    let mut owed = pages()
        .iter()
        .filter(|page| page.kind.is_owed())
        .filter(|page| config.cutoff.is_none_or(|cutoff| page.version > cutoff))
        .collect::<Vec<_>>();

    owed.sort_by_key(|page| page.version);
    owed
}

/// The same settings with everything livemix currently *owes* marked read.
///
/// The cutoff goes to the highest version *this build knows about* rather than
/// to the highest one owed, so answering one section answers the one below it
/// that had already been read. The two are the same number in every case but
/// one — a build older than the stored cutoff — and there the older build must
/// not quietly lower what a newer one wrote.
pub(crate) fn read_everything(config: &TutorialConfig) -> TutorialConfig {
    let highest = pages()
        .iter()
        .filter(|page| page.kind.is_owed())
        .map(|page| page.version)
        .max();

    TutorialConfig {
        cutoff: match (config.cutoff, highest) {
            (Some(cutoff), Some(highest)) => Some(cutoff.max(highest)),
            (cutoff, highest) => cutoff.or(highest),
        },
    }
}

/// What a page is: an introduction, a note about something new, or a page of the
/// manual.
///
/// The first two are what the reader is told they are looking at, and nothing
/// else — both are *owed*, both are shown the same way, and both are answered by
/// the same press. The third is the difference that matters: a page of the
/// manual is read when it is looked for and is **never put up**, because a
/// reference somebody is shown unasked is an interruption rather than an answer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// How livemix works, for somebody who has not seen it before.
    Tutorial,
    /// Something livemix grew, for somebody who has.
    Hint,
    /// A page of the manual, which is only ever gone to.
    #[default]
    Reference,
}

impl Kind {
    /// Whether a reader who has not seen this page is owed it.
    ///
    /// The whole of what separates the introduction from the manual behind it.
    pub(crate) fn is_owed(self) -> bool {
        matches!(self, Kind::Tutorial | Kind::Hint)
    }

    /// The heading this kind of page is shown under, as an l10n key.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Kind::Tutorial => "help-heading",
            Kind::Hint => "help-hint-heading",
            Kind::Reference => "help-reference-heading",
        }
    }

    /// The glyph beside that heading.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Kind::Tutorial => "academic-cap",
            Kind::Hint => "sparkles",
            Kind::Reference => "book-open",
        }
    }
}

impl FromStr for Kind {
    type Err = ParseKindError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input {
            "tutorial" => Ok(Kind::Tutorial),
            "hint" => Ok(Kind::Hint),
            "reference" => Ok(Kind::Reference),
            _ => Err(ParseKindError),
        }
    }
}

/// A word that names none of the kinds above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParseKindError;

/// One markdown file, taken apart into what it says about itself and what it
/// says.
/// **Owned, and built once.** The bytes are embedded, but `rust-embed` hands
/// them back as a `Cow` whose borrowed case is only borrowed in some builds, so
/// what is kept is what was made of them — which is what [`pages`] holds for the
/// life of the page anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    /// What this page is called by anything naming it: the rail's selection, and
    /// a link written from another page. Stable across a retitling *and* across
    /// a renumbering, which is why it is stated rather than made from either.
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) kind: Kind,
    pub(crate) version: Version,
    /// Everything past the metadata, still markdown.
    pub(crate) body: String,
}

impl Page {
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
    fn parse(source: &str) -> Option<Self> {
        let mut id = None;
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
                "id" => id = Some(value),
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
            id: id?.to_owned(),
            title: title?.to_owned(),
            kind: kind?,
            version: version?,
            body: rest.to_owned(),
        })
    }
}

/// Every page livemix ships, taken apart once, **in filename order**.
///
/// That order is the manual's: an introduction, then how to run it, then what
/// the desk is. It was version order, which was right while every page was a
/// note about something livemix had just grown — the order those happened in is
/// the order they read in. A manual is not a changelog, and a reference page
/// arriving in the middle of one because of the release it was written for is a
/// table of contents nobody could have meant.
///
/// A file that does not parse is **left out rather than half-shown**, which is
/// what a missing title or an unreadable version would otherwise be. Every file
/// livemix ships is checked by a test, so that only ever drops a file nobody
/// built.
pub(crate) fn pages() -> &'static [Page] {
    static PAGES: OnceLock<Vec<Page>> = OnceLock::new();

    PAGES.get_or_init(|| {
        let mut names = Assets::iter()
            .filter(|name| name.ends_with(PAGE_SUFFIX))
            .collect::<Vec<_>>();

        // `iter` makes no promise about order, and the order is the manual's.
        names.sort();

        names
            .iter()
            .filter_map(|name| {
                let file = Assets::get(name)?;
                Page::parse(std::str::from_utf8(&file.data).ok()?)
            })
            .collect()
    })
}

/// How many files in the directory are pages, whether or not they parsed.
///
/// What a test compares [`pages`] against: a page that fell out for a header it
/// could not read is one that silently is not in the manual.
#[cfg(test)]
fn shipped() -> usize {
    Assets::iter()
        .filter(|name| name.ends_with(PAGE_SUFFIX))
        .count()
}

/// One occurrence of what somebody searched for.
///
/// Held as *where it is* rather than as the text around it: a hit is somewhere
/// to be sent, and the page it names is what draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hit {
    /// Which page, as an index into [`pages`].
    pub(crate) page: usize,
    /// Which occurrence it is *on that page*, counted in the order the page
    /// draws them — which is what [`crate::ui::markdown::Highlight`] marks by.
    pub(crate) at: usize,
}

/// Every occurrence of `needle` across the manual, in reading order.
///
/// **Matched over what a page draws, not over what it is written in.** A search
/// for `mixer` means the word, and the `](mixer)` that links to the page is
/// markup rather than prose; see [`crate::ui::markdown::runs`], which is also
/// what makes this count and the marks on the page the same answer.
///
/// Case-insensitive, and empty for an empty needle: a field nobody has typed in
/// has not found everything, it has not been asked.
pub(crate) fn search(needle: &str) -> Vec<Hit> {
    let needle = needle.trim().to_lowercase();

    if needle.is_empty() {
        return Vec::new();
    }

    let mut hits = Vec::new();

    for (index, page) in pages().iter().enumerate() {
        let mut at = 0;

        for run in crate::ui::markdown::runs(&page.body) {
            let run = run.to_lowercase();
            let mut rest = 0;

            while let Some(found) = run[rest..].find(&needle) {
                hits.push(Hit { page: index, at });
                at += 1;
                rest += found + needle.len();
            }
        }
    }

    hits
}

/// One page by the name anything else calls it.
pub(crate) fn page(id: &str) -> Option<&'static Page> {
    pages().iter().find(|page| page.id == id)
}

/// What a picture named in a document resolves to: a `data:` URL, built once.
///
/// A URL and not a request. Everything a page draws is already in the binary, so
/// fetching it would be asking the server for something this page is holding —
/// and one that failed would be a broken picture in the one document whose whole
/// job is to make a first impression.
///
/// The media type is `rust-embed`'s, taken off the filename, which is the one
/// thing a `data:` URL needs that the bytes do not say.
///
/// Thread-local rather than a `OnceLock`, because an [`AttrValue`] is a pointer
/// clone into a reference count that is not atomic — which is the whole reason
/// it is cheap to hand out, and the reason it cannot live in a `static`. There
/// is one thread here in any case: this is a page.
pub(crate) fn image(name: &str) -> Option<AttrValue> {
    thread_local! {
        static URLS: OnceCell<HashMap<String, AttrValue>> = const { OnceCell::new() };
    }

    URLS.with(|urls| {
        urls.get_or_init(|| {
            Assets::iter()
                .filter(|name| !name.ends_with(PAGE_SUFFIX))
                .filter_map(|name| {
                    let file = Assets::get(&name)?;
                    let mime = file.metadata.mimetype();
                    let url = format!("data:{mime};base64,{}", base64(&file.data));
                    Some((name.to_string(), AttrValue::from(url)))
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
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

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

    use super::{Kind, Page, base64, image, owed, page, pages, read_everything, search, shipped};

    /// **Every file livemix ships is a page.** `Page::parse` answers `None` for a
    /// file missing any of its metadata, which on a running page is a document
    /// that silently is not there.
    #[test]
    fn every_shipped_source_parses() {
        assert_eq!(
            pages().len(),
            shipped(),
            "a page livemix ships did not parse"
        );

        // And the one that has to be there: an introduction at `0.0.0`, which is
        // what a reader who has never been told anything is shown first. It is
        // *first in the listing* as well, because the listing is the order the
        // manual reads in.
        let first = pages().first().expect("at least one page");
        assert_eq!(first.version, Version::default());
        assert_eq!(first.kind, Kind::Tutorial);
        assert!(!first.title.is_empty());
        assert!(first.body.contains("livemix"));
    }

    /// **A page is named once**, or a rail would list two rows answering to one
    /// name and a link could not say which of them it meant.
    #[test]
    fn every_page_is_named_and_named_once() {
        let mut seen = Vec::new();

        for entry in pages() {
            assert!(!entry.id.is_empty(), "{} has no id", entry.title);
            assert!(
                !seen.contains(&entry.id.as_str()),
                "{} is named {}, and so is another page",
                entry.title,
                entry.id
            );

            assert_eq!(page(&entry.id), Some(entry), "{} is not findable", entry.id);
            seen.push(entry.id.as_str());
        }
    }

    /// **The manual is never put up.** Only what is owed is owed: a reference
    /// page carries a version like everything else, and a reader who has never
    /// opened livemix is still shown the introduction and nothing else.
    #[test]
    fn a_reference_page_is_never_owed() {
        let fresh = TutorialConfig::default();
        let owed = owed(&fresh);

        assert!(!owed.is_empty(), "a fresh reader is owed the introduction");

        for entry in owed {
            assert!(entry.kind.is_owed(), "{} was put up unasked", entry.title);
        }

        assert!(
            pages().iter().any(|page| page.kind == Kind::Reference),
            "the manual is what this is about"
        );
    }

    /// **And every picture a section names is one livemix has.** A name that
    /// resolves to nothing draws nothing at all, which is a hole in the page
    /// nobody would notice until somebody read it.
    #[test]
    fn every_picture_a_section_names_is_bundled() {
        for section in pages() {
            for (at, _) in section.body.match_indices("](") {
                let rest = &section.body[at + 2..];

                let Some(end) = rest.find(')') else {
                    continue;
                };

                let name = &rest[..end];

                // Only the names that are meant to be pictures: a link to a URL
                // is not something this answers for, and neither is a link to
                // another page of the manual.
                if image(name).is_none() && page(name).is_none() {
                    assert!(
                        name.contains("://") || name.starts_with('#'),
                        "{} names {name}, which is neither a bundled picture, a \
                         page of the manual, nor a URL",
                        section.title
                    );
                }
            }
        }
    }

    /// The metadata is three lines and the body is everything after the blank
    /// one, including markdown that would otherwise look like more metadata.
    #[test]
    fn a_source_is_its_header_and_then_its_body() {
        let source =
            "id: a\ntitle: A Title\nkind: hint\nversion: 1.2.3\n\n# Head\n\nnot: metadata\n";
        let section = Page::parse(source).expect("it parses");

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
        let ahead = "id: a\ntitle: T\nkind: hint\nversion: 0.1.0\nfuture: yes\n\nbody\n";
        assert!(Page::parse(ahead).is_some());

        assert!(Page::parse("id: a\nkind: hint\nversion: 0.1.0\n\nbody\n").is_none());
        assert!(Page::parse("id: a\ntitle: T\nversion: 0.1.0\n\nbody\n").is_none());
        assert!(Page::parse("id: a\ntitle: T\nkind: hint\n\nbody\n").is_none());
        assert!(Page::parse("title: T\nkind: hint\nversion: 0.1.0\n\nbody\n").is_none());
        assert!(Page::parse("id: a\ntitle: T\nkind: bad\nversion: 0.1.0\n\nb").is_none());
        assert!(Page::parse("id: a\ntitle: T\nkind: hint\nversion: one\n\nb").is_none());
    }

    /// **A search runs over what a page draws, not over what it is written in.**
    ///
    /// The markup is not prose: a reader looking for `mixer` means the word, and
    /// the `](mixer)` that links to the page is punctuation they never see.
    #[test]
    fn a_search_reads_the_prose_and_not_the_markup() {
        // A word that is in the manual, and the same word cased differently:
        // what is typed is not what was written down.
        let plain = search("mixer");
        assert!(!plain.is_empty(), "the manual is about a mixer");
        assert_eq!(plain, search("MiXeR"), "a search is case-insensitive");

        // Every hit names a page that exists and an occurrence on it, and they
        // arrive in reading order — which is what "the next one" means.
        let mut last = None;

        for hit in &plain {
            assert!(hit.page < pages().len());

            if last.map(|page| page == hit.page) == Some(true) {
                // Two on one page count up from where the last one left off.
                continue;
            }

            assert!(last.is_none_or(|page| page < hit.page), "out of order");
            last = Some(hit.page);
        }

        // A field nobody has typed in has not found everything; it has not been
        // asked.
        assert!(search("").is_empty());
        assert!(search("   ").is_empty());

        // And a word the manual does not contain finds nothing rather than
        // everything.
        assert!(search("zzzznotawordzzzz").is_empty());
    }

    /// **The count and the marks are one answer.** A hit is `(page, nth)`, and
    /// `nth` is counted the way the renderer draws them — over the text runs —
    /// so a reader sent to "3 of 7" lands on the third mark and not near it.
    #[test]
    fn a_hit_is_numbered_the_way_the_page_draws_it() {
        let hits = search("livemix");

        for (index, entry) in pages().iter().enumerate() {
            let on_page = hits
                .iter()
                .filter(|hit| hit.page == index)
                .collect::<Vec<_>>();

            // Counted from nothing, once each, in order.
            for (nth, hit) in on_page.iter().enumerate() {
                assert_eq!(hit.at, nth, "{} numbered its hits wrongly", entry.title);
            }
        }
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
