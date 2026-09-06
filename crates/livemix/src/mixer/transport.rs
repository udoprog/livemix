//! The seam between the mixer and whatever delivers audio to it.

use anyhow::Result;

use super::{EventSource, Events};

/// What one publish of a run of messages did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Published {
    pub(crate) sent: usize,
    pub(crate) stalled: u32,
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

/// **The virtual instrument's strikes, as the cycle sees them.** What the port
/// carries was decided when the person named a MIDI device on it - so this
/// answers no question about the format, and it is the port's one source for
/// this cycle and is offered once.
///
/// It lives here rather than with the PipeWire transport because nothing about
/// it is PipeWire's: it is a byte ring this process wrote and a `Delivery` the
/// mixer reads. That is what lets the rig hand a real strike queue to a real
/// cycle - see `mixer::tests`' `a_strike_...` tests, which are the only place
/// the whole injection path is driven, since wiring the queue to a port index
/// needs a stream nothing here can stand up.
pub(crate) struct InjectedDeliveries<'a> {
    source: Option<&'a mut dyn EventSource>,
}

impl<'a> InjectedDeliveries<'a> {
    pub(crate) fn new(source: &'a mut dyn EventSource) -> Self {
        Self {
            source: Some(source),
        }
    }
}

impl Deliveries for InjectedDeliveries<'_> {
    fn carries_events(&mut self, _: bool) {}

    fn next(&mut self) -> Option<Delivery<'_>> {
        Some(Delivery::Events(self.source.take()?))
    }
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
    fn release(&mut self, acquired: Acquired);
}
