use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use client::PortId;
use parking_lot::Mutex;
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

    /// Get the index of the client.
    pub fn index(&self) -> usize {
        self.inner.index
    }

    /// Set the volume for a port.
    pub fn set_volume(&self, direction: Direction, port_id: PortId, volume: f32) {
        let Some(inner) = self.inner.inner.upgrade() else {
            return;
        };

        let volumes = match direction {
            Direction::INPUT => &inner.inputs,
            Direction::OUTPUT => &inner.outputs,
            _ => return,
        };

        if let Some(v) = volumes.get(port_id.index() as usize) {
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

            inner
                .changes
                .fetch_or(1 << port_id.index(), Ordering::AcqRel);

            inner.notify.notify_one();
        }
    }

    /// Get the volume for the specified port and direction.
    pub fn volume(&self, direction: Direction, port_id: usize) -> Option<f32> {
        let inner = self.inner.inner.upgrade()?;

        let volumes = match direction {
            Direction::INPUT => &inner.inputs,
            Direction::OUTPUT => &inner.outputs,
            _ => return None,
        };

        let volume = volumes.get(port_id)?;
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

struct Inner {
    // Input volumes.
    inputs: Vec<AtomicU32>,
    // Output volumes.
    outputs: Vec<AtomicU32>,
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
    pub fn new(inputs: usize, outputs: usize) -> Self {
        Self {
            inner: Arc::new(Inner {
                inputs: (0..inputs).map(|_| AtomicU32::new(0)).collect(),
                outputs: (0..outputs).map(|_| AtomicU32::new(0)).collect(),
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
