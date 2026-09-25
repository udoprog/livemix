//! In-memory localization.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fluent::{FluentBundle, FluentResource};
use fluent_syntax::ast;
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
    resolved: RefCell<HashMap<Locale, HashMap<Box<str>, AttrValue>>>,
}

fn bundle(lang: Locale, source: &'static str) -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(source.to_owned()).unwrap_or_else(|(res, _)| res);

    let mut bundle = FluentBundle::new(vec![langid(lang)]);

    let _ = bundle.add_resource(resource);

    bundle.set_use_isolating(false);
    bundle
}

/// Look a key up in one bundle, formatting its placeables with `args`. `None` if
/// the bundle has no such message.
///
/// A variant key such as `[0]` or `[one]` only matches a number, so a count
/// handed over as its digits would always fall through to `*[other]`. Digits in
/// a variable the message selects on are read as the number they spell.
fn format_in(
    bundle: &FluentBundle<FluentResource>,
    key: &str,
    args: Option<&FluentArgs<'_>>,
) -> Option<String> {
    let message = bundle.get_message(key)?;
    let pattern = message.value()?;

    let mut selected = Vec::new();
    selectors(pattern, &mut selected);
    let numbered = args.and_then(|args| numbered(args, &selected));
    let args = numbered.as_ref().or(args);

    let mut errors = Vec::new();
    Some(
        bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned(),
    )
}

/// The variables `pattern` picks a variant by, at any depth.
fn selectors<'s>(pattern: &ast::Pattern<&'s str>, out: &mut Vec<&'s str>) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            expression_selectors(expression, out);
        }
    }
}

fn expression_selectors<'s>(expression: &ast::Expression<&'s str>, out: &mut Vec<&'s str>) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            if let ast::InlineExpression::VariableReference { id } = selector {
                out.push(id.name);
            }

            for variant in variants {
                selectors(&variant.value, out);
            }
        }
        ast::Expression::Inline(ast::InlineExpression::Placeable { expression }) => {
            expression_selectors(expression, out);
        }
        ast::Expression::Inline(_) => {}
    }
}

/// `args` with every selected variable that is a number written as text turned
/// into that number, or `None` if there is none to turn.
fn numbered<'a>(args: &'a FluentArgs<'_>, selected: &[&str]) -> Option<FluentArgs<'a>> {
    let spelled = |name: &str, value: &FluentValue<'_>| {
        let FluentValue::String(text) = value else {
            return false;
        };

        selected.contains(&name) && matches!(FluentValue::try_number(text), FluentValue::Number(_))
    };

    if !args.iter().any(|(name, value)| spelled(name, value)) {
        return None;
    }

    let mut out = FluentArgs::new();

    for (name, value) in args.iter() {
        let value = match value {
            FluentValue::String(text) if selected.contains(&name) => FluentValue::try_number(text),
            value => value.clone(),
        };

        out.set(name.to_owned(), value);
    }

    Some(out)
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
    use std::path::{Path, PathBuf};

    use super::*;

    const EN: &str = include_str!("../locales/en-US.ftl");

    #[test]
    fn the_english_catalog_parses_without_duplicate_messages() {
        let resource =
            FluentResource::try_new(EN.to_owned()).expect("English messages must be valid Fluent");
        let mut bundle = FluentBundle::new(vec![langid(Locale::EN_US)]);
        bundle
            .add_resource(resource)
            .expect("English message identifiers must be unique");
    }

    /// This crate's own directory, taken at compile time rather than from the
    /// working directory: the same sweep is started from the workspace root by
    /// `tools`, and a relative `src` means two different places.
    fn web(part: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(part)
    }

    /// The sweep both directions come from, run once per test rather than
    /// shared: it reads the crate's sources in about the time an assertion
    /// takes, and a shared one would make each test's failure the other's.
    fn strings() -> sweep::Strings {
        sweep::check_l10n(&web("locales/en-US.ftl"), &web("src")).expect("a sweep of the keys")
    }

    /// **Every word `crates/api` names itself with resolves.** api is the wire
    /// contract, so its enums answer with a message key and the caller looks it
    /// up. The sweep cannot hold these: it reads this crate's sources, and the
    /// only literal spelling of each key is one crate further back, which is
    /// what the `FAMILIES` exemption there covers. So a variant added to one of
    /// these enums without a line in the catalog would read as its own key on
    /// the surface, and this is what refuses it.
    #[test]
    fn every_key_the_wire_contract_names_resolves() {
        let l10n = L10n::new(Locale::EN_US);

        let keys = api::PluginKind::ALL
            .iter()
            .map(|kind| kind.label())
            .chain(api::PluginKind::ALL.iter().map(|kind| kind.tag()))
            .chain(api::Insertion::ALL.iter().map(|point| point.label()))
            .chain(
                [api::Direction::Input, api::Direction::Output]
                    .iter()
                    .map(|direction| direction.long()),
            )
            .chain(api::AudioBackendKind::ALL.iter().map(|kind| kind.title()));

        for key in keys {
            assert_ne!(l10n.text(key), key, "api names {key}, which is missing");
        }
    }

    /// **Every key defined resolves**, which is what lets the sweep read the
    /// catalog as text: it counts a key as defined, and this says a defined key
    /// is a key with a reading behind it.
    #[test]
    fn every_english_key_resolves() {
        let l10n = L10n::new(Locale::EN_US);

        for key in sweep::keys(EN) {
            assert_ne!(l10n.text(&key), key, "en-US key {key} does not resolve");
        }
    }

    /// **And every key the code asks for exists.**
    #[test]
    fn every_key_the_code_asks_for_exists() {
        let missing = strings()
            .missing
            .iter()
            .map(|(key, at)| format!("{at} asks for {key}, which is missing"))
            .collect::<Vec<_>>();

        assert!(missing.is_empty(), "{missing:?}");
    }

    /// **Both halves of the clock page's vocabulary exist.**
    #[test]
    fn both_clock_vocabularies_are_complete() {
        let l10n = L10n::new(Locale::EN_US);
        let asked = sweep::asked_for(&web("src"), &["self.word(\""]).expect("a sweep of the words");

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

    /// **And every key in the file is one something asks for.**
    #[test]
    fn every_key_is_one_something_asks_for() {
        let dangling = strings().dangling;

        assert!(dangling.is_empty(), "nothing asks for {dangling:?}");
    }

    /// **What is read on the surface is written in ASCII punctuation.**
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

    /// **Sends and Feeds are two nouns, and each is described in its own
    /// vocabulary** - not the one shared verb this pair used before the
    /// Sends/Feeds rename, which is exactly the muddle that rename was for.
    #[test]
    fn a_route_is_described_with_one_verb_for_its_own_direction() {
        let l10n = L10n::new(Locale::EN_US);
        let args = args([("name", "X"), ("dca", "X")]);

        for key in [
            "strip-sends-name",
            "strip-sends-show",
            "strip-sends-none",
            "window-mix-sends",
            "mix-showing-sends",
        ] {
            let text = l10n.msg(key, &args).to_lowercase();

            assert!(
                text.contains("send"),
                "{key} does not describe a route as sending: {text}"
            );
        }

        for key in [
            "strip-receives-name",
            "strip-receives-show",
            "strip-receives-none",
            "window-mix-receives",
            "mix-showing-feeds",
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
    #[test]
    fn every_detail_has_the_line_it_explains() {
        let l10n = L10n::new(Locale::EN_US);
        let details = sweep::keys(EN)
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

    /// **One orphaned mapping is not "1 mappings".**
    #[test]
    fn orphaned_mappings_are_counted_in_the_right_number() {
        let l10n = L10n::new(Locale::EN_US);

        let say = |count: usize| {
            l10n.msg(
                "midi-orphaned",
                &args([("count", FluentValue::from(count))]),
            )
        };

        let one = say(1);
        assert!(one.starts_with("One mapping "), "{one}");

        let two = say(2);
        assert!(two.contains("2") && two.contains("mappings"), "{two}");
    }

    /// **A controller with no mappings has none to warn about.**
    #[test]
    fn controller_removal_cost_mentions_mappings_only_when_some_exist() {
        let l10n = L10n::new(Locale::EN_US);

        let say = |count: usize| {
            l10n.msg(
                "controllers-remove-cost",
                &args([("mappings", FluentValue::from(count))]),
            )
        };

        let none = say(0);
        assert!(!none.contains("mapping"), "{none}");

        let some = say(3);
        assert!(some.contains('3') && some.contains("mappings"), "{some}");
    }

    /// **A count picks the same words whether it came as a number or as its
    /// digits**, for every message in the catalog that picks words by a
    /// variable.
    #[test]
    fn a_selected_count_reads_the_same_as_digits() {
        let l10n = L10n::new(Locale::EN_US);
        let source = include_str!("../locales/en-US.ftl");
        let resource = FluentResource::try_new(source.to_owned()).unwrap_or_else(|(res, _)| res);

        let mut checked = Vec::new();

        for entry in resource.entries() {
            let ast::Entry::Message(message) = entry else {
                continue;
            };

            let Some(pattern) = &message.value else {
                continue;
            };

            let mut selected = Vec::new();
            selectors(pattern, &mut selected);

            if selected.is_empty() {
                continue;
            }

            let key = message.id.name;

            for n in [0u32, 1, 2, 12] {
                let number = args(selected.iter().map(|name| (*name, FluentValue::from(n))));
                let digits = args(
                    selected
                        .iter()
                        .map(|name| (*name, FluentValue::from(n.to_string()))),
                );

                assert_eq!(
                    l10n.msg(key, &digits),
                    l10n.msg(key, &number),
                    "{key} with {n} as digits"
                );
            }

            checked.push(key);
        }

        for key in [
            "session-people",
            "project-summary",
            "library-recording-when",
        ] {
            assert!(checked.contains(&key), "{key} not found among {checked:?}");
        }
    }

    /// **Only a selected variable is read as a number.**
    #[test]
    fn digits_that_are_not_selected_on_stay_as_written() {
        let l10n = L10n::new(Locale::EN_US);

        let text = l10n.msg(
            "tracks-editor-notes-picked",
            &args([("picked", "01"), ("count", "1e3")]),
        );

        assert_eq!(text, "01 of 1e3 selected");
    }

    #[test]
    fn detect_matches_the_primary_subtag() {
        assert_eq!(detect("en-GB"), Locale::EN_US);
        assert_eq!(detect("en"), Locale::EN_US);
        assert_eq!(Locale::from_code("en-US"), Some(Locale::EN_US));
        assert_eq!(Locale::from_code("nope"), None);
    }

    /// **A locale livemix has no flag for draws the UN flag**, rather than an
    /// `<flag>` with nothing behind it. Sync follows the language-to-country
    /// mapping, so an unmapped regional country can remain unvendored even
    /// after a refresh. Shipped locales must not silently rely on that fallback.
    /// Missing flag backgrounds are otherwise silent, so both cases are pinned.
    #[test]
    fn an_unvendored_flag_falls_back_to_the_united_nations() {
        assert_eq!(Locale::EN_US.flag(), "US");

        for locale in Locale::ALL {
            assert_ne!(
                locale.flag(),
                Locale::UNKNOWN_FLAG,
                "{locale} is shipped and its flag is not vendored"
            );
        }

        let unvendored = Locale::from_iso("eng-AQ").expect("a locale with no vendored flag");
        assert_eq!(unvendored.flag(), Locale::UNKNOWN_FLAG);

        let unmapped = Locale::from_iso("aaa").expect("a language with no country of its own");
        assert_eq!(unmapped.flag(), Locale::UNKNOWN_FLAG);
    }
}
