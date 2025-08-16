use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Deref;
use std::rc::Rc;
use std::str::FromStr;

use api::PortUuid;

#[derive(Debug)]
pub(crate) struct Port {
    /// The server-side port id.
    pub(crate) id: PortUuid,
    /// The name of the port.
    pub(crate) name: String,
}

#[derive(Debug)]
pub(crate) struct Slider {
    pub(crate) port_id: PortUuid,
    pub(crate) volume: f32,
}

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) sliders: RefCell<BTreeMap<PortUuid, Slider>>,
    pub(crate) input_ports: RefCell<BTreeMap<PortUuid, Port>>,
    pub(crate) output_ports: RefCell<BTreeMap<PortUuid, Port>>,
    pub(crate) links: RefCell<BTreeSet<(PortUuid, PortUuid)>>,
}

#[derive(Clone)]
pub(crate) struct Global {
    state: Rc<State>,
    version: u64,
}

impl Global {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(State::new()),
            version: 0,
        }
    }

    /// Bump version.
    #[inline]
    pub(crate) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }
}

impl Deref for Global {
    type Target = State;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl PartialEq<Global> for Global {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Direction {
    /// An input port.
    Input,
    /// An output port.
    Output,
}

impl Direction {
    /// Invert the port direction.
    #[inline]
    pub(crate) fn inverse(self) -> Self {
        match self {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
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
            sliders: RefCell::new(BTreeMap::new()),
            input_ports: RefCell::new(BTreeMap::new()),
            output_ports: RefCell::new(BTreeMap::new()),
            links: RefCell::new(BTreeSet::new()),
        }
    }

    /// Access ports in the specified direction.
    pub(crate) fn ports(&self, direction: Direction) -> &RefCell<BTreeMap<PortUuid, Port>> {
        match direction {
            Direction::Input => &self.input_ports,
            Direction::Output => &self.output_ports,
        }
    }
}
