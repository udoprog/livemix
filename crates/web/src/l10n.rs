//! In-memory localization.
//!
//! The whole translation dictionary is compiled into the binary and parsed once
//! into a [`FluentBundle`] per shipped language. Descendants reach it through
//! context as an [`L10n`] handle, an `Rc` to the shared bundles plus the
//! currently selected [`Locale`]. The handle is compared by pointer and
//! language, so handing it down only re-renders when the language changes.
//!
//! Only `en-US` ships today; the structure keeps room for more (add a bundle
//! here, a `.ftl` file, and an entry to [`Locale::ALL`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fluent::{FluentBundle, FluentResource};
use unic_langid::{LanguageIdentifier, langid};
use yew::AttrValue;

pub(crate) use api::Locale;
pub(crate) use fluent::{FluentArgs, FluentValue};

/// Build [`FluentArgs`] from `(name, value)` pairs, for the common case of a
/// message with a few same-typed placeables.
pub(crate) fn args<'a, I, V>(pairs: I) -> FluentArgs<'a>
where
    I: IntoIterator<Item = (&'a str, V)>,
    V: Into<FluentValue<'a>>,
{
    let mut args = FluentArgs::new();

    for (name, value) in pairs {
        args.set(name, value);
    }

    args
}

/// The Fluent language identifier for a locale. Only `en-US` ships today.
fn langid(_locale: Locale) -> LanguageIdentifier {
    langid!("en-US")
}

/// Best guess from a `navigator.language` string such as `en`, `en-GB`: match on
/// the primary subtag, fall back to the default.
pub(crate) fn detect(navigator: &str) -> Locale {
    let primary = navigator.split(['-', '_']).next().unwrap_or("");

    match primary {
        "en" => Locale::EN_US,
        _ => Locale::DEFAULT,
    }
}

/// The language to start in: a previous choice from localStorage if there is
/// one, otherwise the browser's preference, otherwise the default.
pub(crate) fn load() -> Locale {
    let window = web_sys::window();

    if let Some(storage) = window
        .as_ref()
        .and_then(|w| w.local_storage().ok().flatten())
        && let Ok(Some(code)) = storage.get_item(STORAGE_KEY)
        && let Some(locale) = Locale::from_code(&code)
    {
        return locale;
    }

    if let Some(navigator) = window.and_then(|w| w.navigator().language()) {
        return detect(&navigator);
    }

    Locale::DEFAULT
}

/// Remember this choice so it survives a reload.
pub(crate) fn store(locale: Locale) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = storage.set_item(STORAGE_KEY, &locale.code());
    }
}

/// localStorage key under which the chosen language code is remembered.
const STORAGE_KEY: &str = "lang";

/// The full dictionary, built once and shared behind the `Rc` in [`L10n`].
struct Inner {
    en: FluentBundle<FluentResource>,
    /// Every message with no placeables that has been asked for, as it came
    /// out, per language.
    ///
    /// **A lookup is not a cheap thing to do in `view`, and `view` is where they
    /// all are.** Resolving one is a hash lookup into the bundle, a walk of the
    /// message's pattern and a `String` at the end of it, and a component draws
    /// a dozen or more of them every time anything it watches moves: a fader
    /// under the hand rebuilds every title on its strip once per pointer event,
    /// and none of them said anything different.
    ///
    /// A message with no placeables is the same text every time it is asked
    /// for, until the language changes, so it is resolved once and handed out
    /// as an [`AttrValue`], which is a pointer clone. That is the whole of the
    /// amortization: the cost is paid when the answer actually changes.
    ///
    /// Keyed by language as well, because the handle a component holds is one
    /// language's view of a dictionary every language shares; two handles at two
    /// languages must not read each other's answers.
    ///
    /// [`L10n::msg`] is deliberately not cached: its answer depends on the
    /// arguments it is given, so a cache keyed by the message alone would hand
    /// back somebody else's numbers.
    resolved: RefCell<HashMap<Locale, HashMap<Box<str>, AttrValue>>>,
}

fn bundle(lang: Locale, source: &'static str) -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(source.to_owned()).unwrap_or_else(|(res, _)| res);

    let mut bundle = FluentBundle::new(vec![langid(lang)]);

    // A `.ftl` we shipped ourselves; a parse error is a build-time mistake, but
    // there is nothing a running user can do about it, so keep whatever parsed.
    let _ = bundle.add_resource(resource);

    // These render into HTML text nodes, so the bidi isolation marks Fluent adds
    // around placeables would surface as stray control characters.
    bundle.set_use_isolating(false);
    bundle
}

/// Look a key up in one bundle, formatting its placeables with `args`. `None` if
/// the bundle has no such message.
fn format_in(
    bundle: &FluentBundle<FluentResource>,
    key: &str,
    args: Option<&FluentArgs<'_>>,
) -> Option<String> {
    let message = bundle.get_message(key)?;
    let pattern = message.value()?;
    let mut errors = Vec::new();
    Some(
        bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned(),
    )
}

/// Context handle through which the UI looks up localized text.
#[derive(Clone)]
pub(crate) struct L10n {
    inner: Rc<Inner>,
    lang: Locale,
}

impl PartialEq for L10n {
    fn eq(&self, other: &Self) -> bool {
        self.lang == other.lang && Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl L10n {
    /// Parse every language and select `lang`. Called once; language switches go
    /// through [`L10n::with_lang`].
    pub(crate) fn new(lang: Locale) -> Self {
        let inner = Inner {
            en: bundle(Locale::EN_US, include_str!("../locales/en-US.ftl")),
            resolved: RefCell::new(HashMap::new()),
        };

        Self {
            inner: Rc::new(inner),
            lang,
        }
    }

    pub(crate) fn lang(&self) -> Locale {
        self.lang
    }

    /// A handle onto the same dictionary at a different language. Cheap, it
    /// only clones the `Rc`.
    pub(crate) fn with_lang(&self, lang: Locale) -> Self {
        Self {
            inner: self.inner.clone(),
            lang,
        }
    }

    fn bundle(&self, _lang: Locale) -> &FluentBundle<FluentResource> {
        &self.inner.en
    }

    /// Look `key` up in the current language, falling back to `en-US`, then to
    /// the key itself so a missing message is visible rather than blank.
    fn format(&self, key: &str, args: Option<&FluentArgs<'_>>) -> String {
        format_in(self.bundle(self.lang), key, args)
            .or_else(|| format_in(self.bundle(Locale::EN_US), key, args))
            .unwrap_or_else(|| key.to_owned())
    }

    /// A message with no placeables, resolved once per language and handed out
    /// as a pointer clone thereafter. See [`Inner::resolved`].
    pub(crate) fn text(&self, key: &str) -> AttrValue {
        if let Some(text) = self
            .inner
            .resolved
            .borrow()
            .get(&self.lang)
            .and_then(|texts| texts.get(key))
        {
            return text.clone();
        }

        let text = AttrValue::from(self.format(key, None));

        self.inner
            .resolved
            .borrow_mut()
            .entry(self.lang)
            .or_default()
            .insert(Box::from(key), text.clone());

        text
    }

    /// A message with placeables, e.g. `msg("window-routing-bus", &args)`.
    pub(crate) fn msg(&self, key: &str, args: &FluentArgs<'_>) -> String {
        self.format(key, Some(args))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = include_str!("../locales/en-US.ftl");

    /// The message keys defined in a `.ftl` source, in file order.
    fn keys(source: &str) -> Vec<String> {
        source
            .lines()
            .filter_map(|line| {
                let (key, _) = line.split_once(" = ")?;
                (!key.starts_with([' ', '#', '.'])).then(|| key.to_owned())
            })
            .collect()
    }

    #[test]
    fn every_english_key_resolves() {
        // A key that renders to itself means the message is missing or the file
        // failed to parse. `bundle` swallows parse errors, so this is the guard.
        let l10n = L10n::new(Locale::EN_US);

        for key in keys(EN) {
            assert_ne!(l10n.text(&key), key, "en-US key {key} does not resolve");
        }
    }

    /// **And every key the code asks for exists.**
    ///
    /// The test above walks the *file*, which says nothing about whether
    /// anything asks for a key that is not in it — and a missing key renders as
    /// its own name, so the surface reads `tracks-name` where a sentence should
    /// be and nothing anywhere says so. That is exactly how `tracks-name` came
    /// to be shipped missing.
    ///
    /// Only the keys written as literals, which is nearly all of them: one
    /// reached through a `match` or a helper returning `&'static str` is not
    /// visible here, and those are the ones the file test covers from the other
    /// end. Reading the sources at test time rather than embedding them, because
    /// what is being checked is *every* call site and there is no list of the
    /// files to embed that would not itself go stale.
    #[test]
    fn every_key_the_code_asks_for_exists() {
        let l10n = L10n::new(Locale::EN_US);
        let asked = asked_for(&["l10n.text(\"", "l10n.msg(\""]);

        assert!(
            asked.len() > 100,
            "the scan found {} keys, which means it stopped working rather than \
             that the application stopped asking for any",
            asked.len(),
        );

        for (key, at) in asked {
            assert_ne!(
                l10n.text(&key),
                key,
                "{at} asks for {key}, which is missing"
            );
        }
    }

    /// **Both halves of the clock page's vocabulary exist.**
    ///
    /// The settings page names its clock readings in the running backend's
    /// words: the keys as they stand are the graph's, and `Settings::word`
    /// appends `-device` for a backend that opens its own devices. Appending is
    /// invisible to the scan above — it only ever sees the first spelling — so
    /// without this a key added to the page and to the locale file in its graph
    /// form alone would draw its own name on Windows and pass every test on
    /// Linux, which is the one place nobody would look.
    ///
    /// Scanned rather than listed for the reason the test above is: a list of
    /// the readings would be a second place to forget one.
    #[test]
    fn both_clock_vocabularies_are_complete() {
        let l10n = L10n::new(Locale::EN_US);
        let asked = asked_for(&["self.word(\""]);

        assert!(
            !asked.is_empty(),
            "the scan found no backend-named readings, which means it stopped \
             working rather than that the clock page stopped having any",
        );

        for (key, at) in asked {
            for key in [key.clone(), format!("{key}-device")] {
                assert_ne!(
                    l10n.text(&key),
                    key,
                    "{at} asks for {key}, which is missing"
                );
            }
        }
    }

    /// Every key passed as a literal to one of `calls`, with the file it was
    /// asked in.
    ///
    /// Reading the sources at test time rather than embedding them, because what
    /// is being checked is *every* call site and there is no list of the files to
    /// embed that would not itself go stale.
    fn asked_for(calls: &[&str]) -> Vec<(String, String)> {
        fn used(dir: &std::path::Path, calls: &[&str], into: &mut Vec<(String, String)>) {
            let entries = std::fs::read_dir(dir).expect("the crate's own sources");

            for entry in entries.flatten() {
                let path = entry.path();

                if path.is_dir() {
                    used(&path, calls, into);
                    continue;
                }

                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }

                let source = std::fs::read_to_string(&path).expect("a source file");
                let where_ = path.display().to_string();

                for call in calls {
                    for (at, _) in source.match_indices(call) {
                        let rest = &source[at + call.len()..];

                        let Some(end) = rest.find('"') else {
                            continue;
                        };

                        into.push((rest[..end].to_owned(), where_.clone()));
                    }
                }
            }
        }

        let mut asked = Vec::new();
        used(std::path::Path::new("src"), calls, &mut asked);
        asked
    }

    /// Every `.rs` under `src`, as one string.
    ///
    /// The other direction from [`asked_for`], which reads *calls*: what is
    /// wanted below is whether a key is written down anywhere at all, and by the
    /// time a key is being reached for it may be a `match` arm or a `&'static
    /// str` on a struct rather than an argument to anything.
    fn sources() -> String {
        fn read(dir: &std::path::Path, into: &mut String) {
            let entries = std::fs::read_dir(dir).expect("the crate's own sources");

            for entry in entries.flatten() {
                let path = entry.path();

                if path.is_dir() {
                    read(&path, into);
                    continue;
                }

                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }

                into.push_str(&std::fs::read_to_string(&path).expect("a source file"));
                into.push('\n');
            }
        }

        let mut all = String::new();
        read(std::path::Path::new("src"), &mut all);
        all
    }

    /// **And every key in the file is one something asks for.**
    ///
    /// The two tests above walk the file and the code from one end each and both
    /// pass on a key nothing wants: it resolves, and no call site names it. So
    /// twelve keys outlived the *Mixer settings page* — a page that has not
    /// existed for some time — plus `rta-range`, replaced by `analyzer-range`,
    /// and `fx-empty`, replaced by nothing. Dead prose is worse here than dead
    /// code, because it is *translated*: somebody is paid to put twelve
    /// sentences into another language that nobody will ever read.
    ///
    /// Three ways of asking count, and they are the three the frontend has:
    ///
    /// - the key written down as a literal, wherever and however;
    /// - a literal with one of `SUFFIXES` appended, which is how a `Help` mark
    ///   beside a named thing finds its sentence (`format!("{name}-hint")`) and
    ///   how a `components::Note` finds the rest of its line;
    /// - a `FAMILIES` prefix, for a key named after a value rather than after a
    ///   place in the code — the backends, whose keys are `kind.name()`.
    ///
    /// The suffix rule is the loose one: a dead `x-hint` beside a live `"x"` is
    /// reachable by this test and is not reachable by anything else. That is one
    /// of the fourteen it would have caught thirteen of, and tightening it means
    /// listing the append sites, which is a second place to forget one.
    #[test]
    fn every_key_is_one_something_asks_for() {
        const SUFFIXES: [&str; 3] = ["-hint", "-detail", "-device"];
        const FAMILIES: [&str; 1] = ["clock-backend-"];

        let sources = sources();
        let names = keys(EN);

        assert!(
            names.len() > 100,
            "the scan found {} keys, which means it stopped working rather than \
             that the application stopped having any",
            names.len(),
        );

        let asked = |key: &str| sources.contains(&format!("\"{key}\""));

        for key in &names {
            if asked(key) || FAMILIES.iter().any(|family| key.starts_with(family)) {
                continue;
            }

            let reached = SUFFIXES.iter().any(|suffix| {
                key.strip_suffix(suffix)
                    .is_some_and(|stem| asked(stem) || asked(&format!("{stem}-hint")))
            });

            assert!(reached, "nothing asks for {key}");
        }
    }

    /// **What is read on the surface is written in ASCII punctuation.**
    ///
    /// Not a rule about characters: an em dash in a message is a clause that was
    /// never given a conjunction, and forty of them made the desk read like an
    /// essay about itself. What replaced each one is what the sentence actually
    /// wanted — a comma, a colon, brackets, or a full stop and a second
    /// sentence — so the guard is against the dash coming back, and with it the
    /// habit.
    ///
    /// Values only. The comments in the file are prose for whoever is editing
    /// it, which is the same distinction the sweep drew by hand, and a `#` line
    /// is not read by anybody using livemix.
    ///
    /// The technical symbols are *not* in this: `∞`, `μ`, `→` and `×` are what
    /// those readings are called wherever they are read, and none of them is
    /// punctuation standing in for a word.
    #[test]
    fn the_surface_is_written_in_ascii_punctuation() {
        const TYPOGRAPHIC: [(char, &str); 6] = [
            (
                '\u{2014}',
                "an em dash, which is a clause wanting a conjunction",
            ),
            ('\u{2013}', "an en dash; a range reads \"x to y\""),
            ('\u{2026}', "an ellipsis; three full stops read the same"),
            (
                '\u{201c}',
                "a curly quote; the straight one is the same quote",
            ),
            (
                '\u{201d}',
                "a curly quote; the straight one is the same quote",
            ),
            (
                '\u{00b7}',
                "a middot; a title takes a colon and a summary a comma",
            ),
        ];

        let mut found = 0;

        for line in EN.lines() {
            let Some((key, value)) = line.split_once(" = ") else {
                continue;
            };

            if key.starts_with([' ', '#', '.']) {
                continue;
            }

            found += 1;

            for (character, why) in TYPOGRAPHIC {
                assert!(
                    !value.contains(character),
                    "{key} holds {character:?}, {why}"
                );
            }
        }

        assert!(
            found > 100,
            "the scan read {found} messages, which means it stopped working \
             rather than that the application stopped having any",
        );
    }

    /// **One question is asked in one vocabulary.**
    ///
    /// Where a strip is wired is asked both ways round — what feeds it, and what
    /// it feeds — and that pair is written in six places: the two buttons, the
    /// two windows they open, the heading inside each, and the refusal drawn
    /// where that side has nothing on it. It had drifted into three vocabularies
    /// (*Fed by* on the button, *Sends · X* on the window it opened, *X sends
    /// to* on the heading inside), which leaves the reader to work out that they
    /// are the same thing.
    ///
    /// What is checked is the verb rather than the phrasing: the phrasings are
    /// deliberately mirror images of each other and no containment test can say
    /// so, but a heading that has gone back to *sends to* has stopped using the
    /// word every other one of these uses, and that is exactly the drift.
    #[test]
    fn a_route_is_described_with_one_verb_wherever_it_is_described() {
        let l10n = L10n::new(Locale::EN_US);
        let args = args([("name", "X"), ("dca", "X")]);

        for key in [
            "strip-sends-name",
            "strip-receives-name",
            "strip-sends-show",
            "strip-receives-show",
            "strip-sends-none",
            "strip-receives-none",
            "window-mix-sends",
            "window-mix-receives",
            "mix-group-sends",
            "mix-group-receives",
            "strip-link-hint",
            "strip-unlink-hint",
        ] {
            let text = l10n.msg(key, &args).to_lowercase();

            assert!(
                text.contains("feed") || text.contains("fed"),
                "{key} does not describe a route as feeding: {text}"
            );
        }
    }

    /// **A `-detail` is the rest of a line, and the line has to be there.**
    ///
    /// `components::Note` draws a message and hangs the paragraph behind it off
    /// the mark beside it, and the paragraph is the line's own key with
    /// `-detail` on the end. Four call sites build that name with `format!`
    /// (`Settings::why`, the backend mismatch, `rate_refused`,
    /// `device_running_hint`), so the pair is invisible to
    /// [`every_key_the_code_asks_for_exists`] from both ends: renaming the line
    /// leaves a detail nothing can reach, and nothing renders wrong until
    /// somebody is already in the trouble the note is about.
    ///
    /// Which direction this catches is the *orphan*. A line that grows a new
    /// arm and forgets its detail is the one case still uncovered — say both
    /// halves when adding one.
    #[test]
    fn every_detail_has_the_line_it_explains() {
        let l10n = L10n::new(Locale::EN_US);
        let details = keys(EN)
            .into_iter()
            .filter(|key| key.ends_with("-detail"))
            .collect::<Vec<_>>();

        assert!(
            details.len() > 15,
            "the scan found {} details, which means the naming changed rather \
             than that the application stopped explaining anything",
            details.len(),
        );

        for detail in details {
            let line = detail.trim_end_matches("-detail");

            assert_ne!(
                l10n.text(line),
                line,
                "{detail} explains {line}, which is missing"
            );
        }
    }

    #[test]
    fn placeables_are_interpolated() {
        let l10n = L10n::new(Locale::EN_US);
        let text = l10n.msg("toolbar-dsp-glitches", &args([("count", 3)]));
        assert!(text.contains('3'), "{text}");
    }

    #[test]
    fn detect_matches_the_primary_subtag() {
        assert_eq!(detect("en-GB"), Locale::EN_US);
        assert_eq!(detect("en"), Locale::EN_US);
        assert_eq!(Locale::from_code("en-US"), Some(Locale::EN_US));
        assert_eq!(Locale::from_code("nope"), None);
    }
}
