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

/// Drains the virtual instrument once and replays it to each destination,
/// retaining held notes so removing one destination can release just its notes.
/// This crossing is platform-neutral: the cycle rig uses the same byte queue
/// and delivery path as the backend, without needing a live PipeWire stream.
pub(crate) struct Injection {
    pub(crate) ports: Vec<PortIndex>,
    pub(crate) source: crate::network::Receiver,
    events: super::Events,
    held: Vec<(PortIndex, super::Notes)>,
}

impl Injection {
    pub(crate) fn new(ports: Vec<PortIndex>, source: crate::network::Receiver) -> Self {
        let held = ports
            .iter()
            .map(|&port| (port, super::Notes::default()))
            .collect();
        Self {
            ports,
            source,
            events: super::Events::default(),
            held,
        }
    }

    pub(crate) fn retarget(&mut self, ports: Vec<PortIndex>) -> Vec<(PortIndex, super::Notes)> {
        let mut old = core::mem::take(&mut self.held);
        self.held = ports
            .iter()
            .map(
                |&port| match old.iter().position(|(held, _)| *held == port) {
                    Some(at) => old.swap_remove(at),
                    None => (port, super::Notes::default()),
                },
            )
            .collect();
        self.ports = ports;
        old
    }

    pub(crate) fn take_notes(&mut self, port: PortIndex) -> Option<super::Notes> {
        let (_, notes) = self.held.iter_mut().find(|(held, _)| *held == port)?;
        Some(core::mem::take(notes))
    }

    pub(crate) fn visit(&mut self, visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries)) {
        self.events.begin();
        EventSource::drain(&mut self.source, &mut |event| {
            self.events.push(event);
        });

        if self.events.is_empty() {
            return;
        }

        for (port, notes) in &mut self.held {
            for event in self.events.iter() {
                notes.observe(event.kind, event.data);
            }
            let mut source = Replayed(&self.events);
            visit(*port, &mut InjectedDeliveries::new(&mut source));
        }
    }
}

struct Replayed<'a>(&'a super::Events);

impl EventSource for Replayed<'_> {
    fn drain(&mut self, sink: &mut dyn FnMut(super::Event<'_>)) {
        for event in self.0.iter() {
            sink(event);
        }
    }
}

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
