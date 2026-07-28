//! Recursive descent over the tokens, loosest operator outermost.
//!
//! Each level takes the level below it and then as many repetitions as it finds,
//! so `or` sits above `and` sits above `not` sits above a comparison — and a
//! rule reads the way the same expression reads in any other language.
//!
//! The tree is built through [`Rule::all`], [`Rule::any`] and [`Rule::not`]
//! rather than by naming the variants, which is what makes parsing the exact
//! inverse of writing a rule out: a run of `and` is one flat conjunction however
//! it was bracketed, and the four ways to ask about presence all land on the
//! same two trees.

use super::lexer::{Lexer, Token, TokenKind};
use super::{ParseRuleError, Pattern, Rule, RuleErrorKind, Span};

pub(super) struct Parser<'a> {
    lexer: Lexer<'a>,
    /// The lexer is one token ahead whenever a level had to look before it could
    /// decide whether the operator it is repeating is there.
    peeked: Option<Token>,
}

impl<'a> Parser<'a> {
    pub(super) fn new(input: &'a str) -> Self {
        Self {
            lexer: Lexer::new(input),
            peeked: None,
        }
    }

    pub(super) fn parse(mut self) -> Result<Rule, ParseRuleError> {
        let rule = self.or()?;

        // A complete rule followed by anything is almost always a missing
        // operator between two of them, which is what the error says rather
        // than that the input is long.
        if let Some(token) = self.next()? {
            return Err(ParseRuleError::new(
                token.span,
                RuleErrorKind::TrailingInput,
            ));
        }

        Ok(rule)
    }

    fn or(&mut self) -> Result<Rule, ParseRuleError> {
        let mut rules = vec![self.and()?];

        while self.eat(TokenKind::Or)? {
            rules.push(self.and()?);
        }

        Ok(Rule::any(rules))
    }

    fn and(&mut self) -> Result<Rule, ParseRuleError> {
        let mut rules = vec![self.unary()?];

        while self.eat(TokenKind::And)? {
            rules.push(self.unary()?);
        }

        Ok(Rule::all(rules))
    }

    fn unary(&mut self) -> Result<Rule, ParseRuleError> {
        if self.eat(TokenKind::Not)? {
            return Ok(Rule::not(self.unary()?));
        }

        self.primary()
    }

    fn primary(&mut self) -> Result<Rule, ParseRuleError> {
        let Some(token) = self.next()? else {
            return Err(self.at_end(RuleErrorKind::ExpectedRule));
        };

        match token.kind {
            TokenKind::Open => {
                let rule = self.or()?;

                match self.next()? {
                    Some(token) if token.kind == TokenKind::Close => Ok(rule),
                    Some(token) => Err(ParseRuleError::new(
                        token.span,
                        RuleErrorKind::ExpectedClosingParen,
                    )),
                    None => Err(self.at_end(RuleErrorKind::ExpectedClosingParen)),
                }
            }
            TokenKind::True => Ok(Rule::always()),
            TokenKind::False => Ok(Rule::never()),
            // A quoted property is the way out of the keywords being reserved,
            // so it is a property here exactly as a bare word is.
            TokenKind::Property(property) | TokenKind::String(property) => self.predicate(property),
            _ => Err(ParseRuleError::new(token.span, RuleErrorKind::ExpectedRule)),
        }
    }

    fn predicate(&mut self, property: String) -> Result<Rule, ParseRuleError> {
        let Some(token) = self.next()? else {
            return Err(self.at_end(RuleErrorKind::ExpectedOperator));
        };

        match token.kind {
            TokenKind::Equals => {
                let (value, _) = self.string()?;
                Ok(Rule::equals(property, value))
            }
            TokenKind::NotEquals => {
                let (value, _) = self.string()?;
                Ok(Rule::not(Rule::equals(property, value)))
            }
            TokenKind::Matches => self.pattern(property),
            TokenKind::NotMatches => Ok(Rule::not(self.pattern(property)?)),
            TokenKind::Is => self.presence(property),
            _ => Err(ParseRuleError::new(
                token.span,
                RuleErrorKind::ExpectedOperator,
            )),
        }
    }

    /// A regular expression is compiled as it is read, and the error is reported
    /// against the pattern rather than the rule: while a rule is being typed the
    /// pattern is unfinished more often than it is wrong, and a surface can only
    /// say which part that is if the span says so.
    fn pattern(&mut self, property: String) -> Result<Rule, ParseRuleError> {
        let (pattern, span) = self.string()?;

        let pattern = Pattern::new(&pattern)
            .map_err(|error| ParseRuleError::new(span, RuleErrorKind::InvalidPattern(error)))?;

        Ok(Rule::Matches { property, pattern })
    }

    /// `is set`, `is unset`, and the two spellings with `not` in them, which are
    /// the same two trees.
    fn presence(&mut self, property: String) -> Result<Rule, ParseRuleError> {
        let negated = self.eat(TokenKind::Not)?;

        let Some(token) = self.next()? else {
            return Err(self.at_end(RuleErrorKind::ExpectedPresence));
        };

        let set = match token.kind {
            TokenKind::Set => true,
            TokenKind::Unset => false,
            _ => {
                return Err(ParseRuleError::new(
                    token.span,
                    RuleErrorKind::ExpectedPresence,
                ));
            }
        };

        let rule = Rule::set(property);

        Ok(if set == negated {
            Rule::not(rule)
        } else {
            rule
        })
    }

    /// The right-hand side of a comparison, which is always quoted: a bare word
    /// there would be a value that cannot hold a space and a keyword that means
    /// something else depending on where it appears.
    fn string(&mut self) -> Result<(String, Span), ParseRuleError> {
        let Some(token) = self.next()? else {
            return Err(self.at_end(RuleErrorKind::ExpectedString));
        };

        match token.kind {
            TokenKind::String(value) => Ok((value, token.span)),
            _ => Err(ParseRuleError::new(
                token.span,
                RuleErrorKind::ExpectedString,
            )),
        }
    }

    fn next(&mut self) -> Result<Option<Token>, ParseRuleError> {
        match self.peeked.take() {
            Some(token) => Ok(Some(token)),
            None => self.lexer.next(),
        }
    }

    /// Consume the next token if it is this one.
    fn eat(&mut self, kind: TokenKind) -> Result<bool, ParseRuleError> {
        if self.peeked.is_none() {
            self.peeked = self.lexer.next()?;
        }

        let found = matches!(&self.peeked, Some(token) if token.kind == kind);

        if found {
            self.peeked = None;
        }

        Ok(found)
    }

    /// An error about the end of the input, which has no text to point at, only
    /// the place the next thing was expected.
    fn at_end(&self, kind: RuleErrorKind) -> ParseRuleError {
        ParseRuleError::new(Span::at(self.lexer.offset()), kind)
    }
}
