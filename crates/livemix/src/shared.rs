use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::Result;
use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};
use protocol::consts::Direction;
use slab::Slab;
use tokio::sync::Notify;
use tokio::sync::futures::Notified;

use crate::model;

struct ClientInner {
    index: usize,
    // Notification for the given client.
    notify: Notify,
    // Bitset of ports that have been changed.
    changes: AtomicU64,
    added_inputs: AtomicU64,
    added_outputs: AtomicU64,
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
    fn new(index: usize, inner: Weak<Inner>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                index,
                notify: Notify::new(),
                changes: AtomicU64::new(0),
                added_inputs: AtomicU64::new(0),
                added_outputs: AtomicU64::new(0),
                inner,
            }),
        }
    }

    /// Get the full shared state.
    #[inline]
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

    /// Set the volume for a port.
    pub fn add_port(&self, direction: Direction, name: &str) {
        let Some(inner) = self.inner.inner.upgrade() else {
            return;
        };

        let mut ports = match direction {
            Direction::INPUT => inner.input_ports.lock(),
            Direction::OUTPUT => inner.output_ports.lock(),
            _ => return,
        };

        let len = ports.len();

        ports.push(Port {
            name: name.to_string(),
        });

        inner.notify(self.inner.index, |inner| match direction {
            Direction::INPUT => {
                inner.added_inputs.fetch_add(1 << len, Ordering::AcqRel);
            }
            Direction::OUTPUT => {
                inner.added_outputs.fetch_add(1 << len, Ordering::AcqRel);
            }
            _ => {}
        });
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

    pub fn added_inputs(&self) -> u64 {
        self.inner.added_inputs.swap(0, Ordering::AcqRel)
    }

    pub fn added_outputs(&self) -> u64 {
        self.inner.added_outputs.swap(0, Ordering::AcqRel)
    }
}

pub struct Port {
    /// The name of the input port.
    pub name: String,
}

struct Inner {
    input_ports: Mutex<Vec<Port>>,
    output_ports: Mutex<Vec<Port>>,
    // Output volumes.
    volumes: Vec<AtomicU32>,
    // Connected clients to update.
    clients: Mutex<Slab<Weak<ClientInner>>>,
}

impl Inner {
    fn notify(&self, this: usize, set: impl Fn(&ClientInner)) {
        for (index, client) in self.clients.lock().iter() {
            // Don't notify the client which made the change.
            if index == this {
                continue;
            }

            let Some(inner) = client.upgrade() else {
                continue;
            };

            set(&inner);
            inner.notify.notify_one();
        }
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
    pub fn from_config() -> Result<Self> {
        let config = crate::model::from_config()?;

        let mut input_ports = Vec::new();

        for (_, port) in config.input_ports.into_iter().enumerate() {
            input_ports.push(Port { name: port.name });
        }

        let mut output_ports = Vec::new();

        for (_, port) in config.output_ports.into_iter().enumerate() {
            output_ports.push(Port { name: port.name });
        }

        Ok(Self {
            inner: Arc::new(Inner {
                input_ports: Mutex::new(input_ports),
                output_ports: Mutex::new(output_ports),
                volumes: (0..128).map(|_| AtomicU32::new(0)).collect(),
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
    pub fn client(&self) -> SharedClient {
        let inner = Arc::downgrade(&self.inner);
        let mut clients = self.inner.clients.lock();
        let client = SharedClient::new(clients.vacant_key(), inner);
        clients.insert(Arc::downgrade(&client.inner));
        client
    }
}
