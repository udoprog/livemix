use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::future;
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{BusUuid, Channel, Color, Direction, Link, PortUuid};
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

use crate::config::Config;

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
    PortUpdated(PortUuid),
    /// A port has been removed.
    PortRemoved(PortUuid),
    /// Ports have been reordered.
    PortsReordered,
    /// A bus has been added.
    BusUpdated(BusUuid),
    /// A bus has been removed.
    BusRemoved(BusUuid),
    /// Buses have been reordered.
    BusesReordered,
    /// A link was added.
    LinkUpdated(BusUuid, Link),
    /// A link was removed.
    LinkRemoved(BusUuid, Link),
}

#[derive(Default)]
pub(crate) struct ClientSampling {
    port_samples: Vec<(PortUuid, f32)>,
    bus_samples: Vec<((BusUuid, Link), f32)>,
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
        port_samples: impl IntoIterator<Item = (&'a PortUuid, &'a f32)>,
        bus_samples: impl IntoIterator<Item = (&'a (BusUuid, Link), &'a f32)>,
    ) {
        let mut sampling = self.sampling.lock();

        sampling.port_samples.clear();
        sampling.bus_samples.clear();

        sampling
            .port_samples
            .extend(port_samples.into_iter().map(|(&id, &s)| (id, s)));

        sampling
            .bus_samples
            .extend(bus_samples.into_iter().map(|(&key, &s)| (key, s)));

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
    #[inline]
    pub fn ports(&self) -> &Mutex<HashMap<PortUuid, Port>> {
        &self.inner.ports
    }

    /// Get buses.
    #[inline]
    pub fn buses(&self) -> &Mutex<HashMap<BusUuid, Bus>> {
        &self.inner.buses
    }

    /// Lock and return information on input ports.
    #[inline]
    pub fn shared_ports(&self) -> SharedPorts<'_> {
        let ports = self.inner.ports.lock();
        SharedPorts { ports }
    }

    /// Lock and return information on buses.
    #[inline]
    pub fn shared_buses(&self) -> SharedBuses<'_> {
        let buses = self.inner.buses.lock();
        SharedBuses { buses }
    }

    #[inline]
    pub fn update_client_samples<'a>(
        &self,
        port_samples: impl IntoIterator<Item = (&'a PortUuid, &'a f32)> + Copy,
        bus_samples: impl IntoIterator<Item = (&'a (BusUuid, Link), &'a f32)> + Copy,
    ) {
        self.inner.clients.lock().iter().for_each(|(_, client)| {
            if let Some(client) = client.upgrade() {
                client.update_samples(port_samples, bus_samples);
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
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    ports: MutexGuard<'a, HashMap<PortUuid, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub fn get(&self, port_id: PortUuid) -> Option<&Port> {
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
        port_samples: &mut Vec<(PortUuid, f32)>,
        bus_samples: &mut Vec<((BusUuid, Link), f32)>,
    ) {
        let mut sampling = self.inner.sampling.lock();
        port_samples.extend(sampling.port_samples.drain(..));
        bus_samples.extend(sampling.bus_samples.drain(..));
    }

    /// Update and replace samples.
    #[inline]
    pub fn update_samples<'a>(
        &self,
        port_samples: impl IntoIterator<Item = (&'a PortUuid, &'a f32)>,
        bus_samples: impl IntoIterator<Item = (&'a (BusUuid, Link), &'a f32)>,
    ) {
        self.inner.update_samples(port_samples, bus_samples);
    }

    /// Initialize client with events.
    pub fn initialize(&self) {
        let shared = self.shared();
        let ports = shared.ports().lock();

        let mut queue = self.inner.queue.lock();

        for port in ports.values() {
            queue.push_back(ClientEvent::PortUpdated(port.id));
        }

        for bus in shared.inner.buses.lock().values() {
            queue.push_back(ClientEvent::BusUpdated(bus.id));

            for &link in bus.links.keys() {
                queue.push_back(ClientEvent::LinkUpdated(bus.id, link));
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
    pub fn update_port_state(&self, port_id: PortUuid, f: impl FnOnce(&mut Port)) {
        let shared = self.shared();
        let mut ports = shared.ports().lock();

        let Some(entry) = ports.get_mut(&port_id) else {
            return;
        };

        f(entry);

        self.inner.shared.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Set the volume for a port.
    pub fn add_port(&self, direction: api::Direction, name: &str, channel: Channel, color: Color) {
        let mut ports = self.inner.shared.ports.lock();

        let port_id = PortUuid::new(Uuid::now_v6(&self.inner.shared.machine_id));
        let order = ports.len() as u32;
        ports.insert(
            port_id,
            Port::new(direction, port_id, order, name.to_owned(), channel, color),
        );

        self.inner.shared.notify(ClientEvent::PortUpdated(port_id));
    }

    /// Remove the given port.
    pub fn remove_port(&self, port_id: PortUuid) {
        let mut ports = self.inner.shared.ports.lock();

        if ports.remove(&port_id).is_some() {
            self.inner.shared.notify(ClientEvent::PortRemoved(port_id));
        }
    }

    /// Remove the given port.
    pub fn update_port(&self, port_id: PortUuid, edit: impl FnOnce(&mut Port) -> bool) {
        let mut ports = self.inner.shared.ports.lock();

        let Some(port) = ports.get_mut(&port_id) else {
            return;
        };

        if edit(port) {
            self.inner.shared.notify(ClientEvent::PortUpdated(port_id));
        }
    }

    /// Reorder the given port.
    pub fn reorder_port(&self, port_id: PortUuid, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut ports = self.inner.shared.ports.lock();

        let Some(direction) = ports.get(&port_id).map(|p| p.direction) else {
            return;
        };

        let mut sort = ports
            .values()
            .filter(|p| p.direction == direction)
            .map(|p| (p.order, p.id))
            .collect::<Vec<_>>();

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
            self.inner.shared.notify(ClientEvent::PortsReordered);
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

    /// Set the volume for a port.
    pub fn update_link(&self, bus_id: BusUuid, link: Link, f: impl FnOnce(&mut BusLink)) {
        let shared = self.shared();
        let mut buses = shared.buses().lock();

        let Some(entry) = buses.get_mut(&bus_id) else {
            return;
        };

        let data = match entry.links.entry(link) {
            Entry::Vacant(e) => e.insert(BusLink::default()),
            Entry::Occupied(e) => e.into_mut(),
        };

        f(data);

        self.inner
            .shared
            .notify(ClientEvent::LinkUpdated(bus_id, link));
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
pub struct BusLink {
    /// If the link is enabled.
    pub(crate) enabled: bool,
    /// The volume set on the port.
    pub(crate) gain: f32,
    /// If the port is muted.
    pub(crate) mute: bool,
    /// If the port is soloed.
    pub(crate) solo: bool,
}

impl Default for BusLink {
    #[inline]
    fn default() -> Self {
        Self {
            enabled: false,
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

#[derive(Debug, Clone)]
pub struct Port {
    /// The direction of the port.
    pub direction: Direction,
    /// The port identifier.
    pub id: PortUuid,
    /// Order specification for the port.
    pub order: u32,
    /// The name of the input port.
    pub name: String,
    /// The channel the port is assigned to.
    pub channel: Channel,
    /// The color of the port.
    pub color: Color,
    /// The volume set on the port.
    pub gain: f32,
    /// If the port is muted.
    pub mute: bool,
    /// If the port is soloed.
    pub solo: bool,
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
            gain: 0.0,
            mute: false,
            solo: false,
        }
    }
}

/// A collection of samples.
pub struct Sampling {
    pub(crate) port_samples: Vec<(PortUuid, f32)>,
    pub(crate) bus_samples: Vec<((BusUuid, Link), f32)>,
}

#[derive(Clone, Copy)]
pub(crate) struct Timings {
    pub(crate) sum: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
}

struct SharedInner {
    /// Unique machine identifier.
    machine_id: [u8; 6],
    timings: Mutex<Timings>,
    ports: Mutex<HashMap<PortUuid, Port>>,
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

        Ok(Self {
            inner: Arc::new(SharedInner {
                machine_id: config.machine_id(),
                timings: Mutex::new(Timings {
                    sum: 0,
                    count: 0,
                    min: 0,
                    max: 0,
                }),
                ports: Mutex::new(ports),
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
