use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{Direction, PortUuid};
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

use crate::model::{self, Config};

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
pub enum ClientEvent {
    /// A port has been added.
    PortUpdated(api::Direction, PortUuid),
    /// A port has been removed.
    PortRemoved(api::Direction, PortUuid),
    /// The volume of a port has been changed.
    VolumeChanged(api::Direction, PortUuid, f32),
    /// A link was added.
    LinkAdded(PortUuid, PortUuid),
    /// A link was removed.
    LinkRemoved(PortUuid, PortUuid),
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
    input_samples: Vec<AtomicU32>,
    // Samples sent from the audio backend.
    output_samples: Vec<AtomicU32>,
}

impl ClientInner {
    /// Update samples.
    #[inline]
    pub fn update_samples(&self, inputs: &[f32], outputs: &[f32]) {
        for (v, o) in inputs.iter().zip(&self.input_samples) {
            o.fetch_max(v.to_bits(), Ordering::Relaxed);
        }

        for (v, o) in outputs.iter().zip(&self.output_samples) {
            o.fetch_max(v.to_bits(), Ordering::Relaxed);
        }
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
    /// Lock and return information on input ports.
    pub fn ports(&self) -> SharedPorts<'_> {
        let inputs = self.inner.input_ports.lock();
        let outputs = self.inner.output_ports.lock();
        SharedPorts { inputs, outputs }
    }

    /// Update samples.
    #[inline]
    pub fn update_samples(&self, inputs: &[f32], outputs: &[f32]) {
        for (v, o) in inputs.iter().zip(&self.inner.input_samples) {
            o.fetch_max(v.to_bits(), Ordering::Relaxed);
        }

        for (v, o) in outputs.iter().zip(&self.inner.output_samples) {
            o.fetch_max(v.to_bits(), Ordering::Relaxed);
        }
    }

    /// Collect output samples.
    #[inline]
    pub fn take_samples(&self, inputs: &mut Vec<f32>, outputs: &mut Vec<f32>) {
        inputs.clear();
        inputs.extend(
            self.inner
                .input_samples
                .iter()
                .map(|s| f32::from_bits(s.swap(0, Ordering::Relaxed))),
        );

        outputs.clear();
        outputs.extend(
            self.inner
                .output_samples
                .iter()
                .map(|s| f32::from_bits(s.swap(0, Ordering::Relaxed))),
        );
    }

    pub fn update_client_samples(&self, inputs: &[f32], outputs: &[f32]) {
        self.inner.clients.lock().iter().for_each(|(_, client)| {
            if let Some(client) = client.upgrade() {
                client.update_samples(inputs, outputs);
            }
        });
    }

    /// Write volumes to the given iterator in port uuid order.
    pub fn write_volumes(&self, out: &mut Vec<f32>) {
        let volumes = self.inner.gains.lock();

        out.resize(volumes.len(), 0.0);

        for (o, v) in out.iter_mut().zip(volumes.values()) {
            *o = *v;
        }
    }
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    inputs: MutexGuard<'a, BTreeMap<PortUuid, Port>>,
    outputs: MutexGuard<'a, BTreeMap<PortUuid, Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub fn get(&self, direction: Direction, port_id: PortUuid) -> Option<&Port> {
        match direction {
            Direction::Input => self.inputs.get(&port_id),
            Direction::Output => self.outputs.get(&port_id),
        }
    }

    /// Get a reference to an input port.
    pub fn input(&self, port_id: PortUuid) -> Option<&Port> {
        self.inputs.get(&port_id)
    }

    /// Get a reference to an output port.
    pub fn output(&self, port_id: PortUuid) -> Option<&Port> {
        self.outputs.get(&port_id)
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
                input_samples: (0..64).map(|_| AtomicU32::new(0)).collect(),
                output_samples: (0..64).map(|_| AtomicU32::new(0)).collect(),
            }),
        }
    }

    /// Collect output samples.
    #[inline]
    pub fn take_samples(&self, inputs: &mut Vec<f32>, outputs: &mut Vec<f32>) {
        inputs.clear();
        inputs.extend(
            self.inner
                .input_samples
                .iter()
                .map(|s| f32::from_bits(s.swap(0, Ordering::Relaxed))),
        );

        outputs.clear();
        outputs.extend(
            self.inner
                .output_samples
                .iter()
                .map(|s| f32::from_bits(s.swap(0, Ordering::Relaxed))),
        );
    }

    /// Update and replace samples.
    #[inline]
    pub fn update_samples(&self, inputs: &[f32], outputs: &[f32]) {
        self.inner.update_samples(inputs, outputs);
    }

    /// Initialize client with events.
    pub fn initialize(&self) {
        let shared = self.shared();
        let ports = shared.ports();

        let mut queue = self.inner.queue.lock();

        for port in ports.inputs.values() {
            queue.push_back(ClientEvent::PortUpdated(Direction::Input, port.id));
        }

        for port in ports.outputs.values() {
            queue.push_back(ClientEvent::PortUpdated(Direction::Output, port.id));
        }

        for ((direction, port_id), volume) in shared.inner.gains.lock().iter() {
            queue.push_back(ClientEvent::VolumeChanged(*direction, *port_id, *volume));
        }

        for &(from, to) in shared.inner.links.lock().iter() {
            queue.push_back(ClientEvent::LinkAdded(from, to));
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
    pub fn set_volume(&self, direction: Direction, port_id: PortUuid, volume: f32) {
        self.inner
            .shared
            .gains
            .lock()
            .insert((direction, port_id), volume);
        self.inner.shared.notify(
            self.inner.index,
            ClientEvent::VolumeChanged(direction, port_id, volume),
        );
    }

    /// Set the volume for a port.
    pub fn add_port(&self, direction: api::Direction) {
        let mut ports = match direction {
            api::Direction::Input => self.inner.shared.input_ports.lock(),
            api::Direction::Output => self.inner.shared.output_ports.lock(),
        };

        let port_id = PortUuid::new(Uuid::now_v6(&self.inner.shared.machine_id));
        let n = ports.len();
        let name = format!("{}/{n}", direction.short());
        ports.insert(port_id, Port { id: port_id, name });

        // NB: We include ourselves in the update, since we expect the add port
        // event to be triggered with the chosen name.
        self.inner
            .shared
            .notify(usize::MAX, ClientEvent::PortUpdated(direction, port_id));
    }

    /// Add a link.
    pub fn add_link(&self, from: PortUuid, to: PortUuid) {
        if !self.inner.shared.links.lock().insert((from, to)) {
            return;
        }

        // NB: We include ourselves in the update, since we expect the add port
        // event to be triggered with the chosen name.
        self.inner
            .shared
            .notify(usize::MAX, ClientEvent::LinkAdded(from, to));
    }

    /// Remove a link.
    pub fn remove_link(&self, from: PortUuid, to: PortUuid) {
        if !self.inner.shared.links.lock().remove(&(from, to)) {
            return;
        }

        // NB: We include ourselves in the update, since we expect the add port
        // event to be triggered with the chosen name.
        self.inner
            .shared
            .notify(usize::MAX, ClientEvent::LinkRemoved(from, to));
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

#[derive(Debug, Clone)]
pub struct Port {
    /// The port identifier.
    pub id: PortUuid,
    /// The name of the input port.
    pub name: String,
}

struct SharedInner {
    /// Unique machine identifier.
    machine_id: [u8; 6],
    input_ports: Mutex<BTreeMap<PortUuid, Port>>,
    output_ports: Mutex<BTreeMap<PortUuid, Port>>,
    links: Mutex<BTreeSet<(PortUuid, PortUuid)>>,
    // Output volumes.
    gains: Mutex<BTreeMap<(Direction, PortUuid), f32>>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<ClientInner>>>,
    // Input samples sent from the audio backend.
    input_samples: Vec<AtomicU32>,
    // Samples sent from the audio backend.
    output_samples: Vec<AtomicU32>,
}

impl SharedInner {
    fn notify(&self, this: usize, event: ClientEvent) {
        for (index, client) in self.clients.lock().iter() {
            // Don't notify the client which made the change.
            if index == this {
                continue;
            }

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
        fn to_shared(port: &model::Port) -> Port {
            Port {
                id: port.id,
                name: port.name.clone(),
            }
        }

        let input_ports = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input)
            .map(|p| (p.id, to_shared(p)))
            .collect::<BTreeMap<_, _>>();

        let output_ports = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Output)
            .map(|p| (p.id, to_shared(p)))
            .collect::<BTreeMap<_, _>>();

        let mut gains = BTreeMap::new();

        for (&(direction, port_id), &gain) in config.gains.iter() {
            gains.insert((direction, port_id), gain);
        }

        let links = config.links.clone();

        Ok(Self {
            inner: Arc::new(SharedInner {
                machine_id: config.machine_id(),
                input_ports: Mutex::new(input_ports),
                output_ports: Mutex::new(output_ports),
                links: Mutex::new(links),
                gains: Mutex::new(gains),
                clients: Mutex::new(Slab::new()),
                input_samples: (0..64).map(|_| AtomicU32::new(0)).collect(),
                output_samples: (0..64).map(|_| AtomicU32::new(0)).collect(),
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
