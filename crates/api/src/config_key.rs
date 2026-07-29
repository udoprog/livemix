use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};
use core::mem::MaybeUninit;
use core::str::FromStr;

use musli::mode::{Binary, Text};
use musli::{Allocator, Context, Decode, Decoder, Encode, Encoder};

use crate::{ConfigField, ParseRawIdError, RawId};

/// How many segments a key can hold.
///
/// The deepest key anything uses is `band[0].enabled`, which is three. Four
/// leaves room for one more without making the key big enough to be worth
/// putting behind a pointer.
pub const MAX_SEGMENTS: usize = 4;

/// One component of a [`ConfigKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConfigSegment {
    Field(ConfigField),
    Index(usize),
    /// A member named by identifier rather than by position, written with the
    /// same indexing operator an index is: `window[0x1f]`. A position is only a
    /// name for as long as nothing before it is removed, so anything keyed
    /// against a thing that outlives the run is keyed by its identifier.
    ///
    /// The identifier carries no kind. A key is only read by something that
    /// already knows what it is a path into — everything under `window` is a
    /// window — and `0x` is what tells it from the index beside it.
    Id(RawId),
}

/// A canonical, navigable configuration path.
///
/// Used by everything that stores settings by key: a plugin's parameters, and a
/// port's or a bus's own configuration. Stored and sent as text, but parsed at
/// every boundary, so whitespace between tokens is insignificant and every
/// consumer observes the same key for `band[0].gain` and ` band [ 0 ] . gain `.
///
/// Held inline rather than in a `Vec`, which makes it `Copy` and keeps a lookup
/// while preparing an audio block away from the allocator. A key that would need
/// more than [`MAX_SEGMENTS`] does not parse.
#[derive(Clone, Copy)]
pub struct ConfigKey {
    /// Only the first `len` are initialised. Nothing reads past `len`, and
    /// nothing advances `len` past an entry it has not just written.
    segments: [MaybeUninit<ConfigSegment>; MAX_SEGMENTS],
    len: usize,
}

impl ConfigKey {
    /// A key of one field, which is what a port's or a bus's configuration uses.
    #[inline]
    pub const fn field(field: ConfigField) -> Self {
        let mut segments = [const { MaybeUninit::uninit() }; MAX_SEGMENTS];
        segments[0] = MaybeUninit::new(ConfigSegment::Field(field));
        Self { segments, len: 1 }
    }

    /// The same key with one member addressed by identifier — `window[0x1f]`.
    ///
    /// Silently answers the key unchanged when it is already full, which cannot
    /// happen for any key livemix builds: the deepest is three segments and
    /// nothing constructs one near the limit. A parsed key reports the overflow
    /// instead, because there the text is the caller's rather than this crate's.
    #[inline]
    pub const fn with_id(self, id: RawId) -> Self {
        self.push_const(ConfigSegment::Id(id))
    }

    /// The same key with one member addressed by position — `band[0]`.
    ///
    /// A position rather than an identifier, for the things that *are* numbered
    /// rather than named: an equalizer's third band is the third band and
    /// nothing else, and a key spelling that as an opaque identifier would be
    /// inventing one to store.
    #[inline]
    pub const fn with_index(self, index: usize) -> Self {
        self.push_const(ConfigSegment::Index(index))
    }

    /// The same key with one field appended — `dock.left`.
    #[inline]
    pub const fn with_field(self, field: ConfigField) -> Self {
        self.push_const(ConfigSegment::Field(field))
    }

    /// Append a segment, or answer the key unchanged if it is already full. See
    /// [`Self::with_id`].
    #[inline]
    const fn push_const(mut self, segment: ConfigSegment) -> Self {
        if self.len < MAX_SEGMENTS {
            self.segments[self.len] = MaybeUninit::new(segment);
            self.len += 1;
        }

        self
    }

    /// The segments this key is made of.
    #[inline]
    pub fn as_slice(&self) -> &[ConfigSegment] {
        let initialised = &self.segments[..self.len];

        // SAFETY: `len` only ever advances past an entry that has just been
        // written, and never past `MAX_SEGMENTS`, so every entry below it is
        // initialised. `MaybeUninit<T>` is guaranteed to have the same layout as
        // `T`, so the initialised prefix is a valid `[ConfigSegment]`.
        unsafe { &*(initialised as *const [MaybeUninit<ConfigSegment>] as *const [ConfigSegment]) }
    }

    /// Iterate over the fields and indices in this key.
    #[inline]
    pub fn segments(&self) -> impl ExactSizeIterator<Item = &ConfigSegment> {
        self.as_slice().iter()
    }

    /// Whether this key is the same path as `input`.
    ///
    /// Parsing is what decides, so the two cannot disagree about the grammar.
    /// Nothing is allocated doing it, which is what lets a descriptor lookup sit
    /// on the path that prepares an audio block.
    #[inline]
    pub fn matches(&self, input: &str) -> bool {
        input.parse::<ConfigKey>().is_ok_and(|key| key == *self)
    }

    /// Append a segment, failing if the key is already full.
    #[inline]
    fn push(&mut self, segment: ConfigSegment, at: usize) -> Result<(), ParseConfigKeyError> {
        if self.len >= MAX_SEGMENTS {
            return Err(ParseConfigKeyError::new(
                at,
                ConfigKeyErrorKind::TooManySegments,
            ));
        }

        self.segments[self.len] = MaybeUninit::new(segment);
        self.len += 1;
        Ok(())
    }
}

impl Default for ConfigKey {
    #[inline]
    fn default() -> Self {
        Self {
            segments: [const { MaybeUninit::uninit() }; MAX_SEGMENTS],
            len: 0,
        }
    }
}

impl PartialEq for ConfigKey {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for ConfigKey {}

impl PartialOrd for ConfigKey {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ConfigKey {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_slice().cmp(other.as_slice())
    }
}

impl Hash for ConfigKey {
    #[inline]
    fn hash<H>(&self, state: &mut H)
    where
        H: Hasher,
    {
        self.as_slice().hash(state);
    }
}

impl fmt::Debug for ConfigKey {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl fmt::Display for ConfigKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, segment) in self.segments().enumerate() {
            match segment {
                ConfigSegment::Field(field) => {
                    if position > 0 {
                        f.write_str(".")?;
                    }
                    f.write_str(field.as_str())?;
                }
                ConfigSegment::Index(index) => write!(f, "[{index}]")?,
                ConfigSegment::Id(id) => write!(f, "[{id}]")?,
            }
        }

        Ok(())
    }
}

impl Encode<Binary> for ConfigKey {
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

impl Encode<Text> for ConfigKey {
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

impl<'de, A> Decode<'de, Binary, A> for ConfigKey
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
        decoder.decode_unsized(|string: &str| string.parse().map_err(|e| cx.custom(e)))
    }
}

impl<'de, A> Decode<'de, Text, A> for ConfigKey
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
        decoder.decode_unsized(|string: &str| string.parse().map_err(|e| cx.custom(e)))
    }
}

/// Bound and read as text: the canonical string is the key's identity, so the
/// column holds exactly what [`fmt::Display`] produces.
#[cfg(feature = "sqll")]
impl ::sqll::BindValue for ConfigKey {
    #[inline]
    fn bind_value(&self, stmt: &mut ::sqll::Statement, index: ::sqll::Index) -> ::sqll::Result<()> {
        self.to_string().as_str().bind_value(stmt, index)
    }
}

#[cfg(feature = "sqll")]
impl ::sqll::FromColumn<'_> for ConfigKey {
    type Type = ::sqll::ty::Text;

    fn from_column(stmt: &::sqll::Statement, index: ::sqll::ty::Text) -> ::sqll::Result<Self> {
        let text = <&str>::from_column(stmt, index)?;
        text.parse()
            .map_err(|e| ::sqll::Error::new(::sqll::Code::MISMATCH, e))
    }
}

impl FromStr for ConfigKey {
    type Err = ParseConfigKeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Parser::new(input).parse()
    }
}

/// Why a configuration key could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigKeyErrorKind {
    InvalidCharacter(char),
    UnknownField,
    ExpectedField,
    ExpectedIndex,
    ExpectedClosingBracket,
    ExpectedSeparator,
    IndexOverflow,
    InvalidId(ParseRawIdError),
    TooManySegments,
}

/// An error at a byte offset in a configuration key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseConfigKeyError {
    offset: usize,
    kind: ConfigKeyErrorKind,
}

impl ParseConfigKeyError {
    fn new(offset: usize, kind: ConfigKeyErrorKind) -> Self {
        Self { offset, kind }
    }

    /// The byte offset at which parsing failed.
    #[inline]
    pub fn offset(self) -> usize {
        self.offset
    }

    #[inline]
    pub fn kind(self) -> ConfigKeyErrorKind {
        self.kind
    }
}

impl fmt::Display for ParseConfigKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self.kind() {
            ConfigKeyErrorKind::InvalidCharacter(c) => {
                return write!(
                    f,
                    "invalid character {c:?} at byte {} in configuration key",
                    self.offset()
                );
            }
            ConfigKeyErrorKind::InvalidId(error) => {
                return write!(f, "{error} at byte {} in configuration key", self.offset());
            }
            ConfigKeyErrorKind::UnknownField => "not a known field",
            ConfigKeyErrorKind::ExpectedField => "expected a field",
            ConfigKeyErrorKind::ExpectedIndex => {
                "expected an unsigned integer index or a `<kind>:<identifier>`"
            }
            ConfigKeyErrorKind::ExpectedClosingBracket => "expected `]`",
            ConfigKeyErrorKind::ExpectedSeparator => "expected `.` or `[`",
            ConfigKeyErrorKind::IndexOverflow => "index does not fit in a usize",
            ConfigKeyErrorKind::TooManySegments => "more segments than a key can hold",
        };

        write!(
            f,
            "{message} at byte {} in configuration key",
            self.offset()
        )
    }
}

impl core::error::Error for ParseConfigKeyError {}

#[derive(Debug, Clone, Copy)]
struct Token {
    kind: TokenKind,
    start: usize,
}

/// A token is already what the parser stores: the lexer resolves a word to the
/// field it names or the index it spells, so no stage after it looks at the text
/// again.
#[derive(Debug, Clone, Copy)]
enum TokenKind {
    Field(ConfigField),
    Index(usize),
    Id(RawId),
    Dot,
    OpenBracket,
    CloseBracket,
}

/// Characters a word is made of. `-` is not an operator here, so allowing it
/// lets a key read as `text-color` rather than `text_color`.
///
/// Hex digits and the `x` of the `0x` prefix are alphanumeric, so an identifier
/// is one word like everything else and the lexer needs no separate mode for
/// one.
#[inline]
fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

struct Lexer<'a> {
    input: &'a str,
    at: usize,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, at: 0 }
    }

    fn next(&mut self) -> Result<Option<Token>, ParseConfigKeyError> {
        while let Some(c) = self.input[self.at..].chars().next() {
            if !c.is_whitespace() {
                break;
            }

            self.at += c.len_utf8();
        }

        let start = self.at;
        let Some(c) = self.input[start..].chars().next() else {
            return Ok(None);
        };

        let kind = match c {
            '.' => {
                self.at += 1;
                TokenKind::Dot
            }
            '[' => {
                self.at += 1;
                TokenKind::OpenBracket
            }
            ']' => {
                self.at += 1;
                TokenKind::CloseBracket
            }
            c if c.is_ascii() && is_word(c as u8) => {
                self.at += 1;
                self.word();

                let word = &self.input[start..self.at];

                // Three things a word can be, told apart by how it begins and
                // nothing else. `0x` is an identifier, all digits is an index,
                // and anything else names a field — no field begins with a
                // digit, so none of the three can be read as another.
                if word.starts_with("0x") {
                    let id = word.parse().map_err(|error| {
                        ParseConfigKeyError::new(start, ConfigKeyErrorKind::InvalidId(error))
                    })?;

                    TokenKind::Id(id)
                } else if word.bytes().all(|byte| byte.is_ascii_digit()) {
                    let index = word.parse().map_err(|_| {
                        ParseConfigKeyError::new(start, ConfigKeyErrorKind::IndexOverflow)
                    })?;

                    TokenKind::Index(index)
                } else {
                    let field = word.parse().map_err(|_| {
                        ParseConfigKeyError::new(start, ConfigKeyErrorKind::UnknownField)
                    })?;

                    TokenKind::Field(field)
                }
            }
            c => {
                return Err(ParseConfigKeyError::new(
                    start,
                    ConfigKeyErrorKind::InvalidCharacter(c),
                ));
            }
        };

        Ok(Some(Token { kind, start }))
    }

    /// Advance past a run of word characters.
    fn word(&mut self) {
        while let Some(byte) = self.input.as_bytes().get(self.at) {
            if !is_word(*byte) {
                break;
            }

            self.at += 1;
        }
    }

    fn offset(&self) -> usize {
        self.at
    }
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    key: ConfigKey,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            lexer: Lexer::new(input),
            key: ConfigKey::default(),
        }
    }

    fn parse(mut self) -> Result<ConfigKey, ParseConfigKeyError> {
        let token = self.next_or(ConfigKeyErrorKind::ExpectedField)?;
        self.field(token)?;

        loop {
            let Some(token) = self.lexer.next()? else {
                return Ok(self.key);
            };

            match token.kind {
                TokenKind::Dot => {
                    let field = self.next_or(ConfigKeyErrorKind::ExpectedField)?;
                    self.field(field)?;
                }
                TokenKind::OpenBracket => self.index()?,
                TokenKind::Field(_)
                | TokenKind::Index(_)
                | TokenKind::Id(_)
                | TokenKind::CloseBracket => {
                    return Err(ParseConfigKeyError::new(
                        token.start,
                        ConfigKeyErrorKind::ExpectedSeparator,
                    ));
                }
            }
        }
    }

    fn field(&mut self, token: Token) -> Result<(), ParseConfigKeyError> {
        let TokenKind::Field(field) = token.kind else {
            return Err(ParseConfigKeyError::new(
                token.start,
                ConfigKeyErrorKind::ExpectedField,
            ));
        };

        self.key.push(ConfigSegment::Field(field), token.start)
    }

    fn index(&mut self) -> Result<(), ParseConfigKeyError> {
        let token = self.next_or(ConfigKeyErrorKind::ExpectedIndex)?;

        // The one operator addresses a member either way: by where it sits, or
        // by what it is called.
        let segment = match token.kind {
            TokenKind::Index(index) => ConfigSegment::Index(index),
            TokenKind::Id(id) => ConfigSegment::Id(id),
            TokenKind::Field(_)
            | TokenKind::Dot
            | TokenKind::OpenBracket
            | TokenKind::CloseBracket => {
                return Err(ParseConfigKeyError::new(
                    token.start,
                    ConfigKeyErrorKind::ExpectedIndex,
                ));
            }
        };

        self.key.push(segment, token.start)?;

        let closing = self.next_or(ConfigKeyErrorKind::ExpectedClosingBracket)?;

        if !matches!(closing.kind, TokenKind::CloseBracket) {
            return Err(ParseConfigKeyError::new(
                closing.start,
                ConfigKeyErrorKind::ExpectedClosingBracket,
            ));
        }

        Ok(())
    }

    fn next_or(&mut self, kind: ConfigKeyErrorKind) -> Result<Token, ParseConfigKeyError> {
        self.lexer
            .next()?
            .ok_or_else(|| ParseConfigKeyError::new(self.lexer.offset(), kind))
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigField, ConfigKey, ConfigKeyErrorKind, ConfigSegment, MAX_SEGMENTS};
    use crate::{BusId, ParseRawIdError, PortId, RawId};

    #[test]
    fn normalizes_whitespace_and_preserves_the_path() {
        let key = " band [ 0 ] . gain ".parse::<ConfigKey>().unwrap();

        assert_eq!(key.to_string(), "band[0].gain");
        assert_eq!(
            key.as_slice(),
            [
                ConfigSegment::Field(ConfigField::Band),
                ConfigSegment::Index(0),
                ConfigSegment::Field(ConfigField::Gain),
            ]
        );
    }

    #[test]
    fn accepts_hyphens_in_field_names() {
        let key = "text-color".parse::<ConfigKey>().unwrap();

        assert_eq!(key.to_string(), "text-color");
        assert_eq!(key, ConfigField::TextColor.key());
        assert!(key.matches("text-color"));
        assert!(!key.matches("color"));
    }

    #[test]
    fn a_key_is_copy() {
        let key = "band[0].gain".parse::<ConfigKey>().unwrap();
        let copied = key;

        // Both are usable afterwards, which is only true of a `Copy` type.
        assert_eq!(key, copied);
        assert_eq!(key.to_string(), copied.to_string());
    }

    #[test]
    fn matches_agrees_with_the_parser() {
        for (key, input, expected) in [
            ("band[0].gain", "band[0].gain", true),
            ("band[0].gain", " band [ 00 ] . gain ", true),
            ("band[0].gain", "band[1].gain", false),
            ("band[0].gain", "band[0]", false),
            ("band[0]", "band[0].gain", false),
            ("band[0].gain", "band[0].freq", false),
            ("gain", "gain", true),
            ("gain", "", false),
            ("gain", "gain.", false),
            ("gain", "gain]", false),
            ("gain", "nonesuch", false),
        ] {
            let parsed = key.parse::<ConfigKey>().unwrap();
            assert_eq!(parsed.matches(input), expected, "{key:?} vs {input:?}");
        }
    }

    #[test]
    fn reports_expected_tokens_at_the_failure_offset() {
        let cases = [
            ("", 0, ConfigKeyErrorKind::ExpectedField),
            ("band.", 5, ConfigKeyErrorKind::ExpectedField),
            ("band..gain", 5, ConfigKeyErrorKind::ExpectedField),
            ("band[]", 5, ConfigKeyErrorKind::ExpectedIndex),
            ("band[one]", 5, ConfigKeyErrorKind::UnknownField),
            ("band[1", 6, ConfigKeyErrorKind::ExpectedClosingBracket),
            ("band gain", 5, ConfigKeyErrorKind::ExpectedSeparator),
            ("band]", 4, ConfigKeyErrorKind::ExpectedSeparator),
            ("nonesuch", 0, ConfigKeyErrorKind::UnknownField),
        ];

        for (input, offset, kind) in cases {
            let error = input.parse::<ConfigKey>().unwrap_err();
            assert_eq!(error.offset(), offset, "{input:?}");
            assert_eq!(error.kind(), kind, "{input:?}");
        }
    }

    #[test]
    fn reports_invalid_characters_using_byte_offsets() {
        let error = "band.💥".parse::<ConfigKey>().unwrap_err();

        assert_eq!(error.offset(), 5);
        assert_eq!(error.kind(), ConfigKeyErrorKind::InvalidCharacter('💥'));
        assert_eq!(
            error.to_string(),
            "invalid character '💥' at byte 5 in configuration key"
        );
    }

    #[test]
    fn reports_indices_that_do_not_fit_in_usize() {
        let input = format!("band[{}0]", usize::MAX);
        let error = input.parse::<ConfigKey>().unwrap_err();

        assert_eq!(error.offset(), 5);
        assert_eq!(error.kind(), ConfigKeyErrorKind::IndexOverflow);
    }

    #[test]
    fn addresses_a_member_by_identifier() {
        let port = PortId::new(0x1122334455667788);
        let input = format!("band[{}].gain", RawId::from(port));

        assert_eq!(input, "band[0x1122334455667788].gain");

        let key = input.parse::<ConfigKey>().unwrap();

        assert_eq!(key.to_string(), input);
        assert!(key.matches(&input));
        assert_eq!(
            key.as_slice(),
            [
                ConfigSegment::Field(ConfigField::Band),
                ConfigSegment::Id(RawId::from(port)),
                ConfigSegment::Field(ConfigField::Gain),
            ]
        );

        // The kind is not part of the key, so the same number written against
        // two kinds of thing is the same segment. What it names is decided by
        // what the key is a path into.
        assert_eq!(RawId::from(BusId::new(1)), RawId::from(PortId::new(1)));
    }

    /// `0x` is the whole of what tells an identifier from the index beside it,
    /// which is why it is required rather than merely allowed: `band[10]` and
    /// `band[0x10]` name different members.
    #[test]
    fn an_identifier_is_told_from_an_index_by_its_prefix() {
        let index = "band[10]".parse::<ConfigKey>().unwrap();
        let id = "band[0x10]".parse::<ConfigKey>().unwrap();

        assert_eq!(index.as_slice()[1], ConfigSegment::Index(10));
        assert_eq!(id.as_slice()[1], ConfigSegment::Id(RawId::new(16)));
        assert_ne!(index, id);

        // Whitespace around it is insignificant, as it is around an index; the
        // prefix is part of the word, so inside it there is none to be
        // insignificant.
        let key = " band [ 0x2a ] ".parse::<ConfigKey>().unwrap();
        assert_eq!(key.to_string(), "band[0x2a]");
    }

    #[test]
    fn reports_identifiers_it_cannot_read() {
        let cases = [
            ("band[0x]", ParseRawIdError::InvalidId),
            ("band[0xzz]", ParseRawIdError::InvalidId),
            // Upper case would be a second spelling of one identifier, so two
            // keys naming the same window would not compare equal as text.
            ("band[0xAB]", ParseRawIdError::InvalidId),
            ("band[0x11223344556677889]", ParseRawIdError::InvalidId),
        ];

        for (input, expected) in cases {
            let error = input.parse::<ConfigKey>().unwrap_err();
            assert_eq!(error.offset(), 5, "{input:?}");
            assert_eq!(
                error.kind(),
                ConfigKeyErrorKind::InvalidId(expected),
                "{input:?}"
            );
        }
    }

    #[test]
    fn an_identifier_is_addressed_only_through_the_indexing_operator() {
        let id = RawId::from(PortId::new(1));

        // Lexed as the identifier it is, and then refused for standing where a
        // field has to: it can neither lead a key nor follow a dot.
        let error = id.to_string().parse::<ConfigKey>().unwrap_err();
        assert_eq!(error.kind(), ConfigKeyErrorKind::ExpectedField);

        let error = format!("band.{id}").parse::<ConfigKey>().unwrap_err();
        assert_eq!(error.kind(), ConfigKeyErrorKind::ExpectedField);
    }

    #[test]
    fn refuses_a_key_deeper_than_it_can_hold() {
        // Four fits; a fifth segment has nowhere to go.
        let key = "band[0].band[1]".parse::<ConfigKey>().unwrap();
        assert_eq!(key.segments().len(), MAX_SEGMENTS);

        let error = "band[0].band[1].gain".parse::<ConfigKey>().unwrap_err();
        assert_eq!(error.kind(), ConfigKeyErrorKind::TooManySegments);
    }
}
