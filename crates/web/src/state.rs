use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::rc::Rc;

use api::{BusUuid, Channel, Color, ControlGroupUuid, ControlTarget, Direction, Link, PortUuid};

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
    /// The direction of the port.
    pub(crate) direction: Direction,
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

#[derive(Default, Debug, Clone)]
pub(crate) struct LocalControlGroup {
    pub(crate) targets: BTreeSet<ControlTarget>,
}

#[derive(Debug)]
pub(crate) struct ControlGroups {
    groups: BTreeMap<ControlGroupUuid, LocalControlGroup>,
    membership: HashMap<ControlTarget, BTreeSet<ControlGroupUuid>>,
}

impl ControlGroups {
    #[inline]
    fn new() -> Self {
        Self {
            groups: BTreeMap::new(),
            membership: HashMap::new(),
        }
    }

    #[inline]
    pub(crate) fn groups_of(&self, target: ControlTarget) -> &BTreeSet<ControlGroupUuid> {
        static EMPTY: BTreeSet<ControlGroupUuid> = BTreeSet::new();
        self.membership.get(&target).map(|v| v).unwrap_or(&EMPTY)
    }

    #[inline]
    pub(crate) fn groups(&self) -> &BTreeMap<ControlGroupUuid, LocalControlGroup> {
        &self.groups
    }

    #[inline]
    pub(crate) fn get(&self, group_id: ControlGroupUuid) -> Option<&LocalControlGroup> {
        self.groups.get(&group_id)
    }

    #[inline]
    pub(crate) fn create_group(&mut self, group_id: ControlGroupUuid, target: ControlTarget) {
        let group = LocalControlGroup {
            targets: std::iter::once(target).collect(),
        };
        self.groups.insert(group_id, group);
        self.membership.entry(target).or_default().insert(group_id);
    }

    #[inline]
    pub(crate) fn assign_to_control_group(
        &mut self,
        group_id: ControlGroupUuid,
        target: ControlTarget,
    ) {
        let group = self.groups.entry(group_id).or_default();
        group.targets.insert(target);
        self.membership.entry(target).or_default().insert(group_id);
    }

    #[inline]
    pub(crate) fn unassign_from_control_group(
        &mut self,
        group_id: ControlGroupUuid,
        target: ControlTarget,
    ) {
        let Some(group) = self.groups.get_mut(&group_id) else {
            return;
        };

        group.targets.remove(&target);

        if group.targets.is_empty() {
            self.groups.remove(&group_id);
        }

        if let Some(memberships) = self.membership.get_mut(&target) {
            memberships.remove(&group_id);

            if memberships.is_empty() {
                self.membership.remove(&target);
            }
        }
    }

    #[inline]
    pub(crate) fn remove_target_from_all_groups(&mut self, target: ControlTarget) {
        let Some(group_ids) = self.membership.remove(&target) else {
            return;
        };

        for group_id in group_ids {
            let Some(group) = self.groups.get_mut(&group_id) else {
                return;
            };

            group.targets.remove(&target);

            if group.targets.is_empty() {
                self.groups.remove(&group_id);
            }
        }
    }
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

    #[inline]
    pub(crate) fn get(&self, id: &I) -> Option<&T> {
        self.mapping.get(id).and_then(|&index| self.data.get(index))
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, id: &I) -> Option<&mut T> {
        self.mapping
            .get(id)
            .and_then(|&index| self.data.get_mut(index))
    }

    #[inline]
    pub(crate) fn sort(&mut self) {
        self.data.sort_by_key(|p| (p.order(), *p.id()));
        self.mapping.clear();

        for (index, p) in self.data.iter().enumerate() {
            self.mapping.insert(*p.id(), index);
        }
    }

    #[inline]
    pub(crate) fn remove(&mut self, id: &I) -> Option<T> {
        let index = self.mapping.remove(id)?;
        Some(self.data.remove(index))
    }
}

struct GlobalSamplesState {
    samples: RefCell<Samples>,
    bus_samples: RefCell<BusSamples>,
}

impl GlobalSamplesState {
    pub(crate) fn new() -> Self {
        Self {
            samples: RefCell::new(Samples::new()),
            bus_samples: RefCell::new(BusSamples::new()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct GlobalSamples {
    state: Rc<GlobalSamplesState>,
    version: u64,
}

impl GlobalSamples {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(GlobalSamplesState::new()),
            version: 0,
        }
    }

    #[inline]
    pub(crate) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    #[inline]
    pub(crate) fn samples(&self) -> &RefCell<Samples> {
        &self.state.samples
    }

    #[inline]
    pub(crate) fn bus_samples(&self) -> &RefCell<BusSamples> {
        &self.state.bus_samples
    }
}

impl PartialEq<GlobalSamples> for GlobalSamples {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}

#[derive(Debug, Default)]
pub(crate) struct GlobalTimings {
    pub(crate) sum: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
}

impl GlobalTimings {
    pub(crate) fn average(&self) -> u64 {
        if self.count == 0 {
            0
        } else {
            self.sum / self.count
        }
    }
}

#[derive(Debug)]
struct GlobalState {
    ports: RefCell<ById<PortUuid, Port>>,
    buses: RefCell<ById<BusUuid, Bus>>,
    timings: RefCell<GlobalTimings>,
    control_groups: RefCell<ControlGroups>,
}

impl GlobalState {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            ports: RefCell::new(ById::new()),
            buses: RefCell::new(ById::new()),
            timings: RefCell::new(GlobalTimings::default()),
            control_groups: RefCell::new(ControlGroups::new()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Global {
    state: Rc<GlobalState>,
    version: u64,
}

impl Global {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(GlobalState::new()),
            version: 0,
        }
    }

    #[inline]
    pub(crate) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    #[inline]
    pub(crate) fn ports(&self) -> &RefCell<ById<PortUuid, Port>> {
        &self.state.ports
    }

    #[inline]
    pub(crate) fn buses(&self) -> &RefCell<ById<BusUuid, Bus>> {
        &self.state.buses
    }

    #[inline]
    pub(crate) fn timings(&self) -> &RefCell<GlobalTimings> {
        &self.state.timings
    }

    #[inline]
    pub(crate) fn control_groups(&self) -> &RefCell<ControlGroups> {
        &self.state.control_groups
    }
}

impl PartialEq<Global> for Global {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}
