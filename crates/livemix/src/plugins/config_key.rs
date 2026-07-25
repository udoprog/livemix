use std::fmt;
use std::str::FromStr;

/// A canonical, navigable plugin setting path.
///
/// The database continues to store this as text, but it is parsed at the
/// control-plane boundary. Whitespace between tokens is insignificant, so
/// every consumer observes the same key for `bands[0].gain` and
/// ` bands [ 0 ] . gain `.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ConfigKey {
    segments: Vec<ConfigSegment>,
}

/// One component of a [`ConfigKey`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ConfigSegment {
    Field(String),
    Index(usize),
}

impl ConfigKey {
    /// Iterate over the fields and indices in this key.
    pub(crate) fn segments(&self) -> impl ExactSizeIterator<Item = &ConfigSegment> {
        self.segments.iter()
    }

    /// Whether this structural key is the descriptor's canonical text key.
    ///
    /// Descriptor lookups happen while preparing an audio block, so this
    /// compares in place instead of parsing and allocating another key.
    pub(crate) fn matches(&self, input: &str) -> bool {
        let mut at = 0;

        for (position, segment) in self.segments().enumerate() {
            match segment {
                ConfigSegment::Field(field) => {
                    if position > 0 {
                        if input.as_bytes().get(at) != Some(&b'.') {
                            return false;
                        }
                        at += 1;
                    }

                    if !input[at..].starts_with(field) {
                        return false;
                    }
                    at += field.len();
                }
                ConfigSegment::Index(expected) => {
                    if input.as_bytes().get(at) != Some(&b'[') {
                        return false;
                    }
                    at += 1;

                    let start = at;
                    while input.as_bytes().get(at).is_some_and(u8::is_ascii_digit) {
                        at += 1;
                    }

                    if start == at || input.as_bytes().get(at) != Some(&b']') {
                        return false;
                    }

                    let Ok(index) = input[start..at].parse::<usize>() else {
                        return false;
                    };

                    if index != *expected {
                        return false;
                    }
                    at += 1;
                }
            }
        }

        at == input.len()
    }
}

impl fmt::Display for ConfigKey {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, segment) in self.segments().enumerate() {
            match segment {
                ConfigSegment::Field(field) => {
                    if position > 0 {
                        f.write_str(".")?;
                    }
                    f.write_str(field)?;
                }
                ConfigSegment::Index(index) => write!(f, "[{index}]")?,
            }
        }

        Ok(())
    }
}

impl FromStr for ConfigKey {
    type Err = ParseConfigKeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Parser::new(input).parse()
    }
}

/// Why a plugin setting key could not be parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigKeyErrorKind {
    InvalidCharacter(char),
    ExpectedField,
    ExpectedIndex,
    ExpectedClosingBracket,
    ExpectedSeparator,
    IndexOverflow,
}

/// An error at a byte offset in a plugin setting key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParseConfigKeyError {
    offset: usize,
    kind: ConfigKeyErrorKind,
}

impl ParseConfigKeyError {
    fn new(offset: usize, kind: ConfigKeyErrorKind) -> Self {
        Self { offset, kind }
    }

    /// The byte offset at which parsing failed.
    #[inline]
    pub(crate) fn offset(self) -> usize {
        self.offset
    }

    #[inline]
    pub(crate) fn kind(self) -> ConfigKeyErrorKind {
        self.kind
    }
}

impl fmt::Display for ParseConfigKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self.kind() {
            ConfigKeyErrorKind::InvalidCharacter(c) => {
                return write!(
                    f,
                    "invalid character {c:?} at byte {} in plugin setting key",
                    self.offset()
                );
            }
            ConfigKeyErrorKind::ExpectedField => "expected a field",
            ConfigKeyErrorKind::ExpectedIndex => "expected an unsigned integer index",
            ConfigKeyErrorKind::ExpectedClosingBracket => "expected `]`",
            ConfigKeyErrorKind::ExpectedSeparator => "expected `.` or `[`",
            ConfigKeyErrorKind::IndexOverflow => "index does not fit in a usize",
        };

        write!(
            f,
            "{message} at byte {} in plugin setting key",
            self.offset()
        )
    }
}

impl std::error::Error for ParseConfigKeyError {}

#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    kind: TokenKind<'a>,
    start: usize,
}

#[derive(Debug, Clone, Copy)]
enum TokenKind<'a> {
    Word(&'a str),
    Dot,
    OpenBracket,
    CloseBracket,
}

struct Lexer<'a> {
    input: &'a str,
    at: usize,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, at: 0 }
    }

    fn next(&mut self) -> Result<Option<Token<'a>>, ParseConfigKeyError> {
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
            c if c.is_ascii_alphanumeric() || c == '_' => {
                self.at += 1;

                while let Some(byte) = self.input.as_bytes().get(self.at) {
                    if !byte.is_ascii_alphanumeric() && *byte != b'_' {
                        break;
                    }

                    self.at += 1;
                }

                TokenKind::Word(&self.input[start..self.at])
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

    fn offset(&self) -> usize {
        self.at
    }
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    segments: Vec<ConfigSegment>,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        let segment_capacity = 1 + input
            .bytes()
            .filter(|byte| matches!(byte, b'.' | b'['))
            .count();

        Self {
            lexer: Lexer::new(input),
            segments: Vec::with_capacity(segment_capacity),
        }
    }

    fn parse(mut self) -> Result<ConfigKey, ParseConfigKeyError> {
        let token = self.next_or(ConfigKeyErrorKind::ExpectedField)?;
        self.field(token)?;

        loop {
            let Some(token) = self.lexer.next()? else {
                return Ok(ConfigKey {
                    segments: self.segments,
                });
            };

            match token.kind {
                TokenKind::Dot => {
                    let field = self.next_or(ConfigKeyErrorKind::ExpectedField)?;
                    self.field(field)?;
                }
                TokenKind::OpenBracket => self.index()?,
                TokenKind::Word(_) | TokenKind::CloseBracket => {
                    return Err(ParseConfigKeyError::new(
                        token.start,
                        ConfigKeyErrorKind::ExpectedSeparator,
                    ));
                }
            }
        }
    }

    fn field(&mut self, token: Token<'a>) -> Result<(), ParseConfigKeyError> {
        let TokenKind::Word(field) = token.kind else {
            return Err(ParseConfigKeyError::new(
                token.start,
                ConfigKeyErrorKind::ExpectedField,
            ));
        };

        self.segments.push(ConfigSegment::Field(field.to_owned()));
        Ok(())
    }

    fn index(&mut self) -> Result<(), ParseConfigKeyError> {
        let token = self.next_or(ConfigKeyErrorKind::ExpectedIndex)?;
        let TokenKind::Word(digits) = token.kind else {
            return Err(ParseConfigKeyError::new(
                token.start,
                ConfigKeyErrorKind::ExpectedIndex,
            ));
        };

        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ParseConfigKeyError::new(
                token.start,
                ConfigKeyErrorKind::ExpectedIndex,
            ));
        }

        let index = digits.parse().map_err(|_| {
            ParseConfigKeyError::new(token.start, ConfigKeyErrorKind::IndexOverflow)
        })?;
        let closing = self.next_or(ConfigKeyErrorKind::ExpectedClosingBracket)?;

        if !matches!(closing.kind, TokenKind::CloseBracket) {
            return Err(ParseConfigKeyError::new(
                closing.start,
                ConfigKeyErrorKind::ExpectedClosingBracket,
            ));
        }

        self.segments.push(ConfigSegment::Index(index));
        Ok(())
    }

    fn next_or(&mut self, kind: ConfigKeyErrorKind) -> Result<Token<'a>, ParseConfigKeyError> {
        self.lexer
            .next()?
            .ok_or_else(|| ParseConfigKeyError::new(self.lexer.offset(), kind))
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigKey, ConfigKeyErrorKind, ConfigSegment};

    #[test]
    fn normalizes_whitespace_and_preserves_the_path() {
        let key = " bands [ 0 ] . gain ".parse::<ConfigKey>().unwrap();

        assert_eq!(key.to_string(), "bands[0].gain");
        assert_eq!(
            key.segments().cloned().collect::<Vec<_>>(),
            [
                ConfigSegment::Field("bands".to_owned()),
                ConfigSegment::Index(0),
                ConfigSegment::Field("gain".to_owned()),
            ]
        );
    }

    #[test]
    fn parses_nested_indices_and_fields() {
        let key = "matrix[01][2].channel_3".parse::<ConfigKey>().unwrap();

        assert_eq!(key.to_string(), "matrix[1][2].channel_3");
        assert_eq!(
            key.segments().cloned().collect::<Vec<_>>(),
            [
                ConfigSegment::Field("matrix".to_owned()),
                ConfigSegment::Index(1),
                ConfigSegment::Index(2),
                ConfigSegment::Field("channel_3".to_owned()),
            ]
        );
        assert!(key.matches("matrix[1][2].channel_3"));
        assert!(!key.matches("matrix[1][3].channel_3"));
    }

    #[test]
    fn reports_expected_tokens_at_the_failure_offset() {
        let cases = [
            ("", 0, ConfigKeyErrorKind::ExpectedField),
            ("bands.", 6, ConfigKeyErrorKind::ExpectedField),
            ("bands..gain", 6, ConfigKeyErrorKind::ExpectedField),
            ("bands[]", 6, ConfigKeyErrorKind::ExpectedIndex),
            ("bands[one]", 6, ConfigKeyErrorKind::ExpectedIndex),
            ("bands[1", 7, ConfigKeyErrorKind::ExpectedClosingBracket),
            ("bands gain", 6, ConfigKeyErrorKind::ExpectedSeparator),
            ("bands]", 5, ConfigKeyErrorKind::ExpectedSeparator),
        ];

        for (input, offset, kind) in cases {
            let error = input.parse::<ConfigKey>().unwrap_err();
            assert_eq!(error.offset(), offset, "{input:?}");
            assert_eq!(error.kind(), kind, "{input:?}");
        }
    }

    #[test]
    fn reports_invalid_characters_using_byte_offsets() {
        let error = "bands.💥".parse::<ConfigKey>().unwrap_err();

        assert_eq!(error.offset(), 6);
        assert_eq!(error.kind(), ConfigKeyErrorKind::InvalidCharacter('💥'));
        assert_eq!(
            error.to_string(),
            "invalid character '💥' at byte 6 in plugin setting key"
        );
    }

    #[test]
    fn reports_indices_that_do_not_fit_in_usize() {
        let input = format!("bands[{}0]", usize::MAX);
        let error = input.parse::<ConfigKey>().unwrap_err();

        assert_eq!(error.offset(), 6);
        assert_eq!(error.kind(), ConfigKeyErrorKind::IndexOverflow);
    }
}
