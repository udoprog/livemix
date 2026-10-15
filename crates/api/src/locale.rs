use core::fmt;
use core::str::FromStr;

#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::VNode;

use crate::{Country, Language};

/// A UI locale: a [`Language`] paired with an optional [`Country`], for example
/// `en-US`. Parsing never yields the language-less sentinel that
/// [`koine::Locale::DEFAULT`] is.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Locale(koine::Locale);

/// Error produced when a string cannot be parsed as a [`Locale`].
#[derive(Debug)]
pub struct ParseLocaleErr;

impl fmt::Display for ParseLocaleErr {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid locale code")
    }
}

impl core::error::Error for ParseLocaleErr {}

impl Locale {
    /// English (United States).
    pub const EN_US: Locale = Locale(koine::Locale::EN_US);

    /// Every locale we ship UI translations for, in the order the selector lists
    /// them. Extend this (and add its `.ftl` source to web's catalog) to add a
    /// language.
    pub const ALL: &'static [Locale] = &[Locale::EN_US];

    /// The default, and the fallback when a translation is missing.
    pub const DEFAULT: Locale = Locale::EN_US;

    /// Construct a locale from its language and country components.
    #[inline]
    pub const fn new(language: Language, country: Country) -> Self {
        Self(koine::Locale::new(language, country))
    }

    /// The language component.
    #[inline]
    pub const fn language(&self) -> Language {
        self.0.language()
    }

    /// The country component.
    #[inline]
    pub const fn country(&self) -> Country {
        self.0.country()
    }

    /// The full language code, e.g. `"en-US"`. Doubles as the localStorage value
    /// and the Fluent bundle selector.
    #[inline]
    pub fn code(&self) -> String {
        self.to_string()
    }

    /// Match a code such as one read back from localStorage, resolving it to one
    /// of the shipped [`Locale::ALL`]. `None` if it is not a code we ship.
    pub fn from_code(code: &str) -> Option<Locale> {
        let parsed = Self::from_iso(code)?;
        Locale::ALL.iter().copied().find(|l| *l == parsed)
    }

    /// The language's own name, for the selector. An endonym for the locales we
    /// ship; falls back to the ISO 639 reference name otherwise.
    pub fn label(&self) -> &'static str {
        match self.language() {
            Language::ENG => "English",
            other => other.to_iso().map(|l| l.name).unwrap_or("Unknown"),
        }
    }

    /// The flag drawn for a locale livemix has not vendored a flag for: the
    /// United Nations flag, which reads as "not this one yet" where an empty box
    /// reads as a hole in the toolbar.
    ///
    /// The vendored set follows the language-to-country mapping, not every
    /// country a locale may name. Refreshing it with `cargo run -p tools --
    /// download-icons` adds newly mapped countries, but a regional locale whose
    /// country is absent from that mapping still uses this fallback. Check the
    /// flag when adding a shipped locale rather than assuming sync supplies it.
    pub const UNKNOWN_FLAG: &'static str = "UN";

    /// The flag to render for this locale: an ISO 3166-1 alpha-2 code such as
    /// `"US"`, the country's when a country is set and the language's own
    /// default otherwise, or [`Locale::UNKNOWN_FLAG`] where that is not
    /// vendored, so what this returns always has a stylesheet rule.
    pub fn flag(&self) -> &'static str {
        self.0
            .flag()
            .filter(|code| crate::flags::is_vendored(code))
            .unwrap_or(Self::UNKNOWN_FLAG)
    }

    /// Build from a `language[-country]` ISO code (case-insensitive), e.g.
    /// `"en-US"` or `"en"`.
    pub fn from_iso(code: &str) -> Option<Self> {
        let locale = koine::Locale::from_iso(code)?;

        if locale.is_default() {
            return None;
        }

        Some(Self(locale))
    }
}

impl fmt::Display for Locale {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for Locale {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Locale {
    type Err = ParseLocaleErr;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_iso(s).ok_or(ParseLocaleErr)
    }
}

#[cfg(feature = "yew")]
impl IntoPropValue<VNode> for Locale {
    #[inline]
    fn into_prop_value(self) -> VNode {
        self.to_string().into()
    }
}

#[cfg(test)]
mod tests {
    /// The vendored flags are synced from koine's language-to-country mapping,
    /// so a koine upgrade that maps a language somewhere new needs
    /// `cargo run -p tools -- download-icons` before that language draws its
    /// flag. `UN` stands for no language.
    #[test]
    fn every_mapped_language_flag_is_vendored() {
        for language in koine::language::iter() {
            let Some(flag) = language.flag else {
                continue;
            };

            assert_ne!(flag, super::Locale::UNKNOWN_FLAG, "{}", language.id);
            assert!(
                crate::flags::is_vendored(flag),
                "{flag} of {} is not vendored",
                language.id
            );
        }
    }
}
