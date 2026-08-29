//! The seam between the mixer and whatever delivers audio to it.

use anyhow::Result;

use super::{EventSource, Events};

/// What one publish of a run of messages actually did.
///
/// **The third field is the whole reason this is not a pair.** A cycle that
/// published nothing can mean two opposite things: the buffer was not available
/// this time, which is transient and where carrying the run is right; or the
/// message at the head is larger than any buffer this port will ever offer, in
/// which case carrying it blocks every message behind it for the life of the
/// process. Both used to come back as a zero, so the mixer could not tell them
/// apart and always chose to carry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Published {
    /// How many messages went out, which is what [`Events::commit`] carries the
    /// tail from.
    pub(crate) sent: usize,
    /// Peers that had not read the block they were given before this one
    /// replaced it.
    pub(crate) stalled: u32,
    /// **The head does not fit an empty buffer**, so no cycle will ever carry
    /// it. The mixer drops and counts it rather than holding the channel.
    pub(crate) unsendable: bool,
}

/// A transport-local port index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct PortIndex(u32);

impl PortIndex {
    #[inline]
    pub(crate) fn new(index: u32) -> Self {
        Self(index)
    }

    #[inline]
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// The driver clock as of the current cycle.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clock {
    pub(crate) rate: u32,
    pub(crate) duration: usize,
    pub(crate) cycle: u32,
    pub(crate) nanos: Option<u64>,
}

/// The format the control plane negotiated for one channel.
#[cfg_attr(
    not(unix),
    allow(dead_code, reason = "only a graph has a port that carries MIDI")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Audio { rate: u32 },
    Midi,
}

/// Why a cycle could not obtain a buffer for an output channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Acquire {
    Busy,
    Unnegotiated,
}

/// A buffer the transport acquired for this cycle and still owns.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Acquired(u32);

impl Acquired {
    #[inline]
    pub(crate) fn new(index: u32) -> Self {
        Self(index)
    }

    #[inline]
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// One source`s contribution to an input port for this cycle.
#[cfg_attr(
    not(unix),
    allow(
        dead_code,
        reason = "only a graph has a source that has not started yet"
    )
)]
pub(crate) enum Delivery<'a> {
    Block(&'a [f32]),
    Events(&'a mut dyn EventSource),
    Missed,
    Inactive,
}

/// The sources feeding one input port this cycle.
pub(crate) trait Deliveries {
    /// Say what this channel carries, before anything is pulled from it.
    fn carries_events(&mut self, events: bool);

    /// The next source's contribution, or `None` once every source feeding this
    /// port has been offered.
    fn next(&mut self) -> Option<Delivery<'_>>;
}

/// Whatever moves audio in and out of the mixer for one graph cycle.
pub(crate) trait Transport {
    /// The driver clock, or `None` if it is not configured yet.
    fn clock(&self) -> Option<Clock>;

    /// Open the cycle. `false` means this cycle is not ours to run and nothing
    /// should be acquired for it.
    fn start_cycle(&mut self) -> Result<bool>;

    /// Close the cycle, returning how long it took, if that is observable.
    fn end_cycle(&mut self) -> Result<Option<u64>>;

    /// Visit every input port in turn with the sources feeding it.
    fn inputs(
        &mut self,
        cycle: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()>;

    /// Visit every output port in turn.
    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex));

    /// Whether anything is reading this port.
    fn has_peers(&self, port: PortIndex) -> bool;

    /// Take a buffer for `port` for this cycle, along with how many samples it
    /// can hold. A capacity below the cycle's duration would silently truncate
    /// the tail of the block, which the mixer counts.
    fn acquire(&mut self, port: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire>;

    /// Hand a finished block back and publish it.
    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32;

    /// Hand a finished run of messages back and publish it.
    fn publish_events(&mut self, acquired: Acquired, events: &Events) -> Published;

    /// Give a buffer back without publishing anything through it.
    ///
    /// **A cycle with nothing to say is not a cycle with something empty to
    /// say.** An audio port always has a block, so it always publishes; a MIDI
    /// port usually has no messages at all, and an empty `SPA_TYPE_Sequence` is
    /// not a smaller version of a message -- it is a handover that says nothing
    /// and that a peer is entitled to ignore. PipeWire's control mixer does
    /// ignore it, and ignores it *without* marking the slot consumed, so every
    /// empty publish was a buffer the peer would never hand back. See
    /// `format::add_port_params`.
    fn release(&mut self, acquired: Acquired);
}
