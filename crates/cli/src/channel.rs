//! How one strip is named on a command line.
//!
//! A strip has a name somebody typed and an identifier livemix made up, and both
//! are worth accepting: the name is what is on the screen, and the identifier is
//! what a script has if it made the strip itself. Names are not unique — two
//! desks' worth of channels may all be called `Ch 1` — so a prefix narrows to
//! one kind, and an ambiguity that survives that is an error naming the
//! candidates rather than a guess.

use std::fmt;

/// Which kinds of strip a name is allowed to match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Input,
    Output,
    Bus,
    Dca,
}

impl Kind {
    /// The word a strip of this kind is written with, both in the table and in
    /// the prefix that narrows to it: one spelling, so what is printed is what
    /// can be typed back.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Input => "in",
            Kind::Output => "out",
            Kind::Bus => "bus",
            Kind::Dca => "dca",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "in" | "input" => Kind::Input,
            "out" | "output" => Kind::Output,
            "bus" => Kind::Bus,
            "dca" => Kind::Dca,
            _ => return None,
        })
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A strip named on the command line: what to match, and what to match it
/// against.
pub(crate) struct Selector {
    /// The kind the prefix narrowed to, if there was one.
    pub(crate) kind: Option<Kind>,
    /// The name or identifier, as written.
    pub(crate) name: String,
}

impl Selector {
    /// Read what was typed.
    ///
    /// A colon only counts as a prefix when what stands before it is a kind:
    /// `bus:main` names a bus, where `Vocals: dry` is a strip somebody called
    /// that. Which is the same rule that lets an identifier through untouched,
    /// since none of them holds a colon.
    pub(crate) fn parse(written: &str) -> Self {
        let written = written.trim();

        if let Some((prefix, rest)) = written.split_once(':')
            && let Some(kind) = Kind::parse(&prefix.to_lowercase())
        {
            return Self {
                kind: Some(kind),
                name: rest.trim().to_owned(),
            };
        }

        Self {
            kind: None,
            name: written.to_owned(),
        }
    }

    /// Whether this names `strip`.
    ///
    /// The name is matched without regard to case, because a name is prose and
    /// nobody types prose the same way twice; the identifier is matched exactly,
    /// because it is base64 and case is what half of it *is*.
    pub(crate) fn matches(&self, kind: Kind, name: &str, id: &str) -> bool {
        if self.kind.is_some_and(|want| want != kind) {
            return false;
        }

        self.name.eq_ignore_ascii_case(name) || self.name == id
    }
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            Some(kind) => write!(f, "{kind}:{}", self.name),
            None => f.write_str(&self.name),
        }
    }
}
