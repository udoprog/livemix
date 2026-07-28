//! Turning the text of a rule into tokens.
//!
//! Every token carries the [`Span`] it was read from, and every error names one:
//! the surface that reports a bad rule is a text box being typed into, so the
//! only useful thing to say about a mistake is where it is.

use super::{ParseRuleError, RuleErrorKind, Span};

/// One token, and the text it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub(super) kind: TokenKind,
    pub(super) span: Span,
}

/// What a token is.
///
/// A word is resolved here rather than in the parser: the keywords are a closed
/// set, so anything that is not one of them is a property, and nothing after
/// this stage looks at the text of a word again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TokenKind {
    /// A bare word that is not a keyword, or a quoted string in the position a
    /// property is named in.
    Property(String),
    /// A quoted string, unescaped.
    String(String),
    And,
    Or,
    Not,
    Is,
    Set,
    Unset,
    True,
    False,
    /// `=` or `==`.
    Equals,
    /// `!=`.
    NotEquals,
    /// `~`.
    Matches,
    /// `!~`.
    NotMatches,
    Open,
    Close,
}

/// The keywords, which are matched without regard to case: a rule is typed by
/// hand, and `AND` is not a different operator from `and`. A property that
/// happens to be spelled like one of them is written quoted.
static KEYWORDS: [(&str, TokenKind); 8] = [
    ("and", TokenKind::And),
    ("or", TokenKind::Or),
    ("not", TokenKind::Not),
    ("is", TokenKind::Is),
    ("set", TokenKind::Set),
    ("unset", TokenKind::Unset),
    ("true", TokenKind::True),
    ("false", TokenKind::False),
];

/// Whether a character can begin a bare property.
///
/// A digit cannot, so nothing in the language has to look past the first
/// character to tell a word from anything else.
#[inline]
fn is_property_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// Whether a byte can continue a bare property.
///
/// PipeWire keys are dotted paths (`node.name`, `port.alias`, `format.dsp`) and
/// occasionally carry a `-`, `_` or `:`, so all of those are part of the word
/// rather than operators — there is nothing they could otherwise be.
#[inline]
fn is_property_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b':')
}

/// Whether a property key can be written without quotes.
///
/// This is what [`super::write_property`] asks before writing a key bare, so the
/// lexer decides both directions and the two cannot come to disagree about which
/// keys need quoting.
pub(super) fn is_bare_property(property: &str) -> bool {
    let mut chars = property.chars();

    let Some(first) = chars.next() else {
        return false;
    };

    if !is_property_start(first) {
        return false;
    }

    if !property.bytes().skip(1).all(is_property_continue) {
        return false;
    }

    !KEYWORDS
        .iter()
        .any(|(keyword, _)| property.eq_ignore_ascii_case(keyword))
}

pub(super) struct Lexer<'a> {
    input: &'a str,
    at: usize,
}

impl<'a> Lexer<'a> {
    pub(super) fn new(input: &'a str) -> Self {
        Self { input, at: 0 }
    }

    /// Where the lexer has read up to, which is where an error about the end of
    /// the input points.
    pub(super) fn offset(&self) -> usize {
        self.at
    }

    pub(super) fn next(&mut self) -> Result<Option<Token>, ParseRuleError> {
        self.skip_whitespace();

        let start = self.at;

        let Some(c) = self.peek() else {
            return Ok(None);
        };

        let kind = match c {
            '(' => {
                self.at += 1;
                TokenKind::Open
            }
            ')' => {
                self.at += 1;
                TokenKind::Close
            }
            '=' => {
                self.at += 1;
                // `==` is the same operator. Nothing else in the language begins
                // with `=`, so accepting it costs nothing and spares anyone who
                // types rules the way they write code.
                self.eat(b'=');
                TokenKind::Equals
            }
            '~' => {
                self.at += 1;
                TokenKind::Matches
            }
            '!' => {
                self.at += 1;

                if self.eat(b'=') {
                    TokenKind::NotEquals
                } else if self.eat(b'~') {
                    TokenKind::NotMatches
                } else {
                    TokenKind::Not
                }
            }
            '&' | '|' => {
                self.at += 1;

                if !self.eat(c as u8) {
                    return Err(ParseRuleError::new(
                        Span::new(start, self.at),
                        RuleErrorKind::IncompleteOperator(c),
                    ));
                }

                if c == '&' {
                    TokenKind::And
                } else {
                    TokenKind::Or
                }
            }
            '"' | '\'' => TokenKind::String(self.string(c)?),
            c if is_property_start(c) => {
                self.at += c.len_utf8();

                while let Some(byte) = self.input.as_bytes().get(self.at) {
                    if !is_property_continue(*byte) {
                        break;
                    }

                    self.at += 1;
                }

                let word = &self.input[start..self.at];

                match KEYWORDS
                    .iter()
                    .find(|(keyword, _)| word.eq_ignore_ascii_case(keyword))
                {
                    Some((_, kind)) => kind.clone(),
                    None => TokenKind::Property(word.to_owned()),
                }
            }
            c => {
                return Err(ParseRuleError::new(
                    Span::new(start, start + c.len_utf8()),
                    RuleErrorKind::UnexpectedCharacter(c),
                ));
            }
        };

        Ok(Some(Token {
            kind,
            span: Span::new(start, self.at),
        }))
    }

    /// Read a quoted string, resolving escapes.
    ///
    /// Both quotes are accepted and mean the same thing, so a value holding one
    /// of them can be written without escaping anything. What is *written back*
    /// is always double quoted (see [`super::write_string`]).
    fn string(&mut self, quote: char) -> Result<String, ParseRuleError> {
        let open = self.at;
        self.at += quote.len_utf8();

        let mut out = String::new();

        loop {
            let Some(c) = self.peek() else {
                return Err(ParseRuleError::new(
                    Span::new(open, self.at),
                    RuleErrorKind::UnterminatedString,
                ));
            };

            if c == quote {
                self.at += c.len_utf8();
                return Ok(out);
            }

            if c != '\\' {
                self.at += c.len_utf8();
                out.push(c);
                continue;
            }

            let escape = self.at;
            self.at += 1;

            let Some(c) = self.peek() else {
                return Err(ParseRuleError::new(
                    Span::new(open, self.at),
                    RuleErrorKind::UnterminatedString,
                ));
            };

            self.at += c.len_utf8();

            out.push(match c {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                '\\' => '\\',
                '"' => '"',
                '\'' => '\'',
                'u' => self.unicode_escape(escape)?,
                c => {
                    return Err(ParseRuleError::new(
                        Span::new(escape, self.at),
                        RuleErrorKind::UnknownEscape(c),
                    ));
                }
            });
        }
    }

    /// Read the `{7f}` of a `\u{7f}`, which has already had its `\u` consumed.
    fn unicode_escape(&mut self, escape: usize) -> Result<char, ParseRuleError> {
        if !self.eat(b'{') {
            return Err(self.invalid_unicode(escape));
        }

        let start = self.at;

        while let Some(byte) = self.input.as_bytes().get(self.at) {
            if !byte.is_ascii_hexdigit() {
                break;
            }

            self.at += 1;
        }

        let digits = &self.input[start..self.at];

        // Six is every codepoint there is, and a bound is what keeps the parse
        // from overflowing on a string of digits rather than failing on it.
        if digits.is_empty() || digits.len() > 6 || !self.eat(b'}') {
            return Err(self.invalid_unicode(escape));
        }

        let Ok(code) = u32::from_str_radix(digits, 16) else {
            return Err(self.invalid_unicode(escape));
        };

        // Surrogates and anything past the last plane have no character.
        let Some(c) = char::from_u32(code) else {
            return Err(self.invalid_unicode(escape));
        };

        Ok(c)
    }

    fn invalid_unicode(&self, escape: usize) -> ParseRuleError {
        ParseRuleError::new(
            Span::new(escape, self.at),
            RuleErrorKind::InvalidUnicodeEscape,
        )
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if !c.is_whitespace() {
                break;
            }

            self.at += c.len_utf8();
        }
    }

    fn peek(&self) -> Option<char> {
        self.input[self.at..].chars().next()
    }

    /// Consume one byte if it is the one expected.
    fn eat(&mut self, byte: u8) -> bool {
        if self.input.as_bytes().get(self.at) != Some(&byte) {
            return false;
        }

        self.at += 1;
        true
    }
}
