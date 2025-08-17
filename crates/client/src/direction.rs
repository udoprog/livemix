use core::fmt;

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
