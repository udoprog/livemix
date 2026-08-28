//! Matching a PipeWire object by its properties.
//!
//! A link names what to connect to, and that has to outlive the port it was
//! written against: an interface replugged is a new node with new identifiers,
//! and only what the object says about itself survives. An exact `node.name` and
//! `port.name` could not name a device that numbers its ports differently between
//! sessions.
//!
//! A [`Rule`] is a boolean expression over those properties. Stored as JSON,
//! being a tree a column holding one should be readable by anything that opens
//! the database; written in a small language, a tree of JSON being no fun to
//! type. [`Rule::parse`] and [`fmt::Display`] are exact inverses for any rule
//! built through this module's constructors.
//!
//! ```text
//! (node.name = "TEST" and port.name ~ "^capture_") or node.name is unset
//! ```
//!
//! The grammar, loosest to tightest:
//!
//! ```text
//! rule      := or
//! or        := and (("or" | "||") and)*
//! and       := unary (("and" | "&&") unary)*
//! unary     := ("not" | "!") unary | primary
//! primary   := "(" rule ")" | "true" | "false" | predicate
//! predicate := property ("=" | "==") string
//!            | property "!=" string
//!            | property "~" string
//!            | property "!~" string
//!            | property "is" ["not"] ("set" | "unset")
//! property  := word | string
//! ```
//!
//! Deliberately small: no comparison of one property against another and no
//! ordering, since a PipeWire property is a string and the two questions asked of
//! one are whether it is a particular string and whether it looks like one.
//!
//! An absent property is not an empty one. `node.name = ""` is false when the
//! property is missing, and every negation is exactly that, so `node.name != "x"`
//! is true for an object with no `node.name`. Which is what makes `not`
//! distribute as a reader expects, and why `is set` exists.

use core::fmt;
use core::fmt::Write as _;
use core::hash::{BuildHasher, Hash};
use core::ops::Range;
use core::str::FromStr;
use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap};

use musli::mode::{Binary, Text};
use musli::{Allocator, Context, Decode, Decoder, Encode, Encoder};
use regex_lite::Regex;

mod lexer;

mod parser;
use self::parser::Parser;

#[cfg(test)]
mod tests;

/// A boolean expression over the properties of a PipeWire object.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum Rule {
    #[musli(Text, name = "all")]
    All {
        // **An empty list is left out, and reads back as one.** An `all` with no
        // rules is the identity rather than a special case, so `{"type":"all"}`
        // and `{"type":"all","rules":[]}` are the same rule — and the shorter of
        // them is what livemix has always written and what a rule stored by an
        // older build looks like.
        //
        // **`Text` only**, which is the mode the stored JSON is written in, and
        // deliberately not the wire's. Unqualified, it took the field out of the
        // *binary* encoding as well — and a variant of a tagged enum whose every
        // field is skipped is one the descriptive decoder reads off the end of.
        // What that cost was every request carrying an empty `all` or `any`:
        // `AddGraphLink` sends `Rule::never()` and nothing else, so adding a
        // rule was refused by the server without a word.
        #[musli(Text, default, skip_encoding_if = crate::is_default)]
        rules: Vec<Rule>,
    },
    #[musli(Text, name = "any")]
    Any {
        #[musli(Text, default, skip_encoding_if = crate::is_default)]
        rules: Vec<Rule>,
    },
    #[musli(Text, name = "not")]
    Not { rule: Box<Rule> },
    #[musli(Text, name = "eq")]
    Equals { property: String, value: String },
    #[musli(Text, name = "match")]
    Matches { property: String, pattern: Pattern },
    #[musli(Text, name = "set")]
    Set { property: String },
}

impl Rule {
    /// The rule that matches everything.
    #[inline]
    pub fn always() -> Self {
        Rule::All { rules: Vec::new() }
    }

    /// The rule that matches nothing.
    #[inline]
    pub fn never() -> Self {
        Rule::Any { rules: Vec::new() }
    }

    /// Every rule must match.
    pub fn all<I>(rules: I) -> Self
    where
        I: IntoIterator<Item = Self>,
    {
        let mut flat = Vec::new();

        for rule in rules {
            match rule {
                Rule::All { rules } => flat.extend(rules),
                rule => flat.push(rule),
            }
        }

        match take_single(&mut flat) {
            Some(rule) => rule,
            None => Rule::All { rules: flat },
        }
    }

    /// Any one rule must match. The counterpart of [`Rule::all`], flattening
    /// nested disjunctions the same way.
    pub fn any<I>(rules: I) -> Self
    where
        I: IntoIterator<Item = Self>,
    {
        let mut flat = Vec::new();

        for rule in rules {
            match rule {
                Rule::Any { rules } => flat.extend(rules),
                rule => flat.push(rule),
            }
        }

        match take_single(&mut flat) {
            Some(rule) => rule,
            None => Rule::Any { rules: flat },
        }
    }

    /// The rule must not match.
    // Named for the sibling it stands beside (`all`, `any`, `not` are how a
    // rule is built) rather than for `std::ops::Not`, which this deliberately
    // is not: `!` promises a wrapper, and the collapse above is the whole point
    // of the function.
    #[allow(clippy::should_implement_trait)]
    pub fn not(rule: Self) -> Self {
        match rule {
            Rule::Not { rule } => *rule,
            rule => Rule::Not {
                rule: Box::new(rule),
            },
        }
    }

    /// The property is present and exactly `value`.
    pub fn equals<P, V>(property: P, value: V) -> Self
    where
        P: Into<String>,
        V: Into<String>,
    {
        Rule::Equals {
            property: property.into(),
            value: value.into(),
        }
    }

    /// The property is present and `pattern` is found in it.
    pub fn matches<P>(property: P, pattern: &str) -> Result<Self, InvalidPattern>
    where
        P: Into<String>,
    {
        Ok(Rule::Matches {
            property: property.into(),
            pattern: Pattern::new(pattern)?,
        })
    }

    /// The property is present.
    pub fn set<P>(property: P) -> Self
    where
        P: Into<String>,
    {
        Rule::Set {
            property: property.into(),
        }
    }

    /// The property is absent.
    pub fn unset<P>(property: P) -> Self
    where
        P: Into<String>,
    {
        Rule::not(Rule::set(property))
    }

    /// Parse a rule from the matching language.
    pub fn parse(input: &str) -> Result<Self, ParseRuleError> {
        Parser::new(input).parse()
    }

    /// Whether this rule matches an object with these properties.
    pub fn is_match<P>(&self, properties: &P) -> bool
    where
        P: ?Sized + Properties,
    {
        match self {
            Rule::All { rules } => rules.iter().all(|rule| rule.is_match(properties)),
            Rule::Any { rules } => rules.iter().any(|rule| rule.is_match(properties)),
            Rule::Not { rule } => !rule.is_match(properties),
            Rule::Equals { property, value } => properties
                .get(property.as_str())
                .is_some_and(|found| found == value.as_str()),
            Rule::Matches { property, pattern } => properties
                .get(property.as_str())
                .is_some_and(|found| pattern.is_match(found)),
            Rule::Set { property } => properties.get(property.as_str()).is_some(),
        }
    }

    /// What this rule says one property must be, where it says so exactly.
    pub fn equals_of(&self, property: &str) -> Option<&str> {
        match self {
            Rule::All { rules } | Rule::Any { rules } => {
                rules.iter().find_map(|rule| rule.equals_of(property))
            }
            Rule::Equals {
                property: named,
                value,
            } if named == property => Some(value.as_str()),
            // Not under a negation: what a rule says a property is *not* is not
            // a name for anything.
            _ => None,
        }
    }

    /// Put a tree into the shape the constructors build.
    pub fn normalized(self) -> Self {
        match self {
            Rule::All { rules } => Rule::all(rules.into_iter().map(Rule::normalized)),
            Rule::Any { rules } => Rule::any(rules.into_iter().map(Rule::normalized)),
            Rule::Not { rule } => Rule::not((*rule).normalized()),
            rule => rule,
        }
    }

    /// Encode this rule as the JSON a stored graph link holds.
    pub fn to_json(&self) -> Result<String, musli::json::Error> {
        musli::json::to_string(self)
    }

    /// Decode a stored rule, normalizing it (see [`Rule::normalized`]).
    pub fn from_json(json: &str) -> Result<Self, musli::json::Error> {
        Ok(musli::json::from_str::<Rule>(json)?.normalized())
    }
}

impl FromStr for Rule {
    type Err = ParseRuleError;

    #[inline]
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Rule::parse(input)
    }
}

/// Take the one rule out of a group that holds exactly one, since a group of one
/// is that rule.
fn take_single(rules: &mut Vec<Rule>) -> Option<Rule> {
    if rules.len() != 1 {
        return None;
    }

    rules.pop()
}

/// How tightly the operator around a rule binds, which is what decides whether
/// the rule needs parentheses to survive being written out and read back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    Or,
    And,
    Unary,
}

impl fmt::Display for Rule {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, Binding::Or)
    }
}

impl Rule {
    fn write(&self, f: &mut fmt::Formatter<'_>, binding: Binding) -> fmt::Result {
        match self {
            Rule::All { rules } if rules.is_empty() => f.write_str("true"),
            Rule::Any { rules } if rules.is_empty() => f.write_str("false"),
            Rule::All { rules } => write_group(f, rules, " and ", Binding::And, binding),
            Rule::Any { rules } => write_group(f, rules, " or ", Binding::Or, binding),
            // The three negations that have a spelling of their own are written
            // in it. `not` in front of a comparison parses back to exactly this
            // tree, so the compact form is the canonical one and nothing has to
            // remember which of the two the user typed.
            Rule::Not { rule } => match &**rule {
                Rule::Equals { property, value } => {
                    write_property(f, property)?;
                    f.write_str(" != ")?;
                    write_string(f, value)
                }
                Rule::Matches { property, pattern } => {
                    write_property(f, property)?;
                    f.write_str(" !~ ")?;
                    write_string(f, pattern.as_str())
                }
                Rule::Set { property } => {
                    write_property(f, property)?;
                    f.write_str(" is unset")
                }
                rule => {
                    f.write_str("not ")?;
                    rule.write(f, Binding::Unary)
                }
            },
            Rule::Equals { property, value } => {
                write_property(f, property)?;
                f.write_str(" = ")?;
                write_string(f, value)
            }
            Rule::Matches { property, pattern } => {
                write_property(f, property)?;
                f.write_str(" ~ ")?;
                write_string(f, pattern.as_str())
            }
            Rule::Set { property } => {
                write_property(f, property)?;
                f.write_str(" is set")
            }
        }
    }
}

fn write_group(
    f: &mut fmt::Formatter<'_>,
    rules: &[Rule],
    separator: &str,
    own: Binding,
    binding: Binding,
) -> fmt::Result {
    let parenthesized = binding > own;

    if parenthesized {
        f.write_str("(")?;
    }

    for (index, rule) in rules.iter().enumerate() {
        if index > 0 {
            f.write_str(separator)?;
        }

        rule.write(f, own)?;
    }

    if parenthesized {
        f.write_str(")")?;
    }

    Ok(())
}

/// Write a property key, quoting it if it is not something the lexer would read
/// back as one bare word.
fn write_property(f: &mut fmt::Formatter<'_>, property: &str) -> fmt::Result {
    if self::lexer::is_bare_property(property) {
        f.write_str(property)
    } else {
        write_string(f, property)
    }
}

/// Write a quoted string, escaping what the lexer would not otherwise read back
/// unchanged.
fn write_string(f: &mut fmt::Formatter<'_>, value: &str) -> fmt::Result {
    f.write_str("\"")?;

    for c in value.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\0' => f.write_str("\\0")?,
            // Anything else that cannot be seen is written as its codepoint. A
            // literal control character in a rule is indistinguishable from a
            // stray keystroke on the surface that shows it.
            c if c.is_control() => write!(f, "\\u{{{:x}}}", c as u32)?,
            c => f.write_char(c)?,
        }
    }

    f.write_str("\"")
}

/// A compiled regular expression, and the source it was compiled from.
#[derive(Clone)]
pub struct Pattern {
    source: String,
    regex: Regex,
}

impl Pattern {
    /// Compile a pattern.
    pub fn new(source: &str) -> Result<Self, InvalidPattern> {
        let regex = Regex::new(source).map_err(|error| InvalidPattern {
            message: error.to_string(),
        })?;

        Ok(Self {
            source: source.to_owned(),
            regex,
        })
    }

    /// The pattern as it was written.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Whether the pattern is found anywhere in `haystack`.
    #[inline]
    pub fn is_match(&self, haystack: &str) -> bool {
        self.regex.is_match(haystack)
    }
}

impl fmt::Debug for Pattern {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.source, f)
    }
}

impl fmt::Display for Pattern {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

impl PartialEq for Pattern {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl Eq for Pattern {}

impl FromStr for Pattern {
    type Err = InvalidPattern;

    #[inline]
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        Pattern::new(source)
    }
}

impl Encode<Binary> for Pattern {
    type Encode = Self;

    const IS_BITWISE_ENCODE: bool = false;

    #[inline]
    fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
    where
        E: Encoder<Mode = Binary>,
    {
        encoder.collect_string(self)
    }

    #[inline]
    fn as_encode(&self) -> &Self::Encode {
        self
    }
}

impl Encode<Text> for Pattern {
    type Encode = Self;

    const IS_BITWISE_ENCODE: bool = false;

    #[inline]
    fn encode<E>(&self, encoder: E) -> Result<(), E::Error>
    where
        E: Encoder<Mode = Text>,
    {
        encoder.collect_string(self)
    }

    #[inline]
    fn as_encode(&self) -> &Self::Encode {
        self
    }
}

impl<'de, A> Decode<'de, Binary, A> for Pattern
where
    A: Allocator,
{
    const IS_BITWISE_DECODE: bool = false;

    #[inline]
    fn decode<D>(decoder: D) -> Result<Self, D::Error>
    where
        D: Decoder<'de>,
    {
        let cx = decoder.cx();
        decoder.decode_unsized(|source: &str| Pattern::new(source).map_err(|e| cx.custom(e)))
    }
}

impl<'de, A> Decode<'de, Text, A> for Pattern
where
    A: Allocator,
{
    const IS_BITWISE_DECODE: bool = false;

    #[inline]
    fn decode<D>(decoder: D) -> Result<Self, D::Error>
    where
        D: Decoder<'de>,
    {
        let cx = decoder.cx();
        decoder.decode_unsized(|source: &str| Pattern::new(source).map_err(|e| cx.custom(e)))
    }
}

/// A regular expression that could not be compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidPattern {
    message: String,
}

impl fmt::Display for InvalidPattern {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl core::error::Error for InvalidPattern {}

/// The properties of one object, as a rule sees them.
pub trait Properties {
    /// The value of one property, or `None` if the object does not carry it.
    fn get(&self, key: &str) -> Option<&str>;
}

/// Two sets of properties read as one, the first winning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Union<A, B>(pub A, pub B);

impl<A, B> Properties for Union<A, B>
where
    A: Properties,
    B: Properties,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        match self.0.get(key) {
            Some(value) => Some(value),
            None => self.1.get(key),
        }
    }
}

impl<T> Properties for &T
where
    T: ?Sized + Properties,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        (**self).get(key)
    }
}

impl<K, V, S> Properties for HashMap<K, V, S>
where
    K: Borrow<str> + Eq + Hash,
    V: AsRef<str>,
    S: BuildHasher,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        HashMap::get(self, key).map(AsRef::as_ref)
    }
}

impl<K, V> Properties for BTreeMap<K, V>
where
    K: Borrow<str> + Ord,
    V: AsRef<str>,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        BTreeMap::get(self, key).map(AsRef::as_ref)
    }
}

impl<K, V> Properties for [(K, V)]
where
    K: AsRef<str>,
    V: AsRef<str>,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        self.iter()
            .find(|(found, _)| found.as_ref() == key)
            .map(|(_, value)| value.as_ref())
    }
}

impl<K, V, const N: usize> Properties for [(K, V); N]
where
    K: AsRef<str>,
    V: AsRef<str>,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        Properties::get(self.as_slice(), key)
    }
}

impl<K, V> Properties for Vec<(K, V)>
where
    K: AsRef<str>,
    V: AsRef<str>,
{
    #[inline]
    fn get(&self, key: &str) -> Option<&str> {
        Properties::get(self.as_slice(), key)
    }
}

/// A byte range in the text a rule was parsed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    /// Construct a span.
    #[inline]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// An empty span at one offset, which is what an error at the end of the
    /// input has: there is no text to point at, only a place.
    #[inline]
    pub const fn at(offset: usize) -> Self {
        Self {
            start: offset,
            end: offset,
        }
    }

    /// Whether the span covers no text.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    /// The span as a range, for slicing the source it came from.
    #[inline]
    pub const fn range(&self) -> Range<usize> {
        self.start..self.end
    }

    /// The text this span covers, or `None` if it is not a range of `source`.
    #[inline]
    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        source.get(self.range())
    }
}

impl fmt::Display for Span {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// Why a rule could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleErrorKind {
    UnexpectedCharacter(char),
    UnterminatedString,
    UnknownEscape(char),
    InvalidUnicodeEscape,
    IncompleteOperator(char),
    ExpectedRule,
    ExpectedOperator,
    ExpectedString,
    ExpectedPresence,
    ExpectedClosingParen,
    TrailingInput,
    InvalidPattern(InvalidPattern),
}

/// A parse failure, and the span of text it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseRuleError {
    span: Span,
    kind: RuleErrorKind,
}

impl ParseRuleError {
    #[inline]
    pub(crate) fn new(span: Span, kind: RuleErrorKind) -> Self {
        Self { span, kind }
    }

    /// The text this error is about.
    #[inline]
    pub fn span(&self) -> Span {
        self.span
    }

    /// What went wrong.
    #[inline]
    pub fn kind(&self) -> &RuleErrorKind {
        &self.kind
    }
}

impl fmt::Display for ParseRuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            RuleErrorKind::UnexpectedCharacter(c) => write!(f, "unexpected character {c:?}"),
            RuleErrorKind::UnterminatedString => f.write_str("string is missing its closing quote"),
            RuleErrorKind::UnknownEscape(c) => write!(f, "unknown escape `\\{c}`"),
            RuleErrorKind::InvalidUnicodeEscape => {
                f.write_str("expected a codepoint, as in `\\u{7f}`")
            }
            RuleErrorKind::IncompleteOperator(c) => write!(f, "expected `{c}{c}`"),
            RuleErrorKind::ExpectedRule => f.write_str("expected a rule"),
            RuleErrorKind::ExpectedOperator => f.write_str("expected `=`, `!=`, `~`, `!~` or `is`"),
            RuleErrorKind::ExpectedString => f.write_str("expected a quoted string"),
            RuleErrorKind::ExpectedPresence => f.write_str("expected `set` or `unset`"),
            RuleErrorKind::ExpectedClosingParen => f.write_str("expected `)`"),
            RuleErrorKind::TrailingInput => f.write_str("expected `and` or `or`"),
            RuleErrorKind::InvalidPattern(error) => {
                write!(f, "invalid regular expression: {error}")
            }
        }
    }
}

impl core::error::Error for ParseRuleError {}
