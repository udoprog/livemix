//! Matching a PipeWire object by its properties.
//!
//! A link names *what to connect to*, and what it names has to outlive the port
//! it was written against: an interface that is unplugged and plugged back in is
//! a new node with new identifiers, and the only thing that survives is what the
//! object says about itself. That used to be an exact `node.name` and an exact
//! `port.name`, which is one property pair out of the dozens PipeWire publishes,
//! and exact, so a device that numbers its ports differently between sessions,
//! or an application that puts a stream index in its node name, could not be
//! named at all.
//!
//! A [`Rule`] is a boolean expression over those properties instead. It is
//! stored as JSON, because it is a tree and a column holding one should be
//! readable by anything that opens the database; it is *written* in a small
//! language, because a tree of JSON is not something anyone wants to type.
//! [`Rule::parse`] and [`fmt::Display`] are the two directions, and they are
//! exact inverses for any rule built through this module's constructors: the
//! text is a projection of the tree, not a second source of truth beside it.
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
//! Everything about it is deliberately small. There is no comparison of one
//! property against another, and no ordering: a PipeWire property is a string,
//! and the two questions actually asked of one are whether it is a particular
//! string and whether it looks like one.
//!
//! An absent property is not an empty one. `node.name = ""` is false when the
//! property is missing, and every negation is exactly that, the negation, so
//! `node.name != "x"` is *true* for an object that has no `node.name` at all.
//! That is what makes `not` distribute the way a reader expects, and it is why
//! `is set` exists: a rule that means "has a name, and it is not x" says so.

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
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::is_default;

mod lexer;

mod parser;
use self::parser::Parser;

#[cfg(test)]
mod tests;

/// A boolean expression over the properties of a PipeWire object.
///
/// Constructed by parsing (see [`Rule::parse`]), by decoding the stored JSON
/// (see [`Rule::from_json`]), or through the constructors here, never by naming
/// the variants directly, unless the caller is prepared to normalize afterwards.
/// [`Rule::all`], [`Rule::any`] and [`Rule::not`] are what keep a tree in the one
/// shape [`fmt::Display`] can write and the parser can read back, and
/// [`Rule::normalized`] is what puts a tree that came from somewhere else into
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, Serialize, Deserialize)]
#[musli(Text, tag = "type")]
#[serde(tag = "type")]
pub enum Rule {
    /// Every rule must match.
    ///
    /// An empty `all` matches everything, which is the identity of conjunction
    /// and not a special case: adding a rule to it can only ever narrow what
    /// matches, from the whole graph downwards.
    #[musli(Text, name = "all")]
    #[serde(rename = "all")]
    All {
        // **`musli(default)` because serde omits this field when it is empty**,
        // and the two encodings meet: a rule written by serde into the old
        // `graph_links.rules` column is read back by musli, as part of the keyed
        // value a link is now (`2026-08-19-05`). Without it, `{"type":"all"}` —
        // which is exactly what `Rule::always()` serializes to — fails to decode
        // with "expected tag rules".
        //
        // An `all` with no rules is the identity rather than a special case, so
        // absent and empty are the same rule and either decoder may say so.
        #[musli(default)]
        #[serde(default, skip_serializing_if = "is_default")]
        rules: Vec<Rule>,
    },
    /// Any one rule must match.
    ///
    /// An empty `any` matches nothing, for the same reason in the other
    /// direction: adding a rule to it can only ever widen what matches, from
    /// nothing upwards.
    #[musli(Text, name = "any")]
    #[serde(rename = "any")]
    Any {
        #[musli(default)]
        #[serde(default, skip_serializing_if = "is_default")]
        rules: Vec<Rule>,
    },
    /// The rule must not match.
    #[musli(Text, name = "not")]
    #[serde(rename = "not")]
    Not { rule: Box<Rule> },
    /// The property is present and exactly this string.
    #[musli(Text, name = "eq")]
    #[serde(rename = "eq")]
    Equals { property: String, value: String },
    /// The property is present and the pattern is found in it.
    ///
    /// Unanchored, like every regular expression engine: `^` and `$` are how a
    /// whole-value match is asked for.
    #[musli(Text, name = "match")]
    #[serde(rename = "match")]
    Matches { property: String, pattern: Pattern },
    /// The property is present, whatever it says.
    #[musli(Text, name = "set")]
    #[serde(rename = "set")]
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
    ///
    /// Nested conjunctions are flattened and a single rule is returned as
    /// itself, so this is exactly what the parser builds from `a and b and c`,
    /// which is what makes writing a rule out and reading it back the identity.
    /// It is also how a surface that offers several boxes, each holding one
    /// expression, joins them: `Rule::all(boxes.map(Rule::parse))`.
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
    ///
    /// A double negation collapses, because `not not a` and `a` are the same
    /// question asked twice, and because it is how `is not unset` becomes
    /// `is set` without the parser having to spell out each of the four ways
    /// presence can be written.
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
    ///
    /// The error carries the [`Span`] of the text that could not be read, so a
    /// surface parsing on each keystroke can underline exactly the part that is
    /// wrong rather than reporting that the whole line is.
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

    /// Put a tree into the shape the constructors build.
    ///
    /// Only decoding produces a tree that might not already be in it: a stored
    /// rule is whatever was written to the column, and `{"type":"all","rules":
    /// [{"type":"all","rules":[…]}]}` is a perfectly valid way to say something
    /// this module would have written flat. Normalizing on the way in is what
    /// lets everything downstream (comparison, and writing the rule back out as
    /// text) treat the flat form as the only form.
    pub fn normalized(self) -> Self {
        match self {
            Rule::All { rules } => Rule::all(rules.into_iter().map(Rule::normalized)),
            Rule::Any { rules } => Rule::any(rules.into_iter().map(Rule::normalized)),
            Rule::Not { rule } => Rule::not((*rule).normalized()),
            rule => rule,
        }
    }

    /// Encode this rule as the JSON that is stored in the database.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Decode a stored rule, normalizing it (see [`Rule::normalized`]).
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        Ok(serde_json::from_str::<Rule>(json)?.normalized())
    }
}

impl FromStr for Rule {
    type Err = ParseRuleError;

    #[inline]
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Rule::parse(input)
    }
}

/// Stored as JSON text rather than as the language it is written in: the tree is
/// what a rule *is*, and a column holding it should be readable by anything that
/// opens the database rather than only by something carrying this parser. The
/// text is the editing surface, and it is reconstructed from the tree.
#[cfg(feature = "sqll")]
impl ::sqll::BindValue for Rule {
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        let json = self
            .to_json()
            .map_err(|e| ::sqll::Error::new(::sqll::Code::MISMATCH, e))?;

        json.as_str().bind_value(stmt, index)
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for Rule {
    type Type = ::sqll::ty::Text;

    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Text) -> ::sqll::Result<Self> {
        let text = <&str>::from_column(stmt, index)?;

        Rule::from_json(text).map_err(|e| ::sqll::Error::new(::sqll::Code::MISMATCH, e))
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
///
/// Compiled once, when the rule is parsed or decoded, rather than each time it
/// is asked about a port: a graph change re-runs every rule over every object,
/// and a pattern is the one part of a rule that is expensive to prepare and
/// cheap to run.
///
/// Two patterns are equal when their sources are, which is the only comparison a
/// compiled program supports and the only one a rule needs.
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

impl Serialize for Pattern {
    #[inline]
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.source)
    }
}

impl<'de> Deserialize<'de> for Pattern {
    #[inline]
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let source = String::deserialize(deserializer)?;
        Pattern::new(&source).map_err(D::Error::custom)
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
///
/// Implemented for the maps a caller is likely to already hold, and for a slice
/// of pairs, which is what a test and a handful of properties look like.
pub trait Properties {
    /// The value of one property, or `None` if the object does not carry it.
    fn get(&self, key: &str) -> Option<&str>;
}

/// Two sets of properties read as one, the first winning.
///
/// A rule is written against an object as a person thinks of it (this channel
/// of that device) while PipeWire publishes the channel and the device as two
/// objects with a property set each. This is what puts them back together; see
/// [`crate::GraphPort::matched`], which is the one place that matters.
///
/// The first set winning is not arbitrary: it is the more specific of the two,
/// so a port that states its own `object.path` is not answered with its node's.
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
///
/// Byte offsets rather than character ones, so the range slices the source it
/// came from directly, which is what a surface underlining the part of a rule
/// that does not parse is doing with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    /// The first byte covered.
    pub start: usize,
    /// One past the last byte covered.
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
    ///
    /// A span always comes from parsing some text, but nothing stops a caller
    /// from holding an error longer than the string it was reported against.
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
    /// A character that begins nothing in the language.
    UnexpectedCharacter(char),
    /// A string that runs to the end of the input without its closing quote.
    UnterminatedString,
    /// A `\` followed by something that is not an escape.
    UnknownEscape(char),
    /// A `\u{…}` that is not a hexadecimal codepoint.
    InvalidUnicodeEscape,
    /// A `&` or `|` that is not part of `&&` or `||`.
    IncompleteOperator(char),
    /// Something that is not the start of a rule.
    ExpectedRule,
    /// A property is not followed by an operator.
    ExpectedOperator,
    /// A comparison is not followed by a quoted string.
    ExpectedString,
    /// `is` is not followed by `set` or `unset`.
    ExpectedPresence,
    /// A `(` group is not closed.
    ExpectedClosingParen,
    /// The rule is complete but the input is not spent.
    TrailingInput,
    /// A regular expression that does not compile.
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
