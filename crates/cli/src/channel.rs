//! How one strip is named on a command line.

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
    pub(crate) kind: Option<Kind>,
    pub(crate) name: String,
}

impl Selector {
    /// Read what was typed.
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
