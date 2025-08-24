use std::collections::VecDeque;
use std::future;
use std::sync::{Arc, Weak};

use api::{BusUuid, ControlGroupUuid, ControlTarget, Link, PortUuid};
use parking_lot::Mutex;
use system::EventFd;
use tokio::sync::Notify;

use super::{SharedState, shared};

pub(super) enum ClientNotify {
    /// Asynchronous notification.
    Notify(Notify),
    /// Write to event fd.
    EventFd(Arc<EventFd>),
}

impl ClientNotify {
    #[inline]
    pub(super) fn notify(&self) {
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
    /// A control target was assigned to a group.
    ControlTargetAssigned(ControlGroupUuid, ControlTarget),
    /// A control target was unassigned from a group.
    ControlTargetUnassigned(ControlGroupUuid, ControlTarget),
    /// A control target was removed from all groups.
    ControlTargetRemoved(ControlTarget),
}

#[derive(Default)]
pub(crate) struct ClientSampling {
    port_samples: Vec<(PortUuid, f32)>,
    bus_samples: Vec<((BusUuid, Link), f32)>,
}

pub(super) struct Inner {
    index: usize,
    // Weak reference to inner collection.
    shared: Arc<shared::Inner>,
    // How to notify the specific client.
    notify: ClientNotify,
    // Queue of client events.
    queue: Mutex<VecDeque<ClientEvent>>,
    // Input samples sent from the audio backend.
    sampling: Mutex<ClientSampling>,
    // Notification send when samples have been updated.
    samples_notify: Notify,
}

impl Inner {
    /// Send a client event.
    #[inline]
    pub(crate) fn send(&self, event: ClientEvent) {
        self.queue.lock().push_back(event);
        self.notify.notify();
    }

    /// Update samples.
    #[inline]
    pub(crate) fn update_samples<'a>(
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

impl Drop for Inner {
    #[inline]
    fn drop(&mut self) {
        tracing::info!(client.index = self.index, "Removing client");
        self.shared.remove_client(self.index);
    }
}

/// A shared client.
#[derive(Clone)]
pub struct SharedClient {
    inner: Arc<Inner>,
}

impl SharedClient {
    #[inline]
    pub(super) fn new(index: usize, shared: Arc<shared::Inner>, notify: ClientNotify) -> Self {
        Self {
            inner: Arc::new(Inner {
                index,
                shared,
                notify,
                queue: Mutex::new(VecDeque::new()),
                sampling: Mutex::new(ClientSampling::default()),
                samples_notify: Notify::new(),
            }),
        }
    }

    /// Downgrade inner client.
    #[inline]
    pub(super) fn downgrade(&self) -> Weak<Inner> {
        Arc::downgrade(&self.inner)
    }

    /// Get a notification for when samples have been updated.
    #[inline]
    pub(crate) async fn samples_notified(&self) {
        self.inner.samples_notify.notified().await;
    }

    /// Collect output samples.
    #[inline]
    pub(crate) fn take_samples(
        &self,
        port_samples: &mut Vec<(PortUuid, f32)>,
        bus_samples: &mut Vec<((BusUuid, Link), f32)>,
    ) {
        let mut sampling = self.inner.sampling.lock();
        port_samples.extend(sampling.port_samples.drain(..));
        bus_samples.extend(sampling.bus_samples.drain(..));
    }

    /// Initialize client with events.
    pub(crate) fn initialize(&self) {
        let shared = self.shared();

        let mut queue = self.inner.queue.lock();

        for port in shared.ports().lock().values() {
            queue.push_back(ClientEvent::PortUpdated(port.id));
        }

        for bus in shared.buses().lock().values() {
            queue.push_back(ClientEvent::BusUpdated(bus.id));

            for &link in bus.links.keys() {
                queue.push_back(ClientEvent::LinkUpdated(bus.id, link));
            }
        }

        for (&group_id, group) in shared.control_groups().read().groups.iter() {
            for &target in &group.targets {
                queue.push_back(ClientEvent::ControlTargetAssigned(group_id, target));
            }
        }
    }

    /// Get the next event for the client.
    #[inline]
    pub(crate) fn next(&self) -> Option<ClientEvent> {
        self.inner.queue.lock().pop_front()
    }

    /// Get the full shared state.
    #[inline]
    pub(crate) fn shared(&self) -> SharedState<'_> {
        SharedState::new(&self.inner.shared)
    }

    /// Get the index of the client.
    pub(crate) fn index(&self) -> usize {
        self.inner.index
    }

    /// Return a future that can be awaited for notification.
    ///
    /// Note that if this client is not an asynchronous client, this will block
    /// forever.
    pub(crate) async fn notified(&self) {
        match &self.inner.notify {
            ClientNotify::Notify(notify) => notify.notified().await,
            ClientNotify::EventFd(..) => future::pending().await,
        }
    }
}
