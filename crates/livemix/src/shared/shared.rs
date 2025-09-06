use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::slice;
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{BusUuid, Channel, Color, ControlGroupUuid, ControlTarget, Direction, Link, PortUuid};
use parking_lot::{Mutex, MutexGuard, RwLock};
use slab::Slab;
use system::EventFd;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::config::{self, Config};

use super::{ClientEvent, ClientNotify, SharedClient, client};

#[derive(Default)]
pub(crate) struct ControlGroup {
    pub(crate) targets: BTreeSet<ControlTarget>,
}

#[derive(Default)]
pub(crate) struct ControlGroups {
    pub(crate) groups: BTreeMap<ControlGroupUuid, ControlGroup>,
    membership: HashMap<ControlTarget, BTreeSet<ControlGroupUuid>>,
    assignments: HashMap<ControlTarget, Vec<ControlTarget>>,
}

impl ControlGroups {
    fn rebuild_all_assignments(&mut self) {
        for (&target, targets) in &self.membership {
            let assignments = self.assignments.entry(target).or_default();
            assignments.clear();

            for &group_id in targets {
                let Some(g) = self.groups.get(&group_id) else {
                    return;
                };

                for &target in &g.targets {
                    assignments.push(target);
                }
            }

            assignments.sort();
            assignments.dedup();
        }
    }

    fn push_config(&mut self, config: &config::ControlGroup) {
        let group_id = config.id;
        let mut targets = BTreeSet::new();

        for &t in &config.targets {
            self.membership.entry(t).or_default().insert(group_id);
            targets.insert(t);
        }

        self.groups.insert(group_id, ControlGroup { targets });
        self.rebuild_all_assignments();
    }
}

/// Shared state for the server.
#[derive(Clone)]
pub struct Shared {
    inner: Arc<Inner>,
}

impl Shared {
    /// Construct new shared.
    #[inline]
    pub(crate) fn from_config(config: &Config) -> Result<Self> {
        let ports = config
            .ports
            .iter()
            .map(|p| (p.id, p.to_shared()))
            .collect::<HashMap<_, _>>();

        let mut buses = HashMap::new();

        for (id, b) in &config.buses {
            let mut bus = Bus {
                id: id.clone(),
                order: b.order,
                name: b.name.clone(),
                gain: b.gain,
                links: HashMap::new(),
            };

            for (&link, data) in &b.links {
                bus.links.insert(link, data.to_shared());
            }

            buses.insert(bus.id, bus);
        }

        let mut control_groups = ControlGroups::default();

        for cg in &config.control_groups {
            control_groups.push_config(cg);
        }

        Ok(Self {
            inner: Arc::new(Inner {
                machine_id: config.machine_id(),
                timings: Mutex::new(Timings {
                    sum: 0,
                    count: 0,
                    min: 0,
                    max: 0,
                }),
                ports: Mutex::new(ports),
                buses: Mutex::new(buses),
                control_groups: RwLock::new(control_groups),
                clients: Mutex::new(Slab::new()),
            }),
        })
    }

    /// Get a reference to the shared state.
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState { inner: &self.inner }
    }

    /// Set up a new client.
    #[inline]
    pub(crate) fn notify_client(&self) -> SharedClient {
        self.client_inner(ClientNotify::Notify(Notify::new()))
    }

    /// Set up a new client.
    #[inline]
    pub(crate) fn event_fd_client(&self, event_fd: Arc<EventFd>) -> SharedClient {
        self.client_inner(ClientNotify::EventFd(event_fd))
    }

    /// Set up a new client.
    #[inline]
    fn client_inner(&self, notify: ClientNotify) -> SharedClient {
        let shared = self.inner.clone();
        let mut clients = self.inner.clients.lock();
        let client = SharedClient::new(clients.vacant_key(), shared, notify);
        clients.insert(client.downgrade());
        client
    }
}

/// Accessor for full shared state.
pub struct SharedState<'a> {
    inner: &'a Inner,
}

impl<'a> SharedState<'a> {
    #[inline]
    pub(super) fn new(inner: &'a Inner) -> Self {
        Self { inner }
    }

    /// Get ports.
    #[inline]
    pub(crate) fn ports(&self) -> &Mutex<HashMap<PortUuid, Port>> {
        &self.inner.ports
    }

    /// Get buses.
    #[inline]
    pub(crate) fn buses(&self) -> &Mutex<HashMap<BusUuid, Bus>> {
        &self.inner.buses
    }

    /// Get control groups.
    #[inline]
    pub(crate) fn control_groups(&self) -> &RwLock<ControlGroups> {
        &self.inner.control_groups
    }

    /// Lock and return information on input ports.
    #[inline]
    pub(crate) fn shared_ports(&self) -> SharedPorts<'_> {
        let ports = self.inner.ports.lock();
        SharedPorts { ports }
    }

    /// Lock and return information on buses.
    #[inline]
    pub(crate) fn shared_buses(&self) -> SharedBuses<'_> {
        let buses = self.inner.buses.lock();
        SharedBuses { buses }
    }

    #[inline]
    pub(crate) fn update_client_samples<'s>(
        &self,
        port_samples: impl IntoIterator<Item = (&'s PortUuid, f32)> + Clone,
        bus_samples: impl IntoIterator<Item = (&'s (BusUuid, Link), f32)> + Clone,
    ) {
        self.inner.clients.lock().iter().for_each(|(_, client)| {
            if let Some(client) = client.upgrade() {
                client.update_samples(port_samples.clone(), bus_samples.clone());
            }
        });
    }

    #[inline]
    pub(crate) fn update_timings(&self, update: Timings) {
        if let Some(mut timings) = self.inner.timings.try_lock() {
            *timings = update;
        }
    }

    /// Try to get timings.
    #[inline]
    pub(crate) fn get_timings(&self) -> Timings {
        *self.inner.timings.lock()
    }

    /// Set the volume for a port.
    pub(crate) fn update_state(&self, target: ControlTarget, mut f: impl FnMut(&mut State)) {
        let mut ports = self.inner.ports.lock();
        let mut buses = self.inner.buses.lock();
        let control_groups = self.inner.control_groups.read();

        let targets = if let Some(targets) = control_groups.assignments.get(&target) {
            targets
        } else {
            slice::from_ref(&target)
        };

        for target in targets {
            match *target {
                ControlTarget::Port { id } => {
                    if let Some(port) = ports.get_mut(&id) {
                        f(&mut port.state);
                        self.inner.notify(ClientEvent::PortUpdated(id));
                    }
                }
                ControlTarget::BusLink { id, link } => {
                    if let Some(bus) = buses.get_mut(&id) {
                        if let Some(bus_link) = bus.links.get_mut(&link) {
                            f(&mut bus_link.state);
                            self.inner.notify(ClientEvent::LinkUpdated(id, link));
                        }
                    }
                }
            }
        }
    }

    /// Set the volume for a port.
    pub(crate) fn add_port(
        &self,
        direction: api::Direction,
        name: &str,
        channel: Channel,
        color: Color,
    ) {
        let mut ports = self.inner.ports.lock();

        let port_id = PortUuid::new(Uuid::now_v6(&self.inner.machine_id));
        let order = ports.len() as u32;
        ports.insert(
            port_id,
            Port::new(direction, port_id, order, name.to_owned(), channel, color),
        );

        self.inner.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Remove the given port.
    pub(crate) fn remove_port(&self, port_id: PortUuid) {
        let mut ports = self.inner.ports.lock();

        if ports.remove(&port_id).is_some() {
            self.inner.notify(ClientEvent::PortRemoved(port_id));
        }
    }

    /// Remove the given port.
    pub(crate) fn update_port(&self, port_id: PortUuid, edit: impl FnOnce(&mut Port) -> bool) {
        let mut ports = self.inner.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if edit(port) {
            self.inner.notify(ClientEvent::PortUpdated(port_id));
        }
    }

    /// Reorder the given port.
    pub(crate) fn reorder_port(&self, port_id: PortUuid, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut ports = self.inner.ports.lock();

        let Some(direction) = ports.get(&port_id).map(|p| p.direction) else {
            return;
        };

        let mut sort = ports
            .values()
            .filter(|p| p.direction == direction)
            .map(|p| (p.order, p.id))
            .collect::<Vec<_>>();

        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == port_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, (order, id)) in sort.into_iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(p) = ports.get_mut(&id)
            {
                p.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.inner.notify(ClientEvent::PortsReordered);
        }
    }

    /// Set the volume for a port.
    pub(crate) fn add_bus(&self, name: &str) {
        let mut buses = self.inner.buses.lock();

        let bus_id = BusUuid::new(Uuid::now_v6(&self.inner.machine_id));
        let order = buses.len() as u32;
        buses.insert(bus_id, Bus::new(bus_id, order, name.to_owned()));

        self.inner.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Remove the given bus.
    pub(crate) fn remove_bus(&self, bus_id: BusUuid) {
        let mut buses = self.inner.buses.lock();

        if buses.remove(&bus_id).is_some() {
            self.inner.notify(ClientEvent::BusRemoved(bus_id));
        }
    }

    /// Remove the given bus.
    pub(crate) fn edit_bus(&self, bus_id: BusUuid, name: &str) {
        let mut buses = self.inner.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        let mut changed = false;

        if bus.name != name {
            bus.name = name.to_owned();
            changed = true;
        }

        if changed {
            self.inner.notify(ClientEvent::BusUpdated(bus_id));
        }
    }

    /// Reorder the given bus.
    pub(crate) fn reorder_bus(&self, bus_id: BusUuid, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut buses = self.inner.buses.lock();

        let mut sort = buses.values().map(|p| (p.order, p.id)).collect::<Vec<_>>();
        sort.sort();

        // Get current defacto position and calculate the new position.
        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == bus_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, (order, id)) in sort.into_iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(p) = buses.get_mut(&id)
            {
                p.order = new_order;
                changed = true;
            }
        }

        if changed {
            self.inner.notify(ClientEvent::BusesReordered);
        }
    }

    /// Set the volume for a port.
    pub(crate) fn update_link(&self, bus_id: BusUuid, link: Link, f: impl FnOnce(&mut BusLink)) {
        let mut buses = self.buses().lock();

        let Some(entry) = buses.get_mut(&bus_id) else {
            return;
        };

        let data = match entry.links.entry(link) {
            Entry::Vacant(e) => e.insert(BusLink::default()),
            Entry::Occupied(e) => e.into_mut(),
        };

        f(data);

        self.inner.notify(ClientEvent::LinkUpdated(bus_id, link));
    }

    /// Create a new control group with the given target in it.
    pub(crate) fn create_control_group(&self, target: ControlTarget) {
        let group_id = ControlGroupUuid::new(Uuid::now_v6(&self.inner.machine_id));
        self.assign_to_control_group(group_id, target);
    }

    /// Assign a target to an existing control group.
    pub(crate) fn assign_to_control_group(
        &self,
        group_id: ControlGroupUuid,
        target: ControlTarget,
    ) {
        let mut control_groups = self.inner.control_groups.write();

        let group = control_groups.groups.entry(group_id).or_default();

        let mut changed = false;
        changed |= group.targets.insert(target);
        changed |= control_groups
            .membership
            .entry(target)
            .or_default()
            .insert(group_id);

        control_groups.rebuild_all_assignments();

        if changed {
            self.inner
                .notify(ClientEvent::ControlTargetAssigned(group_id, target));
        }
    }

    /// Unassign a target from a control group.
    pub(crate) fn unassign_from_control_group(
        &self,
        group_id: ControlGroupUuid,
        target: ControlTarget,
    ) {
        let mut control_groups = self.inner.control_groups.write();

        let Some(group_ids) = control_groups.membership.get_mut(&target) else {
            return;
        };

        group_ids.remove(&group_id);

        if group_ids.is_empty() {
            control_groups.membership.remove(&target);
        }

        if let Some(group) = control_groups.groups.get_mut(&group_id) {
            group.targets.remove(&target);

            if group.targets.is_empty() {
                control_groups.groups.remove(&group_id);
            }
        }

        control_groups.rebuild_all_assignments();

        self.inner
            .notify(ClientEvent::ControlTargetUnassigned(group_id, target));
    }

    /// Remove a target from all control groups.
    pub(crate) fn remove_from_all_control_groups(&self, target: ControlTarget) {
        let mut control_groups = self.inner.control_groups.write();

        let Some(group_ids) = control_groups.membership.remove(&target) else {
            return;
        };

        for group_id in group_ids {
            let Some(group) = control_groups.groups.get_mut(&group_id) else {
                continue;
            };

            group.targets.remove(&target);

            if !group.targets.is_empty() {
                continue;
            }

            control_groups.groups.remove(&group_id);
        }

        self.inner.notify(ClientEvent::ControlTargetRemoved(target));
    }
}

pub(super) struct Inner {
    /// Unique machine identifier.
    machine_id: [u8; 6],
    timings: Mutex<Timings>,
    ports: Mutex<HashMap<PortUuid, Port>>,
    buses: Mutex<HashMap<BusUuid, Bus>>,
    // Control groups.
    control_groups: RwLock<ControlGroups>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<client::Inner>>>,
}

impl Inner {
    /// Remove a client by id.
    #[inline]
    pub(super) fn remove_client(&self, index: usize) {
        self.clients.lock().remove(index);
    }

    pub(super) fn notify(&self, event: ClientEvent) {
        for (_, client) in self.clients.lock().iter() {
            let Some(inner) = client.upgrade() else {
                continue;
            };

            inner.send(event);
        }
    }
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    ports: MutexGuard<'a, HashMap<PortUuid, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub(crate) fn get(&self, port_id: PortUuid) -> Option<&Port> {
        self.ports.get(&port_id)
    }
}

/// Shared collection of buses.
pub struct SharedBuses<'a> {
    buses: MutexGuard<'a, HashMap<BusUuid, Bus>>,
}

impl SharedBuses<'_> {
    /// Get a reference to a bus.
    #[inline]
    pub(crate) fn get(&self, bus_id: &BusUuid) -> Option<&Bus> {
        self.buses.get(bus_id)
    }

    /// Iterate over buses.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &Bus> {
        self.buses.values()
    }
}

/// The settings for a bus port.
#[derive(Debug, Clone, Copy)]
pub struct BusLink {
    /// If the link is enabled.
    pub(crate) enabled: bool,
    /// The state of the bus link.
    pub(crate) state: State,
}

impl Default for BusLink {
    #[inline]
    fn default() -> Self {
        Self {
            enabled: false,
            state: State {
                gain: 1.0,
                mute: false,
                solo: false,
            },
        }
    }
}

/// A bus that can group a set of outputs.
pub struct Bus {
    /// The identifier of the bus.
    pub(crate) id: BusUuid,
    /// The order of the bus.
    pub(crate) order: u32,
    /// The name of the bus.
    pub(crate) name: String,
    /// Master gain set on the bus.
    pub(crate) gain: f32,
    /// Bus port settings.
    pub(crate) links: HashMap<Link, BusLink>,
}

impl Bus {
    #[inline]
    fn new(id: BusUuid, order: u32, name: String) -> Self {
        Self {
            id,
            order,
            name,
            gain: 1.0,
            links: HashMap::new(),
        }
    }
}

/// The state of a target, such as a [`Port`] or a [`BusLink`].
#[derive(Debug, Clone, Copy)]
pub struct State {
    /// The gain for the target.
    pub(crate) gain: f32,
    /// If the target is muted.
    pub(crate) mute: bool,
    /// If the target is soloed.
    pub(crate) solo: bool,
}

#[derive(Debug, Clone)]
pub struct Port {
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The port identifier.
    pub(crate) id: PortUuid,
    /// Order specification for the port.
    pub(crate) order: u32,
    /// The name of the input port.
    pub(crate) name: String,
    /// The channel the port is assigned to.
    pub(crate) channel: Channel,
    /// The color of the port.
    pub(crate) color: Color,
    /// The port state.
    pub(crate) state: State,
}

impl Port {
    #[inline]
    fn new(
        direction: Direction,
        id: PortUuid,
        order: u32,
        name: String,
        channel: Channel,
        color: Color,
    ) -> Self {
        Self {
            direction,
            id,
            order,
            name,
            channel,
            color,
            state: State {
                gain: 0.0,
                mute: false,
                solo: false,
            },
        }
    }
}

/// A collection of samples.
pub struct Sampling {
    pub(crate) port_samples: Vec<(PortUuid, Vec<f32>)>,
    pub(crate) bus_samples: Vec<((BusUuid, Link), Vec<f32>)>,
    /// Stored buffers to avoid reallocations.
    pub(crate) buffers: VecDeque<Vec<f32>>,
}

impl Sampling {
    /// Allocate a buffer of the given size.
    pub(crate) fn alloc(&mut self, capacity: usize) -> Vec<f32> {
        if let Some(mut buf) = self.buffers.pop_front() {
            if buf.capacity() < capacity {
                buf.clear();
                buf.reserve(capacity);
            }

            return buf;
        }

        Vec::with_capacity(capacity)
    }

    /// Return a buffer to the pool.
    pub(crate) fn free(&mut self, buf: Vec<f32>) {
        self.buffers.push_back(buf);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Timings {
    pub(crate) sum: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
}
