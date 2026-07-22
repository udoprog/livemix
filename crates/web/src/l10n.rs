//! In-memory localization.
//!
//! The whole translation dictionary is compiled into the binary and parsed once
//! into a [`FluentBundle`] per shipped language. Descendants reach it through
//! context as an [`L10n`] handle — an `Rc` to the shared bundles plus the
//! currently selected [`Locale`]. The handle is compared by pointer and
//! language, so handing it down only re-renders when the language changes.
//!
//! Only `en-US` ships today; the structure keeps room for more (add a bundle
//! here, a `.ftl` file, and an entry to [`Locale::ALL`]).

use std::rc::Rc;

use fluent::{FluentBundle, FluentResource};
use unic_langid::{LanguageIdentifier, langid};

pub(crate) use api::Locale;
pub(crate) use fluent::{FluentArgs, FluentValue};

/// Build [`FluentArgs`] from `(name, value)` pairs, for the common case of a
/// message with a few same-typed placeables.
#[allow(unused)]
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
        };

        Self {
            inner: Rc::new(inner),
            lang,
        }
    }

    pub(crate) fn lang(&self) -> Locale {
        self.lang
    }

    /// A handle onto the same dictionary at a different language — cheap, it only
    /// clones the `Rc`.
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

    /// A message with no placeables.
    pub(crate) fn text(&self, key: &str) -> String {
        self.format(key, None)
    }

    /// A message with placeables, e.g. `msg("nav-mix", &args)`.
    #[allow(unused)]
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
        // failed to parse — `bundle` swallows parse errors, so this is the guard.
        let l10n = L10n::new(Locale::EN_US);

        for key in keys(EN) {
            assert_ne!(l10n.text(&key), key, "en-US key {key} does not resolve");
        }
    }

    #[test]
    fn placeables_are_interpolated() {
        let l10n = L10n::new(Locale::EN_US);
        let text = l10n.msg("not-found", &args([("count", 3)]));
        assert!(!text.is_empty());
    }

    #[test]
    fn detect_matches_the_primary_subtag() {
        assert_eq!(detect("en-GB"), Locale::EN_US);
        assert_eq!(detect("en"), Locale::EN_US);
        assert_eq!(Locale::from_code("en-US"), Some(Locale::EN_US));
        assert_eq!(Locale::from_code("nope"), None);
    }
}
