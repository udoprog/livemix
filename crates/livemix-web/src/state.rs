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
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) input_sliders: RefCell<BTreeMap<PortUuid, Slider>>,
    pub(crate) output_sliders: RefCell<BTreeMap<PortUuid, Slider>>,
    pub(crate) input_ports: RefCell<BTreeMap<PortUuid, Port>>,
    pub(crate) output_ports: RefCell<BTreeMap<PortUuid, Port>>,
    pub(crate) links: RefCell<BTreeSet<(PortUuid, PortUuid)>>,
    pub(crate) input_samples: RefCell<Vec<f32>>,
    pub(crate) output_samples: RefCell<Vec<f32>>,
}

impl State {
    pub(crate) fn samples(&self, direction: Direction) -> &RefCell<Vec<f32>> {
        match direction {
            Direction::Input => &self.input_samples,
            Direction::Output => &self.output_samples,
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Direction {
    /// An input port.
    Input,
    /// An output port.
    Output,
}

impl Direction {
    /// Long description.
    #[inline]
    pub(crate) fn long(self) -> &'static str {
        match self {
            Direction::Input => "Input",
            Direction::Output => "Output",
        }
    }

    /// Invert the port direction.
    #[inline]
    pub(crate) fn inverse(self) -> Self {
        match self {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        }
    }

    #[inline]
    pub(crate) fn from_api(direction: api::Direction) -> Self {
        match direction {
            api::Direction::Input => Direction::Input,
            api::Direction::Output => Direction::Output,
        }
    }

    #[inline]
    pub(crate) fn to_api(self) -> api::Direction {
        match self {
            Direction::Input => api::Direction::Input,
            Direction::Output => api::Direction::Output,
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
            input_sliders: RefCell::new(BTreeMap::new()),
            output_sliders: RefCell::new(BTreeMap::new()),
            input_ports: RefCell::new(BTreeMap::new()),
            output_ports: RefCell::new(BTreeMap::new()),
            links: RefCell::new(BTreeSet::new()),
            input_samples: RefCell::new(Vec::new()),
            output_samples: RefCell::new(Vec::new()),
        }
    }

    /// Access ports in the specified direction.
    #[inline]
    pub(crate) fn ports(&self, direction: Direction) -> &RefCell<BTreeMap<PortUuid, Port>> {
        match direction {
            Direction::Input => &self.input_ports,
            Direction::Output => &self.output_ports,
        }
    }

    /// Access sliders in the specified direction.
    #[inline]
    pub(crate) fn sliders(&self, direction: Direction) -> &RefCell<BTreeMap<PortUuid, Slider>> {
        match direction {
            Direction::Input => &self.input_sliders,
            Direction::Output => &self.output_sliders,
        }
    }
}
