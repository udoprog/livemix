use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::Deref;
use std::rc::Rc;

use api::{BusUuid, Channel, Color, Direction, Link, PortUuid};

#[derive(Debug)]
pub(crate) struct Bus {
    pub(crate) id: BusUuid,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) gain: f32,
    pub(crate) links: HashMap<Link, BusLink>,
}

#[derive(Debug)]
pub(crate) struct Port {
    /// The server-side port id.
    pub(crate) id: PortUuid,
    /// The port order.
    pub(crate) order: u32,
    /// The name of the port.
    pub(crate) name: String,
    /// The channel of the port.
    pub(crate) channel: Channel,
    /// The color of the port.
    pub(crate) color: Color,
    /// The knob associated with the port.
    pub(crate) slider: BusLink,
}

#[derive(Debug, Default)]
pub(crate) struct BusLink {
    pub(crate) enabled: bool,
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

#[derive(Debug)]
pub(crate) struct Samples {
    data: HashMap<PortUuid, f32>,
}

impl Samples {
    fn new() -> Self {
        Self {
            data: HashMap::new(),
        }
    }

    #[inline]
    pub(crate) fn replace(&mut self, samples: &[(PortUuid, f32)]) {
        for (id, value) in samples {
            self.data.insert(*id, *value);
        }
    }

    #[inline]
    pub(crate) fn get(&self, id: PortUuid) -> f32 {
        let Some(s) = self.data.get(&id) else {
            return 0.0;
        };

        *s
    }
}

#[derive(Debug)]
pub(crate) struct BusSamples {
    data: HashMap<(BusUuid, Link), f32>,
}

impl BusSamples {
    fn new() -> Self {
        Self {
            data: HashMap::new(),
        }
    }

    #[inline]
    pub(crate) fn replace(&mut self, samples: &[((BusUuid, Link), f32)]) {
        for (id, value) in samples {
            self.data.insert(*id, *value);
        }
    }

    #[inline]
    pub(crate) fn get(&self, bus_id: BusUuid, link: Link) -> f32 {
        let Some(s) = self.data.get(&(bus_id, link)) else {
            return 0.0;
        };

        *s
    }
}

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) input_ports: RefCell<ById<PortUuid, Port>>,
    pub(crate) output_ports: RefCell<ById<PortUuid, Port>>,
    pub(crate) buses: RefCell<ById<BusUuid, Bus>>,
    pub(crate) input_samples: RefCell<Samples>,
    pub(crate) output_samples: RefCell<Samples>,
    pub(crate) bus_samples: RefCell<BusSamples>,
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

impl Identifiable<BusUuid> for Bus {
    #[inline]
    fn id(&self) -> &BusUuid {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }
}

pub(crate) struct Occupied<'a, T> {
    entry: &'a mut T,
}

impl<'a, T> Occupied<'a, T> {
    /// Coerce into the mutable entry.
    pub(crate) fn into_mut(self) -> &'a mut T {
        self.entry
    }
}

pub(crate) struct Vacant<'a, I, T> {
    collection: &'a mut ById<I, T>,
}

impl<'a, I, T> Vacant<'a, I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    /// Insert a new value into the collection.
    pub(crate) fn insert(self, value: T) -> &'a mut T {
        let at = self.collection.data.len();
        self.collection.data.push(value);
        self.collection.sort();
        &mut self.collection.data[at]
    }
}

pub enum Entry<'a, I, T> {
    Occupied(Occupied<'a, T>),
    Vacant(Vacant<'a, I, T>),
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

    /// Get the length of the collection.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    /// Test if the collection is empty.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Clear the current collection.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.data.clear();
        self.mapping.clear();
    }

    /// Iterate over the collection.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.data.iter()
    }
}

impl<I, T> ById<I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    pub(crate) fn entry(&mut self, id: I) -> Entry<'_, I, T> {
        if let Some(&index) = self.mapping.get(&id) {
            Entry::Occupied(Occupied {
                entry: &mut self.data[index],
            })
        } else {
            Entry::Vacant(Vacant { collection: self })
        }
    }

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

impl State {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            input_ports: RefCell::new(ById::new()),
            output_ports: RefCell::new(ById::new()),
            buses: RefCell::new(ById::new()),
            input_samples: RefCell::new(Samples::new()),
            output_samples: RefCell::new(Samples::new()),
            bus_samples: RefCell::new(BusSamples::new()),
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

    /// Access samples in the given direction.
    #[inline]
    pub(crate) fn samples(&self, direction: Direction) -> &RefCell<Samples> {
        match direction {
            Direction::Input => &self.input_samples,
            Direction::Output => &self.output_samples,
        }
    }

    /// Access bus samples.
    #[inline]
    pub(crate) fn bus_samples(&self) -> &RefCell<BusSamples> {
        &self.bus_samples
    }
}
