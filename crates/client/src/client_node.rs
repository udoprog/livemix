use core::cell::Cell;
use core::fmt;
use core::mem::{self, MaybeUninit};

use core::num::NonZeroU64;
use std::collections::{BTreeMap, HashSet};
use std::collections::{BTreeSet, HashMap};
use std::vec::Vec;

use anyhow::{Result, bail};
use pod::{AsSlice, DynamicBuf, Object};
use protocol::Properties;
use protocol::consts::{self, Activation};
use protocol::ffi;
use protocol::flags::{self, Status};
use protocol::id::{self, Param};
use protocol::prop::Prop;
use slab::Slab;
use system::{EventFd, Token};

use crate::activation;
use crate::memory::Region;
use crate::ptr::{atomic, volatile};
use crate::utils;
use crate::{LocalId, Parameters, PeerActivation, PortId, Ports, Stats};

/// The driver clock timing for a single processing cycle.
///
/// In PipeWire the graph runs at a single negotiated clock: `duration` is the
/// number of samples in the current cycle and `rate` is the clock rate
/// expressed as a fraction of *seconds per sample* (e.g. `1 / 48000`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    /// Clock rate as a fraction of seconds per sample (`num / denom`).
    pub rate: ffi::Fraction,
    /// Duration of the current cycle, in samples.
    pub duration: u64,
    /// Graph cycle counter, incremented each cycle. Its low bit selects the
    /// active slot of an async buffer IO area.
    pub cycle: u32,
}

impl Clock {
    /// The wall-clock time that this cycle represents, in nanoseconds.
    ///
    /// This is `duration * rate` scaled to nanoseconds. Returns `None` if the
    /// clock rate has not been configured yet (a zero denominator).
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
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    /// Convert the `ClientNodeId` into a `u32`.
    #[inline]
    pub(crate) fn into_u32(self) -> u32 {
        self.0
    }

    /// Get the index of the client node.
    ///
    /// Since it was constructed from a `u32`, it can always be safely coerced
    /// into one.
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
    /// The unique identifier for this node.
    pub id: LocalId,
    /// Activation record for this node.
    pub activation: Option<Region<ffi::NodeActivation>>,
    /// Activation records for dependent nodes.
    pub peer_activations: Vec<PeerActivation>,
    /// Ports associated with the client node.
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

    /// Set max input ports.
    pub fn set_max_input_ports(&mut self, value: u32) {
        self.max_input_ports = value;
        self.modified = true;
    }

    /// Set max output ports.
    pub fn set_max_output_ports(&mut self, value: u32) {
        self.max_output_ports = value;
        self.modified = true;
    }

    /// Set one of the node's properties, answering whether it moved.
    ///
    /// A method rather than reaching into `props`, for the reason the two above
    /// are: what the server is told is only re-sent when the node says it has
    /// been modified, so a property written directly is one the graph never
    /// hears about. Answering whether it changed is what lets a caller restate
    /// its properties on every pass and still send nothing when they agree.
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
    ///
    /// This reads both the cycle `duration` (in samples) *and* the clock `rate`
    /// (seconds per sample) so that the wall-clock time a process call
    /// represents can be derived through [`Clock::nanos`].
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
    ///
    /// Returns whether this node actually owns the cycle. A node that was not
    /// in the `TRIGGERED` state was not woken for this cycle -- the wakeup was
    /// spurious, or the graph moved on without us -- and the caller must skip
    /// processing entirely rather than run a half cycle.
    ///
    /// Running anyway would acquire output buffers without having recycled the
    /// previous cycle's, and [`ClientNode::end_process`] would then decline to
    /// signal any peer, so nothing would ever hand those buffers back.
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

    /// End processing for this node.
    pub fn end_process(&self, stats: &mut Stats) -> Result<Option<u64>> {
        let Some(na) = &self.activation else {
            bail!("Missing activation area for node {}", self.id);
        };

        let now = utils::get_monotonic_nsec()?;

        unsafe {
            // The status is driven to FINISHED unconditionally, so a node that
            // missed its AWAKE transition still ends the cycle in a state the
            // next trigger can move out of. Only the peer signalling is gated on
            // having actually owned the cycle.
            let was_awake =
                unsafe { atomic!(na, status).swap(Activation::FINISHED) } == Activation::AWAKE;

            if was_awake {
                for a in &self.peer_activations {
                    unsafe {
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
    ///
    /// **The parameters are part of it**, because they are part of what an
    /// update carries: `client_node_update` sends the whole param list, so a
    /// param that moved is a node that moved. Left out, a param *restated* — a
    /// volume followed as a fader moves — was written into the collection,
    /// announced to nobody, and served to the next reader as whatever it said
    /// when something else happened to mark the node dirty. It is the same trap
    /// [`ClientNode::set_prop`] exists to close, one field along.
    ///
    /// Both are taken whatever the first answers, so neither flag can be left
    /// standing to fire an update nothing asked for.
    #[inline]
    pub(super) fn take_modified(&mut self) -> bool {
        let params = self.params.take_modified();
        mem::take(&mut self.modified) | params
    }
}
