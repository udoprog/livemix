use core::fmt;
use std::{cell::RefCell, str::FromStr};

#[derive(Debug, PartialEq)]
pub(crate) struct Port {
    pub(crate) name: String,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Slider {
    pub(crate) volume: f32,
}

#[derive(Debug, PartialEq)]
pub(crate) struct State {
    pub(crate) sliders: RefCell<Vec<Slider>>,
    pub(crate) input_ports: RefCell<Vec<Port>>,
    pub(crate) output_ports: RefCell<Vec<Port>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Direction {
    Input,
    Output,
}

impl Direction {
    /// Get a long description of the direction.
    #[inline]
    pub(crate) fn long(&self) -> &'static str {
        match self {
            Direction::Input => "Input",
            Direction::Output => "Output",
        }
    }
}

impl fmt::Display for Direction {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Direction::Input => write!(f, "in"),
            Direction::Output => write!(f, "out"),
        }
    }
}

impl FromStr for Direction {
    type Err = ();

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "in" => Ok(Direction::Input),
            "out" => Ok(Direction::Output),
            _ => Err(()),
        }
    }
}

impl State {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            sliders: RefCell::new(Vec::new()),
            input_ports: RefCell::new(Vec::new()),
            output_ports: RefCell::new(Vec::new()),
        }
    }

    /// Access ports in the specified direction.
    pub(crate) fn ports(&self, direction: Direction) -> &RefCell<Vec<Port>> {
        match direction {
            Direction::Input => &self.input_ports,
            Direction::Output => &self.output_ports,
        }
    }
}
