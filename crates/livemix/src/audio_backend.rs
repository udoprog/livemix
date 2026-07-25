use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::mem::{self, MaybeUninit};
use std::os::fd::AsRawFd;
use std::ptr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
// `client::PortId` (a pipewire buffer/port index) and the local `BusId` index
// type share the bare `Id` names, so the api identifiers are aliased here.
use api::{
    BusId as ApiBusId, ChainHost, ChannelMap, GraphLinkId, Insertion, Kind, Link as ApiLink,
    MAX_CHANNELS, MeterLevels, PluginId, PluginValue, PortId as ApiPortId, SampleTarget,
};
use bittle::{Bits, BitsMut};
use client::events::{ObjectKind, RemovePortParamEvent, SetPortParamEvent, StreamEvent};
use client::{
    ClientNode, ClientNodeId, Direction, GlobalId, GraphLinkObjectId, Port, PortId,
    PortOutputBuffer, Stats, Stream,
};
use pod::{ChoiceType, Id, Type};
use protocol::Connection;
use protocol::ffi;
use protocol::flags::ChunkFlags;
use protocol::object;
use protocol::param;
use protocol::prop;
use protocol::{Properties, id};
use system::{EventFd, Interest, Poll, PollEvent, RecvBuf, Token};
use tokio::io::unix::AsyncFd;

use crate::SharedClient;
use crate::audio_math::{self as math, FlushDenormals};
use crate::gain_smoother::{DEFAULT_SMOOTHING_NANOS, GainSmoother};
use crate::meter::PeakMeter;
use crate::plugins::{Aux, Blocks, ConfigKey, Ctx, Inserts};
use crate::shared::{
    AtomicMeter, AtomicSpectrum, AtomicState, AtomicValue, ClientEvent, ExternalPort, Health,
    RuntimeLink, Timings,
};
use crate::spectrum::{SpectrumConfig, SpectrumEngine, SpectrumRing};

const TIMING_SAMPLES: usize = 128;
const WANTED_BUFFER_SAMPLES: u32 = 128;
const WANTED_DEFAULT_RATE: u32 = 48000;
/// The largest quantum livemix is prepared to run, matching PipeWire's default
/// `clock.quantum-limit`. Buffer sizes are advertised against this so a
/// negotiated buffer always holds a whole cycle.
const QUANTUM_LIMIT: u32 = crate::MAX_BLOCK_FRAMES as u32;
/// The processing latency livemix adds, in quanta.
///
/// The node is async, so a block read in one cycle is handed to consumers in the
/// next: exactly one quantum, independent of rate or buffer size.
const PROCESS_LATENCY_QUANTUM: f32 = 1.0;
// Fallback wall-clock time of a process cycle, used when the driver clock rate
// is not yet available so gains still converge instead of stalling.
const FALLBACK_CYCLE_NANOS: u64 = DEFAULT_SMOOTHING_NANOS;
/// Initial backing storage for cycle-local metadata. Audio samples never live
/// here; this comfortably covers hundreds of acquired output-buffer handles.
const PROCESS_ARENA_BYTES: usize = 16 * 1024;

cfg_select! {
    feature = "timings" => {
        macro_rules! time_it {
            ($label:ident, $expr:expr) => {{
                let start = ::std::time::Instant::now();
                let result = $expr;

                tracing::info! {
                    target: "timings",
                    elapsed = ?start.elapsed(),
                    label = stringify!($label),
                };

                result
            }};
        }
    }
    _ => {
        macro_rules! time_it {
            ($_:ident, $expr:expr) => {{
                $expr
            }};
        }
    }
}

/// A PipeWire output buffer acquired for the current cycle, paired with the
/// channel whose mix accumulator is written into it.
struct Output<'a> {
    /// The slot of the livemix port in [`Processor::outputs`].
    slot: usize,
    /// Which channel of that port this buffer belongs to.
    channel: usize,
    ob: PortOutputBuffer<'a>,
}

/// Gain, mute and solo for a single target, mirrored from shared state.
///
/// The lock-free `control` handle is polled once per process cycle rather than
/// reacted to per change, so a fast gain-knob drag never contends on the shared
/// `ports`/`buses` lock or wakes this backend: only the latest value is
/// observed and the smoother ramps towards it, avoiding clicks.
///
/// Mute is not a separate switch over that gain but the gain's target while it
/// is engaged, so muting and unmuting are ordinary fader moves and ramp like
/// one. `mute` itself is kept only to tell a fader that is *at* zero from one
/// that has been *muted* to zero, which is the difference between a level and a
/// guarantee — see [`Dynamics::is_muted`].
#[derive(Default, Clone)]
struct Dynamics {
    gain: GainSmoother,
    mute: bool,
    solo: bool,
    control: Option<Arc<AtomicState>>,
}

impl Dynamics {
    /// The gain this fader is heading for: its own, or silence while muted.
    ///
    /// Mute is the fader's *target* rather than a branch over its output. A
    /// mute that stepped the gain to zero at a block boundary is the same
    /// discontinuity as an unsmoothed fader move, and clicks for the same
    /// reason — so it goes through the same smoother, and every consumer that
    /// already interpolates the fader across the block fades through a mute
    /// without knowing mute exists.
    #[inline]
    fn target(gain: f32, mute: bool) -> f32 {
        if mute { 0.0 } else { gain }
    }

    /// Pull the latest control state and advance the smoother by the wall-clock
    /// time of a single process cycle.
    #[inline]
    fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            let s = control.load();
            self.gain.set_target(Self::target(s.gain, s.mute));
            self.mute = s.mute;
            self.solo = s.solo;
        }

        self.gain
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The gain at the start and at the end of the current block, mute
    /// included.
    #[inline]
    fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Whether this target is muted *and* has finished fading down to it.
    ///
    /// This is the point at which the mute is complete rather than under way:
    /// what the fader feeds can be skipped outright rather than multiplied by
    /// zero, and what has already been produced from it can be replaced with
    /// silence outright.
    ///
    /// A mute that is still fading deliberately does not qualify — dropping it
    /// part-way through would reintroduce the very step the fade exists to
    /// avoid — and neither does a fader merely resting at zero, which is a
    /// level rather than a mute and leaves a pre-fader tap reading as it
    /// should.
    #[inline]
    fn is_muted(&self) -> bool {
        self.mute && self.gain.previous() == 0.0 && self.gain.current() == 0.0
    }

    /// Adopt the shared control handle and the state published alongside it. A
    /// freshly seen target snaps to its gain, an existing one ramps to it.
    fn attach(
        &mut self,
        control: &Arc<AtomicState>,
        gain: f32,
        mute: bool,
        solo: bool,
        snap: bool,
    ) {
        // A target seen for the first time is already muted or not; there is no
        // previous signal for a fade to be continuous with, so it starts where
        // it belongs.
        let target = Self::target(gain, mute);

        if snap {
            self.gain.reset(target);
        } else {
            self.gain.set_target(target);
        }

        self.control = Some(control.clone());
        self.mute = mute;
        self.solo = solo;
    }
}

/// The input trim of a port, mirrored from shared state.
///
/// Trim is polled from its own lock-free cell once per cycle, exactly like
/// [`Dynamics`], and ramped by the same smoother so a knob drag never clicks.
#[derive(Default, Clone)]
struct Trim {
    gain: GainSmoother,
    control: Option<Arc<AtomicValue>>,
}

impl Trim {
    /// Pull the latest trim and advance the smoother by one process cycle.
    #[inline]
    fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            self.gain.set_target(control.load());
        }

        self.gain
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The trim at the start and at the end of the current block.
    #[inline]
    fn ramp(&self) -> (f32, f32) {
        (self.gain.previous(), self.gain.current())
    }

    /// Adopt the shared trim cell and the value published alongside it. A
    /// freshly seen port snaps to its trim, an existing one ramps to it.
    fn attach(&mut self, control: &Arc<AtomicValue>, trim: f32, snap: bool) {
        if snap {
            self.gain.reset(trim);
        } else {
            self.gain.set_target(trim);
        }

        self.control = Some(control.clone());
    }
}

/// The balance of a stereo target, mirrored from shared state.
///
/// Polled and ramped exactly like a [`Trim`], but its neutral is the centre
/// rather than unity, and what it yields is a gain per channel rather than one
/// gain for the whole signal.
#[derive(Clone)]
struct Balance {
    value: GainSmoother,
    control: Option<Arc<AtomicValue>>,
}

impl Default for Balance {
    #[inline]
    fn default() -> Self {
        Self {
            value: GainSmoother::new(0.0),
            control: None,
        }
    }
}

impl Balance {
    /// Pull the latest balance and advance the smoother by one process cycle.
    #[inline]
    fn advance(&mut self, cycle_nanos: u64, smoothing_alpha: f32) {
        if let Some(control) = &self.control {
            self.value.set_target(control.load());
        }

        self.value
            .advance_with_default_alpha(cycle_nanos, smoothing_alpha);
    }

    /// The gain this balance applies to `channel` at the start and at the end of
    /// the current block. A signal narrower than a stereo pair has no sides to
    /// balance, so it passes through untouched.
    #[inline]
    fn ramp(&self, channel: usize, channels: usize) -> (f32, f32) {
        if channels < 2 {
            return (1.0, 1.0);
        }

        (
            api::balance_gain(self.value.previous(), channel),
            api::balance_gain(self.value.current(), channel),
        )
    }

    /// Adopt the shared balance cell and the value published alongside it. A
    /// freshly seen target snaps to its balance, an existing one ramps to it.
    fn attach(&mut self, control: &Arc<AtomicValue>, balance: f32, snap: bool) {
        if snap {
            self.value.reset(balance);
        } else {
            self.value.set_target(balance);
        }

        self.control = Some(control.clone());
    }
}

/// Peak metering and optional frequency-domain analysis of a single signal.
///
/// A stereo target is metered and analyzed a channel at a time — that is what
/// the mixer shows as a pair of meters beside one fader, and what the RTA draws
/// as a trace per side.
#[derive(Default, Clone)]
struct Analysis {
    /// Peak-meter envelope per channel, advanced inline while processing. A mono
    /// target only ever attacks the first, leaving the second at silence.
    meters: [PeakMeter; MAX_CHANNELS],
    /// Lock-free cell the meter levels are published to for the UI.
    meter_cell: Option<Arc<AtomicMeter>>,
    /// Where the meter and the analyzer tap their signal.
    insertion: Insertion,
    /// Whether the target's persistent RTA toggle is enabled.
    configured: bool,
    /// Whether at least one transient analyzer view currently needs this target.
    requested: bool,
    /// Fractional-octave filter bank per channel, advanced when analysis is
    /// enabled.
    rings: [SpectrumRing; MAX_CHANNELS],
    /// How many channels were fed this cycle.
    ///
    /// Recounted every cycle rather than configured, so a target that changes
    /// layout — or stops being processed at all — publishes exactly the channels
    /// it actually produced, with no separate plumbing to keep in step.
    channels: usize,
    /// How many channels the analyzer last saw audio on, which is how many it
    /// runs down to silence when the signal stops. Zero once it has finished
    /// doing so, which is what makes an idle target cost nothing.
    idle_channels: usize,
    /// Whether this cycle's samples were the silence injected by
    /// [`Analysis::idle`] rather than real audio.
    idling: bool,
    /// Lock-free cell the spectrum magnitudes are published to for the UI.
    cell: Option<Arc<AtomicSpectrum>>,
}

impl Analysis {
    #[inline]
    fn enabled(&self) -> bool {
        self.configured || self.requested
    }

    /// Provision analyzer state on the control plane before it can be fed.
    fn reserve_spectrum(&mut self) {
        for ring in &mut self.rings {
            ring.reserve();
        }
    }

    fn set_requested(&mut self, requested: bool) {
        if requested {
            self.reserve_spectrum();
        }

        self.requested = requested;
    }

    /// Release every channel's meter over the elapsed cycle, before this cycle's
    /// peak is folded in during processing.
    #[inline]
    fn decay(&mut self, multiplier: f32) {
        if self.meter_cell.is_none() && self.idle_channels == 0 {
            self.channels = 0;
            self.idling = false;
            return;
        }

        for meter in &mut self.meters {
            meter.decay_by(multiplier);
        }

        self.channels = 0;
        self.idling = false;
    }

    /// Whether this tap sits at the point `at` in the signal flow.
    ///
    /// A host offers each of its four points in turn and feeds the one that
    /// answers here, so a stage the tap is not at costs a comparison. Two points
    /// that a host cannot tell apart — either side of a chain that is empty —
    /// are the same block, so a tap at either reads the same signal without
    /// needing a fallback.
    #[inline]
    fn taps(&self, at: Insertion) -> bool {
        self.insertion.is_post_fader() == at.is_post_fader()
            && self.insertion.has_effects() == at.has_effects()
    }

    /// The scale this tap applies, given the fader `gain` of the signal being
    /// tapped: a post-fader tap includes the fader, a pre-fader tap does not.
    ///
    /// Used where the faded signal is never written anywhere and the tap has to
    /// account for the fader itself — a peak and a filter bank are both linear
    /// in the signal, so scaling as they accumulate is exact.
    #[inline]
    fn tap(&self, gain: f32) -> f32 {
        if self.insertion.is_post_fader() {
            gain.abs()
        } else {
            1.0
        }
    }

    /// Fold `block` — channel `channel` of the signal, scaled by `scale` — into
    /// that channel's meter and, when analysis is enabled, into that channel's
    /// analysis window.
    ///
    /// A peak scales linearly (`peak(x * g) == peak(x) * |g|`) and the ring
    /// applies the scale as it accumulates, so a scaled copy of the block is
    /// never materialized.
    fn feed(&mut self, channel: usize, block: &[f32], scale: f32, config: &SpectrumConfig) {
        self.feed_meter(channel, block, scale);

        if self.enabled()
            && let Some(ring) = self.rings.get_mut(channel)
        {
            if scale == 1.0 {
                ring.push(block, config);
            } else {
                ring.push_scaled(block, scale, config);
            }

            self.idle_channels = self.idle_channels.max(channel + 1);
        }
    }

    /// Advance the analyzer over a cycle that fed it nothing.
    ///
    /// A target stops being fed for all sorts of ordinary reasons — an input
    /// that lost its format, a route whose source went muted, a bus whose only
    /// destination was busy — and its filter bank would then hold whatever was
    /// playing at the time indefinitely, so the UI would show a spectrum frozen
    /// on a signal that stopped. Running the same number of samples of silence
    /// through it instead lets it fall to the floor exactly as it would have if
    /// the signal had simply gone quiet, and once it is there [`Analysis::compute`]
    /// stops it, so an idle target settles back to costing nothing.
    fn idle(&mut self, duration: usize, config: &SpectrumConfig) {
        if !self.enabled() || self.channels != 0 || self.idle_channels == 0 {
            return;
        }

        for channel in 0..self.idle_channels.min(MAX_CHANNELS) {
            let Some(ring) = self.rings.get_mut(channel) else {
                break;
            };

            ring.push_silence(duration, config);
        }

        self.channels = self.idle_channels;
        self.idling = true;
    }

    /// Fold `block` into the channel's meter only, leaving the analysis window
    /// alone.
    ///
    /// Used where one target is metered from several signals in turn — a bus's
    /// contribution to each of its destinations. The meter is a peak, so feeding
    /// it repeatedly shows the loudest of them, which is what a bus master meter
    /// should read. A spectrum window has no such reading: pushing several
    /// signals into it would interleave them into a spectrum of nothing, so only
    /// the leading signal goes through [`Analysis::feed`].
    fn feed_meter(&mut self, channel: usize, block: &[f32], scale: f32) {
        let Some(meter) = self.meters.get_mut(channel) else {
            return;
        };

        let peak = block.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
        meter.attack(peak * scale);

        self.channels = self.channels.max(channel + 1);
    }

    /// Publish the current meter levels to their shared cell for the UI.
    #[inline]
    fn publish(&self) {
        if let Some(cell) = &self.meter_cell {
            cell.store(MeterLevels {
                left: self.meters[0].level(),
                right: self.meters[1].level(),
            });
        }
    }

    /// Publish every channel whose logarithmic filter bank has advanced by a
    /// full hop. Costs nothing when analysis is disabled.
    ///
    /// The channels are fed the same number of samples each cycle, so they come
    /// ready together; a channel that is not is simply left out of the count
    /// rather than publishing a window that is not full yet.
    fn compute(&mut self, engine: &mut SpectrumEngine) {
        if !self.enabled() {
            return;
        }

        let mut ready = 0;

        for channel in 0..self.channels.min(MAX_CHANNELS) {
            let Some(ring) = self.rings.get_mut(channel) else {
                break;
            };

            if !ring.take_ready() {
                break;
            }

            engine.analyze(ring, channel);
            ready = channel + 1;
        }

        if ready == 0 {
            return;
        }

        if let Some(cell) = &self.cell {
            cell.store(engine.mags(ready), ready, engine.bands());
        }

        // A target that has been running down to silence has now published a
        // frame at the floor. There is nothing below it to decay to, so it stops
        // being advanced until real audio reaches it again.
        if self.idling && self.rings.iter().take(ready).all(SpectrumRing::is_silent) {
            self.idle_channels = 0;
        }
    }

    /// Adopt the shared cells and settings published for this target.
    fn attach(
        &mut self,
        meter: &Arc<AtomicMeter>,
        spectrum: &Arc<AtomicSpectrum>,
        insertion: Insertion,
        analyze: bool,
    ) {
        self.meter_cell = Some(meter.clone());
        self.cell = Some(spectrum.clone());
        self.insertion = insertion;
        self.configured = analyze;

        if analyze {
            self.reserve_spectrum();
        }
    }

    fn clear(&mut self) {
        self.meters = [PeakMeter::default(); MAX_CHANNELS];
        self.meter_cell = None;
        self.insertion = Insertion::default();
        self.configured = false;
        self.requested = false;

        for ring in &mut self.rings {
            ring.reset();
        }

        self.channels = 0;
        self.idle_channels = 0;
        self.idling = false;
        self.cell = None;
    }
}

/// One channel of a livemix port, backed by a single PipeWire port.
///
/// A mono port has one of these; a stereo port has two, sharing the fader,
/// mute/solo and analysis of the port they belong to.
struct PortChannel {
    /// The audio format negotiated on the PipeWire port backing this channel.
    format: Option<object::AudioFormat>,
    /// This cycle's block of exactly `duration` samples: for an input, summed
    /// from every mix that delivered; for an output, the mix accumulator.
    buffer: Vec<f32>,
    /// Whether this channel takes part in the cycle: for an input, that the
    /// block above is usable; for an output, that a PipeWire buffer was
    /// acquired for it.
    active: bool,
}

impl Default for PortChannel {
    fn default() -> Self {
        Self {
            format: None,
            // Port layout changes happen on the control plane, so provisioning
            // the advertised maximum here keeps first use and quantum growth
            // out of the realtime allocator.
            buffer: Vec::with_capacity(crate::MAX_BLOCK_FRAMES),
            active: false,
        }
    }
}

impl PortChannel {
    /// Start a fresh cycle: an inactive channel contributes silence rather than
    /// stale audio.
    #[inline]
    fn begin(&mut self, duration: usize) {
        self.buffer.resize(duration, 0.0);
        self.buffer.fill(0.0);
        self.active = false;
    }
}

/// A `duration`-long scratch buffer per channel, reused across cycles.
///
/// Used where a signal has to be materialized to be processed: the post-fader
/// tap of an input port, and a bus's contribution to one destination.
struct Scratch {
    channels: [Vec<f32>; MAX_CHANNELS],
    /// How many leading channels are live this cycle.
    len: usize,
}

impl Default for Scratch {
    fn default() -> Self {
        Self {
            channels: std::array::from_fn(|_| Vec::new()),
            len: 0,
        }
    }
}

impl Scratch {
    /// Provision every channel on the control plane before this scratch can be
    /// reached by the process callback.
    fn reserve_limit(&mut self) {
        for channel in &mut self.channels {
            if channel.capacity() < crate::MAX_BLOCK_FRAMES {
                channel.reserve_exact(crate::MAX_BLOCK_FRAMES.saturating_sub(channel.len()));
            }
        }
    }

    fn preallocated() -> Self {
        let mut scratch = Self::default();
        scratch.reserve_limit();
        scratch
    }

    /// Size the scratch for `channels` channels of `duration` samples, zeroed.
    ///
    /// Storage is provisioned to the advertised quantum limit when the scratch
    /// is created on the control plane, so normal resizing cannot allocate.
    #[inline]
    fn begin(&mut self, channels: usize, duration: usize) {
        self.prepare(channels, duration, true);
    }

    /// Size scratch that is about to be completely overwritten.
    ///
    /// Growing still initializes new `Vec` elements as Rust requires, but the
    /// common steady-state path avoids clearing a block only to copy over every
    /// sample immediately afterwards.
    #[inline]
    fn begin_overwrite(&mut self, channels: usize, duration: usize) {
        self.prepare(channels, duration, false);
    }

    #[inline]
    fn prepare(&mut self, channels: usize, duration: usize, zero: bool) {
        self.len = channels.min(MAX_CHANNELS);

        for c in self.channels.iter_mut().take(self.len) {
            c.resize(duration, 0.0);

            if zero {
                c.fill(0.0);
            }
        }
    }

    /// The live channels, for processing in place.
    #[inline]
    fn blocks(&mut self) -> Blocks<'_> {
        Blocks::new(
            self.channels
                .iter_mut()
                .take(self.len)
                .map(Vec::as_mut_slice),
        )
    }

    /// One channel, for reading.
    #[inline]
    fn get(&self, channel: usize) -> Option<&[f32]> {
        if channel >= self.len {
            return None;
        }

        self.channels.get(channel).map(Vec::as_slice)
    }
}

/// The processing state of one livemix input port.
#[derive(Default)]
struct InputPort {
    /// The api-level identifier of the port.
    id: ApiPortId,
    /// The port's channels, in channel order. The first channel's local port id
    /// is the slot this port lives at, so it never moves as the port's layout
    /// changes and the routing matrices stay keyed on it.
    channels: Vec<PortChannel>,
    /// Whether any channel is usable this cycle. An inactive port (no matching
    /// format on any channel) stays silent and routes nothing.
    active: bool,
    dynamics: Dynamics,
    /// The head of the channel strip: applied to the block as it is read, so
    /// everything downstream sees the trimmed signal.
    trim: Trim,
    /// Applied with the trim, so the port's meter and every route it feeds see
    /// the balanced signal.
    balance: Balance,
    analysis: Analysis,
    /// This port's plugin chains, around its fader.
    inserts: Inserts,
    /// The signal as it arrived, before the pre-fader chain shaped it,
    /// materialized only when there is a pre-fader chain at all.
    ///
    /// A chain processes the block in place, so this is the only point in the
    /// strip that would otherwise be lost. Both this port's own tap and every
    /// route that injects ahead of its inserts read it, and a copy is a rounding
    /// error beside the chain that is about to run over the same samples.
    dry: Scratch,
    /// Whether `dry` holds this cycle's signal from ahead of the pre-fader chain.
    dry_ready: bool,
    /// The post-fader signal, materialized only when there is a post-fader chain
    /// to run over it.
    ///
    /// The input fader is otherwise never written into a block — it is folded
    /// into each route's gain in [`Processor::mix_buses`] — so a post-fader
    /// insert has nothing to process until one exists. Pre-fader routes keep
    /// reading the untouched block either way.
    post: Scratch,
    /// Whether `post` holds this cycle's post-fader signal.
    post_ready: bool,
}

impl InputPort {
    /// The source-fader gain a route still has to apply, given where it taps.
    ///
    /// A post-fader route normally folds the fader into its own gain, because
    /// the faded signal is never written anywhere. When a post-fader chain has
    /// materialized it, the fader is already in the block and there is nothing
    /// left to fold — but only for a tap that sits after that chain; one that
    /// sits between the fader and the chain still reads the unfaded block.
    ///
    /// The fader carries mute, so a post-fader route fades out with one and a
    /// pre-fader route is untouched by it — which is what taking the signal
    /// from ahead of the fader means.
    #[inline]
    fn source_ramp(&self, insertion: Insertion) -> (f32, f32) {
        if !insertion.is_post_fader() || (insertion.has_effects() && self.post_ready) {
            return (1.0, 1.0);
        }

        self.dynamics.ramp()
    }

    /// The block a route reads for one source channel.
    ///
    /// Three of the four points are already materialized: `dry` ahead of the
    /// pre-fader chain, the port's own block between the chains, and `post`
    /// after the post-fader chain. The fourth — after the fader but ahead of the
    /// post-fader chain — is the port's block with the fader still to be folded
    /// in, which [`InputPort::source_ramp`] hands back for the caller to ramp.
    #[inline]
    fn source_block(&self, insertion: Insertion, channel: usize) -> Option<&[f32]> {
        if insertion.taps_dry() && self.dry_ready {
            return self.dry.get(channel);
        }

        if insertion.is_post_fader() && insertion.has_effects() && self.post_ready {
            return self.post.get(channel);
        }

        Some(self.channels.get(channel)?.buffer.as_slice())
    }

    fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
        self.active = false;
        self.dynamics = Dynamics::default();
        self.trim = Trim::default();
        self.balance = Balance::default();
        self.analysis.clear();
        self.inserts.clear();
        self.dry_ready = false;
        self.post_ready = false;
    }
}

/// The processing state of one livemix output port.
#[derive(Default)]
struct OutputPort {
    /// The api-level identifier of the port.
    id: ApiPortId,
    /// The port's channels, in channel order; see [`InputPort::channels`]. Bus
    /// mixes sum into each channel's accumulator, which is then faded, metered
    /// and copied into the PipeWire buffer acquired for this cycle.
    channels: Vec<PortChannel>,
    /// Whether any channel acquired a PipeWire buffer for this cycle. An output
    /// that was not instantly ready takes no part in the cycle.
    ready: bool,
    dynamics: Dynamics,
    /// Applied with the output fader, over the finished mix.
    balance: Balance,
    analysis: Analysis,
    /// This port's plugin chains, around its fader.
    inserts: Inserts,
}

impl OutputPort {
    fn clear(&mut self) {
        self.id = ApiPortId::EMPTY;
        self.channels.clear();
        self.ready = false;
        self.dynamics = Dynamics::default();
        self.analysis.clear();
        self.inserts.clear();
    }
}

/// The processing state of one route through a bus, from an input port to an
/// output port.
#[derive(Default, Clone)]
struct BusMix {
    from: ApiPortId,
    to: ApiPortId,
    /// Where this route injects the source signal, relative to the source
    /// fader.
    insertion: Insertion,
    /// Which source channels feed which destination channels. Unset means the
    /// natural fold through the bus applies.
    channels: ChannelMap,
    dynamics: Dynamics,
    /// How this route sits between the channels it is delivered into, applied
    /// alongside its own fader.
    balance: Balance,
    analysis: Analysis,
}

pub struct AudioBackend<'a, P> {
    inner: Processor,
    shutdown_token: Token,
    notify_token: Token,
    shutdown: &'a EventFd,
    notify: &'a EventFd,
    client: &'a SharedClient,
    current_node: Option<ClientNodeId>,
    events: [PollEvent; 4],
    recv: RecvBuf,
    stream: Stream,
    poll: P,
    n: usize,
}

// SAFETY: Sending the audio backend across threads is not an issue.
unsafe impl<P> Send for AudioBackend<'_, P> {}

/// Trait for coercing something into a [`Poll`] reference.
pub trait AsPoll {
    fn as_poll(&self) -> &Poll;
}

impl AsPoll for AsyncFd<Poll> {
    #[inline]
    fn as_poll(&self) -> &Poll {
        AsyncFd::get_ref(self)
    }
}

impl AsPoll for Poll {
    #[inline]
    fn as_poll(&self) -> &Poll {
        self
    }
}

impl<'a, P> AudioBackend<'a, P>
where
    P: AsPoll,
{
    fn new_inner(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
        poll: P,
    ) -> Result<Self> {
        let c = Connection::open()?;
        c.set_nonblocking(true)?;

        let mut properties = Properties::new();
        properties.insert(prop::APPLICATION_NAME, "livemix");

        let mut stream = Stream::new(c, properties)?;

        let shutdown_token = stream.token()?;
        poll.as_poll()
            .add(shutdown.as_raw_fd(), shutdown_token, Interest::READ)?;

        let notify_token = stream.token()?;
        poll.as_poll()
            .add(notify.as_raw_fd(), notify_token, Interest::READ)?;

        let events = [PollEvent::EMPTY; 4];
        let recv = RecvBuf::new();

        Ok(AudioBackend {
            inner: Processor {
                duration: 0,
                cycle: 0,
                // A PipeWire buffer tracks at most 128 distinct mixes. Reserve
                // the same order of peer ids before processing begins so the
                // first successful handover cannot allocate in the callback.
                stats: Stats::with_capacity(128),
                inputs: Vec::new(),
                outputs: Vec::new(),
                buses: Vec::new(),
                to_port: HashMap::new(),
                input_channels: ChannelIndex::default(),
                output_channels: ChannelIndex::default(),
                to_bus: HashMap::new(),
                timings: VecDeque::with_capacity(TIMING_SAMPLES),
                graph: GraphLinkReconciler::default(),
                spectrum: SpectrumEngine::new(),
                graph_rate: 0,
                coefficient_nanos: u64::MAX,
                meter_decay: 1.0,
                smoothing_alpha: 0.0,
                report_accum_nanos: 0,
                report_diag: false,
                publish_timings: false,
                window: Health::default(),
                health: Health::default(),
            },
            shutdown_token,
            notify_token,
            shutdown,
            notify,
            client,
            current_node: None,
            events,
            recv,
            stream,
            poll,
            n: 0,
        })
    }

    fn run_stream(&mut self, alloc: &mut bumpalo::Bump) -> Result<()> {
        while let Some(ev) = self.stream.run(self.poll.as_poll(), &mut self.recv)? {
            tracing::trace!(?ev, "Processing stream event");

            match ev {
                StreamEvent::Started => {
                    let mut properties = Properties::new();

                    properties.insert(prop::NODE_NAME, "livemix");
                    properties.insert(prop::NODE_DESCRIPTION, "Livemix");
                    properties.insert(prop::MEDIA_CLASS, "Audio/Duplex");
                    properties.insert(prop::MEDIA_TYPE, "Audio");
                    properties.insert(prop::MEDIA_CATEGORY, "Duplex");
                    properties.insert(prop::MEDIA_ROLE, "DSP");
                    // Run as an async node so PipeWire hands input buffers over a
                    // cycle boundary (via the async buffer areas advertised on
                    // input ports), decoupling livemix from producers that don't
                    // complete within its cycle.
                    properties.insert(prop::NODE_ASYNC, "true");

                    self.stream.create_object("client-node", &properties)?;
                }
                StreamEvent::ObjectCreated(kind) => match kind {
                    ObjectKind::Node(node_id) => {
                        let node = self.stream.node_mut(node_id)?;
                        node.params.set_writable(id::Param::PROPS);
                        self.stream.client_node_set_active(node_id, true)?;
                        self.current_node = Some(node_id);
                        self.client.initialize();
                        self.inner.update_from_client(
                            &self.client,
                            self.current_node,
                            &mut self.stream,
                        )?;
                    }
                    _ => {
                        bail!("Unsupported object kind {kind:?}");
                    }
                },
                StreamEvent::Process(node) => {
                    let node = self.stream.node(node)?;
                    alloc.reset();

                    self.inner.process(alloc, node).context("Processing node")?;

                    // Publish the negotiated sample rate so the web layer can
                    // label spectrum frequencies. Cheap relaxed store per cycle.
                    self.client.shared().set_graph_rate(self.inner.graph_rate);

                    if self.inner.publish_timings && !self.inner.timings.is_empty() {
                        self.inner.publish_timings = false;
                        let timings = &self.inner.timings;
                        let mut update = Timings {
                            sum: 0,
                            count: timings.len() as u64,
                            min: u64::MAX,
                            max: u64::MIN,
                            health: self.inner.health,
                        };

                        for &s in timings {
                            update.sum = update.sum.saturating_add(s);
                            update.min = update.min.min(s);
                            update.max = update.max.max(s);
                        }

                        self.client.shared().update_timings(update);
                    }

                    // Meter levels are computed inline in `process` and published
                    // to per-target atomics; nothing is shipped from here.
                }
                StreamEvent::SetPortParam(SetPortParamEvent {
                    node_id,
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    let node = self.stream.node(node_id)?;
                    let port = node.ports.get(direction, port_id)?;

                    if let [param] = port.params.get(id::Param::FORMAT) {
                        let format = param.value.as_ref().read::<object::Format>()?;

                        match format.media_type {
                            id::MediaType::AUDIO => {
                                let audio_format =
                                    param.value.as_ref().read::<object::AudioFormat>()?;

                                self.inner
                                    .set_format(direction, port_id, Some(audio_format));
                            }
                            other => {
                                tracing::error!(?other, "Unsupported media type on port");
                            }
                        }
                    }
                }
                StreamEvent::RemovePortParam(RemovePortParamEvent {
                    direction,
                    port_id,
                    param: id::Param::FORMAT,
                    ..
                }) => {
                    tracing::trace!("Removed format parameter from port {direction}/{port_id}");
                    self.inner.set_format(direction, port_id, None);
                }
                StreamEvent::GraphNodeAdded(_)
                | StreamEvent::GraphNodeRemoved(_)
                | StreamEvent::GraphPortAdded(_)
                | StreamEvent::GraphPortRemoved(_) => {
                    // The graph changed; re-run reconciliation once, after the
                    // event drain, rather than doing per-event work.
                    self.inner.graph.dirty = true;
                }
                StreamEvent::GraphLinkCreated { object, id } => {
                    self.inner.note_graph_link_created(object, id);
                }
                StreamEvent::GraphLinkRemoved { object } => {
                    self.inner.note_graph_link_removed(object);
                }
                _ => {
                    // Other events, ignore.
                }
            }
        }

        if let Some(node_id) = self.current_node {
            self.inner
                .reconcile_graph(self.client, node_id, &mut self.stream)?;
        }

        Ok(())
    }

    fn stream_drive(&mut self) -> Result<bool> {
        for &e in &self.events[..self.n] {
            if e.interest.is_error() || e.interest.is_hup() {
                bail!(
                    "File descriptor with token {:?} and interest {:?} unexpectedly errored or huped",
                    e.token,
                    e.interest
                );
            }

            if e.token == self.shutdown_token {
                let n = self.shutdown.read()?;

                if n > 0 {
                    tracing::info!("Received shutdown signal, shutting down");
                    return Ok(true);
                }
            }

            if e.token == self.notify_token {
                let n = self.notify.read()?;

                if n > 0 {
                    self.inner.update_from_client(
                        &self.client,
                        self.current_node,
                        &mut self.stream,
                    )?;
                    continue;
                }
            }

            self.stream.drive(&mut self.recv, e)?;
        }

        Ok(false)
    }
}

impl<'a> AudioBackend<'a, Poll> {
    /// Construct a new synchronous audio backend.
    #[allow(unused)]
    pub(crate) fn new(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
    ) -> Result<Self> {
        let poll = Poll::new()?;

        Self::new_inner(shutdown, notify, client, poll)
    }

    /// Run the audio backend synchronously.
    #[allow(unused)]
    pub(crate) fn run(&mut self) -> Result<()> {
        // Provision the arena before PipeWire can invoke the process callback,
        // so its normal cycle-local handle list never grows the system heap.
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        loop {
            self.run_stream(&mut alloc)?;
            self.n = self.poll.poll(&mut self.events, -1)?;

            if self.stream_drive()? {
                return Ok(());
            }
        }
    }
}

impl<'a> AudioBackend<'a, AsyncFd<Poll>> {
    /// Construct a new asynchronous audio backend.
    #[allow(unused)]
    pub(crate) fn new_async(
        shutdown: &'a EventFd,
        notify: &'a EventFd,
        client: &'a SharedClient,
    ) -> Result<Self> {
        let poll = Poll::new()?;
        poll.set_nonblocking(true)?;
        let poll = AsyncFd::new(poll)?;

        Self::new_inner(shutdown, notify, client, poll)
    }

    /// Run the audio backend asynchronously.
    #[allow(unused)]
    pub(crate) async fn run_async(&mut self) -> Result<()> {
        let mut alloc = bumpalo::Bump::with_capacity(PROCESS_ARENA_BYTES);

        loop {
            self.run_stream(&mut alloc)?;

            let mut guard = self.poll.readable().await?;
            self.n = guard.get_ref().get_ref().poll(&mut self.events, 0)?;

            if self.n == 0 {
                guard.clear_ready();
            }

            if self.stream_drive()? {
                return Ok(());
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct BusId(usize);

impl BusId {
    /// Get the index of the bus identifier.
    #[inline]
    fn index(&self) -> usize {
        self.0
    }
}

struct Matrix<T> {
    data: Vec<Vec<T>>,
}

impl<T> Matrix<T> {
    fn new() -> Self {
        let mut data = Vec::with_capacity(64);

        // Pre-size buffers to avoid future allocations.
        for _ in 0..64 {
            data.push(Vec::with_capacity(64));
        }

        Self { data }
    }

    #[inline]
    fn reserve(&mut self, x: usize, y: usize, default: T)
    where
        T: Clone,
    {
        let needed_x = x.saturating_add(1);

        if needed_x >= self.data.len() {
            self.data.resize(needed_x, Vec::new());
        }

        let Some(line) = self.data.get_mut(x) else {
            return;
        };

        let needed_y = y.saturating_add(1);

        if needed_y >= line.len() {
            line.resize(needed_y, default);
        }
    }

    #[inline]
    fn get_mut(&mut self, x: usize, y: usize) -> Option<&mut T> {
        self.data.get_mut(x)?.get_mut(y)
    }

    #[inline]
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.data.iter_mut().flat_map(|row| row.iter_mut())
    }

    #[inline]
    fn iter(&self) -> impl Iterator<Item = &T> {
        self.data.iter().flat_map(|row| row.iter())
    }

    /// Every row, so a column-wise summary can be built from them.
    #[inline]
    fn iter_rows(&self) -> impl Iterator<Item = &[T]> {
        self.data.iter().map(Vec::as_slice)
    }
}

impl<T> Matrix<T>
where
    [T]: BitsMut,
{
    #[inline]
    fn set_bit(&mut self, x: u32, y: u32)
    where
        T: Default + Copy,
    {
        let needed_x = (x as usize).saturating_add(1);

        if needed_x >= self.data.len() {
            self.data.resize(needed_x, Vec::new());
        }

        let Some(line) = self.data.get_mut(x as usize) else {
            return;
        };

        let needed_y = ((y as usize) / (mem::size_of::<T>() * 8)).saturating_add(1);

        if needed_y >= line.len() {
            line.resize(needed_y, T::default());
        }

        line.set_bit(y);
    }

    #[inline]
    fn clear_bit(&mut self, x: u32, y: u32) {
        if let Some(line) = self.data.get_mut(x as usize) {
            if line.is_empty() {
                return;
            }

            line.clear_bit(y);
        }
    }

    #[inline]
    fn clear_row_bit(&mut self, index: u32) {
        if let Some(line) = self.data.get_mut(index as usize) {
            line.clear_bits();
        }
    }

    #[inline]
    fn clear_column_bit(&mut self, index: u32) {
        for line in &mut self.data[..] {
            if !line.is_empty() {
                line.clear_bit(index);
            }
        }
    }
}

/// A bus's processing state for one destination output port.
///
/// A bus is a matrix of crosspoints, not a summing bus, so the only signal it
/// has that a plugin could act on is its contribution to a particular
/// destination. That is what this holds — which means a bus feeding several
/// destinations runs its chain once per destination, with shared parameters and
/// independent state. For the single-destination bus that is exactly what one
/// would expect; for several, each destination gets its own compressor
/// responding to what actually reaches it.
#[derive(Default)]
struct BusDest {
    /// The chains around the bus master fader.
    inserts: Inserts,
    /// Enabled input slots for each destination, rebuilt with `dests` so a
    /// sparse destination does not scan every graph input in the callback.
    sources: Vec<usize>,
}

struct BusData {
    /// The associated bus identifier.
    id: ApiBusId,
    // Which (input, output) pairs are enabled.
    routes: Matrix<u64>,
    // The state of every route in the bus, indexed by (input, output).
    links: Matrix<BusMix>,
    // The output slots this bus feeds: the union of every enabled row of
    // `routes`, recomputed on the control plane so the mix can walk
    // destinations without scanning the whole matrix.
    dests: Vec<u64>,
    // Per-destination processing state, indexed by output slot.
    dest_state: Vec<BusDest>,
    // The bus's contribution to the destination currently being mixed. One
    // buffer set is enough: destinations are processed one after another.
    scratch: Scratch,
    // Master state of the bus: the gain applied to every route through it, plus
    // its mute and solo. Polled from its own lock-free cell exactly like a port
    // fader.
    dynamics: Dynamics,
    // Peak metering and analysis of the bus master signal.
    analysis: Analysis,
    // The channel layout of the bus. It decides how a route with no channel
    // map of its own reaches its destination: a mono bus sums a stereo source
    // on the way through, a stereo bus keeps both channels apart. A route that
    // carries an explicit map ignores it.
    kind: Kind,
    // Whether frequency-domain analysis is enabled for this bus's routes.
    analyze: bool,
}

impl BusData {
    /// Recompute the set of output slots this bus feeds.
    ///
    /// Runs on the control plane whenever a route is enabled or disabled, so the
    /// mix can walk destinations directly instead of scanning every crosspoint.
    fn rebuild_dests(&mut self) {
        let BusData {
            routes,
            dests,
            dest_state,
            ..
        } = self;

        dests.clear();

        for dest in dest_state.iter_mut() {
            dest.sources.clear();
        }

        for (input_id, row) in routes.iter_rows().enumerate() {
            if dests.len() < row.len() {
                dests.resize(row.len(), 0);
            }

            for (acc, word) in dests.iter_mut().zip(row) {
                *acc |= *word;
            }

            for output_id in row.iter_ones() {
                let output_id = output_id as usize;

                if dest_state.len() <= output_id {
                    dest_state.resize_with(output_id + 1, BusDest::default);
                }

                dest_state[output_id].sources.push(input_id);
            }
        }
    }

    /// Mix this bus's contribution to one destination, run the chains around its
    /// master fader, and add the result into the destination's accumulator.
    ///
    /// Returns whether a signal was actually produced, which is what decides
    /// which destination counts as the leading one for analysis.
    fn mix_destination(
        &mut self,
        output_id: usize,
        inputs: &[InputPort],
        outputs: &mut [OutputPort],
        duration: usize,
        spectrum: &SpectrumConfig,
        leading: bool,
    ) -> bool {
        let BusData {
            links,
            dest_state,
            scratch,
            dynamics,
            analysis,
            kind,
            ..
        } = self;

        let bus_channels = kind.channels();

        let Some(dest) = dest_state.get_mut(output_id) else {
            return false;
        };

        // Every route into this destination is metered first, whether or not the
        // destination takes part this cycle: the signal is real either way, and
        // a meter that went dark because a sink was busy would be lying.
        for &input_id in &dest.sources {
            let Some(input) = inputs.get(input_id) else {
                continue;
            };

            if !input.active || input.dynamics.is_muted() {
                continue;
            }

            let Some(link) = links.get_mut(input_id, output_id) else {
                continue;
            };

            let (_, source_end) = input.source_ramp(link.insertion);
            let (_, link_end) = link.dynamics.ramp();

            // This route's meter and analyzer see the source at the route's
            // insertion point, a level per source channel, with the route's own
            // fader folded in when the meter taps after it (so a muted
            // post-fader route reads zero). Metering the source rather than any
            // folded form of it keeps the meter honest whatever the channel map
            // does with those channels afterwards.
            let scale = source_end.abs() * link.analysis.tap(link_end);

            for s in 0..input.channels.len() {
                let Some(block) = input.source_block(link.insertion, s) else {
                    continue;
                };

                link.analysis.feed(s, block, scale, spectrum);
            }
        }

        let Some(output) = outputs.get_mut(output_id) else {
            return false;
        };

        if !output.ready {
            return false;
        }

        let output_channels = output.channels.len();

        // The bus's contribution is materialized at the *destination's* width,
        // so the channel map and the per-route balance are resolved exactly as
        // they were before any of this existed. The bus's own layout still
        // decides what a route folds through on the way, which is all it ever
        // did.
        scratch.begin(output_channels, duration);

        for &input_id in &dest.sources {
            let Some(input) = inputs.get(input_id) else {
                continue;
            };

            // A muted source contributes nothing anywhere, including through
            // its pre-fader routes. One that is still fading into a mute is not
            // muted yet and keeps being mixed, so what its destinations hear is
            // the fade rather than a cut.
            if !input.active || input.dynamics.is_muted() {
                continue;
            }

            let Some(link) = links.get_mut(input_id, output_id) else {
                continue;
            };

            let source_channels = input.channels.len();
            let (source_start, source_end) = input.source_ramp(link.insertion);
            let (link_start, link_end) = link.dynamics.ramp();

            // Premultiply the source and route gains at the block's start and
            // end; the per-sample value is interpolated between them. The bus
            // master is deliberately *not* folded in here — it belongs after the
            // pre-fader chain, on the summed signal.
            let gain_start = source_start * link_start;
            let gain_end = source_end * link_end;

            // Delivery goes from a source channel straight to a destination
            // channel, through the bus only while the route's map is unset.
            let delivery = link
                .channels
                .delivery(source_channels, bus_channels, output_channels);

            for d in 0..output_channels {
                let Some(out) = scratch.channels.get_mut(d) else {
                    continue;
                };

                // The route's balance sets how much of it lands on each side of
                // what it feeds, so it is applied per destination channel — the
                // channels it actually sits between. A mono destination has no
                // sides, so it is left alone.
                let (balance_start, balance_end) = link.balance.ramp(d, output_channels);

                let start = gain_start * balance_start;
                let end = gain_end * balance_end;

                // Every source channel mapped onto this destination channel is
                // accumulated in turn, each carrying the same ramp.
                for s in (0..source_channels).filter(|&s| delivery.get(s, d)) {
                    let Some(block) = input.source_block(link.insertion, s) else {
                        continue;
                    };

                    math::add_ramp(out, block, start, end);
                }
            }
        }

        let ctx = Ctx {
            rate: spectrum.rate as f32,
            frames: duration,
        };

        let aux = Aux::default();

        // The bus master's own meter and analyzer see the bus signal at the
        // point they are set to tap it. Like an output port, the bus builds its
        // signal in one place, so the tap is offered each of the four points as
        // the master strip is walked and reads the one it sits at in place — no
        // copy of any stage is needed. A stereo bus is metered a channel at a
        // time, like every other target.
        //
        // Only the leading destination feeds the analyzer: a bus is one target
        // with as many signals as it has destinations, and a filter bank fed
        // from several at once would be a spectrum of none of them. The peak
        // meter takes all of them, so it reads the loudest.
        let tap = |analysis: &mut Analysis, scratch: &Scratch, at| {
            if !analysis.taps(at) {
                return;
            }

            for channel in 0..scratch.len {
                let Some(block) = scratch.get(channel) else {
                    continue;
                };

                if leading {
                    analysis.feed(channel, block, 1.0, spectrum);
                } else {
                    analysis.feed_meter(channel, block, 1.0);
                }
            }
        };

        tap(analysis, scratch, Insertion::PreFader);

        // Only the leading destination publishes what its plugins are doing:
        // every destination runs its own copy of the chain, and a transfer
        // curve flickering between two of them would show neither.
        dest.inserts.set_publish(leading);
        dest.inserts.pre.process(&mut scratch.blocks(), &aux, &ctx);

        tap(analysis, scratch, Insertion::PreFaderEffects);

        // The bus master sits between the two chains, ramped over the summed
        // signal rather than premultiplied into each route — which is what makes
        // it an insertion point at all.
        let (bus_start, bus_end) = dynamics.ramp();

        for c in scratch.channels.iter_mut().take(scratch.len) {
            math::scale_ramp(c, bus_start, bus_end);
        }

        tap(analysis, scratch, Insertion::PostFader);

        dest.inserts.post.process(&mut scratch.blocks(), &aux, &ctx);

        tap(analysis, scratch, Insertion::PostFaderEffects);

        // As on an output port, mute is exact once its fade has landed: the
        // chain above was handed silence but is not obliged to hand silence
        // back while its filters are still settling. The taps above have
        // already read, so a pre-fader tap still shows a muted bus what it is
        // being fed.
        if dynamics.is_muted() {
            for c in scratch.channels.iter_mut().take(scratch.len) {
                c.fill(0.0);
            }

            // The taps above have already seen their selected stage. Silence
            // has no contribution to accumulate into the destination.
            return true;
        }

        for d in 0..output_channels {
            let (Some(out), Some(block)) = (output.channels.get_mut(d), scratch.get(d)) else {
                continue;
            };

            if !out.active {
                continue;
            }

            math::add(&mut out.buffer, block);
        }

        true
    }
}

/// The local PipeWire ports backing one livemix port.
#[derive(Clone)]
struct PortMapping {
    /// The direction of the livemix port.
    direction: Direction,
    /// The local port of each channel, in channel order. Never empty; the first
    /// entry is the slot the port's data model and routing live at.
    channels: Vec<PortId>,
}

impl PortMapping {
    /// The slot this port's data model lives at, i.e. the index of its first
    /// channel's local port.
    #[inline]
    fn slot(&self) -> Option<usize> {
        Some(self.channels.first()?.index())
    }
}

/// Resolve a local PipeWire port back to the livemix port channel it backs.
///
/// The reverse of [`PortMapping`], as a flat table indexed by local port so the
/// process path does no hashing.
#[derive(Default)]
struct ChannelIndex {
    slots: Vec<Option<(usize, usize)>>,
}

impl ChannelIndex {
    /// Record that `local` backs channel `channel` of the port at `slot`.
    fn insert(&mut self, local: PortId, slot: usize, channel: usize) {
        let index = local.index();

        if self.slots.len() <= index {
            self.slots.resize(index + 1, None);
        }

        self.slots[index] = Some((slot, channel));
    }

    /// Forget a local port that no longer exists.
    fn remove(&mut self, local: PortId) {
        if let Some(entry) = self.slots.get_mut(local.index()) {
            *entry = None;
        }
    }

    /// The (slot, channel) `local` backs, if any.
    #[inline]
    fn get(&self, local: PortId) -> Option<(usize, usize)> {
        *self.slots.get(local.index())?
    }
}

struct Processor {
    /// The number of samples in the current process cycle, taken from the
    /// driver clock. Every buffer in the cycle is exactly this long.
    duration: usize,
    /// Graph cycle counter for the current process call; selects the async
    /// input IO reader slot.
    cycle: u32,
    stats: Stats,
    inputs: Vec<InputPort>,
    outputs: Vec<OutputPort>,
    buses: Vec<BusData>,
    to_port: HashMap<ApiPortId, PortMapping>,
    /// Reverse index from a local input port to the (slot, channel) it backs.
    input_channels: ChannelIndex,
    /// Reverse index from a local output port to the (slot, channel) it backs.
    output_channels: ChannelIndex,
    to_bus: HashMap<ApiBusId, BusId>,
    // Collected timings.
    timings: VecDeque<u64>,
    // Reconciles persistent graph links against the live PipeWire graph.
    graph: GraphLinkReconciler,
    // Shared analyzer configuration and output staging.
    spectrum: SpectrumEngine,
    // The graph's negotiated sample rate (Hz) as of the last processed cycle,
    // published to shared state so the UI can label spectrum frequencies.
    graph_rate: u32,
    // Derived coefficients shared by every target in a process cycle. Graph
    // quantum/rate is normally stable, so keying these by elapsed block time
    // removes even the once-per-cycle exponential calculations.
    coefficient_nanos: u64,
    meter_decay: f32,
    smoothing_alpha: f32,
    // Wall-clock nanoseconds accumulated since the last diagnostics emission.
    // Rolls over roughly every second to pace the once-per-second logging below
    // independently of the clock rate/quantum.
    report_accum_nanos: u64,
    // Set on cycles where the ~1s diagnostics window has elapsed, so the input
    // pass can emit a per-port line on the same cycle. Only ever acted on when
    // the `livemix::audio_backend` debug level is enabled.
    report_diag: bool,
    // Set when the roughly one-second diagnostics window closes. Timing
    // aggregation and its shared-state write happen only then, not per block.
    publish_timings: bool,
    // Health counters for the ~1s window in progress. Accumulated across every
    // cycle of the window (rather than sampled on the report cycle) so
    // intermittent glitches are not missed.
    window: Health,
    // Monotonic cumulative health counters, published to shared state alongside
    // the timings so the UI can show them regardless of the tracing log level.
    health: Health,
}

/// Desired persistent graph link, mirrored from client events.
#[derive(Clone)]
struct DesiredLink {
    /// The livemix port to link.
    port: ApiPortId,
    /// Which channel of that port to link; `0` for a mono port.
    channel: u32,
    /// The direction of the livemix port (determines link orientation).
    direction: api::Direction,
    /// The `node.name` of the external endpoint.
    node_name: String,
    /// The `port.name` of the external endpoint.
    port_name: String,
    /// Whether the link should be active.
    enabled: bool,
}

/// A graph link this backend has created (or is waiting to bind).
struct LiveLink {
    /// The local handle returned by the stream.
    object: GraphLinkObjectId,
    /// The global id, once the link has bound.
    global: Option<GlobalId>,
}

/// Reconciles the set of desired persistent graph links against the live
/// PipeWire graph, creating links when both endpoints are present and
/// recreating them when an endpoint disappears and later returns.
#[derive(Default)]
struct GraphLinkReconciler {
    /// Desired links, mirrored from `ClientEvents`.
    desired: HashMap<GraphLinkId, DesiredLink>,
    /// Live PipeWire links we have created. Because `node.name` is not unique, a
    /// single desired link may fan out to several external ports, so each is
    /// tracked per external-port global id.
    created: HashMap<GraphLinkId, HashMap<GlobalId, LiveLink>>,
    /// Reverse index from a created link's local handle to (desired link,
    /// external port global) so bind/removal events can be applied.
    by_object: HashMap<GraphLinkObjectId, (GraphLinkId, GlobalId)>,
    /// Last external-port snapshot pushed to shared state (for the UI browser).
    external_seen: BTreeMap<(String, String), ExternalPort>,
    /// Last live-link snapshot pushed to shared state (for the UI detail view).
    runtime_seen: Vec<RuntimeLink>,
    /// Set when the desired set or the graph model changed; drives a coalesced
    /// reconcile pass.
    dirty: bool,
}

/// Grow `data` so that `index` is addressable, and return the entry at it.
fn entry<T>(data: &mut Vec<T>, index: usize) -> &mut T
where
    T: Default,
{
    if data.len() <= index {
        data.resize_with(index + 1, T::default);
    }

    &mut data[index]
}

/// The PipeWire `port.name` and `audio.channel` for one channel of a livemix
/// port.
///
/// A mono port keeps its own name and channel mapping. A stereo port is two
/// PipeWire ports, so each side is suffixed and pinned to front left/right —
/// the convention peers use to recognize a stereo pair — regardless of the
/// channel configured on the port itself.
fn channel_props(
    name: &str,
    channel: api::Channel,
    kind: Kind,
    index: usize,
) -> (String, Cow<'static, str>) {
    if !kind.is_stereo() {
        return (name.to_owned(), channel.as_prop_value());
    }

    match index {
        0 => (format!("{name}_FL"), Cow::Borrowed("FL")),
        _ => (format!("{name}_FR"), Cow::Borrowed("FR")),
    }
}

/// Whether the negotiated `format` on a port is one we can process this cycle.
/// `graph_rate` is the driver clock's sample rate (`rate.denom`).
///
/// The port's format rate must equal the graph rate: in PipeWire the whole
/// graph runs on a single negotiated clock, and rate conversion is the job of
/// dedicated adapter nodes at the graph boundary, not a DSP node like this one.
/// A disagreement means formats are mid-renegotiation (or a bug), so we skip the
/// port until they reconcile rather than play it back at the wrong pitch.
fn format_matches(format: Option<&object::AudioFormat>, port: PortId, graph_rate: u32) -> bool {
    let Some(f) = format else {
        return false;
    };

    if f.channels != 1
        || !matches!(f.format, id::AudioFormat::F32P | id::AudioFormat::F32)
        || f.rate == 0
    {
        return false;
    }

    if graph_rate != 0 && f.rate != graph_rate {
        tracing::warn!(
            ?port,
            port_rate = f.rate,
            graph_rate,
            "Port format rate disagrees with graph clock rate, skipping port"
        );
        return false;
    }

    true
}

impl Processor {
    /// Record the audio format negotiated on a local port.
    fn set_format(
        &mut self,
        direction: Direction,
        port_id: PortId,
        format: Option<object::AudioFormat>,
    ) {
        // The format is negotiated per PipeWire port, so it belongs to a single
        // channel of the livemix port that owns it.
        match direction {
            Direction::Input => {
                let Some((slot, channel)) = self.input_channels.get(port_id) else {
                    return;
                };

                if let Some(c) = self
                    .inputs
                    .get_mut(slot)
                    .and_then(|d| d.channels.get_mut(channel))
                {
                    c.format = format;
                }
            }
            Direction::Output => {
                let Some((slot, channel)) = self.output_channels.get(port_id) else {
                    return;
                };

                if let Some(c) = self
                    .outputs
                    .get_mut(slot)
                    .and_then(|d| d.channels.get_mut(channel))
                {
                    c.format = format;
                }
            }
        }
    }

    /// Poll every target's control state, advance its gain smoother and release
    /// its meter by the wall-clock time of a single process cycle.
    ///
    /// Called exactly once per cycle, before any audio is touched, so every gain
    /// used below is the one belonging to this block.
    fn advance_dynamics(&mut self, cycle_nanos: u64) {
        // Plugin parameters are polled in the same pass as every fader, so all
        // of a block's configuration is settled before any of it is processed.
        let ctx = Ctx {
            rate: self.graph_rate as f32,
            frames: self.duration,
        };
        if self.coefficient_nanos != cycle_nanos {
            self.coefficient_nanos = cycle_nanos;
            self.meter_decay = PeakMeter::decay_multiplier(cycle_nanos);
            self.smoothing_alpha = GainSmoother::default_alpha(cycle_nanos);
        }

        let meter_decay = self.meter_decay;
        let smoothing_alpha = self.smoothing_alpha;

        for d in self.inputs.iter_mut() {
            d.dynamics.advance(cycle_nanos, smoothing_alpha);
            d.trim.advance(cycle_nanos, smoothing_alpha);
            d.balance.advance(cycle_nanos, smoothing_alpha);
            d.analysis.decay(meter_decay);
            d.inserts.advance(&ctx);
        }

        for d in self.outputs.iter_mut() {
            d.dynamics.advance(cycle_nanos, smoothing_alpha);
            d.balance.advance(cycle_nanos, smoothing_alpha);
            d.analysis.decay(meter_decay);
            d.inserts.advance(&ctx);
        }

        for bus in self.buses.iter_mut() {
            bus.dynamics.advance(cycle_nanos, smoothing_alpha);
            bus.analysis.decay(meter_decay);

            // Every destination runs its own copy of the bus's chain, so every
            // copy has to be brought up to date.
            for dest in bus.dest_state.iter_mut() {
                dest.inserts.advance(&ctx);
            }

            // Padding and disabled route cells need only let any visible meter
            // settle. Poll controls exclusively for the sparse active routes.
            for link in bus.links.iter_mut() {
                link.analysis.decay(meter_decay);
            }

            for (output_id, dest) in bus.dest_state.iter().enumerate() {
                for &input_id in &dest.sources {
                    let Some(link) = bus.links.get_mut(input_id, output_id) else {
                        continue;
                    };

                    link.dynamics.advance(cycle_nanos, smoothing_alpha);
                    link.balance.advance(cycle_nanos, smoothing_alpha);
                }
            }
        }
    }

    /// Phase 1: give every input port exactly one `duration`-long block of
    /// audio.
    ///
    /// The buffer is zeroed first, so a port whose sources all missed this cycle
    /// contributes silence rather than stale audio, and every consumer
    /// downstream sees the same fixed-length block regardless of what the
    /// sources did.
    fn read_inputs(&mut self, node: &ClientNode, spectrum: &SpectrumConfig) -> Result<()> {
        let cycle = self.cycle;
        let duration = self.duration;
        let graph_rate = self.graph_rate;
        let report_diag = self.report_diag;

        let Processor {
            inputs,
            input_channels,
            window,
            ..
        } = self;

        // A data model whose port is gone must not keep routing the last block
        // it read, so nothing is active until this cycle says so.
        for d in inputs.iter_mut() {
            d.active = false;

            for c in d.channels.iter_mut() {
                c.active = false;
            }
        }

        for port in node.ports.input_ports() {
            let Some((slot, channel)) = input_channels.get(port.id) else {
                continue;
            };

            let Some(d) = inputs
                .get_mut(slot)
                .and_then(|d| d.channels.get_mut(channel))
            else {
                continue;
            };

            if !format_matches(d.format.as_ref(), port.id, graph_rate) {
                // Not processed this cycle; the port's meter simply releases.
                continue;
            }

            d.begin(duration);
            d.active = true;

            // Per-port diagnostics for the ~1s line below.
            let mut mixes = 0usize;
            let mut delivered = 0usize;

            for mix in port.mixes() {
                // A source that has not handed over its buffer by the time this
                // cycle runs cannot be waited for: the block is due now. Its
                // contribution is silence, which is an xrun.
                if !mix.have_data(cycle) {
                    window.input_xruns += 1;
                    continue;
                }

                let ib = mix.next_input(cycle)?;
                mixes += 1;

                let buffer = ib.buffer();
                let data = &buffer.datas[0];

                // SAFETY: Since this is an input buffer, we assume that it is
                // valid.
                let valid_region = unsafe { data.valid_region() };

                let Some(input_region) = valid_region else {
                    bail!("No valid memory region");
                };

                let input_region = input_region.cast_array::<f32>()?;
                let input = input_region.as_slice();

                // PipeWire hands each connected source exactly one cycle per
                // tick, so anything else means livemix and the source disagree
                // about the block size: the surplus is dropped and any
                // shortfall stays silent, either of which is audible.
                //
                // TODO: If input length is longer than duration, we have a
                // surplus that can be buffered and used in the next cycle. We
                // don't have to mark the buffer as `need_data()` in which case
                // the producer should not feel compelled to produce more data.
                // We just need to keep track of where our read cursor is.
                if input.len() < duration {
                    window.input_size_mismatch += 1;
                }

                delivered = delivered.max(input.len());

                if mixes == 1 {
                    let len = d.buffer.len().min(input.len());
                    d.buffer[..len].copy_from_slice(&input[..len]);
                } else {
                    math::add(&mut d.buffer, input);
                }

                unsafe {
                    ib.need_data();
                }
            }

            // Paced to ~1/s. One line per fed port exposes whether a source
            // delivers fewer than `duration` samples per cycle (a rate deficit)
            // and how many of its mixes are actually delivering, so a single
            // starving source can be told apart from healthy ones.
            if report_diag && mixes > 0 {
                tracing::debug!(
                    port = port.id.index(),
                    channel,
                    mixes,
                    delivered,
                    duration,
                    fmt_rate = d.format.as_ref().map(|f| f.rate).unwrap_or(0),
                    "input port cycle"
                );
            }
        }

        // Every channel has its block by now, so the port can be metered as a
        // whole, at whichever of the four points around its chains and its fader
        // the tap is set to.
        let ctx = Ctx {
            rate: graph_rate as f32,
            frames: duration,
        };

        let aux = Aux::default();

        for d in inputs.iter_mut() {
            let InputPort {
                channels,
                active,
                dynamics,
                trim,
                balance,
                analysis,
                inserts,
                dry,
                dry_ready,
                post,
                post_ready,
                ..
            } = d;

            *dry_ready = false;
            *post_ready = false;
            *active = channels.iter().any(|c| c.active);

            if !*active {
                continue;
            }

            // A partially active stereo port still presents both channels to
            // plugins and routing. Clear only its missing side; ports with no
            // active channel were skipped without touching their buffers.
            for c in channels.iter_mut().filter(|c| !c.active) {
                c.begin(duration);
            }

            // Trim and balance both sit at the head of the channel strip, so
            // they are applied to the block itself: this port's meter and
            // analyzer, its fader, and every route it feeds all see the
            // corrected signal. Like every other gain they ramp across the block
            // rather than stepping at the boundary. Both are neutral in the
            // overwhelmingly common case, which costs nothing to skip.
            let (trim_start, trim_end) = trim.ramp();
            let count = channels.len();

            for (channel, c) in channels.iter_mut().enumerate() {
                let (balance_start, balance_end) = balance.ramp(channel, count);

                let start = trim_start * balance_start;
                let end = trim_end * balance_end;

                if start == 1.0 && end == 1.0 {
                    continue;
                }

                math::scale_ramp(&mut c.buffer, start, end);
            }

            // The pre-fader chain sits where trim and balance leave off, so a
            // tap that sits after it — and every route that injects after it —
            // sees what it does. That is what "pre-fader insert" means. It
            // processes in place, so the signal ahead of it is kept: it is the
            // only point in the strip that would otherwise be lost, and the copy
            // is negligible beside the chain about to run over the same samples.
            if inserts.pre.is_active() {
                dry.begin_overwrite(count, duration);

                for (channel, c) in channels.iter().enumerate() {
                    let Some(out) = dry.channels.get_mut(channel) else {
                        continue;
                    };

                    out.copy_from_slice(&c.buffer);
                }

                *dry_ready = true;

                let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
                inserts.pre.process(&mut blocks, &aux, &ctx);
            }

            // The input fader is otherwise never written into a block — it is
            // folded into each route's gain when the mix runs — so a post-fader
            // insert has nothing to process until the faded signal is
            // materialized. That only happens when there is a chain to run over
            // it; without one, nothing here costs anything and every route reads
            // the block exactly as it always did.
            if inserts.post.is_active() {
                post.begin_overwrite(count, duration);

                let (fader_start, fader_end) = dynamics.ramp();

                for (channel, c) in channels.iter().enumerate() {
                    let Some(out) = post.channels.get_mut(channel) else {
                        continue;
                    };

                    math::copy_ramp(out, &c.buffer, fader_start, fader_end);
                }

                inserts.post.process(&mut post.blocks(), &aux, &ctx);
                *post_ready = true;
            }

            // The port's own tap resolves exactly as a route's does — see
            // [`InputPort::source_block`] — with the one point that is never
            // written anywhere, between the fader and the post-fader chain,
            // reading the block and folding the fader in as the tap
            // accumulates. Mute rides in the fader, so a pre-fader tap keeps
            // reading a muted channel and a post-fader one follows it down.
            let insertion = analysis.insertion;
            let (_, fader) = dynamics.ramp();

            let (source, scale) = if insertion.taps_dry() && *dry_ready {
                (Some(&*dry), 1.0)
            } else if insertion.has_effects() && insertion.is_post_fader() && *post_ready {
                (Some(&*post), 1.0)
            } else {
                (None, analysis.tap(fader))
            };

            for channel in 0..count {
                let block = match source {
                    Some(scratch) => scratch.get(channel),
                    None => channels.get(channel).map(|c| c.buffer.as_slice()),
                };

                let Some(block) = block else {
                    continue;
                };

                analysis.feed(channel, block, scale, spectrum);
            }
        }

        Ok(())
    }

    /// Phase 2: acquire a PipeWire buffer for every output port that is
    /// instantly ready, and zero its mix accumulator.
    ///
    /// An output with no free buffer right now takes no part in this cycle.
    /// There is nothing to wait for inside a realtime cycle, so it is counted as
    /// an xrun and skipped; the routing phase leaves it alone.
    fn acquire_outputs<'a>(
        &mut self,
        node: &'a ClientNode,
        acquired: &mut bumpalo::collections::Vec<'_, Output<'a>>,
    ) -> Result<()> {
        let duration = self.duration;
        let graph_rate = self.graph_rate;
        let cycle = self.cycle;

        let Processor {
            outputs,
            output_channels,
            window,
            ..
        } = self;

        // Nothing is mixed into an output until this cycle has acquired a
        // buffer for it, so a port that is gone cannot be written to.
        for d in outputs.iter_mut() {
            d.ready = false;

            for c in d.channels.iter_mut() {
                c.active = false;
            }
        }

        for port in node.ports.output_ports() {
            let Some((slot, channel)) = output_channels.get(port.id) else {
                continue;
            };

            let Some(d) = outputs
                .get_mut(slot)
                .and_then(|d| d.channels.get_mut(channel))
            else {
                continue;
            };

            // Sitting out a cycle only costs something when somebody is
            // listening: a port with no links has no peer to re-read a stale
            // block, so it is idle rather than unhealthy and must not be
            // counted. Otherwise every unlinked port would tick the counter
            // 48000/quantum times a second and bury the real signal.
            let has_peers = port.mixes().next().is_some();

            // Counted rather than skipped in silence: the port has peers, and
            // every cycle it sits out is a cycle in which they re-read the block
            // they already have. Brief during link setup, but sustained counts
            // mean a port that never finished negotiating -- which is otherwise
            // inaudible in every other counter.
            if !format_matches(d.format.as_ref(), port.id, graph_rate) {
                if has_peers {
                    window.output_inactive += 1;
                }

                continue;
            }

            let ob = match port.next_output(cycle) {
                Ok(ob) => ob,
                Err(e) if e.no_free_buffer() => {
                    window.output_xruns += 1;
                    continue;
                }
                // A port whose buffers have not been negotiated yet cannot
                // produce anything, but that is a setup state rather than a
                // missed cycle and must not be reported as an xrun.
                Err(e) if e.no_buffers() => {
                    if has_peers {
                        window.output_inactive += 1;
                    }

                    continue;
                }
                Err(e) => return Err(anyhow!(e)),
            };

            // The region is a capacity rather than a length, so it may be larger
            // than the quantum; only a region too small to hold a whole cycle is
            // a fault, and it would silently truncate the tail of the block.
            let len = ob.buffer().datas[0]
                .uninit_region()
                .cast_array::<MaybeUninit<f32>>()?
                .len();

            if len < duration {
                window.output_size_mismatch += 1;
            }

            d.begin(duration);
            d.active = true;

            acquired.push(Output { slot, channel, ob });
        }

        // A port takes part in the cycle as soon as any of its channels
        // acquired a buffer; routing then skips the channels that did not.
        for d in outputs.iter_mut() {
            d.ready = d.channels.iter().any(|c| c.active);

            if d.ready {
                // Plugins process the port as a whole, so a missing side of a
                // partially ready stereo output must still be presented as
                // silence. Fully inactive ports avoid the clear altogether.
                for c in d.channels.iter_mut().filter(|c| !c.active) {
                    c.begin(duration);
                }
            }
        }

        Ok(())
    }

    /// Phase 3: sum every enabled route into the accumulator of the output port
    /// it feeds.
    ///
    /// Because the inputs are already read and the outputs already acquired,
    /// this is a pure in-memory mix: no route can arrive too late for the buffer
    /// it feeds, and no output can be finalized before a route reaches it.
    ///
    /// Walks destinations rather than sources, because a bus's master fader,
    /// its chains and its meter all act on what the bus delivers to one
    /// destination — the only signal a bus of crosspoints actually has.
    fn mix_buses(&mut self, spectrum: &SpectrumConfig) {
        let duration = self.duration;

        let Processor {
            inputs,
            outputs,
            buses,
            ..
        } = self;

        for bus in buses.iter_mut() {
            // The bus master is one target with as many signals as it has
            // destinations. Its peak meter takes the loudest of them (every
            // destination attacks it in turn), while its analyzer and its
            // plugins' operating points come from the lowest-numbered
            // destination alone — a spectrum window fed from several signals at
            // once would not be a spectrum of anything.
            let mut leading = true;

            // `dests` is already the sparse union of this bus's enabled route
            // columns. Walk its set bits directly instead of testing every
            // output slot in the graph.
            for word_index in 0..bus.dests.len() {
                let mut destinations = bus.dests[word_index];

                while destinations != 0 {
                    let bit = destinations.trailing_zeros() as usize;
                    let output_id = word_index * u64::BITS as usize + bit;
                    destinations &= destinations - 1;

                    if bus.mix_destination(output_id, inputs, outputs, duration, spectrum, leading)
                    {
                        leading = false;
                    }
                }
            }
        }
    }

    /// Phase 4: run the output chains, apply the fader, meter, mute, and hand
    /// each acquired buffer back to PipeWire.
    ///
    /// Runs in two passes. The first finishes each port as a whole, because a
    /// stereo plugin needs both of its channels at once and the acquired buffers
    /// arrive one channel at a time; the second is nothing but the handover.
    fn write_outputs(
        &mut self,
        acquired: &mut bumpalo::collections::Vec<'_, Output<'_>>,
        spectrum: &SpectrumConfig,
    ) -> Result<()> {
        let duration = self.duration;
        let graph_rate = self.graph_rate;

        let Processor {
            outputs, window, ..
        } = self;

        let ctx = Ctx {
            rate: graph_rate as f32,
            frames: duration,
        };

        let aux = Aux::default();

        for d in outputs.iter_mut() {
            let OutputPort {
                channels,
                ready,
                dynamics,
                balance,
                analysis,
                inserts,
                ..
            } = d;

            if !*ready {
                continue;
            }

            let count = channels.len();

            // An output port's only consumer of the signal ahead of its
            // pre-fader chain is its own tap, so unlike an input port it never
            // has to keep a copy: the tap is offered each point in turn as the
            // strip is walked, and reads the one it sits at in place.
            //
            // Two points either side of a chain that is empty are the same
            // block, so a tap at either sees the same signal — an output with no
            // plugins behaves exactly as it did before there were any.
            let tap = |analysis: &mut Analysis, channels: &[PortChannel], at| {
                if !analysis.taps(at) {
                    return;
                }

                for (channel, c) in channels.iter().enumerate() {
                    analysis.feed(channel, &c.buffer, 1.0, spectrum);
                }
            };

            tap(analysis, channels, Insertion::PreFader);

            // The pre-fader chain runs over the finished mix.
            if inserts.pre.is_active() {
                let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
                inserts.pre.process(&mut blocks, &aux, &ctx);
            }

            tap(analysis, channels, Insertion::PreFaderEffects);

            let (fader_start, fader_end) = dynamics.ramp();

            for (channel, c) in channels.iter_mut().enumerate() {
                // Balance rides along with the fader: it is a per-channel trim
                // of the same finished mix, so folding it in costs nothing over
                // applying the fader alone, and a post-fader tap sees it for
                // the same reason it sees the fader.
                let (balance_start, balance_end) = balance.ramp(channel, count);
                let gain_start = fader_start * balance_start;
                let gain_end = fader_end * balance_end;

                // The output fader ramps across the finished mix — and carries
                // mute with it, so muting fades out over the smoother's time
                // constant instead of stepping to zero at this block's edge.
                math::scale_ramp(&mut c.buffer, gain_start, gain_end);
            }

            tap(analysis, channels, Insertion::PostFader);

            // The post-fader chain is the last thing to touch the signal, so a
            // limiter placed here governs what actually leaves.
            if inserts.post.is_active() {
                let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
                inserts.post.process(&mut blocks, &aux, &ctx);
            }

            tap(analysis, channels, Insertion::PostFaderEffects);

            // Mute has to be exactly silent, and a chain that was handed silence
            // is not obliged to hand silence back — an equalizer rings on past
            // its input for as long as its filters take to settle. Once the fade
            // has actually reached zero the block is replaced outright, which
            // costs a memset on a port that is already delivering nothing and
            // never truncates the fade itself.
            if dynamics.is_muted() {
                for c in channels.iter_mut() {
                    c.buffer.fill(0.0);
                }
            }
        }

        for Output { slot, channel, ob } in acquired.drain(..) {
            let Some(d) = outputs.get_mut(slot) else {
                continue;
            };

            let Some(c) = d.channels.get_mut(channel) else {
                continue;
            };

            let b = ob.buffer();
            let data = &b.datas[0];

            let region = data.uninit_region().cast_array::<MaybeUninit<f32>>()?;
            let len = region.len().min(c.buffer.len());

            // SAFETY: The region is at least `len` samples long, and it is
            // distinct memory from the accumulator being copied out of.
            unsafe {
                ptr::copy_nonoverlapping(c.buffer.as_ptr(), region.as_mut_ptr().cast::<f32>(), len);
            }

            data.write_chunk(ffi::Chunk {
                size: u32::try_from(len.saturating_mul(mem::size_of::<f32>())).unwrap_or(u32::MAX),
                offset: 0,
                stride: mem::size_of::<f32>() as i32,
                flags: ChunkFlags::NONE,
            });

            // The handover reports peers that had not read the block they were
            // given before this one replaced it. Nothing else observes that: a
            // buffer was free, the publish succeeded, and the pool never ran
            // dry, so every other counter stays at zero while whole cycles are
            // dropped unread by a sink that cannot keep pace.
            let handover = ob.have_data();
            window.output_stalled += u64::from(handover.stalled);
        }

        Ok(())
    }

    /// Publish each target's current meter level to its shared cell for the UI.
    fn publish_meters(&self) {
        for d in &self.inputs {
            d.analysis.publish();
        }

        for d in &self.outputs {
            d.analysis.publish();
        }

        for bus in &self.buses {
            bus.analysis.publish();

            for link in bus.links.iter() {
                link.analysis.publish();
            }
        }
    }

    /// Publish any analyzed target whose filter bank has advanced by a hop.
    ///
    /// The comparatively expensive transform is confined to this once-per-cycle
    /// pass (the hot path only accumulates samples), and it runs only for
    /// targets that opted in, so a mix with no analyzers enabled pays nothing
    /// beyond the branch. The engine's scratch buffers are reused across every
    /// target, so no allocation happens here.
    ///
    /// A target that was fed nothing this cycle is advanced over the same length
    /// of silence first, so a signal that stops decays away instead of leaving
    /// its last frame in the shared cell for the UI to keep drawing. See
    /// [`Analysis::idle`].
    fn compute_spectra(&mut self, config: &SpectrumConfig) {
        let duration = self.duration;

        // Destructure so the engine and the per-target data can be borrowed
        // disjointly and mutably at the same time.
        let Processor {
            spectrum,
            inputs,
            outputs,
            buses,
            ..
        } = self;

        for d in inputs.iter_mut() {
            d.analysis.idle(duration, config);
            d.analysis.compute(spectrum);
        }

        for d in outputs.iter_mut() {
            d.analysis.idle(duration, config);
            d.analysis.compute(spectrum);
        }

        for bus in buses.iter_mut() {
            bus.analysis.idle(duration, config);
            bus.analysis.compute(spectrum);

            for link in bus.links.iter_mut() {
                link.analysis.idle(duration, config);
                link.analysis.compute(spectrum);
            }
        }
    }

    /// Apply transient single-view analyzer requirements without changing the
    /// persistent RTA toggles carried by ports and buses.
    fn sync_analyzer_requests(&mut self) {
        let Processor {
            spectrum,
            inputs,
            outputs,
            buses,
            ..
        } = self;

        for port in inputs {
            port.analysis
                .set_requested(spectrum.requests(SampleTarget::Port { id: port.id }));
        }

        for port in outputs {
            port.analysis
                .set_requested(spectrum.requests(SampleTarget::Port { id: port.id }));
        }

        for bus in buses {
            bus.analysis
                .set_requested(spectrum.requests(SampleTarget::Bus { id: bus.id }));

            for link in bus.links.iter_mut() {
                link.analysis
                    .set_requested(spectrum.requests(SampleTarget::BusLink {
                        id: bus.id,
                        link: ApiLink::new(link.from, link.to),
                    }));
            }
        }
    }

    /// Process one graph cycle.
    ///
    /// The cycle is strictly linear: read every input, acquire the outputs that
    /// are ready, mix, then write. Every buffer involved is exactly
    /// `node.duration` samples long, so the phases can be reasoned about — and
    /// metered — independently of each other.
    #[cfg_attr(feature = "timings", tracing::instrument(skip(self, alloc, node)))]
    fn process(&mut self, alloc: &bumpalo::Bump, node: &ClientNode) -> Result<()> {
        // A cycle we were not triggered for is not ours to run: the previous
        // cycle's output buffers have not been recycled, and `end_process` will
        // decline to signal any peer, so anything acquired here would be
        // stranded. Settle the activation state and wait for the next wakeup.
        if !node.start_process(&mut self.stats)? {
            node.end_process(&mut self.stats)?;
            return Ok(());
        }

        let _flush_denormals = FlushDenormals::new();

        #[cfg(feature = "timings")]
        if let Some(a) = &node.activation {
            if let Some(started) = node.processing_started().map(|t| t.get()) {
                let signal_time = unsafe { client::ptr::volatile!(a, signal_time).read() };
                let diff = started.wrapping_sub(signal_time);
                tracing::info!(target: "timings", ?diff, ?signal_time, ?started);
            }
        }

        let Some(clock) = node.clock() else {
            bail!("Clock is not configured on node")
        };

        let duration = clock.duration as usize;

        if duration > crate::MAX_BLOCK_FRAMES {
            // The node advertises buffers against this same limit. Refuse a
            // broken negotiation instead of growing every accumulator from the
            // realtime callback.
            node.end_process(&mut self.stats)?;
            bail!(
                "Graph quantum {duration} exceeds livemix limit {}",
                crate::MAX_BLOCK_FRAMES
            );
        }

        self.duration = duration;
        // The graph cycle counter, whose low bit selects the reader slot of an
        // async input IO area.
        self.cycle = clock.cycle;

        // The graph's negotiated sample rate. In PipeWire the clock rate is a
        // fraction of seconds per sample, so its denominator is the rate in Hz.
        self.graph_rate = clock.rate.denom;

        // The wall-clock time this cycle represents, derived from the driver
        // clock's cycle duration (in samples) and rate (seconds per sample).
        // Advances the gain smoothers and releases the meters by exactly one
        // cycle.
        let cycle_nanos = clock.nanos().unwrap_or(FALLBACK_CYCLE_NANOS);
        let spectrum_config = self.spectrum.config(self.graph_rate);

        self.advance_dynamics(cycle_nanos);

        // Pace the input diagnostics to roughly one emission per second so a
        // troubleshooting session (`RUST_LOG=livemix::audio_backend=debug`) gets
        // a readable per-port picture instead of one line per cycle.
        self.report_accum_nanos = self.report_accum_nanos.saturating_add(cycle_nanos);
        self.report_diag = self.report_accum_nanos >= 1_000_000_000;

        let mut acquired = bumpalo::collections::Vec::with_capacity_in(
            node.ports.output_ports().size_hint().1.unwrap_or_default(),
            alloc,
        );

        time_it!(read_inputs, self.read_inputs(node, &spectrum_config))?;
        time_it!(acquire_outputs, self.acquire_outputs(node, &mut acquired))?;
        time_it!(mix_buses, self.mix_buses(&spectrum_config));
        time_it!(
            write_outputs,
            self.write_outputs(&mut acquired, &spectrum_config)
        )?;

        // Publish the meter envelopes (decayed this cycle, attacked during
        // processing) to their shared cells for the UI to read.
        time_it!(publish_meters, self.publish_meters());

        // Publish any due analyzer frames. Skipped entirely for targets without
        // analysis enabled.
        time_it!(compute_spectra, self.compute_spectra(&spectrum_config));

        // Roughly once per second, fold the window's health into the monotonic
        // cumulative counters published to the web UI (via the timings channel)
        // independently of whether debug logging is enabled. The UI subtracts a
        // baseline to implement "reset", so the backend never needs to be told
        // to zero these.
        if self.report_diag {
            self.report_accum_nanos = 0;
            self.report_diag = false;
            self.publish_timings = true;

            self.health.accumulate(&self.window);

            if tracing::enabled!(tracing::Level::DEBUG) {
                tracing::debug!(
                    duration = self.duration,
                    graph_rate = self.graph_rate,
                    input_xruns = self.window.input_xruns,
                    output_xruns = self.window.output_xruns,
                    input_size_mismatch = self.window.input_size_mismatch,
                    output_size_mismatch = self.window.output_size_mismatch,
                    output_stalled = self.window.output_stalled,
                    output_inactive = self.window.output_inactive,
                    "dsp health (last ~1s)"
                );
            }

            self.window = Health::default();
        }

        if let Some(timing) = node.end_process(&mut self.stats)? {
            // Pop before pushing so a full VecDeque never transiently grows to
            // 129 elements and reallocates inside the callback.
            if self.timings.len() == TIMING_SAMPLES {
                self.timings.pop_front();
            }

            self.timings.push_back(timing);
        }

        Ok(())
    }

    /// Adopt a host's plugin chain as the control plane currently describes it.
    ///
    /// A bus gets one copy of the chain per destination it feeds: the only
    /// signal a bus of crosspoints has is what it delivers to a particular
    /// destination, so that is what its plugins act on. Parameters are shared
    /// between the copies; their state — filter memory, envelopes — is not.
    ///
    /// Runs on the control plane between cycles, where allocating and locking
    /// are already the norm.
    fn attach_plugins(&mut self, host: ChainHost, chain: &[crate::shared::Plugin]) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let Some(slot) = mapping.slot() else {
                    return;
                };

                let inserts = match mapping.direction {
                    Direction::Input => self.inputs.get_mut(slot).map(|d| &mut d.inserts),
                    Direction::Output => self.outputs.get_mut(slot).map(|d| &mut d.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.attach(chain);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = self.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = self.buses.get_mut(bus_id.index()) else {
                    return;
                };

                for output_id in bus.dests.as_slice().iter_ones() {
                    let Some(dest) = bus.dest_state.get_mut(output_id as usize) else {
                        continue;
                    };

                    dest.inserts.attach(chain);
                }
            }
        }
    }

    /// Apply one plugin setting without rebuilding the host's chains.
    ///
    /// A port owns one runtime chain. A bus owns one independent runtime chain
    /// per destination, so the same delta is forwarded to every active copy.
    /// Each matching slot keeps its DSP history and is reconfigured before the
    /// next block is processed.
    fn set_plugin_setting(
        &mut self,
        host: ChainHost,
        plugin_id: PluginId,
        key: &ConfigKey,
        value: &PluginValue,
    ) {
        match host {
            ChainHost::Port { id } => {
                let Some(mapping) = self.to_port.get(&id) else {
                    return;
                };

                let Some(slot) = mapping.slot() else {
                    return;
                };

                let inserts = match mapping.direction {
                    Direction::Input => self.inputs.get_mut(slot).map(|data| &mut data.inserts),
                    Direction::Output => self.outputs.get_mut(slot).map(|data| &mut data.inserts),
                };

                if let Some(inserts) = inserts {
                    inserts.set_setting(plugin_id, key, value);
                }
            }
            ChainHost::Bus { id } => {
                let Some(bus_id) = self.to_bus.get(&id) else {
                    return;
                };

                let Some(bus) = self.buses.get_mut(bus_id.index()) else {
                    return;
                };

                for output_id in bus.dests.as_slice().iter_ones() {
                    let Some(dest) = bus.dest_state.get_mut(output_id as usize) else {
                        continue;
                    };

                    dest.inserts.set_setting(plugin_id, key, value);
                }
            }
        }
    }

    fn update_from_client(
        &mut self,
        client: &SharedClient,
        current_node: Option<ClientNodeId>,
        stream: &mut Stream,
    ) -> Result<()> {
        fn api_direction(direction: api::Direction) -> Direction {
            match direction {
                api::Direction::Input => Direction::Input,
                api::Direction::Output => Direction::Output,
            }
        }

        let Some(node_id) = current_node else {
            return Ok(());
        };

        let mut node_changed = false;

        // Chains are adopted after the event loop rather than inside it: several
        // events imply the same host, the shared `plugins` map has to be locked
        // to read one, and a host that has only just come into existence has no
        // slot to attach to until its own event has been handled.
        let mut attach: Vec<ChainHost> = Vec::new();

        while let Some(ev) = client.next() {
            tracing::trace!(?ev, "Processing client event");

            match ev {
                ClientEvent::PortUpdated(id) => {
                    let shared = client.shared();
                    let ports = shared.shared_ports();

                    let Some(p) = ports.get(id) else {
                        // Port has already been removed.
                        continue;
                    };

                    // Pin the advertised format to the current graph clock rate
                    // so sources at other rates are resampled to it, rather than
                    // linked through and starving livemix. Falls back to the
                    // default until the first cycle establishes the real rate.
                    let rate = if self.graph_rate != 0 {
                        self.graph_rate
                    } else {
                        WANTED_DEFAULT_RATE
                    };

                    let node = stream.node_mut(node_id)?;

                    // A freshly seen port should adopt its gain immediately; an
                    // update to an existing port should ramp to it.
                    let is_new = !self.to_port.contains_key(&id);

                    let direction = api_direction(p.direction);
                    let wanted = p.kind.channels();

                    let mut mapping = self.to_port.remove(&id).unwrap_or(PortMapping {
                        direction,
                        channels: Vec::new(),
                    });

                    let channels = match direction {
                        Direction::Input => &mut self.input_channels,
                        Direction::Output => &mut self.output_channels,
                    };

                    // Narrowing (stereo -> mono) drops trailing channels. The
                    // first channel is never removed, so the slot the routing
                    // matrices are keyed on survives a layout change.
                    while mapping.channels.len() > wanted {
                        let Some(local) = mapping.channels.pop() else {
                            break;
                        };

                        if node.ports.remove(direction, local) {
                            node_changed = true;
                        }

                        channels.remove(local);
                    }

                    // Widening (mono -> stereo), or a brand new port, adds the
                    // PipeWire ports the layout is missing.
                    while mapping.channels.len() < wanted {
                        node_changed = true;

                        let port = node.ports.insert(direction)?;
                        port.props
                            .insert(prop::FORMAT_DSP, "32 bit float mono audio");
                        add_port_params(port, rate)?;
                        mapping.channels.push(port.id);
                    }

                    // Name and channel-map every backing port. A stereo port
                    // presents itself to the graph as a front left/right pair so
                    // peers auto-connect it as one stereo device.
                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        let (name, audio_channel) =
                            channel_props(&p.name, p.channel, p.kind, channel);
                        let port = node.ports.get_mut(direction, local)?;

                        if port.props.insert(prop::PORT_NAME, &name) {
                            node_changed = true;
                        }

                        if port.props.insert(prop::PORT_ALIAS, &name) {
                            node_changed = true;
                        }

                        if port.props.insert(prop::AUDIO_CHANNEL, audio_channel) {
                            node_changed = true;
                        }
                    }

                    let slot = match mapping.slot() {
                        Some(slot) => slot,
                        // A layout always has at least one channel, so this
                        // cannot happen; put the mapping back rather than losing
                        // track of the ports it owns.
                        None => {
                            self.to_port.insert(id, mapping);
                            continue;
                        }
                    };

                    // Attach the lock-free control handle; gain/mute/solo are
                    // then polled from it each process cycle rather than carried
                    // on this event. A freshly seen port snaps to its stored
                    // gain, an existing one ramps. The meter and spectrum cells
                    // are where the levels computed each cycle are published.
                    let (data_channels, dynamics, analysis, balance, trim) = match p.direction {
                        api::Direction::Input => {
                            let data = entry(&mut self.inputs, slot);
                            data.id = p.id;
                            data.dry.reserve_limit();
                            data.post.reserve_limit();
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                Some(&mut data.trim),
                            )
                        }
                        api::Direction::Output => {
                            let data = entry(&mut self.outputs, slot);
                            data.id = p.id;
                            (
                                &mut data.channels,
                                &mut data.dynamics,
                                &mut data.analysis,
                                &mut data.balance,
                                None,
                            )
                        }
                    };

                    dynamics.attach(&p.control, p.state.gain, p.state.mute, p.state.solo, is_new);
                    analysis.attach(&p.meter, &p.spectrum, p.meter_insertion, p.analyze);
                    balance.attach(&p.balance_control, p.balance, is_new);

                    // Only an input port has a trim; it is the head of a capture
                    // channel strip, and there is nothing ahead of an output.
                    if let Some(trim) = trim {
                        trim.attach(&p.trim_control, p.trim, is_new);
                    }

                    // Mirror the layout into the data model and the reverse
                    // index the process path resolves ports through.
                    data_channels.resize_with(wanted, PortChannel::default);

                    for (channel, &local) in mapping.channels.iter().enumerate() {
                        channels.insert(local, slot, channel);
                    }

                    self.to_port.insert(id, mapping);
                    // A port that has only just appeared has a chain waiting for
                    // it in shared state with no event of its own, so every port
                    // update re-adopts one. Rebuilding reuses slots by
                    // identifier, so doing so repeatedly costs nothing and
                    // resets no filter.
                    attach.push(ChainHost::Port { id });
                }
                ClientEvent::PortRemoved(port_id) => {
                    let Some(mapping) = self.to_port.remove(&port_id) else {
                        continue;
                    };

                    let direction = mapping.direction;
                    let node = stream.node_mut(node_id)?;

                    let channels = match direction {
                        Direction::Input => &mut self.input_channels,
                        Direction::Output => &mut self.output_channels,
                    };

                    for &local in &mapping.channels {
                        if node.ports.remove(direction, local) {
                            node_changed = true;
                        }

                        channels.remove(local);
                    }

                    let Some(slot) = mapping.slot() else {
                        continue;
                    };

                    match direction {
                        Direction::Input => {
                            if let Some(d) = self.inputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                        Direction::Output => {
                            if let Some(d) = self.outputs.get_mut(slot) {
                                d.clear();
                            }
                        }
                    }

                    for bus in &mut self.buses {
                        match direction {
                            Direction::Input => {
                                bus.routes.clear_row_bit(slot as u32);
                            }
                            Direction::Output => {
                                bus.routes.clear_column_bit(slot as u32);
                            }
                        }

                        bus.rebuild_dests();
                    }
                }
                ClientEvent::BusUpdated(bus_id) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    let analyze = bus.analyze;

                    let index = match self.to_bus.get(&bus_id) {
                        Some(id) => id.index(),
                        None => {
                            let at = self.buses.len();

                            self.buses.push(BusData {
                                id: bus_id,
                                routes: Matrix::new(),
                                links: Matrix::new(),
                                dests: Vec::new(),
                                dest_state: Vec::new(),
                                scratch: Scratch::preallocated(),
                                dynamics: Dynamics::default(),
                                analysis: Analysis::default(),
                                kind: bus.kind,
                                analyze,
                            });

                            self.to_bus.insert(bus_id, BusId(at));
                            at
                        }
                    };

                    let Some(d) = self.buses.get_mut(index) else {
                        continue;
                    };

                    // The master is a fader like any other: attached to its
                    // lock-free cell once, then polled and ramped every cycle. A
                    // freshly seen bus snaps to its gain, an existing one ramps.
                    let is_new = d.dynamics.control.is_none();
                    d.dynamics.attach(
                        &bus.control,
                        bus.state.gain,
                        bus.state.mute,
                        bus.state.solo,
                        is_new,
                    );

                    d.analysis
                        .attach(&bus.meter, &bus.spectrum, bus.meter_insertion, analyze);

                    // The analysis toggle and the channel layout are bus-wide
                    // settings that every route in it follows.
                    d.analyze = analyze;
                    d.kind = bus.kind;

                    for link in d.links.iter_mut() {
                        link.analysis.configured = analyze;

                        if analyze && link.analysis.meter_cell.is_some() {
                            link.analysis.reserve_spectrum();
                        }
                    }

                    attach.push(ChainHost::Bus { id: bus_id });
                }
                ClientEvent::BusRemoved(bus_id) => {
                    let Some(bus_id) = self.to_bus.remove(&bus_id) else {
                        continue;
                    };

                    if bus_id.index() >= self.buses.len() {
                        continue;
                    }

                    // Remove the bus efficiently.
                    self.buses.swap_remove(bus_id.index());

                    // Map the moved bus to the correct id.
                    if let Some(bus) = self.buses.get_mut(bus_id.index()) {
                        self.to_bus.insert(bus.id, bus_id);
                    }
                }
                ClientEvent::LinkUpdated(bus_id, link) => {
                    let shared = client.shared();
                    let buses = shared.shared_buses();

                    // A route is keyed on the slot of each endpoint, which is the
                    // local port of its first channel and stays put across
                    // layout changes.
                    let Some(from) = self
                        .to_port
                        .get(&link.from)
                        .filter(|m| m.direction == Direction::Input)
                        .and_then(PortMapping::slot)
                    else {
                        continue;
                    };

                    let Some(to) = self
                        .to_port
                        .get(&link.to)
                        .filter(|m| m.direction == Direction::Output)
                        .and_then(PortMapping::slot)
                    else {
                        continue;
                    };

                    let Some(bus_local_id) = self.to_bus.get(&bus_id) else {
                        continue;
                    };

                    let Some(bus) = buses.get(&bus_id) else {
                        continue;
                    };

                    let Some(bus_data) = self.buses.get_mut(bus_local_id.index()) else {
                        continue;
                    };

                    // Analysis is a bus-wide setting, so every route in the bus
                    // follows the bus it belongs to.
                    let analyze = bus_data.analyze;

                    bus_data.links.reserve(from, to, BusMix::default());

                    let enabled = if let (Some(data), Some(d)) =
                        (bus_data.links.get_mut(from, to), bus.links.get(&link))
                    {
                        data.from = link.from;
                        data.to = link.to;
                        data.insertion = d.insertion;
                        data.channels = d.channels;

                        // Attach the lock-free control handle; gain/mute/solo are
                        // polled from it each process cycle. Snap on first
                        // attach, ramp on subsequent updates.
                        let is_new = data.dynamics.control.is_none();

                        data.dynamics.attach(
                            &d.control,
                            d.state.gain,
                            d.state.mute,
                            d.state.solo,
                            is_new,
                        );

                        data.balance.attach(&d.balance_control, d.balance, is_new);

                        data.analysis
                            .attach(&d.meter, &d.spectrum, d.meter_insertion, analyze);

                        d.enabled
                    } else {
                        false
                    };

                    if enabled {
                        bus_data.routes.set_bit(from as u32, to as u32);
                    } else {
                        bus_data.routes.clear_bit(from as u32, to as u32);
                    }

                    // The set of destinations is what the mix walks, so it is
                    // recomputed here rather than derived from the matrix every
                    // cycle.
                    bus_data.rebuild_dests();

                    // A destination that has just appeared needs its own copy of
                    // the bus's chain.
                    attach.push(ChainHost::Bus { id: bus_id });
                }
                ClientEvent::PluginsChanged(host) => attach.push(host),
                ClientEvent::PluginSettingChanged {
                    host,
                    plugin_id,
                    key,
                    value,
                } => self.set_plugin_setting(host, plugin_id, &key, &value),
                ClientEvent::AnalyzerSettingChanged {
                    client_id,
                    view_id,
                    target,
                    key,
                    value,
                } => self
                    .spectrum
                    .set_setting(client_id, view_id, target, key, value),
                ClientEvent::AnalyzerViewRemoved { client_id, view_id } => {
                    self.spectrum.remove_view(client_id, view_id);
                }
                ClientEvent::PluginRemoved(..) => {
                    // Always followed by a `PluginsChanged` for the same host,
                    // which is what adopts the chain the removal left behind.
                }
                ClientEvent::ConfigChanged(_) => { /* not interested */ }
                ClientEvent::PortsReordered { .. } => { /* not interested */ }
                ClientEvent::BusesReordered { .. } => { /* not interested */ }
                ClientEvent::ControlTargetAssigned(_, _) => { /* not interested */ }
                ClientEvent::ControlTargetUnassigned(_, _) => { /* not interested */ }
                ClientEvent::ControlTargetRemoved(_) => { /* not interested */ }
                ClientEvent::GraphLinkUpdated(id) => {
                    let shared = client.shared();
                    let graph_links = shared.graph_links().lock();

                    if let Some(gl) = graph_links.get(&id) {
                        self.graph.desired.insert(
                            id,
                            DesiredLink {
                                port: gl.port,
                                channel: gl.channel,
                                direction: gl.direction,
                                node_name: gl.node_name.clone(),
                                port_name: gl.port_name.clone(),
                                enabled: gl.enabled,
                            },
                        );
                    }

                    self.graph.dirty = true;
                }
                ClientEvent::GraphLinkRemoved(id) => {
                    self.graph.desired.remove(&id);

                    // Tear down every fanned-out link for this desired link.
                    if let Some(links) = self.graph.created.remove(&id) {
                        for live in links.into_values() {
                            self.graph.by_object.remove(&live.object);
                            stream.destroy_graph_link(live.object)?;
                        }
                    }

                    self.graph.dirty = true;
                }
                ClientEvent::ExternalPortDiscovered(_)
                | ClientEvent::ExternalPortRemoved(_)
                | ClientEvent::RuntimeLinksChanged => {
                    // Produced by this backend from the graph model; ignore the echo.
                }
            }
        }

        if !attach.is_empty() {
            attach.sort_unstable();
            attach.dedup();

            let shared = client.shared();
            let plugins = shared.plugins().lock();

            for host in attach {
                let chain = plugins.get(&host).map(Vec::as_slice).unwrap_or_default();
                self.attach_plugins(host, chain);
            }
        }

        // This also covers ports, buses, or links attached after the analyzer
        // view that requested them.
        self.sync_analyzer_requests();

        // Analyzer settings arrive on this control-plane pass. Rebuild their
        // shared coefficient bank here whenever the graph rate is already
        // known, leaving only an actual graph-rate transition to be handled by
        // the process callback.
        if self.graph_rate != 0 {
            drop(self.spectrum.config(self.graph_rate));
        }

        if node_changed {
            stream.node_updated(node_id);
        }

        self.reconcile_graph(client, node_id, stream)?;

        Ok(())
    }

    /// Record that a link we created has bound to a global id.
    fn note_graph_link_created(&mut self, object: GraphLinkObjectId, id: GlobalId) {
        if let Some(&(glid, ext_port)) = self.graph.by_object.get(&object)
            && let Some(live) = self
                .graph
                .created
                .get_mut(&glid)
                .and_then(|m| m.get_mut(&ext_port))
        {
            live.global = Some(id);
            // The link's active status changed; re-run so the UI snapshot is
            // republished with `active = true`.
            self.graph.dirty = true;
        }
    }

    /// Record that a link we created has been removed by the server (e.g. an
    /// endpoint disappeared), so it is recreated when the endpoint returns.
    fn note_graph_link_removed(&mut self, object: GraphLinkObjectId) {
        if let Some((glid, ext_port)) = self.graph.by_object.remove(&object) {
            if let Some(m) = self.graph.created.get_mut(&glid) {
                m.remove(&ext_port);
            }

            self.graph.dirty = true;
        }
    }

    /// Reconcile desired graph links and the external-port mirror against the
    /// live graph. Coalesced: only runs when the graph or desired set changed.
    fn reconcile_graph(
        &mut self,
        client: &SharedClient,
        node_id: ClientNodeId,
        stream: &mut Stream,
    ) -> Result<()> {
        if !self.graph.dirty {
            return Ok(());
        }

        self.graph.dirty = false;

        let Some(our_node_global) = stream.node_global(node_id) else {
            // Our node isn't bound yet; retry on the next graph change.
            self.graph.dirty = true;
            return Ok(());
        };

        self.reconcile_graph_links(node_id, our_node_global, stream)?;
        self.reconcile_external_ports(client, our_node_global, stream);
        self.publish_runtime_links(client, stream);
        Ok(())
    }

    /// Publish the current set of live links into shared state so the UI can
    /// show, per node group, exactly what has been connected.
    fn publish_runtime_links(&mut self, client: &SharedClient, stream: &Stream) {
        let mut links = Vec::new();

        for (&graph_link, per_port) in &self.graph.created {
            for (&ext_port_global, live) in per_port {
                // Resolve the external node behind this port for a friendly label
                // and a unique id; skip if it has already vanished.
                let (node_id, node_label) = match stream.graph_port(ext_port_global) {
                    Some(port) => {
                        let node = stream.graph_node(port.node);
                        (port.node.get(), node.and_then(|n| n.description.clone()))
                    }
                    None => continue,
                };

                links.push(RuntimeLink {
                    graph_link,
                    node_id,
                    node_label,
                    active: live.global.is_some(),
                });
            }
        }

        // Stable order so change detection and the UI stay steady.
        links.sort_by(|a, b| (a.graph_link.get(), a.node_id).cmp(&(b.graph_link.get(), b.node_id)));

        if links != self.graph.runtime_seen {
            self.graph.runtime_seen = links.clone();
            client.shared().set_runtime_links(links);
        }
    }

    /// Create/destroy PipeWire links so the graph matches the desired set.
    ///
    /// Because `node.name` is not unique, each desired link fans out to *every*
    /// currently-present external port matching its `(node.name, port.name)`.
    fn reconcile_graph_links(
        &mut self,
        node_id: ClientNodeId,
        our_node_global: GlobalId,
        stream: &mut Stream,
    ) -> Result<()> {
        // Snapshot desired links so `created`/`by_object` can be mutated freely.
        let wants = self
            .graph
            .desired
            .iter()
            .map(|(&id, want)| (id, want.clone()))
            .collect::<Vec<_>>();

        for (glid, want) in wants {
            // Our own port's global id, if the link is enabled and the channel
            // it attaches to has been echoed by the registry yet.
            let own_port_global = want
                .enabled
                .then(|| self.to_port.get(&want.port))
                .flatten()
                .and_then(|m| {
                    let local = *m.channels.get(want.channel as usize)?;
                    stream.own_port_global(node_id, m.direction, local)
                });

            // Every external port this link should currently connect to. Empty
            // when disabled or our own port isn't ready.
            let matches = if own_port_global.is_some() {
                stream.resolve_external_ports(&want.node_name, &want.port_name)
            } else {
                Vec::new()
            };

            // Tear down any links whose external port is no longer wanted.
            let existing = self
                .graph
                .created
                .get(&glid)
                .map(|m| m.keys().copied().collect::<Vec<_>>())
                .unwrap_or_default();

            for ext_port in existing {
                if matches.iter().any(|(_, port)| *port == ext_port) {
                    continue;
                }

                if let Some(m) = self.graph.created.get_mut(&glid)
                    && let Some(live) = m.remove(&ext_port)
                {
                    self.graph.by_object.remove(&live.object);
                    stream.destroy_graph_link(live.object)?;
                }
            }

            // Create a link for each newly matching external port.
            if let Some(own_port_global) = own_port_global {
                for (ext_node_global, ext_port_global) in matches {
                    let already = self
                        .graph
                        .created
                        .get(&glid)
                        .is_some_and(|m| m.contains_key(&ext_port_global));

                    if already {
                        continue;
                    }

                    // Orient: a livemix output feeds an external input; a livemix
                    // input captures from an external output.
                    let (out_node, out_port, in_node, in_port) = match want.direction {
                        api::Direction::Output => (
                            our_node_global,
                            own_port_global,
                            ext_node_global,
                            ext_port_global,
                        ),
                        api::Direction::Input => (
                            ext_node_global,
                            ext_port_global,
                            our_node_global,
                            own_port_global,
                        ),
                    };

                    let object = stream.create_graph_link(out_node, out_port, in_node, in_port)?;
                    self.graph.created.entry(glid).or_default().insert(
                        ext_port_global,
                        LiveLink {
                            object,
                            global: None,
                        },
                    );
                    self.graph.by_object.insert(object, (glid, ext_port_global));
                }
            }

            // Drop the (now empty) map so a disabled/removed link leaves no trace.
            if self.graph.created.get(&glid).is_some_and(HashMap::is_empty) {
                self.graph.created.remove(&glid);
            }
        }

        Ok(())
    }

    /// Push the current set of external ports into shared state so the web UI
    /// can browse them. Diffs against the last snapshot to emit minimal deltas.
    fn reconcile_external_ports(
        &mut self,
        client: &SharedClient,
        our_node_global: GlobalId,
        stream: &Stream,
    ) {
        let mut nodes: HashMap<GlobalId, &client::GraphNode> = HashMap::new();

        for node in stream.graph_nodes() {
            nodes.insert(node.id, node);
        }

        let mut current: BTreeMap<(String, String), ExternalPort> = BTreeMap::new();

        for port in stream.graph_ports() {
            if port.node == our_node_global {
                // Skip our own ports.
                continue;
            }

            // livemix only handles audio; hide MIDI/video/control ports so they
            // can neither be shown nor (mis)linked.
            if !port.is_audio() {
                continue;
            }

            let Some(node) = nodes.get(&port.node) else {
                continue;
            };

            let Some(node_name) = &node.name else {
                continue;
            };

            let Some(port_name) = &port.name else {
                continue;
            };

            let ep = ExternalPort {
                node_name: node_name.clone(),
                // Display-only friendlier name; identity stays `node.name`.
                node_label: node.description.clone(),
                port_name: port_name.clone(),
                direction: client_direction(port.direction),
                object_path: node.object_path.clone(),
            };

            current.insert((ep.node_name.clone(), ep.port_name.clone()), ep);
        }

        let shared = client.shared();

        for (key, ep) in &current {
            if self.graph.external_seen.get(key) != Some(ep) {
                shared.upsert_external_port(ep.clone());
            }
        }

        for key in self.graph.external_seen.keys() {
            if !current.contains_key(key) {
                shared.remove_external_port(&key.0, &key.1);
            }
        }

        self.graph.external_seen = current;
    }
}

/// Convert a client-library direction into the api direction.
fn client_direction(direction: Direction) -> api::Direction {
    match direction {
        Direction::Input => api::Direction::Input,
        Direction::Output => api::Direction::Output,
    }
}

fn add_port_params(port: &mut Port, rate: u32) -> Result<()> {
    port.params.clear();

    let mut pod = pod::array();

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::FORMAT,
        id::Param::ENUM_FORMAT,
        |obj| {
            obj.property(id::Format::MEDIA_TYPE)
                .write(id::MediaType::AUDIO)?;
            obj.property(id::Format::MEDIA_SUB_TYPE)
                .write(id::MediaSubType::DSP)?;
            obj.property(id::Format::AUDIO_FORMAT).write_choice(
                ChoiceType::ENUM,
                Type::ID,
                |choice| {
                    choice.write((
                        id::AudioFormat::F32,
                        id::AudioFormat::F32,
                        id::AudioFormat::F32P,
                    ))
                },
            )?;
            obj.property(id::Format::AUDIO_CHANNELS).write(1)?;
            // Advertise a *single* rate — the graph clock rate — not a range.
            // livemix has no inline resampler and always processes at the driver
            // clock, so it must only accept that one rate. Advertising a range
            // that includes a source's native rate (e.g. 44100) lets PipeWire
            // link the source without a resampler; livemix then consumes that
            // slower-rate stream at the graph clock and starves by exactly the
            // rate ratio (44100/48000 ≈ 8%). Pinning the rate forces PipeWire to
            // insert the resampler on the source side instead.
            obj.property(id::Format::AUDIO_RATE).write(rate as i32)?;
            Ok(())
        },
    )?)?;

    port.params.push(pod.clear_mut().embed(param::Meta {
        ty: id::Meta::HEADER,
        size: mem::size_of::<ffi::MetaHeader>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::BUFFERS,
        size: mem::size_of::<ffi::IoBuffers>(),
    })?)?;

    // Every port offers an async (double-slot) buffer area alongside the plain
    // one, so PipeWire can hand buffers over a cycle boundary in both
    // directions: livemix reads what a producer completed last cycle, and a
    // consumer reads what livemix completed last cycle.
    //
    // This must not be restricted to input ports. PipeWire only sets
    // `PW_IMPL_PORT_FLAG_ASYNC` on a port that enumerates `SPA_IO_AsyncBuffers`
    // here (`check_param_io` in pipewire's `impl-port.c`), and a link is async
    // only when *both* of its ports carry that flag (`impl-link.c`). Advertising
    // it on inputs alone therefore leaves every livemix->sink link synchronous
    // no matter what `node.async` says, which forces the sink to consume within
    // the same cycle livemix produced. PipeWire's own comment on that path spells
    // out that same-cycle handover is only safe when the peer has *reliable*
    // scheduling; a bluetooth sink does not, and crackles. `pipewire-jack`
    // advertises both areas on every port with no direction check.
    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::ASYNC_BUFFERS,
        size: mem::size_of::<ffi::IoAsyncBuffers>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::CLOCK,
        size: mem::size_of::<ffi::IoClock>(),
    })?)?;

    port.params.push(pod.clear_mut().embed(param::Io {
        ty: id::IoType::POSITION,
        size: mem::size_of::<ffi::IoPosition>(),
    })?)?;

    port.params.push(pod.clear_mut().embed_object(
        id::ObjectType::PARAM_BUFFERS,
        id::Param::BUFFERS,
        |obj| {
            obj.property(id::ParamBuffers::BUFFERS).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| choice.write((1, 1, 32)),
            )?;

            obj.property(id::ParamBuffers::BLOCKS).write(1i32)?;

            // A SPA range choice is written (default, min, max) and the default
            // has to lie inside the range -- this previously advertised a
            // default of 512 against a minimum of 8192, which is not a range
            // any peer can intersect meaningfully.
            //
            // The default is the value that actually decides the outcome:
            // PipeWire parses this property as a plain Int (so it reads the
            // choice's default, not its bounds) and then takes the largest
            // default across both ends of the link, in `pw_buffers_negotiate`.
            // It therefore has to cover the largest quantum livemix could be
            // asked to run, exactly as PipeWire's own ports size theirs against
            // `clock.quantum-limit`. The minimum stays at the smallest block
            // livemix would accept.
            obj.property(id::ParamBuffers::SIZE).write_choice(
                ChoiceType::RANGE,
                Type::INT,
                |choice| {
                    choice.write((
                        QUANTUM_LIMIT * mem::size_of::<f32>() as u32,
                        WANTED_BUFFER_SAMPLES * mem::size_of::<f32>() as u32,
                        i32::MAX,
                    ))
                },
            )?;

            obj.property(id::ParamBuffers::STRIDE)
                .write(mem::size_of::<f32>())?;
            Ok(())
        },
    )?)?;

    // Report the latency this port contributes so PipeWire can accumulate it
    // along the graph. Without this the node is a hole in that accumulation:
    // livemix is async, so it really does delay audio by a full cycle, and
    // every consumer downstream was being told nothing about it. The delay is
    // exactly one quantum whatever the rate or buffer size, so it is expressed
    // in quanta and the rate/nanosecond fields are left at zero.
    port.params.push(pod.clear_mut().embed(param::Latency {
        direction: Id(match port.direction {
            Direction::Input => 0,
            Direction::Output => 1,
        }),
        min_quantum: PROCESS_LATENCY_QUANTUM,
        max_quantum: PROCESS_LATENCY_QUANTUM,
        min_rate: 0,
        max_rate: 0,
        min_ns: 0,
        max_ns: 0,
    })?)?;

    port.params.set_writable(id::Param::FORMAT);
    Ok(())
}
