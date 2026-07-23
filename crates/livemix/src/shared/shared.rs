use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::slice;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{
    BusId, Channel, Color, ControlGroupId, ControlTarget, Direction, Link, PortId, SampleTarget,
};
use parking_lot::{Mutex, MutexGuard, RwLock};
use slab::Slab;
use system::EventFd;
use tokio::sync::Notify;

use crate::config::{self, Config};

use super::{ClientEvent, ClientNotify, SharedClient, client};

#[derive(Default)]
pub(crate) struct ControlGroup {
    pub(crate) targets: BTreeSet<ControlTarget>,
}

#[derive(Default)]
pub(crate) struct ControlGroups {
    pub(crate) groups: BTreeMap<ControlGroupId, ControlGroup>,
    assignments: HashMap<ControlTarget, Vec<ControlTarget>>,
}

impl ControlGroups {
    fn rebuild_all_assignments(&mut self) {
        self.assignments.clear();

        for group in self.groups.values() {
            for &target in &group.targets {
                let assignment = self.assignments.entry(target).or_default();
                assignment.extend(&group.targets);
            }
        }

        for (_, targets) in &mut self.assignments {
            targets.sort_unstable();
            targets.dedup();
        }
    }

    fn push_config(&mut self, config: &config::ControlGroup) {
        let group = ControlGroup {
            targets: config.targets.clone(),
        };

        self.groups.insert(config.id, group);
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
    pub(crate) fn ports(&self) -> &Mutex<HashMap<PortId, Port>> {
        &self.inner.ports
    }

    /// Get buses.
    #[inline]
    pub(crate) fn buses(&self) -> &Mutex<HashMap<BusId, Bus>> {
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
        samples: impl IntoIterator<Item = (&'s SampleTarget, f32)> + Clone,
    ) {
        self.inner.clients.lock().iter().for_each(|(_, client)| {
            if let Some(client) = client.upgrade() {
                client.update_samples(samples.clone());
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
        let mut changed = false;

        {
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
                            // Mirror into the lock-free cell the audio backend
                            // polls each cycle. No event is queued for it.
                            port.control.store(port.state);
                            changed = true;
                        }
                    }
                    ControlTarget::BusLink { id, link } => {
                        if let Some(bus) = buses.get_mut(&id) {
                            if let Some(bus_link) = bus.links.get_mut(&link) {
                                f(&mut bus_link.state);
                                bus_link.control.store(bus_link.state);
                                changed = true;
                            }
                        }
                    }
                }
            }
        }

        // Coalesce observer notifications outside the state locks: a single
        // dirty flag per client instead of an event (and a locked broadcast /
        // DB write) per update. This keeps a rapid knob drag from starving the
        // task that also drives audio.
        if changed {
            self.inner.mark_observers_state_dirty();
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

        let port_id = PortId::random();
        let order = ports.len() as u32;
        ports.insert(
            port_id,
            Port::new(direction, port_id, order, name.to_owned(), channel, color),
        );

        self.inner.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Remove the given port.
    pub(crate) fn remove_port(&self, port_id: PortId) {
        let mut ports = self.inner.ports.lock();

        if ports.remove(&port_id).is_some() {
            self.inner.notify(ClientEvent::PortRemoved(port_id));
        }
    }

    /// Remove the given port.
    pub(crate) fn update_port(&self, port_id: PortId, edit: impl FnOnce(&mut Port) -> bool) {
        let mut ports = self.inner.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if edit(port) {
            self.inner.notify(ClientEvent::PortUpdated(port_id));
        }
    }

    /// Reorder the given port.
    pub(crate) fn reorder_port(&self, port_id: PortId, delta: i32) {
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

        let bus_id = BusId::random();
        let order = buses.len() as u32;
        buses.insert(bus_id, Bus::new(bus_id, order, name.to_owned()));

        self.inner.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Remove the given bus.
    pub(crate) fn remove_bus(&self, bus_id: BusId) {
        let mut buses = self.inner.buses.lock();

        if buses.remove(&bus_id).is_some() {
            self.inner.notify(ClientEvent::BusRemoved(bus_id));
        }
    }

    /// Remove the given bus.
    pub(crate) fn edit_bus(&self, bus_id: BusId, name: &str) {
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
    pub(crate) fn reorder_bus(&self, bus_id: BusId, delta: i32) {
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
    pub(crate) fn update_link(&self, bus_id: BusId, link: Link, f: impl FnOnce(&mut BusLink)) {
        let mut buses = self.buses().lock();

        let Some(entry) = buses.get_mut(&bus_id) else {
            return;
        };

        let data = match entry.links.entry(link) {
            Entry::Vacant(e) => e.insert(BusLink::default()),
            Entry::Occupied(e) => e.into_mut(),
        };

        f(data);
        // Keep the lock-free mirror consistent. This path also toggles `enabled`
        // (a routing change), so unlike `update_state` the audio backend still
        // needs the event — a full notify.
        data.control.store(data.state);

        self.inner.notify(ClientEvent::LinkUpdated(bus_id, link));
    }

    /// Create a new control group with the given target in it.
    pub(crate) fn create_control_group(&self, target: ControlTarget) {
        let group_id = ControlGroupId::random();
        self.assign_to_control_group(group_id, target);
    }

    /// Assign a target to an existing control group.
    pub(crate) fn assign_to_control_group(&self, group_id: ControlGroupId, target: ControlTarget) {
        let mut control_groups = self.inner.control_groups.write();

        let group = control_groups.groups.entry(group_id).or_default();

        if group.targets.insert(target) {
            control_groups.rebuild_all_assignments();

            self.inner
                .notify(ClientEvent::ControlTargetAssigned(group_id, target));
        }
    }

    /// Unassign a target from a control group.
    pub(crate) fn unassign_from_control_group(
        &self,
        group_id: ControlGroupId,
        target: ControlTarget,
    ) {
        let mut control_groups = self.inner.control_groups.write();
        let mut changed = false;

        if let Some(group) = control_groups.groups.get_mut(&group_id) {
            changed |= group.targets.remove(&target);

            if group.targets.is_empty() {
                control_groups.groups.remove(&group_id);
            }
        }

        if changed {
            control_groups.rebuild_all_assignments();

            self.inner
                .notify(ClientEvent::ControlTargetUnassigned(group_id, target));
        }
    }

    /// Remove a target from all control groups.
    pub(crate) fn remove_from_all_control_groups(&self, target: ControlTarget) {
        let mut control_groups = self.inner.control_groups.write();

        let mut changed = false;

        for group in control_groups.groups.values_mut() {
            changed |= group.targets.remove(&target);
        }

        if changed {
            control_groups.groups.retain(|_, g| !g.targets.is_empty());
            self.inner.notify(ClientEvent::ControlTargetRemoved(target));
        }
    }
}

pub(super) struct Inner {
    timings: Mutex<Timings>,
    ports: Mutex<HashMap<PortId, Port>>,
    buses: Mutex<HashMap<BusId, Bus>>,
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

    /// Mark control state (gain/mute/solo) dirty on observer clients (web
    /// frontends and persistence), skipping the audio backend.
    ///
    /// The audio backend reads control state straight from the [`AtomicState`]
    /// mirror each process cycle, so it needs no notification at all. Observers
    /// only need to know *that* something changed — a single coalescing flag
    /// rather than a queued event per change — and then re-sync current state.
    pub(super) fn mark_observers_state_dirty(&self) {
        for (_, client) in self.clients.lock().iter() {
            let Some(inner) = client.upgrade() else {
                continue;
            };

            if inner.is_audio_backend() {
                continue;
            }

            inner.mark_state_dirty();
        }
    }
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    ports: MutexGuard<'a, HashMap<PortId, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub(crate) fn get(&self, port_id: PortId) -> Option<&Port> {
        self.ports.get(&port_id)
    }
}

/// Shared collection of buses.
pub struct SharedBuses<'a> {
    buses: MutexGuard<'a, HashMap<BusId, Bus>>,
}

impl SharedBuses<'_> {
    /// Get a reference to a bus.
    #[inline]
    pub(crate) fn get(&self, bus_id: &BusId) -> Option<&Bus> {
        self.buses.get(bus_id)
    }

    /// Iterate over buses.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &Bus> {
        self.buses.values()
    }
}

/// The settings for a bus port.
#[derive(Debug, Clone)]
pub struct BusLink {
    /// If the link is enabled.
    pub(crate) enabled: bool,
    /// The state of the bus link.
    pub(crate) state: State,
    /// Lock-free mirror of `state` read by the audio backend.
    pub(crate) control: Arc<AtomicState>,
    /// Lock-free meter level written by the audio backend.
    pub(crate) meter: Arc<AtomicMeter>,
}

impl BusLink {
    /// Construct a bus link from its enabled flag and state, seeding the
    /// lock-free control mirror.
    #[inline]
    pub(crate) fn new(enabled: bool, state: State) -> Self {
        Self {
            enabled,
            control: AtomicState::shared(state),
            meter: AtomicMeter::shared(0.0),
            state,
        }
    }
}

impl Default for BusLink {
    #[inline]
    fn default() -> Self {
        Self::new(
            false,
            State {
                gain: 1.0,
                mute: false,
                solo: false,
            },
        )
    }
}

/// A bus that can group a set of outputs.
pub struct Bus {
    /// The identifier of the bus.
    pub(crate) id: BusId,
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
    fn new(id: BusId, order: u32, name: String) -> Self {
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

const MUTE_BIT: u64 = 1 << 32;
const SOLO_BIT: u64 = 1 << 33;

/// A lock-free mirror of a [`State`].
///
/// Control changes (gain/mute/solo) are stored here as well as in the
/// authoritative [`State`]. The audio backend holds an `Arc` to this cell and
/// reads the latest value once per process cycle, so rapid updates (e.g.
/// dragging a gain knob) never contend on the `ports`/`buses` mutex or wake the
/// audio backend — only the latest value matters, and the smoother interpolates
/// towards it. The whole state is packed into a single atomic so gain, mute and
/// solo are always read as a consistent snapshot.
#[derive(Debug)]
pub struct AtomicState {
    bits: AtomicU64,
}

impl AtomicState {
    #[inline]
    fn pack(state: State) -> u64 {
        let mut bits = u64::from(state.gain.to_bits());

        if state.mute {
            bits |= MUTE_BIT;
        }

        if state.solo {
            bits |= SOLO_BIT;
        }

        bits
    }

    /// Create a new shared atomic mirror seeded with `state`.
    #[inline]
    pub(crate) fn shared(state: State) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(state)),
        })
    }

    /// Store the latest state.
    #[inline]
    pub(crate) fn store(&self, state: State) {
        self.bits.store(Self::pack(state), Ordering::Relaxed);
    }

    /// Load the latest state.
    #[inline]
    pub(crate) fn load(&self) -> State {
        let bits = self.bits.load(Ordering::Relaxed);

        State {
            gain: f32::from_bits(bits as u32),
            mute: bits & MUTE_BIT != 0,
            solo: bits & SOLO_BIT != 0,
        }
    }
}

/// A lock-free meter level for a single target.
///
/// The audio backend computes a peak-meter envelope inline while processing and
/// stores it here each cycle; the meter broadcaster reads the latest value at
/// UI frame rate. A single scalar per target replaces the raw sample buffers
/// that used to be shipped over a channel.
#[derive(Debug)]
pub struct AtomicMeter {
    bits: AtomicU32,
}

impl AtomicMeter {
    /// Create a new shared meter cell seeded with `level`.
    #[inline]
    pub(crate) fn shared(level: f32) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU32::new(level.to_bits()),
        })
    }

    /// Store the latest meter level.
    #[inline]
    pub(crate) fn store(&self, level: f32) {
        self.bits.store(level.to_bits(), Ordering::Relaxed);
    }

    /// Load the latest meter level.
    #[inline]
    pub(crate) fn load(&self) -> f32 {
        f32::from_bits(self.bits.load(Ordering::Relaxed))
    }
}

#[derive(Debug, Clone)]
pub struct Port {
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The port identifier.
    pub(crate) id: PortId,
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
    /// Lock-free mirror of `state` read by the audio backend.
    pub(crate) control: Arc<AtomicState>,
    /// Lock-free meter level written by the audio backend.
    pub(crate) meter: Arc<AtomicMeter>,
}

impl Port {
    #[inline]
    fn new(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        color: Color,
    ) -> Self {
        Self::from_state(
            direction,
            id,
            order,
            name,
            channel,
            color,
            State {
                gain: 0.0,
                mute: false,
                solo: false,
            },
        )
    }

    /// Construct a port from an explicit state, seeding the lock-free control
    /// mirror. Used when building the shared state from persisted config.
    #[inline]
    pub(crate) fn from_state(
        direction: Direction,
        id: PortId,
        order: u32,
        name: String,
        channel: Channel,
        color: Color,
        state: State,
    ) -> Self {
        Self {
            direction,
            id,
            order,
            name,
            channel,
            color,
            control: AtomicState::shared(state),
            meter: AtomicMeter::shared(0.0),
            state,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Timings {
    pub(crate) sum: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
}

#[cfg(test)]
mod tests {
    use super::{AtomicMeter, AtomicState, State};

    #[test]
    fn atomic_meter_round_trips() {
        for &level in &[0.0f32, 0.5, 1.0, 2.5, f32::MIN_POSITIVE, f32::MAX] {
            let cell = AtomicMeter::shared(level);
            assert_eq!(cell.load().to_bits(), level.to_bits());

            let cell = AtomicMeter::shared(0.0);
            cell.store(level);
            assert_eq!(cell.load().to_bits(), level.to_bits());
        }
    }

    fn assert_round_trip(state: State) {
        let cell = AtomicState::shared(state);
        let got = cell.load();
        assert_eq!(got.gain.to_bits(), state.gain.to_bits());
        assert_eq!(got.mute, state.mute);
        assert_eq!(got.solo, state.solo);

        // Also exercise the store path with a fresh cell.
        let cell = AtomicState::shared(State {
            gain: 0.0,
            mute: false,
            solo: false,
        });
        cell.store(state);
        let got = cell.load();
        assert_eq!(got.gain.to_bits(), state.gain.to_bits());
        assert_eq!(got.mute, state.mute);
        assert_eq!(got.solo, state.solo);
    }

    #[test]
    fn atomic_state_round_trips_all_flag_combinations() {
        for mute in [false, true] {
            for solo in [false, true] {
                assert_round_trip(State {
                    gain: 0.5,
                    mute,
                    solo,
                });
            }
        }
    }

    #[test]
    fn atomic_state_round_trips_gain_values() {
        for &gain in &[0.0f32, 1.0, 0.333, 2.5, f32::MIN_POSITIVE, f32::MAX] {
            assert_round_trip(State {
                gain,
                mute: true,
                solo: false,
            });
        }
    }

    #[test]
    fn atomic_state_flags_do_not_corrupt_gain() {
        // The flag bits live above the 32-bit gain, so setting them must never
        // alter the recovered gain.
        let base = State {
            gain: 0.75,
            mute: false,
            solo: false,
        };

        let both = State {
            gain: 0.75,
            mute: true,
            solo: true,
        };

        assert_eq!(
            AtomicState::shared(base).load().gain.to_bits(),
            AtomicState::shared(both).load().gain.to_bits()
        );
    }
}
