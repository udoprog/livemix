use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::hash::Hash;
use std::ops::Deref;
use std::rc::Rc;
use std::str::FromStr;

use api::PortUuid;

#[derive(Debug)]
pub(crate) struct Port {
    /// The server-side port id.
    pub(crate) id: PortUuid,
    /// The port order.
    pub(crate) order: u32,
    /// The name of the port.
    pub(crate) name: String,
}

#[derive(Debug)]
pub(crate) struct Slider {
    pub(crate) port_id: PortUuid,
    pub(crate) order: u32,
    pub(crate) volume: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) input_sliders: RefCell<ById<PortUuid, Slider>>,
    pub(crate) output_sliders: RefCell<ById<PortUuid, Slider>>,
    pub(crate) input_ports: RefCell<ById<PortUuid, Port>>,
    pub(crate) output_ports: RefCell<ById<PortUuid, Port>>,
    pub(crate) links: RefCell<BTreeSet<(PortUuid, PortUuid)>>,
    pub(crate) input_samples: RefCell<Vec<f32>>,
    pub(crate) output_samples: RefCell<Vec<f32>>,
}

pub(crate) trait Identifiable<I> {
    /// Get the port id.
    fn id(&self) -> &I;

    /// Get the order specification for the item.
    fn order(&self) -> u32;
}

impl Identifiable<PortUuid> for Port {
    #[inline]
    fn id(&self) -> &PortUuid {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }
}

impl Identifiable<PortUuid> for Slider {
    #[inline]
    fn id(&self) -> &PortUuid {
        &self.port_id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }
}

#[derive(Debug)]
pub(crate) struct ById<I, T> {
    data: Vec<T>,
    mapping: HashMap<I, usize>,
}

impl<I, T> ById<I, T> {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            mapping: HashMap::new(),
        }
    }
}

impl<I, T> ById<I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    /// Get a value by id.
    #[inline]
    pub(crate) fn get(&self, id: &I) -> Option<&T> {
        self.mapping.get(id).and_then(|&index| self.data.get(index))
    }

    /// Get a value mutably by id.
    #[inline]
    pub(crate) fn get_mut(&mut self, id: &I) -> Option<&mut T> {
        self.mapping
            .get(id)
            .and_then(|&index| self.data.get_mut(index))
    }

    /// Insert a value.
    #[inline]
    pub(crate) fn insert(&mut self, id: I, value: T) -> Option<T> {
        let old = if let Some(index) = self.mapping.remove(&id) {
            Some(self.data.swap_remove(index))
        } else {
            None
        };

        self.data.push(value);
        self.sort();
        old
    }

    /// Sort the current collection.
    #[inline]
    pub(crate) fn sort(&mut self) {
        self.data.sort_by_key(|p| (p.order(), *p.id()));
        self.mapping.clear();

        for (index, p) in self.data.iter().enumerate() {
            self.mapping.insert(*p.id(), index);
        }
    }

    /// Remove a value by id.
    #[inline]
    pub(crate) fn remove(&mut self, id: &I) -> Option<T> {
        let index = self.mapping.remove(id)?;
        Some(self.data.remove(index))
    }
}

impl<I, T> ById<I, T> {
    /// Clear the current collection.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.data.clear();
        self.mapping.clear();
    }

    /// Check if the collection is empty.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Iterate over the collection.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.data.iter()
    }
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
            input_sliders: RefCell::new(ById::new()),
            output_sliders: RefCell::new(ById::new()),
            input_ports: RefCell::new(ById::new()),
            output_ports: RefCell::new(ById::new()),
            links: RefCell::new(BTreeSet::new()),
            input_samples: RefCell::new(Vec::new()),
            output_samples: RefCell::new(Vec::new()),
        }
    }

    /// Access ports in the specified direction.
    #[inline]
    pub(crate) fn ports(&self, direction: Direction) -> &RefCell<ById<PortUuid, Port>> {
        match direction {
            Direction::Input => &self.input_ports,
            Direction::Output => &self.output_ports,
        }
    }

    /// Access sliders in the specified direction.
    #[inline]
    pub(crate) fn sliders(&self, direction: Direction) -> &RefCell<ById<PortUuid, Slider>> {
        match direction {
            Direction::Input => &self.input_sliders,
            Direction::Output => &self.output_sliders,
        }
    }
}
