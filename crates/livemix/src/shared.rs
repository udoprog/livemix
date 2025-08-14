use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use client::PortId;
use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};
use protocol::consts::Direction;
use slab::Slab;
use tokio::sync::Notify;
use tokio::sync::futures::Notified;

struct ClientInner {
    index: usize,
    // Notification for the given client.
    notify: Notify,
    // Bitset of ports that have been changed.
    changes: AtomicU64,
    // Weak reference to inner collection.
    inner: Weak<Inner>,
}

impl Drop for ClientInner {
    #[inline]
    fn drop(&mut self) {
        // When dropping the last client impl, drop the client from the shared
        // collection.
        let Some(inner) = self.inner.upgrade() else {
            return;
        };

        tracing::info!(client.index = self.index, "Removing client");
        inner.clients.lock().remove(self.index);
    }
}

/// Accessor for full shared state.
pub struct SharedState {
    inner: Arc<Inner>,
}

impl SharedState {
    /// Lock and return information on all ports.
    pub fn ports(&self) -> MappedMutexGuard<'_, [Port]> {
        MutexGuard::map(self.inner.ports.lock(), |ports| ports.as_mut_slice())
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
    fn new(index: usize, inner: Weak<Inner>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                index,
                notify: Notify::new(),
                changes: AtomicU64::new(0),
                inner,
            }),
        }
    }

    /// Get the full shared state.
    pub fn state(&self) -> Option<SharedState> {
        let inner = self.inner.inner.upgrade()?;
        Some(SharedState { inner })
    }

    /// Get the index of the client.
    pub fn index(&self) -> usize {
        self.inner.index
    }

    /// Set the volume for a port.
    pub fn set_volume(&self, port_id: u32, volume: f32) {
        let Some(inner) = self.inner.inner.upgrade() else {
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

            inner.changes.fetch_or(1 << port_id, Ordering::AcqRel);

            inner.notify.notify_one();
        }
    }

    /// Get the volume for the specified port and direction.
    pub fn volume(&self, port_id: u32) -> Option<f32> {
        let inner = self.inner.inner.upgrade()?;
        let volume = inner.volumes.get(port_id as usize)?;
        Some(f32::from_bits(volume.load(Ordering::Acquire)))
    }

    /// Wait until shared state is notified.
    pub fn notified(&self) -> Notified<'_> {
        self.inner.notify.notified()
    }

    pub fn changes(&self) -> u64 {
        self.inner.changes.swap(0, Ordering::AcqRel)
    }
}

struct Port {
    name: String,
    direction: Direction,
    port_id: PortId,
}

struct Inner {
    ports: Mutex<Vec<Port>>,
    // Output volumes.
    volumes: Vec<AtomicU32>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<ClientInner>>>,
}

/// Shared state for the server.
#[derive(Clone)]
pub struct Shared {
    inner: Arc<Inner>,
}

impl Shared {
    /// Construct new shared.
    #[inline]
    pub fn new(volumes: usize) -> Self {
        Self {
            inner: Arc::new(Inner {
                ports: Mutex::new(Vec::new()),
                volumes: (0..volumes).map(|_| AtomicU32::new(0)).collect(),
                clients: Mutex::new(Slab::new()),
            }),
        }
    }

    /// Set up a new client.
    #[inline]
    pub fn client(&self) -> SharedClient {
        let inner = Arc::downgrade(&self.inner);
        let mut clients = self.inner.clients.lock();
        let client = SharedClient::new(clients.vacant_key(), inner);
        clients.insert(Arc::downgrade(&client.inner));
        client
    }
}
