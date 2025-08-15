use std::future;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use bittle::Bits;
use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};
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
        /// Input ports have changed.
        INPUT_PORTS = 1 << 1;
        /// Output ports have changed.
        OUTPUT_PORTS = 1 << 2;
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
    shared: Weak<SharedInner>,
    // How to notify the specific client.
    notify: ClientNotify,
    // Bitset of ports that have been changed.
    volumes: AtomicU64,
    // The current mask of changes.
    mask: AtomicU64,
}

impl Drop for ClientInner {
    #[inline]
    fn drop(&mut self) {
        // When dropping the last client impl, drop the client from the shared
        // collection.
        let Some(shared) = self.shared.upgrade() else {
            return;
        };

        tracing::info!(client.index = self.index, "Removing client");
        shared.clients.lock().remove(self.index);
    }
}

/// Accessor for full shared state.
pub struct SharedState {
    inner: Arc<SharedInner>,
}

impl SharedState {
    /// Lock and return information on input ports.
    pub fn input_ports(&self) -> MappedMutexGuard<'_, [Port]> {
        MutexGuard::map(self.inner.input_ports.lock(), |ports| ports.as_mut_slice())
    }

    /// Lock and return information on output ports.
    pub fn output_ports(&self) -> MappedMutexGuard<'_, [Port]> {
        MutexGuard::map(self.inner.output_ports.lock(), |ports| ports.as_mut_slice())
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

/// A shared client.
#[derive(Clone)]
pub struct SharedClient {
    inner: Arc<ClientInner>,
}

impl SharedClient {
    #[inline]
    fn new(index: usize, shared: Weak<SharedInner>, notify: ClientNotify) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                index,
                shared,
                notify,
                volumes: AtomicU64::new(0),
                mask: AtomicU64::new(0),
            }),
        }
    }

    /// Mark the client as initialized, which will cause all updates to be signaled.
    #[inline]
    pub fn initialize(&self) {
        let mask = ClientMask::ALL;
        self.inner.volumes.store(u64::MAX, Ordering::SeqCst);
        self.inner.mask.store(mask.into_raw(), Ordering::SeqCst);
    }

    /// Get the full shared state.
    #[inline]
    pub fn state(&self) -> Option<SharedState> {
        let inner = self.inner.shared.upgrade()?;
        Some(SharedState { inner })
    }

    /// Get the index of the client.
    pub fn index(&self) -> usize {
        self.inner.index
    }

    /// Set the volume for a port.
    pub fn set_volume(&self, port_id: u32, volume: f32) {
        let Some(inner) = self.inner.shared.upgrade() else {
            return;
        };

        if let Some(v) = inner.volumes.get(port_id as usize) {
            v.store(volume.to_bits(), Ordering::Release);
        }

        for (index, client) in inner.clients.lock().iter() {
            // Don't notify the client which made the change.
            if index == self.inner.index {
                continue;
            }

            let Some(inner) = client.upgrade() else {
                continue;
            };

            inner.volumes.fetch_or(1 << port_id, Ordering::AcqRel);
            inner
                .mask
                .fetch_or(ClientMask::VOLUMES.into_raw(), Ordering::AcqRel);
            inner.notify.notify();
        }
    }

    /// Set the volume for a port.
    pub fn add_port(&self, direction: api::Direction) {
        let Some(inner) = self.inner.shared.upgrade() else {
            return;
        };

        let (mut ports, mask) = match direction {
            api::Direction::Input => (inner.input_ports.lock(), ClientMask::INPUT_PORTS),
            api::Direction::Output => (inner.output_ports.lock(), ClientMask::OUTPUT_PORTS),
        };

        let name = format!("{}/{}", direction.short(), ports.len());
        ports.push(Port { name });
        inner.notify(usize::MAX, mask);
    }

    /// Return the set of volumes that have been changed.
    pub fn volumes(&self) -> impl Iterator<Item = u32> + '_ {
        self.inner.volumes.swap(0, Ordering::AcqRel).iter_ones()
    }

    /// Get the volume for the specified port and direction.
    pub fn volume(&self, port_id: u32) -> Option<f32> {
        let inner = self.inner.shared.upgrade()?;
        let volume = inner.volumes.get(port_id as usize)?;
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
    /// The name of the input port.
    pub name: String,
}

struct SharedInner {
    input_ports: Mutex<Vec<Port>>,
    output_ports: Mutex<Vec<Port>>,
    // Output volumes.
    volumes: Vec<AtomicU32>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<ClientInner>>>,
}

impl SharedInner {
    fn notify(&self, this: usize, mask: ClientMask) {
        for (index, client) in self.clients.lock().iter() {
            // Don't notify the client which made the change.
            if index == this {
                continue;
            }

            let Some(inner) = client.upgrade() else {
                continue;
            };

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
        let mut input_ports = Vec::new();

        for (_, port) in config.input_ports.iter().enumerate() {
            input_ports.push(Port {
                name: port.name.clone(),
            });
        }

        let mut output_ports = Vec::new();

        for (_, port) in config.output_ports.iter().enumerate() {
            output_ports.push(Port {
                name: port.name.clone(),
            });
        }

        let mut volumes = (0..128).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();

        for (&(direction, index), &gain) in config.port_gains.iter() {
            let gain = f32::to_bits(gain);

            if direction != model::Direction::Output {
                continue;
            }

            let Some(v) = volumes.get_mut(index as usize) else {
                continue;
            };

            *v = AtomicU32::new(gain);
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

        for port in self.inner.input_ports.lock().iter() {
            config.input_ports.push(model::Port {
                name: port.name.clone(),
            });
        }

        for port in self.inner.output_ports.lock().iter() {
            config.output_ports.push(model::Port {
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
        let inner = Arc::downgrade(&self.inner);
        let mut clients = self.inner.clients.lock();
        let client = SharedClient::new(clients.vacant_key(), inner, notify);
        clients.insert(Arc::downgrade(&client.inner));
        client
    }
}
