use core::{fmt, str::FromStr};

use protocol::consts;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Direction {
    /// The input direction.
    Input,
    /// The output direction.
    Output,
}

impl Direction {
    /// Coerce a direction into its protocol variant.
    pub fn to_protocol(self) -> consts::Direction {
        match self {
            Direction::Input => consts::Direction::INPUT,
            Direction::Output => consts::Direction::OUTPUT,
        }
    }
}

impl fmt::Display for Direction {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Direction::Input => write!(f, "input"),
            Direction::Output => write!(f, "output"),
        }
    }
}

/// Failed to parse identifier.
#[derive(Debug)]
#[non_exhaustive]
pub struct ParseDirectionError;

impl fmt::Display for ParseDirectionError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invalid direction")
    }
}

impl core::error::Error for ParseDirectionError {}

impl FromStr for Direction {
    type Err = ParseDirectionError;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in" => Ok(Direction::Input),
            "out" => Ok(Direction::Output),
            _ => Err(ParseDirectionError),
        }
    }
}
