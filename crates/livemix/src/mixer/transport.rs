//! The seam between the mixer and whatever delivers audio to it.
//!
//! The mixer core knows nothing about PipeWire. It asks a [`Transport`] for the
//! driver clock, for the blocks each input port was handed this cycle, and for
//! somewhere to put each finished output channel. [`crate::audio`]
//! implements this over a PipeWire client node; [`super::testing`] implements
//! it over plain vectors, which is what lets a whole cycle be driven from a
//! test or a benchmark.
//!
//! Nothing here is on a per-sample path. The transport is called a handful of
//! times per cycle plus once per port, and hands audio over a block at a time,
//! so dynamic dispatch costs nothing measurable against a cycle that is doing
//! millisecond-scale work. That is why this is `&mut dyn Transport` rather than
//! a type parameter threaded through every phase.

use anyhow::Result;

use super::{EventSource, Events};

/// A transport-local port index.
///
/// The mixer only ever uses this to resolve a port through
/// [`super::ChannelIndex`], so it is deliberately an opaque dense index rather
/// than anything the transport gives further meaning to.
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
    /// The graph's negotiated sample rate, in Hz.
    pub(crate) rate: u32,
    /// How many samples this cycle covers. Every buffer in the cycle is exactly
    /// this long.
    pub(crate) duration: usize,
    /// The graph cycle counter, which selects the reader slot of an async input
    /// area.
    pub(crate) cycle: u32,
    /// The wall-clock time this cycle represents, which is what advances the
    /// gain smoothers and releases the meters by exactly one cycle. `None` when
    /// the driver clock rate is not known yet; the mixer substitutes its own
    /// fallback so gains still converge instead of stalling.
    pub(crate) nanos: Option<u64>,
}

/// The format the control plane negotiated for one channel.
///
/// A channel either has one of these or is not processed at all, so its mere
/// presence already means "something livemix can carry". What can still
/// disagree at cycle time depends on which of the two it is, which is why this
/// is a choice rather than a rate: an audio channel and the graph can be at
/// different rates, and a sequence has no rate to be at.
/// See [`super::Processor::set_format`].
///
/// **Only a graph carries MIDI**, which is the same shape [`Delivery`]'s note
/// below describes: a MIDI port is a port on the livemix node negotiating
/// `application/control`, and WASAPI has no such thing to open — an endpoint is
/// a rendering or capture device and nothing else. So [`Format::Midi`] is
/// constructed on some targets and not others, which is a fact about the
/// platform rather than dead code.
#[cfg_attr(
    not(unix),
    allow(dead_code, reason = "only a graph has a port that carries MIDI")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// One channel of `f32`, at this rate in Hz. Never zero; a format that had
    /// no rate never became one of these.
    Audio { rate: u32 },
    /// A sequence of MIDI events, timestamped within whichever cycle carries
    /// them.
    ///
    /// Carries nothing, and that is the whole of what it says: the events are
    /// placed against the cycle they arrive in rather than against a clock of
    /// their own, so there is no second rate for this to disagree with the
    /// graph about. See [`super::format_matches`].
    Midi,
}

/// Why a cycle could not obtain a buffer for an output channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Acquire {
    /// No free buffer was available: the peers reading this port are not
    /// keeping pace with the graph. A missed cycle, counted as an xrun.
    Busy,
    /// Buffers have not been negotiated for this port yet. A setup state rather
    /// than a missed cycle, so it must not be reported as an xrun.
    Unnegotiated,
}

/// A buffer the transport acquired for this cycle and still owns.
///
/// Opaque to the mixer, which only hands it back to [`Transport::publish`]. The
/// transport keeps the buffer itself, so whatever ownership and recycling rules
/// it has stay where they already work.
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
///
/// **Not every transport can produce all three.** A source that has not started
/// is a thing a *graph* has: an IO area that is mapped before its buffers exist,
/// and a peer that has not run a cycle yet. A backend that opens a device
/// directly has no such state — an endpoint that is open is one that is
/// delivering — so that one is constructed on some targets and not others, which
/// is a fact about the platform rather than dead code.
///
/// [`Delivery::Missed`] is **not** in that category, and used not to be
/// constructed here only because the WASAPI backend answered a short FIFO by
/// declining to run the cycle at all. That made one slow capture device stall
/// every other device on the desk, silently: no counter moved, and nothing said
/// which endpoint was holding things up. It now says so the way a graph does.
#[cfg_attr(
    not(unix),
    allow(
        dead_code,
        reason = "only a graph has a source that has not started yet"
    )
)]
pub(crate) enum Delivery<'a> {
    /// A source handed over this block.
    Block(&'a [f32]),
    /// A source handed over these messages, in offset order.
    ///
    /// Pulled one at a time rather than handed over as a slice, for the reason
    /// [`Deliveries`] itself is: the transport is lending out its own buffer and
    /// takes each message back as soon as the mixer has copied it.
    ///
    /// A source with nothing to say this cycle is this with nothing in it, and
    /// **that is not an xrun**. Silence on an audio channel means a producer
    /// failed to deliver; no messages on a MIDI channel means nobody pressed
    /// anything, which is the ordinary state of every MIDI port ever made. See
    /// [`Delivery::Missed`], which a sequence therefore never reports.
    ///
    /// **The annotation that used to sit here said "awaiting the PipeWire
    /// sequence codec", and the codec had landed.** What was missing was the
    /// one line telling the transport which of the two a port carries
    /// (`Deliveries::carries_events`), so this variant was never constructed
    /// outside the test rig and the compiler said so — under an `allow` with a
    /// plausible sentence attached to it. A dead-code allow on a variant the
    /// design requires is worth reading as a question rather than as an answer.
    Events(&'a mut dyn EventSource),
    /// A source had not handed its buffer over by the time this cycle ran. It
    /// cannot be waited for, since the block is due now, so its contribution is
    /// silence, which is an xrun.
    Missed,
    /// A source took no part in this cycle, and had none to take: its buffers
    /// are not negotiated yet, or it has never delivered a block.
    ///
    /// Silence like [`Delivery::Missed`], and told apart from it for the reason
    /// [`Acquire::Unnegotiated`] is told apart from [`Acquire::Busy`] on the way
    /// out — a source starting up has dropped nothing, and counting it as an
    /// xrun means every stream that begins playing paints a fault across the
    /// whole desk's health window.
    ///
    /// An **empty** [`Delivery::Block`] reads the same way and is classified by
    /// the mixer rather than answered here: what a block of no samples means is
    /// one rule, and it has to hold whichever transport delivered it.
    Inactive,
}

/// The sources feeding one input port this cycle.
///
/// Pulled one at a time rather than collected, so the transport can hand out
/// borrows of its own buffers and reclaim each one as soon as the mixer has
/// summed it.
pub(crate) trait Deliveries {
    /// Say what this channel carries, before anything is pulled from it.
    ///
    /// **The mixer is the authority on this, not the transport.** What a channel
    /// carries is decided by the format that was negotiated for it, and the
    /// negotiated format is exactly what the control plane hands the mixer
    /// ([`super::Processor::set_format`]) — so the mixer knows before it asks,
    /// and a transport keeping its own table of which ports are MIDI would be a
    /// second answer to a question that already has one. Two answers is how a
    /// port comes to be read as samples for the cycle after its format changed.
    ///
    /// **Required, and it was defaulted to a no-op.** A transport that already
    /// knows which of the two a source is handing over — the test rig does,
    /// from what a test fed it — has nothing to be told, and saying so cost one
    /// line each. What it cost instead was every MIDI port on the graph: the
    /// one transport that genuinely had to be told never overrode it, the
    /// mixer's call went into the default body, and the port was read as
    /// samples. A decision that has to be made by every implementer is one the
    /// compiler should ask for, so this has no body and each of them answers.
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
    ///
    /// The transport owns the buffer lifecycle, so the mixer never sees a raw
    /// region or has to mark a buffer consumed.
    fn inputs(
        &mut self,
        cycle: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()>;

    /// Visit every output port in turn.
    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex));

    /// Whether anything is reading this port.
    ///
    /// A port with no peer that sits out a cycle is idle rather than unhealthy:
    /// there is nobody to re-read the block it already has, so it must not be
    /// counted against the graph.
    fn has_peers(&self, port: PortIndex) -> bool;

    /// Take a buffer for `port` for this cycle, along with how many samples it
    /// can hold. A capacity below the cycle's duration would silently truncate
    /// the tail of the block, which the mixer counts.
    fn acquire(&mut self, port: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire>;

    /// Hand a finished block back and publish it.
    ///
    /// Returns how many peers were still holding the previous block unread. A
    /// consumer that cannot keep pace shows up here and in no other counter,
    /// since a buffer was free and the publish itself succeeded.
    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32;

    /// Hand a finished run of messages back and publish it.
    ///
    /// **How many fit is the transport's answer, not the mixer's.** A block of
    /// samples is exactly `duration` long and either fits or is truncated to
    /// what does; a run of messages is however many happened, against a buffer
    /// whose size was negotiated with a peer. So this reports how many whole
    /// messages it took, and the mixer carries the rest into the next cycle —
    /// see [`super::Events::commit`], which is what that number is for.
    ///
    /// It must take a whole number of messages from the front. Taking a prefix
    /// of the *bytes* would publish half a message, which is corruption rather
    /// than truncation; see [`super::Events`].
    ///
    /// The second half of the answer is [`Transport::publish`]'s: how many peers
    /// had not read what they were given last time.
    fn publish_events(&mut self, acquired: Acquired, events: &Events) -> (usize, u32);
}
