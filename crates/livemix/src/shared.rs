use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use client::PortId;
use protocol::consts::Direction;
use tokio::sync::Notify;

struct Inner {
    notify: Notify,
    // Input volumes.
    inputs: Vec<AtomicU32>,
    // Output volumes.
    outputs: Vec<AtomicU32>,
    // Bitset of ports that have been changed.
    changes: AtomicU64,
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
                notify: Notify::new(),
                inputs: (0..inputs).map(|_| AtomicU32::new(0)).collect(),
                outputs: (0..outputs).map(|_| AtomicU32::new(0)).collect(),
                changes: AtomicU64::new(0),
            }),
        }
    }

    /// Set the volume for a port.
    pub fn set_volume(&self, direction: Direction, port_id: PortId, volume: f32) {
        let volumes = match direction {
            Direction::INPUT => &self.inner.inputs,
            Direction::OUTPUT => &self.inner.outputs,
            _ => return,
        };

        if let Some(v) = volumes.get(port_id.index() as usize) {
            v.store(volume.to_bits(), Ordering::Release);
        }

        self.inner
            .changes
            .fetch_or(1 << port_id.index(), Ordering::Release);
        self.inner.notify.notify_one();
    }

    /// Get the volume for the specified port and direction.
    #[inline]
    pub fn volume(&self, direction: Direction, port_id: usize) -> Option<f32> {
        let volumes = match direction {
            Direction::INPUT => &self.inner.inputs,
            Direction::OUTPUT => &self.inner.outputs,
            _ => return None,
        };

        let volume = volumes.get(port_id)?;
        Some(f32::from_bits(volume.load(Ordering::Acquire)))
    }

    /// Wait until shared state is notified.
    pub async fn notified(&self) -> u64 {
        self.inner.notify.notified().await;
        let changes = self.inner.changes.swap(0, Ordering::AcqRel);
        changes
    }
}
