use core::cell::Cell;
use core::fmt;
use core::mem::{self, MaybeUninit};

use core::num::NonZeroU64;
use std::vec::Vec;

use anyhow::{Result, bail};
use protocol::Properties;
use protocol::consts::Activation;
use protocol::ffi;
use protocol::flags::{self};
use protocol::prop::Prop;
use slab::Slab;
use system::{EventFd, Token};

use crate::memory::Region;
use crate::ptr::{atomic, volatile};
use crate::utils;
use crate::{LocalId, Parameters, PeerActivation, Ports, Stats};

/// The driver clock timing for a single processing cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub rate: ffi::Fraction,
    pub duration: u64,
    pub cycle: u32,
}

impl Clock {
    /// The wall-clock time that this cycle represents, in nanoseconds.
    pub fn nanos(&self) -> Option<u64> {
        if self.rate.denom == 0 {
            return None;
        }

        Some(
            self.duration
                .saturating_mul(u64::from(self.rate.num))
                .saturating_mul(1_000_000_000)
                / u64::from(self.rate.denom),
        )
    }
}

/// Collection of data related to client nodes.
pub struct ClientNodes {
    data: Slab<ClientNode>,
}

impl ClientNodes {
    /// Create a new `ClientNodes` instance.
    #[inline]
    pub fn new() -> Self {
        Self { data: Slab::new() }
    }

    /// Insert a new client node into the collection.
    pub(crate) fn insert(&mut self, node: ClientNode) -> ClientNodeId {
        let id = self.data.insert(node);
        ClientNodeId::new(id as u32)
    }

    /// Remove a client node from the collection by its identifier.
    pub(crate) fn remove(&mut self, id: ClientNodeId) -> Option<ClientNode> {
        self.data.try_remove(id.index())
    }

    /// Iterate over all client nodes.
    pub(crate) fn iter(&mut self) -> impl Iterator<Item = &ClientNode> {
        self.data.iter().map(|(_, node)| node)
    }

    /// Iterate over all client nodes mutably.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut ClientNode> {
        self.data.iter_mut().map(|(_, node)| node)
    }

    /// Get a reference to the client node with the given ID.
    #[inline]
    pub fn get(&self, id: ClientNodeId) -> Result<&ClientNode> {
        let Some(node) = self.data.get(id.index()) else {
            bail!("No client node found for id {}", id);
        };

        Ok(node)
    }

    /// Get a mutable reference to the client node with the given ID.
    #[inline]
    pub fn get_mut(&mut self, id: ClientNodeId) -> Result<&mut ClientNode> {
        let Some(node) = self.data.get_mut(id.index()) else {
            bail!("No client node found for id {}", id);
        };

        Ok(node)
    }
}

impl Default for ClientNodes {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// A client node identifier.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct ClientNodeId(u32);

impl ClientNodeId {
    /// Create a new `ClientNodeId` from a `u32`.
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Convert the `ClientNodeId` into a `u32`.
    #[inline]
    pub(crate) fn into_u32(self) -> u32 {
        self.0
    }

    /// Get the index of the client node.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for ClientNodeId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for ClientNodeId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A client node.
#[non_exhaustive]
pub struct ClientNode {
    pub id: LocalId,
    pub activation: Option<Region<ffi::NodeActivation>>,
    pub peer_activations: Vec<PeerActivation>,
    pub ports: Ports,
    pub params: Parameters,
    pub props: Properties,
    pub(super) read_fd: Option<EventFd>,
    pub(super) read_token: Token,
    pub(super) write_fd: Option<EventFd>,
    pub(super) write_token: Token,
    pub(super) io_clock: Option<Region<ffi::IoClock>>,
    pub(super) io_control: Option<Region<[MaybeUninit<u8>]>>,
    pub(super) io_position: Option<Region<ffi::IoPosition>>,
    pub(super) max_input_ports: u32,
    pub(super) max_output_ports: u32,
    modified: bool,
    then: Cell<Option<NonZeroU64>>,
}

unsafe impl Send for ClientNode {}

impl ClientNode {
    /// Get the time that processing started.
    pub fn processing_started(&self) -> Option<NonZeroU64> {
        self.then.get()
    }

    pub(crate) fn new(
        id: LocalId,
        ports: Ports,
        write_token: Token,
        read_token: Token,
    ) -> Result<Self> {
        Ok(Self {
            id,
            ports,
            write_fd: None,
            read_fd: None,
            write_token,
            read_token,
            props: Properties::new(),
            params: Parameters::new(),
            activation: None,
            peer_activations: Vec::new(),
            io_control: None,
            io_clock: None,
            io_position: None,
            max_input_ports: 0,
            max_output_ports: 0,
            modified: true,
            then: Cell::new(None),
        })
    }

    // **There are deliberately no setters for the port maxima.** They are
    // reported as zero, and zero is what refuses `module-link-factory`'s
    // node-to-node path in `pw_impl_node_get_free_port_id` — the one route by
    // which the daemon would ask this client to build a port for itself. A
    // livemix node's ports are the strip layout and are added here, so raising a
    // maximum would only open a door nothing is behind; see the node flags in
    // `Client::client_node_update`, which withdraw the matching claim.

    /// Set one of the node's properties, answering whether it moved.
    pub fn set_prop(&mut self, key: impl AsRef<Prop>, value: &str) -> bool {
        if !self.props.insert(key, value) {
            return false;
        }

        self.modified = true;
        true
    }

    pub fn duration(&self) -> Option<u64> {
        Some(self.clock()?.duration)
    }

    /// The driver clock for the current processing cycle.
    pub fn clock(&self) -> Option<Clock> {
        let io_position = self.io_position.as_ref()?;
        let rate = unsafe { volatile!(io_position, clock.rate).read() };
        let duration = unsafe { volatile!(io_position, clock.duration).read() };
        let cycle = unsafe { volatile!(io_position, clock.cycle).read() };
        Some(Clock {
            rate,
            duration,
            cycle,
        })
    }

    /// Start processing for this node.
    #[must_use = "A cycle that was not triggered must not be processed"]
    pub fn start_process(&self, stats: &mut Stats) -> Result<bool> {
        self.then.set(NonZeroU64::new(utils::get_monotonic_nsec()?));

        let Some(na) = &self.activation else {
            bail!("Missing activation area for node {}", self.id);
        };

        unsafe {
            if !atomic!(na, status).compare_exchange(Activation::TRIGGERED, Activation::AWAKE) {
                stats.not_self_triggered += 1;
                return Ok(false);
            }

            let awake_time = volatile!(na, awake_time)
                .replace(self.then.get().map(NonZeroU64::get).unwrap_or_default());
            volatile!(na, prev_awake_time).write(awake_time);
        }

        for port in self.ports.output_ports() {
            port.recycle_output_buffers();
        }

        Ok(true)
    }

    /// Recycle buffers that have been processed.
    pub fn recycle_buffers(&self) {
        for port in self.ports.output_ports() {
            port.recycle_output_buffers();
        }
    }

    /// The driver that started the cycle this node was last scheduled in, or
    /// `None` before any has.
    pub fn driver_id(&self) -> Option<u32> {
        let na = self.activation.as_ref()?;

        // SAFETY: The activation record is valid for as long as it is held.
        let id = unsafe { volatile!(na, driver_id).read() };

        (id != 0 && id != u32::MAX).then_some(id)
    }

    /// Count down the one extra dependency `node.trigger` gives this node,
    /// answering whether that made it runnable. The client-side half of
    /// `pw_impl_node_trigger`: the same decrement and status change as a peer's
    /// link would make, except that the wakeup it owes is this client's own,
    /// so it is handed back to the caller rather than written to an eventfd.
    ///
    /// When the driver's own count is still outstanding this only takes one off
    /// `pending`, and the driver's wakeup arrives through the eventfd as usual.
    pub fn trigger(&self) -> Result<bool> {
        // Not scheduled yet, so there is nothing to count down.
        let Some(na) = &self.activation else {
            return Ok(false);
        };

        let now = utils::get_monotonic_nsec()?;

        // SAFETY: The activation record is valid for as long as it is held, and
        // this is the protocol `trigger_target_v0`/`_v1` follow on the same
        // fields.
        unsafe {
            if atomic!(na, state[0].pending).fetch_sub(1) != 1 {
                return Ok(false);
            }

            if volatile!(na, server_version).read() < 1 {
                atomic!(na, status).store(Activation::TRIGGERED);
            } else if !atomic!(na, status)
                .compare_exchange(Activation::NOT_TRIGGERED, Activation::TRIGGERED)
            {
                return Ok(false);
            }

            volatile!(na, signal_time).write(now);
        }

        Ok(true)
    }

    /// Whether the graph schedules this node asynchronously.
    pub fn is_async(&self) -> bool {
        let Some(na) = &self.activation else {
            return false;
        };

        // SAFETY: The activation record is valid for as long as it is held.
        let value = unsafe { volatile!(na, flags).read() };
        value.contains(flags::ActivationFlags::ASYNC)
    }

    /// End processing for this node.
    pub fn end_process(&self, stats: &mut Stats) -> Result<Option<u64>> {
        let Some(na) = &self.activation else {
            bail!("Missing activation area for node {}", self.id);
        };

        let now = utils::get_monotonic_nsec()?;

        unsafe {
            if !atomic!(na, status).compare_exchange(Activation::AWAKE, Activation::FINISHED) {
                return Ok(None);
            }

            let server_version = volatile!(na, server_version).read();

            if !self.is_async() || server_version < 1 {
                for a in &self.peer_activations {
                    let signaled = a.trigger(now)?;

                    if signaled {
                        stats.signal_ok += 1;
                        if stats.track_peers {
                            stats.signal_ok_set.insert(a.peer_id);
                        }
                    } else {
                        stats.signal_error += 1;
                        if stats.track_peers {
                            stats.signal_error_set.insert(a.peer_id);
                        }
                    }
                }
            }

            let delta = if let Some(then) = self.then.get() {
                let delta = now.saturating_sub(then.get());
                stats.timing_sum = stats.timing_sum.saturating_add(delta);
                stats.timing_count = stats.timing_count.saturating_add(1);
                Some(delta)
            } else {
                None
            };

            // `now`, not the timestamp taken in `start_process`: that one was
            // already published as `awake_time`, so reusing it here would make
            // every cycle look like it completed instantly. PipeWire derives
            // this node's cpu load from `finish_time - signal_time` (see
            // `calculate_stats` in pipewire's `impl-node.c`) and pw-top shows
            // `finish_time - awake_time` as the BUSY column, both of which read
            // as a constant zero when the start time is written back here.
            let prev_finish_time = volatile!(na, finish_time).replace(now);
            volatile!(na, prev_finish_time).write(prev_finish_time);

            Ok(delta)
        }
    }

    /// Everything the graph schedules this node by, read straight out of the
    /// record it shares with the daemon.
    pub fn report_scheduling(&self) {
        let Some(na) = &self.activation else {
            tracing::debug!(target: "livemix::schedule", node = %self.id, "No activation record");
            return;
        };

        // SAFETY: The activation record is valid for as long as it is held, and
        // every read below is of a field of it.
        unsafe {
            let clock = self.clock();

            tracing::debug!(
                target: "livemix::schedule",
                node = %self.id,
                status = ?atomic!(na, status).load(),
                // Signed, because a `pending` past zero is the fault worth
                // seeing: somebody decremented a counter that was never raised
                // for them, and the wakeup that was owed here went with it.
                required = volatile!(na, state[0].required).read() as i32,
                pending = volatile!(na, state[0].pending).read() as i32,
                is_async = self.is_async(),
                driver_id = volatile!(na, driver_id).read(),
                active_driver_id = volatile!(na, active_driver_id).read(),
                client_version = volatile!(na, client_version).read(),
                server_version = volatile!(na, server_version).read(),
                signal_time = volatile!(na, signal_time).read(),
                awake_time = volatile!(na, awake_time).read(),
                finish_time = volatile!(na, finish_time).read(),
                xrun_count = volatile!(na, xrun_count).read(),
                cycle = ?clock.map(|c| c.cycle),
                duration = ?clock.map(|c| c.duration),
                peers = self.peer_activations.len(),
                "Node",
            );

            for a in &self.peer_activations {
                tracing::debug!(
                    target: "livemix::schedule",
                    node = %self.id,
                    peer = a.peer_id,
                    status = ?atomic!(a.region, status).load(),
                    required = volatile!(a.region, state[0].required).read() as i32,
                    pending = volatile!(a.region, state[0].pending).read() as i32,
                    is_async = volatile!(a.region, flags)
                        .read()
                        .contains(flags::ActivationFlags::ASYNC),
                    driver_id = volatile!(a.region, driver_id).read(),
                    active_driver_id = volatile!(a.region, active_driver_id).read(),
                    signal_time = volatile!(a.region, signal_time).read(),
                    awake_time = volatile!(a.region, awake_time).read(),
                    finish_time = volatile!(a.region, finish_time).read(),
                    "Peer",
                );
            }
        }
    }

    /// Replace the activation area for this node.
    #[inline]
    pub(crate) fn take_activation(&mut self) -> Option<Region<ffi::NodeActivation>> {
        let old = self.activation.take();
        self.update_activation_record();
        old
    }

    /// Replace the activation area for this node.
    #[inline]
    pub(crate) fn replace_activation(
        &mut self,
        activation: Region<ffi::NodeActivation>,
    ) -> Option<Region<ffi::NodeActivation>> {
        let old = self.activation.replace(activation);
        self.update_activation_record();
        old
    }

    /// Take the IO position for this node.
    pub(crate) fn take_io_position(&mut self) -> Option<Region<ffi::IoPosition>> {
        let old = self.io_position.take();
        self.update_activation_record();
        old
    }

    /// Replace the activation area for this node.
    #[inline]
    pub(crate) fn replace_io_position(
        &mut self,
        io_position: Region<ffi::IoPosition>,
    ) -> Option<Region<ffi::IoPosition>> {
        let old = self.io_position.replace(io_position);
        self.update_activation_record();
        old
    }

    /// It is important to update some fields in the activation area when the node is in a certain state.
    fn update_activation_record(&mut self) {
        // NB: Do nothing if there is no activation area.
        let Some(a) = &mut self.activation else {
            return;
        };

        let active_driver_id = unsafe { volatile!(a, active_driver_id) };

        let Some(io_position) = &mut self.io_position else {
            // NB: This is equivalent to SPA_ID_INVALID.
            active_driver_id.write(u32::MAX);
            return;
        };

        let id = unsafe { volatile!(io_position, clock.id).read() };
        active_driver_id.write(id);
    }

    /// Take and return the modified state of the node.
    #[inline]
    pub(super) fn take_modified(&mut self) -> bool {
        let params = self.params.take_modified();
        mem::take(&mut self.modified) | params
    }
}
