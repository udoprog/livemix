use core::fmt;
use core::str::FromStr;

#[cfg(feature = "yew")]
use yew::html::IntoPropValue;
#[cfg(feature = "yew")]
use yew::virtual_dom::VNode;

use crate::{Country, Language};

/// A UI locale: a [`Language`] paired with an optional [`Country`], for example
/// `en-US`. Flag and label lookups resolve through the `iso639`/`iso3166` data.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Locale {
    language: Language,
    country: Country,
}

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
    pub const EN_US: Locale = Locale {
        language: Language::ENG,
        country: Country::US,
    };

    /// Every locale we ship UI translations for, in the order the selector lists
    /// them. Extend this (and add a matching `.ftl` bundle) to add a language.
    pub const ALL: &'static [Locale] = &[Locale::EN_US];

    /// The default, and the fallback when a translation is missing.
    pub const DEFAULT: Locale = Locale::EN_US;

    /// Construct a locale from its language and country components.
    #[inline]
    pub const fn new(language: Language, country: Country) -> Self {
        Self { language, country }
    }

    /// The language component.
    #[inline]
    pub const fn language(&self) -> Language {
        self.language
    }

    /// The country component.
    #[inline]
    pub const fn country(&self) -> Country {
        self.country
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
        match self.language {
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
    /// default otherwise, or [`Locale::UNKNOWN_FLAG`] where neither is vendored.
    ///
    /// Both sources are themselves derived from the vendored set — `has_flag`
    /// and a language's `flag` are written by reading the directory — so what
    /// this returns is always a flag the stylesheet has a rule for.
    pub fn flag(&self) -> &'static str {
        let vendored = if self.country.is_default() {
            self.language.to_iso().and_then(|l| l.flag)
        } else {
            self.country
                .to_iso()
                .filter(|c| c.has_flag)
                .map(|c| c.alpha2)
        };

        vendored.unwrap_or(Self::UNKNOWN_FLAG)
    }

    /// Build from a `language[-country]` ISO code (case-insensitive), e.g.
    /// `"en-US"` or `"en"`.
    pub fn from_iso(code: &str) -> Option<Self> {
        let code = code.trim();

        if code.is_empty() {
            return None;
        }

        let (lang, country) = match code.split_once('-') {
            Some((lang, country)) => (lang, Some(country)),
            None => (code, None),
        };

        let language = Language::from_iso(lang)?;

        if language.is_default() {
            return None;
        }

        let country = match country {
            Some(country) => {
                let country = Country::from_iso(country)?;

                if country.is_default() {
                    return None;
                }

                country
            }
            None => Country::DEFAULT,
        };

        Some(Self { language, country })
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.language.to_part1() {
            Some(part1) => f.write_str(part1)?,
            None => write!(f, "{}", self.language)?,
        }

        if !self.country.is_default() {
            write!(f, "-{}", self.country)?;
        }

        Ok(())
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
