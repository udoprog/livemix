use std::collections::{HashMap, HashSet, VecDeque};
use std::future;
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{BusUuid, Channel, Direction, PortUuid};
use parking_lot::{Mutex, MutexGuard};
use slab::Slab;
use system::EventFd;
use tokio::sync::Notify;
use uuid::Uuid;

pod::macros::flags! {
    #[examples = [INPUT_PORTS]]
    #[not_set = []]
    #[module = livemix::shared]
    pub struct ClientMask(u64) {
        NONE;
        /// Volumes has been modified.
        VOLUMES = 1 << 0;
        /// Ports have been modified.
        PORTS = 1 << 1;
    }
}

use crate::config::{self, Config};

enum ClientNotify {
    /// Asynchronous notification.
    Notify(Notify),
    /// Write to event fd.
    EventFd(Arc<EventFd>),
}

impl ClientNotify {
    #[inline]
    fn notify(&self) {
        match self {
            ClientNotify::Notify(notify) => notify.notify_one(),
            ClientNotify::EventFd(event_fd) => {
                if let Err(error) = event_fd.write(1) {
                    tracing::error!("Failed to notify client: {error}");
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum ClientEvent {
    /// A port has been added.
    PortUpdated(api::Direction, PortUuid),
    /// A port has been removed.
    PortRemoved(api::Direction, PortUuid),
    /// Ports have been reordered.
    PortsReordered(api::Direction),
    /// A bus has been added.
    BusUpdated(BusUuid),
    /// A bus has been removed.
    BusRemoved(BusUuid),
    /// A bus port has been added.
    BusPortUpdated(BusUuid, PortUuid),
    /// Buses have been reordered.
    BusesReordered,
    /// A link was added.
    LinkAdded(BusUuid, PortUuid, PortUuid),
    /// A link was removed.
    LinkRemoved(BusUuid, PortUuid, PortUuid),
}

#[derive(Default)]
pub(crate) struct ClientSampling {
    inputs: Vec<(PortUuid, f32)>,
    outputs: Vec<(PortUuid, f32)>,
    buses: Vec<((BusUuid, PortUuid), f32)>,
}

struct ClientInner {
    index: usize,
    // Weak reference to inner collection.
    shared: Arc<SharedInner>,
    // How to notify the specific client.
    notify: ClientNotify,
    // Queue of client events.
    queue: Mutex<VecDeque<ClientEvent>>,
    // Input samples sent from the audio backend.
    sampling: Mutex<ClientSampling>,
    // Notification send when samples have been updated.
    samples_notify: Notify,
}

impl ClientInner {
    /// Update samples.
    #[inline]
    pub fn update_samples<'a>(
        &self,
        inputs: impl IntoIterator<Item = (&'a PortUuid, &'a f32)>,
        outputs: impl IntoIterator<Item = (&'a PortUuid, &'a f32)>,
        buses: impl IntoIterator<Item = (&'a (BusUuid, PortUuid), &'a f32)>,
    ) {
        let mut sampling = self.sampling.lock();

        sampling.inputs.clear();
        sampling.outputs.clear();
        sampling.buses.clear();

        sampling
            .inputs
            .extend(inputs.into_iter().map(|(&id, &s)| (id, s)));

        sampling
            .outputs
            .extend(outputs.into_iter().map(|(&id, &s)| (id, s)));

        sampling
            .buses
            .extend(buses.into_iter().map(|(&key, &s)| (key, s)));

        self.samples_notify.notify_one();
    }
}

impl Drop for ClientInner {
    #[inline]
    fn drop(&mut self) {
        tracing::info!(client.index = self.index, "Removing client");
        self.shared.clients.lock().remove(self.index);
    }
}

/// Accessor for full shared state.
pub struct SharedState<'a> {
    inner: &'a SharedInner,
}

impl SharedState<'_> {
    /// Get ports.
    pub fn ports(&self, direction: Direction) -> &Mutex<HashMap<PortUuid, Port>> {
        match direction {
            Direction::Input => &self.inner.input_ports,
            Direction::Output => &self.inner.output_ports,
        }
    }

    /// Get buses.
    pub fn buses(&self) -> &Mutex<HashMap<BusUuid, Bus>> {
        &self.inner.buses
    }

    /// Lock and return information on input ports.
    pub fn shared_ports(&self) -> SharedPorts<'_> {
        let inputs = self.inner.input_ports.lock();
        let outputs = self.inner.output_ports.lock();
        SharedPorts { inputs, outputs }
    }

    /// Lock and return information on buses.
    pub fn shared_buses(&self) -> SharedBuses<'_> {
        let buses = self.inner.buses.lock();
        SharedBuses { buses }
    }

    pub fn update_client_samples<'a>(
        &self,
        inputs: impl IntoIterator<Item = (&'a PortUuid, &'a f32)> + Copy,
        outputs: impl IntoIterator<Item = (&'a PortUuid, &'a f32)> + Copy,
        buses: impl IntoIterator<Item = (&'a (BusUuid, PortUuid), &'a f32)> + Copy,
    ) {
        self.inner.clients.lock().iter().for_each(|(_, client)| {
            if let Some(client) = client.upgrade() {
                client.update_samples(inputs, outputs, buses);
            }
        });
    }
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    inputs: MutexGuard<'a, HashMap<PortUuid, Port>>,
    outputs: MutexGuard<'a, HashMap<PortUuid, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub fn get(&self, direction: Direction, port_id: PortUuid) -> Option<&Port> {
        self.direction(direction).get(&port_id)
    }

    /// Get a reference to an input port.
    pub fn input(&self, port_id: PortUuid) -> Option<&Port> {
        self.inputs.get(&port_id)
    }

    /// Get a reference to an output port.
    pub fn output(&self, port_id: PortUuid) -> Option<&Port> {
        self.outputs.get(&port_id)
    }

    /// Get a reference to a port.
    #[inline]
    pub fn direction(&self, direction: Direction) -> &HashMap<PortUuid, Port> {
        match direction {
            Direction::Input => &self.inputs,
            Direction::Output => &self.outputs,
        }
    }
}

/// Shared collection of buses.
pub struct SharedBuses<'a> {
    buses: MutexGuard<'a, HashMap<BusUuid, Bus>>,
}

impl SharedBuses<'_> {
    /// Get a reference to a bus.
    #[inline]
    pub fn get(&self, bus_id: &BusUuid) -> Option<&Bus> {
        self.buses.get(bus_id)
    }

    /// Iterate over buses.
    #[inline]
    pub fn values(&self) -> impl Iterator<Item = &Bus> {
        self.buses.values()
    }
}

/// A shared client.
#[derive(Clone)]
pub struct SharedClient {
    inner: Arc<ClientInner>,
}

impl SharedClient {
    #[inline]
    fn new(index: usize, shared: Arc<SharedInner>, notify: ClientNotify) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                index,
                shared,
                notify,
                queue: Mutex::new(VecDeque::new()),
                sampling: Mutex::new(ClientSampling::default()),
                samples_notify: Notify::new(),
            }),
        }
    }

    /// Get a notification for when samples have been updated.
    #[inline]
    pub async fn samples_notified(&self) {
        self.inner.samples_notify.notified().await;
    }

    /// Collect output samples.
    #[inline]
    pub fn take_samples(
        &self,
        inputs: &mut Vec<(PortUuid, f32)>,
        outputs: &mut Vec<(PortUuid, f32)>,
        buses: &mut Vec<((BusUuid, PortUuid), f32)>,
    ) {
        let mut sampling = self.inner.sampling.lock();
        inputs.extend(sampling.inputs.drain(..));
        outputs.extend(sampling.outputs.drain(..));
        buses.extend(sampling.buses.drain(..));
    }

    /// Update and replace samples.
    #[inline]
    pub fn update_samples<'a>(
        &self,
        inputs: impl IntoIterator<Item = (&'a PortUuid, &'a f32)>,
        outputs: impl IntoIterator<Item = (&'a PortUuid, &'a f32)>,
        buses: impl IntoIterator<Item = (&'a (BusUuid, PortUuid), &'a f32)>,
    ) {
        self.inner.update_samples(inputs, outputs, buses);
    }

    /// Initialize client with events.
    pub fn initialize(&self) {
        let shared = self.shared();
        let ports = shared.shared_ports();

        let mut queue = self.inner.queue.lock();

        for port in ports.inputs.values() {
            queue.push_back(ClientEvent::PortUpdated(Direction::Input, port.id));
        }

        for port in ports.outputs.values() {
            queue.push_back(ClientEvent::PortUpdated(Direction::Output, port.id));
        }

        for bus in shared.inner.buses.lock().values() {
            queue.push_back(ClientEvent::BusUpdated(bus.id));

            for &(from, to) in bus.links.iter() {
                queue.push_back(ClientEvent::LinkAdded(bus.id, from, to));
                queue.push_back(ClientEvent::BusPortUpdated(bus.id, from));
            }
        }
    }

    /// Get the next event for the client.
    #[inline]
    pub fn next(&self) -> Option<ClientEvent> {
        self.inner.queue.lock().pop_front()
    }

    /// Get the full shared state.
    #[inline]
    pub fn shared(&self) -> SharedState<'_> {
        SharedState {
            inner: &self.inner.shared,
        }
    }

    /// Get the index of the client.
    pub fn index(&self) -> usize {
        self.inner.index
    }

    /// Set the volume for a port.
    pub fn edit_port_state(
        &self,
        direction: Direction,
        port_id: PortUuid,
        f: impl FnOnce(&mut Port),
    ) {
        let shared = self.shared();
        let mut ports = shared.ports(direction).lock();

        let Some(entry) = ports.get_mut(&port_id) else {
            return;
        };

        f(entry);

        self.inner
            .shared
            .notify(ClientEvent::PortUpdated(direction, port_id));
    }

    /// Set the volume for a port.
    pub fn edit_bus_port_state(
        &self,
        bus_id: BusUuid,
        port_id: PortUuid,
        f: impl FnOnce(&mut PortState),
    ) {
        let shared = self.shared();
        let mut buses = shared.buses().lock();

        let Some(entry) = buses.get_mut(&bus_id) else {
            return;
        };

        let Some(port) = entry.ports.get_mut(&port_id) else {
            return;
        };

        f(port);

        self.inner
            .shared
            .notify(ClientEvent::BusPortUpdated(bus_id, port_id));
    }

    /// Set the volume for a port.
    pub fn add_port(&self, direction: api::Direction, name: &str, channel: Channel) {
        let mut ports = match direction {
            api::Direction::Input => self.inner.shared.input_ports.lock(),
            api::Direction::Output => self.inner.shared.output_ports.lock(),
        };

        let port_id = PortUuid::new(Uuid::now_v6(&self.inner.shared.machine_id));
        let order = ports.len() as u32;
        ports.insert(port_id, Port::new(port_id, order, name.to_owned(), channel));

        self.inner
            .shared
            .notify(ClientEvent::PortUpdated(direction, port_id));
    }

    /// Remove the given port.
    pub fn remove_port(&self, direction: api::Direction, port_id: PortUuid) {
        let mut ports = match direction {
            api::Direction::Input => self.inner.shared.input_ports.lock(),
            api::Direction::Output => self.inner.shared.output_ports.lock(),
        };

        if ports.remove(&port_id).is_some() {
            self.inner
                .shared
                .notify(ClientEvent::PortRemoved(direction, port_id));
        }
    }

    /// Remove the given port.
    pub fn edit_port(
        &self,
        direction: api::Direction,
        port_id: PortUuid,
        name: &str,
        channel: Channel,
    ) {
        let mut ports = match direction {
            api::Direction::Input => self.inner.shared.input_ports.lock(),
            api::Direction::Output => self.inner.shared.output_ports.lock(),
        };

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        let mut changed = false;

        if port.name != name {
            port.name = name.to_owned();
            changed = true;
        }

        if port.channel != channel {
            port.channel = channel;
            changed = true;
        }

        if changed {
            self.inner
                .shared
                .notify(ClientEvent::PortUpdated(direction, port_id));
        }
    }

    /// Reorder the given port.
    pub fn reorder_port(&self, direction: api::Direction, port_id: PortUuid, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut ports = match direction {
            api::Direction::Input => self.inner.shared.input_ports.lock(),
            api::Direction::Output => self.inner.shared.output_ports.lock(),
        };

        let mut sort = ports.values().map(|p| (p.order, p.id)).collect::<Vec<_>>();
        sort.sort();

        // Get current defacto position and calculate the new position.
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
            self.inner
                .shared
                .notify(ClientEvent::PortsReordered(direction));
        }
    }

    /// Set the volume for a port.
    pub fn add_bus(&self, name: &str) {
        let mut buses = self.inner.shared.buses.lock();

        let bus_id = BusUuid::new(Uuid::now_v6(&self.inner.shared.machine_id));
        let order = buses.len() as u32;
        buses.insert(bus_id, Bus::new(bus_id, order, name.to_owned()));

        self.inner.shared.notify(ClientEvent::BusUpdated(bus_id));
    }

    /// Remove the given bus.
    pub fn remove_bus(&self, bus_id: BusUuid) {
        let mut buses = self.inner.shared.buses.lock();

        if buses.remove(&bus_id).is_some() {
            self.inner.shared.notify(ClientEvent::BusRemoved(bus_id));
        }
    }

    /// Remove the given bus.
    pub fn edit_bus(&self, bus_id: BusUuid, name: &str) {
        let mut buses = self.inner.shared.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        let mut changed = false;

        if bus.name != name {
            bus.name = name.to_owned();
            changed = true;
        }

        if changed {
            self.inner.shared.notify(ClientEvent::BusUpdated(bus_id));
        }
    }

    /// Reorder the given bus.
    pub fn reorder_bus(&self, bus_id: BusUuid, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut buses = self.inner.shared.buses.lock();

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
            self.inner.shared.notify(ClientEvent::BusesReordered);
        }
    }

    /// Add a link.
    pub fn add_link(&self, bus_id: BusUuid, from: PortUuid, to: PortUuid) {
        let mut buses = self.inner.shared.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        if !bus.links.insert((from, to)) {
            return;
        }

        // Initialize port state.
        bus.ports.insert(from, PortState::empty());

        // NB: We include ourselves in the update, since we expect the add port
        // event to be triggered with the chosen name.
        self.inner
            .shared
            .notify(ClientEvent::LinkAdded(bus.id, from, to));

        self.inner
            .shared
            .notify(ClientEvent::BusPortUpdated(bus_id, from));
    }

    /// Remove a link.
    pub fn remove_link(&self, bus_id: BusUuid, from: PortUuid, to: PortUuid) {
        let mut buses = self.inner.shared.buses.lock();

        let Some(bus) = buses.get_mut(&bus_id) else {
            return;
        };

        if !bus.links.remove(&(from, to)) {
            return;
        }

        // NB: We include ourselves in the update, since we expect the add port
        // event to be triggered with the chosen name.
        self.inner
            .shared
            .notify(ClientEvent::LinkRemoved(bus.id, from, to));
    }

    /// Return a future that can be awaited for notification.
    ///
    /// Note that if this client is not an asynchronous client, this will block
    /// forever.
    pub async fn notified(&self) {
        match &self.inner.notify {
            ClientNotify::Notify(notify) => notify.notified().await,
            ClientNotify::EventFd(..) => future::pending().await,
        }
    }
}

/// The settings for a bus port.
#[derive(Debug, Clone, Copy)]
pub struct PortState {
    /// The volume set on the port.
    pub(crate) gain: f32,
    /// If the port is muted.
    pub(crate) mute: bool,
    /// If the port is soloed.
    pub(crate) solo: bool,
}

impl PortState {
    #[inline]
    fn empty() -> Self {
        Self {
            gain: 1.0,
            mute: false,
            solo: false,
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
    /// The links of the bus.
    pub(crate) links: HashSet<(PortUuid, PortUuid)>,
    /// Bus port settings.
    pub(crate) ports: HashMap<PortUuid, PortState>,
}

impl Bus {
    #[inline]
    fn new(id: BusUuid, order: u32, name: String) -> Self {
        Self {
            id,
            order,
            name,
            gain: 1.0,
            links: HashSet::new(),
            ports: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Port {
    /// The port identifier.
    pub id: PortUuid,
    /// Order specification for the port.
    pub order: u32,
    /// The name of the input port.
    pub name: String,
    /// The channel the port is assigned to.
    pub channel: Channel,
    /// The volume set on the port.
    pub gain: f32,
    /// If the port is muted.
    pub mute: bool,
    /// If the port is soloed.
    pub solo: bool,
}

impl Port {
    #[inline]
    fn new(id: PortUuid, order: u32, name: String, channel: Channel) -> Self {
        Self {
            id,
            order,
            name,
            channel,
            gain: 0.0,
            mute: false,
            solo: false,
        }
    }
}

/// A collection of samples.
pub struct Sampling {
    pub(crate) inputs: Vec<(PortUuid, f32)>,
    pub(crate) outputs: Vec<(PortUuid, f32)>,
    pub(crate) buses: Vec<((BusUuid, PortUuid), f32)>,
}

struct SharedInner {
    /// Unique machine identifier.
    machine_id: [u8; 6],
    input_ports: Mutex<HashMap<PortUuid, Port>>,
    output_ports: Mutex<HashMap<PortUuid, Port>>,
    buses: Mutex<HashMap<BusUuid, Bus>>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<ClientInner>>>,
}

impl SharedInner {
    fn notify(&self, event: ClientEvent) {
        for (_, client) in self.clients.lock().iter() {
            let Some(inner) = client.upgrade() else {
                continue;
            };

            inner.queue.lock().push_back(event);
            inner.notify.notify();
        }
    }
}

/// Shared state for the server.
#[derive(Clone)]
pub struct Shared {
    inner: Arc<SharedInner>,
}

impl Shared {
    /// Construct new shared.
    #[inline]
    pub fn from_config(config: &Config) -> Result<Self> {
        fn to_shared(port: &config::Port) -> Port {
            Port {
                order: port.order,
                id: port.id,
                name: port.name.clone(),
                channel: port.channel,
                gain: port.gain,
                mute: port.mute,
                solo: port.solo,
            }
        }

        fn port_state_to_shared(state: &config::PortState) -> PortState {
            PortState {
                gain: state.gain,
                mute: state.mute,
                solo: state.solo,
            }
        }

        let input_ports = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input)
            .map(|p| (p.id, to_shared(p)))
            .collect::<HashMap<_, _>>();

        let output_ports = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Output)
            .map(|p| (p.id, to_shared(p)))
            .collect::<HashMap<_, _>>();

        let mut buses = HashMap::new();

        for (id, b) in &config.buses {
            let mut bus = Bus {
                id: id.clone(),
                order: b.order,
                name: b.name.clone(),
                gain: b.gain,
                links: b.links.iter().cloned().collect(),
                ports: HashMap::new(),
            };

            for (id, port) in &b.ports {
                bus.ports.insert(id.clone(), port_state_to_shared(port));
            }

            for (from, _) in &b.links {
                if !bus.ports.contains_key(from) {
                    bus.ports.insert(from.clone(), PortState::empty());
                }
            }

            buses.insert(bus.id, bus);
        }

        Ok(Self {
            inner: Arc::new(SharedInner {
                machine_id: config.machine_id(),
                input_ports: Mutex::new(input_ports),
                output_ports: Mutex::new(output_ports),
                buses: Mutex::new(buses),
                clients: Mutex::new(Slab::new()),
            }),
        })
    }

    /// Get a reference to the shared state.
    #[inline]
    pub fn shared(&self) -> SharedState<'_> {
        SharedState { inner: &self.inner }
    }

    /// Set up a new client.
    #[inline]
    pub fn notify_client(&self) -> SharedClient {
        self.client_inner(ClientNotify::Notify(Notify::new()))
    }

    /// Set up a new client.
    #[inline]
    pub fn event_fd_client(&self, event_fd: Arc<EventFd>) -> SharedClient {
        self.client_inner(ClientNotify::EventFd(event_fd))
    }

    /// Set up a new client.
    #[inline]
    fn client_inner(&self, notify: ClientNotify) -> SharedClient {
        let shared = self.inner.clone();
        let mut clients = self.inner.clients.lock();
        let client = SharedClient::new(clients.vacant_key(), shared, notify);
        clients.insert(Arc::downgrade(&client.inner));
        client
    }
}
