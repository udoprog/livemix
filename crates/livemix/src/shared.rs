use std::future;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use api::{Direction, PortId};
use bittle::Bits;
use parking_lot::{Mutex, MutexGuard};
use slab::Slab;
use system::EventFd;
use tokio::sync::Notify;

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

struct ClientInner {
    index: usize,
    // Weak reference to inner collection.
    shared: Arc<SharedInner>,
    // How to notify the specific client.
    notify: ClientNotify,
    // Bitset of ports that have been changed.
    volumes: AtomicU64,
    // Bitset of input ports that have been changed.
    input_ports: AtomicU64,
    // Bitset of output ports that have been changed.
    output_ports: AtomicU64,
    // The current mask of changes.
    mask: AtomicU64,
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

    /// Iterate over input volumes.
    pub fn volumes(&self) -> impl Iterator<Item = (u32, f32)> + '_ {
        self.inner
            .volumes
            .iter()
            .enumerate()
            .filter_map(|(index, volume)| {
                let volume = f32::from_bits(volume.load(Ordering::Acquire));
                Some((index as u32, volume))
            })
    }
}

/// Shared access to input and output ports.
pub struct SharedPorts<'a> {
    inputs: MutexGuard<'a, Slab<Port>>,
    outputs: MutexGuard<'a, Slab<Port>>,
}

impl SharedPorts<'_> {
    /// Get a reference to a port.
    pub fn get(&self, direction: Direction, port_id: PortId) -> Option<&Port> {
        match direction {
            Direction::Input => self.inputs.get(port_id.index()),
            Direction::Output => self.outputs.get(port_id.index()),
        }
    }

    /// Get a reference to an input port.
    pub fn input(&self, port_id: PortId) -> Option<&Port> {
        self.inputs.get(port_id.index())
    }

    /// Get a reference to an output port.
    pub fn output(&self, port_id: PortId) -> Option<&Port> {
        self.outputs.get(port_id.index())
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
                volumes: AtomicU64::new(0),
                input_ports: AtomicU64::new(0),
                output_ports: AtomicU64::new(0),
                mask: AtomicU64::new(0),
            }),
        }
    }

    /// Mark the client as initialized, which will cause all updates to be signaled.
    #[inline]
    pub fn initialize(&self) {
        let mask = ClientMask::ALL;
        self.inner.volumes.store(u64::MAX, Ordering::SeqCst);
        self.inner.input_ports.store(u64::MAX, Ordering::SeqCst);
        self.inner.output_ports.store(u64::MAX, Ordering::SeqCst);
        self.inner.mask.store(mask.into_raw(), Ordering::SeqCst);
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
    pub fn set_volume(&self, port_id: PortId, volume: f32) {
        if let Some(v) = self.inner.shared.volumes.get(port_id.index()) {
            v.store(volume.to_bits(), Ordering::Release);
        }

        for (index, client) in self.inner.shared.clients.lock().iter() {
            // Don't notify the client which made the change.
            if index == self.inner.index {
                continue;
            }

            let Some(inner) = client.upgrade() else {
                continue;
            };

            inner
                .volumes
                .fetch_or(1 << port_id.index(), Ordering::AcqRel);
            inner
                .mask
                .fetch_or(ClientMask::VOLUMES.into_raw(), Ordering::AcqRel);
            inner.notify.notify();
        }
    }

    /// Set the volume for a port.
    pub fn add_port(&self, direction: api::Direction) {
        let mut ports = match direction {
            api::Direction::Input => self.inner.shared.input_ports.lock(),
            api::Direction::Output => self.inner.shared.output_ports.lock(),
        };

        let port_id = PortId::new(ports.vacant_key() as u32);
        let name = format!("{}/{port_id}", direction.short());
        ports.insert(Port { id: port_id, name });

        // NB: We include ourselves in the update, since we expect the add port
        // event to be triggered with the chosen name.
        self.inner
            .shared
            .notify(usize::MAX, ClientMask::PORTS, |client| match direction {
                api::Direction::Input => {
                    client
                        .input_ports
                        .fetch_or(1 << port_id.index(), Ordering::AcqRel);
                }
                api::Direction::Output => {
                    client
                        .output_ports
                        .fetch_or(1 << port_id.index(), Ordering::AcqRel);
                }
            });
    }

    /// Return the set of volumes that have been changed.
    pub fn volumes(&self) -> impl Iterator<Item = PortId> + '_ {
        self.inner
            .volumes
            .swap(0, Ordering::AcqRel)
            .iter_ones()
            .map(PortId::new)
    }

    /// Return modified ports.
    pub fn modified_ports(&self) -> impl Iterator<Item = (Direction, PortId)> + '_ {
        let a = self
            .inner
            .input_ports
            .swap(0, Ordering::AcqRel)
            .iter_ones()
            .map(|port_id| (Direction::Input, PortId::new(port_id)));

        let b = self
            .inner
            .output_ports
            .swap(0, Ordering::AcqRel)
            .iter_ones()
            .map(|port_id| (Direction::Output, PortId::new(port_id)));

        a.chain(b)
    }

    /// Get the volume for the specified port and direction.
    pub fn volume(&self, port_id: PortId) -> Option<f32> {
        let volume = self.inner.shared.volumes.get(port_id.index())?;
        Some(f32::from_bits(volume.load(Ordering::Acquire)))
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

    pub fn mask(&self) -> ClientMask {
        ClientMask::from_raw(self.inner.mask.swap(0, Ordering::AcqRel))
    }
}

#[derive(Clone)]
pub struct Port {
    /// The port identifier.
    pub id: PortId,
    /// The name of the input port.
    pub name: String,
}

struct SharedInner {
    input_ports: Mutex<Slab<Port>>,
    output_ports: Mutex<Slab<Port>>,
    // Output volumes.
    volumes: Vec<AtomicU32>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<ClientInner>>>,
}

impl SharedInner {
    fn notify(&self, this: usize, mask: ClientMask, mut f: impl FnMut(&ClientInner)) {
        for (index, client) in self.clients.lock().iter() {
            // Don't notify the client which made the change.
            if index == this {
                continue;
            }

            let Some(inner) = client.upgrade() else {
                continue;
            };

            f(&inner);
            inner.mask.fetch_or(mask.into_raw(), Ordering::AcqRel);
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
            .map(|p| (p.id.index(), to_shared(p)))
            .collect::<Slab<_>>();
        let output_ports = config
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Output)
            .map(|p| (p.id.index(), to_shared(p)))
            .collect::<Slab<_>>();

        let mut volumes = (0..128).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();

        for (&(direction, port_id), &gain) in config.port_gains.iter() {
            let gain = f32::to_bits(gain);

            if direction == Direction::Output
                && let Some(v) = volumes.get_mut(port_id.index())
            {
                *v = AtomicU32::new(gain);
            }
        }

        Ok(Self {
            inner: Arc::new(SharedInner {
                input_ports: Mutex::new(input_ports),
                output_ports: Mutex::new(output_ports),
                volumes,
                clients: Mutex::new(Slab::new()),
            }),
        })
    }

    /// Serialize the configuration to JSON.
    pub fn serialize(&self) -> Result<model::Config> {
        let mut config = model::Config::default();

        for (_, port) in self.inner.input_ports.lock().iter() {
            config.ports.push(model::Port {
                direction: Direction::Input,
                id: port.id,
                name: port.name.clone(),
            });
        }

        for (_, port) in self.inner.output_ports.lock().iter() {
            config.ports.push(model::Port {
                direction: Direction::Output,
                id: port.id,
                name: port.name.clone(),
            });
        }

        Ok(config)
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
