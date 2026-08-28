//! ISO 639 languages list.

/// The scope of an ISO 639 [`Language`] entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Individual,
    Macrolanguage,
    Special,
}

/// The type of an ISO 639 [`Language`] entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Type {
    Living,
    Extinct,
    Historical,
    Constructed,
    Special,
}

/// A single ISO 639 language entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub id: &'static str,
    pub part2b: Option<&'static str>,
    pub part2t: Option<&'static str>,
    pub part1: Option<&'static str>,
    pub flag: Option<&'static str>,
    pub scope: Scope,
    pub ty: Type,
    pub name: &'static str,
    pub comment: Option<&'static str>,
}

#[allow(clippy::match_like_matches_macro)]
mod generated;
use generated::ENTRIES;

/// Test if the given byte slice is a valid ISO 639-3 code (3 ASCII letters).
pub const fn is_valid_id(id: &[u8]) -> bool {
    generated::is_valid_id(id)
}

/// Look up a [`Language`] by its 2-letter ISO 639-1 code [`Language::part1`].
///
/// ```
/// let english = iso639::by_part1("en").unwrap();
/// assert_eq!(english.id, "eng");
/// assert_eq!(english.name, "English");
///
/// assert!(iso639::by_part1("zz").is_none());
/// ```
pub fn by_part1(part1: &str) -> Option<&'static Language> {
    generated::BY_PART1.get(part1).and_then(|&i| ENTRIES.get(i))
}

/// Look up a [`Language`] by its 3-letter ISO 639-3 code [`Language::id`].
///
/// ```
/// let english = iso639::by_id("eng").unwrap();
/// assert_eq!(english.part1, Some("en"));
/// assert_eq!(english.name, "English");
///
/// assert!(iso639::by_id("zzz").is_none());
/// ```
pub fn by_id(id: &str) -> Option<&'static Language> {
    generated::BY_ID.get(id).and_then(|&i| ENTRIES.get(i))
}

/// Iterate over every known [`Language`].
///
/// ```
/// assert!(iso639::iter().any(|lang| lang.id == "eng"));
/// ```
pub fn iter() -> impl Iterator<Item = &'static Language> {
    ENTRIES.iter()
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_languages() {
        for entry in super::iter() {
            if entry.part1.is_none() {
                continue;
            }

            assert!(
                entry.flag.is_some(),
                "language {:?} with ISO-639-1 code {:?} is missing from the to-3166-1 mapping",
                entry.id,
                entry.part1
            );
        }
    }
}
