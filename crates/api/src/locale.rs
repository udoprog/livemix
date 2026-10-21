use core::fmt;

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

    /// The koine locale this wraps.
    #[inline]
    pub const fn koine(&self) -> koine::Locale {
        self.0
    }

    /// Match a code such as one read back from localStorage, resolving it to one
    /// of the shipped [`Locale::ALL`]. `None` if it is not a code we ship.
    pub fn from_code(code: &str) -> Option<Locale> {
        Self::shipped(koine::Locale::from_code(code)?)
    }

    /// The shipped [`Locale::ALL`] entry for a koine locale, or `None` if it is
    /// not one we ship.
    pub fn shipped(locale: koine::Locale) -> Option<Locale> {
        Locale::ALL.iter().copied().find(|l| l.0 == locale)
    }

    /// The language's own name, for the selector. An endonym for the locales we
    /// ship; falls back to the ISO 639 reference name otherwise.
    pub fn label(&self) -> &'static str {
        match self.language() {
            Language::ENG => "English",
            other => other.name().unwrap_or("Unknown"),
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
    /// `"en-US"` or `"en"`, shipped or not.
    #[inline]
    pub fn from_iso(code: &str) -> Option<Self> {
        koine::Locale::from_code(code).map(Self)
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
