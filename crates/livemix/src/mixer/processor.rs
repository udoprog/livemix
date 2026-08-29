//! The realtime processing state and the four phases of a cycle.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use anyhow::Result;
use api::{
    BusId as ApiBusId, ChainHost, Direction, Insertion, PluginId, PortId as ApiPortId,
    SampleTarget, TrackTarget,
};

use crate::audio_math::{self as math, FlushDenormals};
use crate::gain_smoother::{DEFAULT_SMOOTHING_NANOS, GainSmoother};
use crate::meter::PeakMeter;
use crate::plugins::{Blocks, Bypass, Ctx};
// `Transport` is the seam audio reaches the mixer through; the tape is the
// playhead every recording track shares. Two different things, one word, so the
// one that is not this module's own subject is aliased.
use crate::shared::{Health, Running, Transport as SharedTransport};
use crate::spectrum::{SpectrumConfig, SpectrumEngine};

use super::{
    Acquire, Acquired, Analysis, BusData, BusId, Captures, ChannelIndex, Delivery, Ear, Events,
    Format, InputPort, Notes, OutputPort, Playbacks, PortChannel, PortIndex, Sidechains, SoloBus,
    Taps, Transport, carries_events, entry, event_velocity, panic_into,
};

pub(crate) const TIMING_SAMPLES: usize = 128;
// Fallback wall-clock time of a process cycle, used when the driver clock rate
// is not yet available so gains still converge instead of stalling.
const FALLBACK_CYCLE_NANOS: u64 = DEFAULT_SMOOTHING_NANOS;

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
            ($_:ident, $expr:expr) => {{ $expr }};
        }
    }
}

/// A buffer the transport acquired for the current cycle, paired with the
/// channel whose mix accumulator is published into it.
pub(crate) struct Output {
    pub(crate) slot: usize,
    pub(crate) channel: usize,
    pub(crate) acquired: Acquired,
}

pub(crate) struct Processor {
    pub(crate) duration: usize,
    pub(crate) cycle: u32,
    pub(crate) inputs: Vec<InputPort>,
    pub(crate) outputs: Vec<OutputPort>,
    pub(crate) buses: Vec<BusData>,
    pub(crate) solo: SoloBus,
    pub(crate) sidechains: Sidechains,
    pub(crate) taps: Taps,
    pub(crate) plugin_out_views: HashMap<(usize, u32), (ChainHost, PluginId)>,
    pub(crate) captures: Captures,
    pub(crate) playbacks: Playbacks,
    pub(crate) tape: Option<Arc<SharedTransport>>,
    pub(crate) transport: Running,
    pub(crate) position: u64,
    pub(crate) generation: u32,
    pub(crate) input_channels: ChannelIndex,
    pub(crate) output_channels: ChannelIndex,
    pub(crate) to_bus: HashMap<ApiBusId, BusId>,
    // Collected timings.
    pub(crate) timings: VecDeque<u64>,
    // Scratch for crossfading a plugin into or out of circuit. One is enough:
    // only one chain runs at a time, and a slot that is not mid-transition does
    // not touch it at all.
    pub(crate) bypass: Bypass,
    // Shared analyzer configuration and output staging.
    pub(crate) spectrum: SpectrumEngine,
    // The graph's negotiated sample rate (Hz) as of the last processed cycle,
    // published to shared state so the UI can label spectrum frequencies.
    pub(crate) graph_rate: u32,
    // Derived coefficients shared by every target in a process cycle. Graph
    // quantum/rate is normally stable, so keying these by elapsed block time
    // removes even the once-per-cycle exponential calculations.
    pub(crate) coefficient_nanos: u64,
    pub(crate) meter_decay: f32,
    pub(crate) smoothing_alpha: f32,
    // Wall-clock nanoseconds accumulated since the last diagnostics emission.
    // Rolls over roughly every second to pace the once-per-second logging below
    // independently of the clock rate/quantum.
    pub(crate) report_accum_nanos: u64,
    // Set on cycles where the ~1s diagnostics window has elapsed, so the input
    // pass can emit a per-port line on the same cycle. Only ever acted on when
    // the `livemix::audio` debug level is enabled.
    pub(crate) midi_panic: bool,
    pub(crate) midi_pending: Vec<(usize, Notes)>,
    pub(crate) told: Vec<(ApiPortId, Events)>,
    pub(crate) ears: Vec<Ear>,
    pub(crate) report_diag: bool,
    // Set when the roughly one-second diagnostics window closes. Timing
    // aggregation and its shared-state write happen only then, not per block.
    pub(crate) publish_timings: bool,
    // Health counters for the ~1s window in progress. Accumulated across every
    // cycle of the window (rather than sampled on the report cycle) so
    // intermittent glitches are not missed.
    pub(crate) window: Health,
    // Monotonic cumulative health counters, published to shared state alongside
    // the timings so the UI and the tray can show them regardless of the
    // tracing log level. Clearing them is a baseline on the control plane, not
    // a write here.
    pub(crate) health: Health,
}

/// Take a copy of a port's channels at one point, for every track recording it.
fn capture_channels(
    captures: &mut Captures,
    track: TrackTarget,
    channels: &[PortChannel],
    duration: usize,
    at: Insertion,
) {
    capture_faded(captures, track, channels, duration, at, 1.0, 1.0);
}

/// The same, with a gain still to be folded in as it is copied.
fn capture_faded(
    captures: &mut Captures,
    track: TrackTarget,
    channels: &[PortChannel],
    duration: usize,
    at: Insertion,
    start: f32,
    end: f32,
) {
    if !captures.taps(track, at) {
        return;
    }

    // Clamped, because `blocks` below is exactly `MAX_CHANNELS` long and the
    // reason `channels` cannot be longer lives three files away
    // (`Kind::channels()`). Costs nothing and makes the slice correct where it
    // is taken rather than where the width was decided.
    let count = channels.len().min(api::MAX_CHANNELS);

    let blocks: [&[f32]; api::MAX_CHANNELS] = std::array::from_fn(|c| {
        channels
            .get(c)
            .map(|c| c.buffer.as_slice())
            .unwrap_or_default()
    });

    captures.feed(track, at, &blocks[..count], duration, start, end);
}

/// The same, out of a materialized signal.
fn capture_scratch(
    captures: &mut Captures,
    track: TrackTarget,
    scratch: &super::Scratch,
    duration: usize,
    at: Insertion,
) {
    if !captures.taps(track, at) {
        return;
    }

    let blocks: [&[f32]; api::MAX_CHANNELS] =
        std::array::from_fn(|c| scratch.get(c).unwrap_or_default());

    captures.feed(track, at, &blocks[..scratch.len], duration, 1.0, 1.0);
}

/// Sum every track playing into a port at one point.
fn play_channels(
    playbacks: &Playbacks,
    track: TrackTarget,
    channels: &mut [PortChannel],
    at: Insertion,
    scale: f32,
) {
    for playback in playbacks.at(track, at) {
        playback.inject_channels(channels, scale);
    }
}

/// Walk one output port's strip: its chains, its fader, its taps and its mute.
#[allow(clippy::too_many_arguments)]
fn finish_output(
    d: &mut OutputPort,
    ctx: &Ctx,
    sidechains: &Sidechains,
    taps: &mut Taps,
    bypass: &mut Bypass,
    spectrum: &SpectrumConfig,
    solo: &mut SoloBus,
    captures: &mut Captures,
    playbacks: &Playbacks,
    duration: usize,
) {
    let OutputPort {
        id,
        channels,
        ready,
        monitor,
        dynamics,
        balance,
        analysis,
        inserts,
        // Answered by `acquire_outputs`, which is what `ready` below already
        // carries; named rather than elided so a field added later has to be
        // considered here.
        fed: _,
    } = d;

    if !*ready {
        return;
    }

    // **A MIDI output is finished the moment something reached it.** Everything
    // below is a fader, a balance, two chains, a tap and a capture, and a
    // sequence has none of them — so the whole of what this does for one is take
    // the reading its meter shows. See `Analysis::mark_event`.
    if channels.first().is_some_and(|c| carries_events(c.format)) {
        // The loudest of however many channels, which is how a meter naming a
        // port rather than one channel of it reads everywhere else. Zero means
        // nothing arrived, which is the one thing `event_velocity` never says.
        let velocity = channels
            .iter()
            .fold(0.0f32, |peak, c| peak.max(c.event_peak));

        if velocity > 0.0 {
            analysis.mark_event(velocity);
        }

        return;
    }

    let host = ChainHost::Port { id: *id };
    let track = TrackTarget::Port { id: *id };
    let count = channels.len();

    // What a track injected into a monitor is worth while the cue is in force.
    // `SoloBus::deliver` has already dimmed the accumulator and summed the cue over
    // it, so an injection at `PreFader` needs nothing; the three later points are
    // past that and carry the dim themselves.
    let dim = if *monitor && solo.cues() {
        solo.in_place_dim()
    } else {
        1.0
    };

    // An output port's only consumer of the signal ahead of its pre-fader chain is
    // its own tap, so unlike an input it never keeps a copy: the tap is offered
    // each point in turn and reads the one it sits at in place. Two points either
    // side of an empty chain are the same block.
    let tap = |analysis: &mut Analysis, channels: &[PortChannel], at| {
        if !analysis.taps(at) {
            return;
        }

        for (channel, c) in channels.iter().enumerate() {
            analysis.feed(at, channel, &c.buffer, 1.0, spectrum);
        }
    };

    // A monitor never feeds the cue, whatever its solo switch says: it is
    // already carrying it, so what it would be contributing is itself.
    let soloed = dynamics.cued() && !*monitor;

    let cue = |solo: &mut SoloBus, channels: &[PortChannel], at| {
        if !soloed || !solo.taps(at) {
            return;
        }

        for (channel, c) in channels.iter().enumerate() {
            solo.feed(channel, count, &c.buffer, 1.0, 1.0);
        }
    };

    tap(analysis, channels, Insertion::PreFader);
    cue(solo, channels, Insertion::PreFader);
    capture_channels(captures, track, channels, duration, Insertion::PreFader);
    play_channels(playbacks, track, channels, Insertion::PreFader, 1.0);

    // The pre-fader chain runs over the finished mix.
    if inserts.pre.is_active() {
        let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
        inserts
            .pre
            .process(host, &mut blocks, sidechains, taps, ctx, bypass, spectrum);
    }

    tap(analysis, channels, Insertion::PreFaderEffects);
    cue(solo, channels, Insertion::PreFaderEffects);
    capture_channels(
        captures,
        track,
        channels,
        duration,
        Insertion::PreFaderEffects,
    );
    play_channels(playbacks, track, channels, Insertion::PreFaderEffects, dim);

    let (fader_start, fader_end) = dynamics.ramp();

    for (channel, c) in channels.iter_mut().enumerate() {
        // Balance rides along with the fader: it is a per-channel trim of the
        // same finished mix, so folding it in costs nothing over applying the
        // fader alone, and a post-fader tap sees it for the same reason it sees
        // the fader.
        let (balance_start, balance_end) = balance.ramp(channel, count);
        let gain_start = fader_start * balance_start;
        let gain_end = fader_end * balance_end;

        // The output fader ramps across the finished mix, and carries mute with
        // it, so muting fades out over the smoother's time constant instead of
        // stepping to zero at this block's edge.
        math::scale_ramp(&mut c.buffer, gain_start, gain_end);
    }

    tap(analysis, channels, Insertion::PostFader);
    cue(solo, channels, Insertion::PostFader);
    capture_channels(captures, track, channels, duration, Insertion::PostFader);
    play_channels(playbacks, track, channels, Insertion::PostFader, dim);

    // The post-fader chain is the last thing to touch the signal, so a limiter
    // placed here governs what actually leaves.
    if inserts.post.is_active() {
        let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
        inserts
            .post
            .process(host, &mut blocks, sidechains, taps, ctx, bypass, spectrum);
    }

    tap(analysis, channels, Insertion::PostFaderEffects);
    cue(solo, channels, Insertion::PostFaderEffects);
    capture_channels(
        captures,
        track,
        channels,
        duration,
        Insertion::PostFaderEffects,
    );
    play_channels(playbacks, track, channels, Insertion::PostFaderEffects, dim);

    // Mute has to be exactly silent, and a chain handed silence need not hand
    // silence back: an equalizer rings on until its filters settle. Once the fade
    // reaches zero the block is replaced outright, which costs a memset and never
    // truncates the fade.
    if dynamics.is_muted() {
        for c in channels.iter_mut() {
            c.buffer.fill(0.0);
        }
    }
}

/// Whether the negotiated `format` on a channel is one we can process this
/// cycle, given the driver clock's sample rate.
#[inline]
pub(crate) fn format_matches(format: Option<Format>, graph_rate: u32) -> bool {
    match format {
        Some(Format::Audio { rate }) => graph_rate == 0 || rate == graph_rate,
        Some(Format::Midi) => true,
        None => false,
    }
}

impl Processor {
    /// An empty mixer: no ports, no buses, nothing routed.
    pub(crate) fn new() -> Self {
        Self {
            duration: 0,
            cycle: 0,
            midi_panic: false,
            midi_pending: Vec::new(),
            ears: Vec::new(),
            told: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            buses: Vec::new(),
            solo: SoloBus::default(),
            sidechains: Sidechains::default(),
            taps: Taps::default(),
            plugin_out_views: HashMap::new(),
            captures: Captures::default(),
            playbacks: Playbacks::default(),
            tape: None,
            transport: Running::default(),
            position: 0,
            generation: 0,
            input_channels: ChannelIndex::default(),
            output_channels: ChannelIndex::default(),
            to_bus: HashMap::new(),
            timings: VecDeque::with_capacity(TIMING_SAMPLES),
            bypass: {
                let mut bypass = Bypass::default();
                bypass.reserve_limit();
                bypass
            },
            spectrum: SpectrumEngine::new(),
            graph_rate: 0,
            // No cycle has been seen, so no coefficient can match yet.
            coefficient_nanos: u64::MAX,
            meter_decay: 1.0,
            smoothing_alpha: 0.0,
            report_accum_nanos: 0,
            report_diag: false,
            publish_timings: false,
            window: Health::default(),
            health: Health::default(),
        }
    }

    /// Record the format negotiated for one transport port.
    pub(crate) fn set_format(
        &mut self,
        direction: Direction,
        port: PortIndex,
        format: Option<Format>,
    ) {
        // Only an audio channel has a rate to disagree about; a sequence is
        // placed against the cycle rather than sampled against a clock. See
        // [`format_matches`], which is the per-cycle half of this.
        if let Some(Format::Audio { rate }) = format
            && self.graph_rate != 0
            && rate != self.graph_rate
        {
            tracing::warn!(
                port = port.index(),
                port_rate = rate,
                graph_rate = self.graph_rate,
                "Port format rate disagrees with graph clock rate, skipping port"
            );
        }

        // The format is negotiated per transport port, so it belongs to a single
        // channel of the livemix port that owns it.
        match direction {
            Direction::Input => {
                let Some((slot, channel)) = self.input_channels.get(port) else {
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
                let Some((slot, channel)) = self.output_channels.get(port) else {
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
    pub(crate) fn advance_dynamics(&mut self, cycle_nanos: u64) {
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
        let duration = self.duration;

        // Pass zero: the tape. Ahead of every fader because it decides whether
        // anything is capturing and which block each playing track contributes, and
        // both have to be one answer for the whole cycle. Solo is settled here for
        // the same reason.
        if let Some(tape) = &self.tape {
            let (running, seek) = tape.poll(&mut self.generation);
            self.transport = running;

            // A seek is answered once. Adopting it here rather than at the end
            // of the cycle is what makes the block this cycle plays the one at
            // the new position rather than one more from the old.
            if let Some(position) = seek {
                self.position = position;
            }
        }

        self.captures.poll(self.transport.captures());

        self.playbacks.poll(
            self.transport.playing,
            self.generation,
            duration,
            cycle_nanos,
            smoothing_alpha,
        );

        // Destructured because the pass below reads the input ports while
        // walking the buses: whether an in-place solo leaves a send standing
        // depends on the port it takes its signal from.
        let Processor {
            inputs,
            outputs,
            buses,
            solo,
            ..
        } = self;

        // Pass one: read every fader's control cell without setting a target. A pass
        // of its own because an in-place solo pulls down every strip that is not
        // part of the solo, so no target can be settled until all are read. Nothing
        // is recomputed later — `poll` leaves what it folded behind.
        let mut soloed = false;

        for d in inputs.iter_mut() {
            d.dynamics.poll();
            soloed |= d.dynamics.solo;
        }

        for d in outputs.iter_mut() {
            d.dynamics.poll();
            // A monitor soloed into itself is a feedback path rather than a
            // cue, so it does not count as something being soloed either.
            soloed |= d.dynamics.solo && !d.monitor;
        }

        for bus in buses.iter_mut() {
            bus.dynamics.poll();
            soloed |= bus.dynamics.solo;

            for &input_id in bus.input_slots.iter() {
                let Some(link) = bus.inputs.get_mut(input_id) else {
                    continue;
                };

                link.dynamics.poll();
                soloed |= link.dynamics.solo;
            }
        }

        solo.active = soloed;
        solo.begin(duration);

        // Settled for the whole cycle, so a strip soloed part-way through cannot
        // leave half the mixer pulled down. Unity unless an in-place solo is
        // engaged, which makes the pass below free on a mixer that is not soloing.
        let dim = solo.in_place_dim();

        // Pass two: which strips an in-place solo leaves standing. Not simply the
        // soloed ones — a soloed input is only heard through a send, a bus and an
        // output — so a strip is open when anything on its path is soloed or solo
        // safe, which propagates both ways. The dim is applied once per path, at
        // its source, or a partial dim would be taken twice; buses and outputs are
        // never dimmed for the same reason. Soloing an output therefore does
        // nothing in place, though it still feeds the cue.
        for d in inputs.iter_mut() {
            d.solo_open = d.dynamics.cued();
        }

        for bus in buses.iter_mut() {
            let bus_open = bus.dynamics.cued();

            for &input_id in bus.input_slots.iter() {
                let (Some(link), Some(input)) =
                    (bus.inputs.get_mut(input_id), inputs.get_mut(input_id))
                else {
                    continue;
                };

                link.solo_open = bus_open || link.dynamics.cued() || input.dynamics.cued();
                input.solo_open |= link.solo_open;
            }
        }

        // Pass three: the rest of what a cycle owes every target.
        for d in inputs.iter_mut() {
            let dim = if d.solo_open { 1.0 } else { dim };

            d.dynamics.advance(cycle_nanos, smoothing_alpha, dim);
            d.trim.advance(cycle_nanos, smoothing_alpha);
            d.polarity.advance(cycle_nanos, smoothing_alpha);
            d.balance.advance(cycle_nanos, smoothing_alpha);
            d.analysis.decay(meter_decay);
            d.inserts.advance(&ctx, cycle_nanos, smoothing_alpha);
        }

        for d in outputs.iter_mut() {
            d.dynamics.advance(cycle_nanos, smoothing_alpha, 1.0);
            d.balance.advance(cycle_nanos, smoothing_alpha);
            d.analysis.decay(meter_decay);
            d.inserts.advance(&ctx, cycle_nanos, smoothing_alpha);
        }

        for bus in buses.iter_mut() {
            bus.dynamics.advance(cycle_nanos, smoothing_alpha, 1.0);
            bus.balance.advance(cycle_nanos, smoothing_alpha);
            bus.analysis.decay(meter_decay);
            bus.inserts.advance(&ctx, cycle_nanos, smoothing_alpha);

            // A disabled route needs only let any visible meter settle. Poll
            // controls exclusively for the sparse enabled ones.
            for link in bus.inputs.iter_mut() {
                link.analysis.decay(meter_decay);
            }

            for &input_id in bus.input_slots.iter() {
                let (Some(link), Some(input)) =
                    (bus.inputs.get_mut(input_id), inputs.get(input_id))
                else {
                    continue;
                };

                // The send is the second place a path can be cut: an input open
                // because it is soloed into one bus still has to be pulled out of
                // every other bus it feeds. An already-dimmed input needs no second
                // cut.
                let dim = if link.solo_open || !input.solo_open {
                    1.0
                } else {
                    dim
                };

                link.dynamics.advance(cycle_nanos, smoothing_alpha, dim);
                link.balance.advance(cycle_nanos, smoothing_alpha);
            }
        }
    }

    /// Phase 1: give every input port exactly one `duration`-long block of
    /// audio.
    pub(crate) fn read_inputs(
        &mut self,
        transport: &mut dyn Transport,
        spectrum: &SpectrumConfig,
    ) -> Result<()> {
        let cycle = self.cycle;
        let duration = self.duration;
        let graph_rate = self.graph_rate;
        let report_diag = self.report_diag;

        let Processor {
            inputs,
            input_channels,
            ears,
            window,
            bypass,
            solo,
            sidechains,
            taps,
            captures,
            playbacks,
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

        for ear in ears.iter_mut() {
            ear.begin();
        }

        transport.inputs(cycle, &mut |port, deliveries| {
            let Some((slot, channel)) = input_channels.get(port) else {
                // Not a strip's, and there is nothing else it could be: every port
                // livemix reads is a port of the desk, control ports included. See
                // [`Ear`].
                return;
            };

            // **Which control port this is, if it is one**, read before the
            // channel is borrowed. An ear is fed from the channel's own
            // deliveries below rather than from a port of its own, so that a
            // control port meters and is heard from one reading of the wire.
            let mut ear = inputs
                .get(slot)
                .map(|d| d.id)
                .and_then(|id| ears.iter_mut().find(|ear| ear.port == id));

            let Some(d) = inputs
                .get_mut(slot)
                .and_then(|d| d.channels.get_mut(channel))
            else {
                return;
            };

            if !format_matches(d.format, graph_rate) {
                // Not processed this cycle; the port's meter simply releases.
                return;
            }

            // Whether this is the first thing to reach the channel this cycle, not
            // the first delivery of this port: more than one transport port may
            // carry one strip channel, and the two have to sum. `active` is cleared
            // per channel at the top of the cycle and set below.
            let first = !d.active;

            // The first writer lays down the whole block, so it is not cleared
            // first; whatever no source reached is zeroed below instead. A port
            // that is fed nothing still ends the cycle silent rather than stale.
            d.begin_overwrite(duration);
            d.active = true;

            // What this channel negotiated, said once before anything is pulled;
            // see `Deliveries::carries_events`.
            deliveries.carries_events(carries_events(d.format));

            // Per-port diagnostics for the ~1s line below.
            let mut mixes = 0usize;
            let mut delivered = 0usize;
            // How hard the hardest thing that came through on a MIDI channel
            // was played, which is what its meter reads; see
            // `Analysis::mark_event`. Zero until something arrives.
            let mut event_peak = 0.0f32;

            while let Some(delivery) = deliveries.next() {
                let input = match delivery {
                    Delivery::Block(input) => input,
                    // Taken and nothing else: no sum, no ramp, no fader, none of which
                    // means anything to a message. Merging sources is the `push`
                    // itself, which keeps the run ordered as they arrive. No
                    // `mixes`/`delivered` bookkeeping either — a cycle carrying no
                    // messages is the ordinary state of a MIDI port.
                    Delivery::Events(source) => {
                        source.drain(&mut |event| {
                            // Read before the push, which takes the borrow: the
                            // reading is two bytes of the message and costs a
                            // branch on a path that was already touching it.
                            event_peak = event_peak.max(event_velocity(event.kind, event.data));

                            // Heard as well as metered on a control port: the copy is
                            // what the pass between cycles drains, and the push keeps
                            // the strip's MIDI meter reading. Nothing routes it, so
                            // this is where a control message stops.
                            if let Some(ear) = ear.as_mut() {
                                ear.hear(event);
                            }

                            d.events.push(event);
                        });

                        continue;
                    }
                    Delivery::Missed => {
                        window.input_xruns += 1;
                        continue;
                    }
                    // A source that has not started is not one that fell behind.
                    Delivery::Inactive => {
                        window.input_inactive += 1;
                        continue;
                    }
                };

                // A chunk of no samples is a peer taking no part in this cycle rather
                // than a truncated block; read as short it ticks
                // `input_size_mismatch`, which points at a rate disagreement.
                if input.is_empty() {
                    window.input_inactive += 1;
                    continue;
                }

                mixes += 1;

                // Each connected source is handed exactly one cycle per tick, so
                // anything else means livemix and the source disagree about the
                // block size: the surplus is dropped and any shortfall stays
                // silent, either of which is audible.
                //
                // **Either direction, not just the shortfall.** A source running
                // through an adaptive resampler delivers `duration ± 1` in
                // alternation, and counting only the short blocks made a rate
                // deficit and a rate surplus read as two different conditions
                // when they are one. An empty block is neither, and is taken out
                // above.
                //
                // TODO: If input length is longer than duration, we have a
                // surplus that can be buffered and used in the next cycle. The
                // transport would have to be told to leave the buffer
                // outstanding rather than reclaiming it, and we would need to
                // keep track of where our read cursor is.
                if input.len() != duration {
                    window.input_size_mismatch += 1;
                }

                delivered = delivered.max(input.len());

                if first && mixes == 1 {
                    let len = d.buffer.len().min(input.len());
                    d.buffer[..len].copy_from_slice(&input[..len]);
                    // Established as this cycle's block; anything the source did
                    // not cover has to be silence rather than the last cycle's.
                    d.silence_from(len);
                } else {
                    math::add(&mut d.buffer, input);
                }
            }

            // Only the first writer may silence the channel. A later port that
            // delivered nothing has nothing to say about what the earlier ones
            // put there, and zeroing here would take their audio with it.
            if first && mixes == 0 {
                d.silence_from(0);
            }

            // The channel's own meter, which for a MIDI port reads how hard
            // what came through was played rather than how loud it is. Set here
            // rather than where a block's peak is taken, because there is no
            // block: the second pass below folds each channel's meter into the
            // port's, and this is the channel half of it.
            if event_peak > 0.0 {
                d.event_peak = d.event_peak.max(event_peak);
            }

            // Paced to ~1/s. One line per fed port exposes whether a source
            // delivers fewer than `duration` samples per cycle (a rate deficit)
            // and how many of its mixes are actually delivering, so a single
            // starving source can be told apart from healthy ones.
            if report_diag && mixes > 0 {
                tracing::debug!(
                    port = port.index(),
                    channel,
                    mixes,
                    delivered,
                    duration,
                    fmt_rate = match d.format {
                        Some(Format::Audio { rate }) => rate,
                        // Zero for a sequence as much as for a channel with no
                        // format at all: the line is about a rate deficit, and
                        // neither of those has a rate to be in deficit of.
                        Some(Format::Midi) | None => 0,
                    },
                    "input port cycle"
                );
            }
        })?;

        // Every channel has its block by now, so the port can be metered as a
        // whole, at whichever of the four points around its chains and its fader
        // the tap is set to.
        let ctx = Ctx {
            rate: graph_rate as f32,
            frames: duration,
        };

        // Trim and balance are a pass of their own so that every port's
        // pre-fader signal is established before any chain has run over one.
        // That is what a sidechain reads, and taking it here is what makes a
        // plugin keyed off another port independent of the order the two are
        // walked in; see [`Sidechains`].
        for d in inputs.iter_mut() {
            let InputPort {
                id: port_id,
                channels,
                active,
                trim,
                polarity,
                balance,
                dry_ready,
                post_ready,
                analysis,
                ..
            } = d;

            *dry_ready = false;
            *post_ready = false;

            // The MIDI meter, which is the one reading taken before anything
            // below runs: everything that follows is trim, polarity, balance and
            // chains, none of which a sequence has. See `Analysis::mark_event`.
            let velocity = channels
                .iter()
                .fold(0.0f32, |peak, c| peak.max(c.event_peak));

            if velocity > 0.0 {
                analysis.mark_event(velocity);
            }

            // **A take playing into this port is a reason to walk it**, even
            // though the graph delivered nothing to it.
            //
            // A port is otherwise active because something arrived, and a
            // livemix input with no links is one nothing ever arrives at — so a
            // lane pointed at such a port was skipped whole, and its take was
            // silent however loud it was and wherever downstream it was routed.
            // It is not a signal that is missing, it is a strip nobody ran; see
            // `Playbacks::plays_into`. The channels below are then cleared to
            // silence, which is exactly what a port with nothing coming in
            // carries, and the injection sums into that.
            let delivered = channels.iter().any(|c| c.active);

            // A port the graph never visited at all, which something is playing
            // into. Asked only when nothing was delivered, so a *partially*
            // delivered stereo port keeps answering exactly as it did.
            let played = !delivered && playbacks.plays_into(TrackTarget::Port { id: *port_id });

            *active = delivered || played;

            if !*active {
                continue;
            }

            // A partially active stereo port still presents both channels to
            // plugins and routing. Clear only its missing side; ports with no
            // active channel were skipped without touching their buffers.
            for c in channels.iter_mut().filter(|c| !c.active) {
                c.begin(duration);

                // **And a port nobody delivered to is silent on every channel
                // rather than missing one**, so its channels are as usable as a
                // delivered port's — which they have to say for themselves,
                // since an injection only reaches a channel that is active
                // (`Playback::inject_channels`) and routing only reads one.
                // Marking the port and not its channels left the strip being
                // walked and the take still going nowhere.
                c.active = played;
            }

            // Trim, polarity and balance all sit at the head of the channel
            // strip, so they are applied to the block itself: this port's meter
            // and analyzer, its fader, and every route it feeds all see the
            // corrected signal. For polarity that is the whole point rather than
            // a convenience: what a flip fixes is how this port sums with
            // another one, so anything reading it ahead of the flip is reading
            // the problem.
            //
            // Like every other gain they ramp across the block rather than
            // stepping at the boundary, and all three are neutral in the
            // overwhelmingly common case, which costs nothing to skip. A sign is
            // one more factor in a multiply that was happening anyway; there is
            // no branch per channel and no second pass over the block.
            //
            // **The head of the strip happens first, and `PreFader` is after
            // it.**
            //
            // Trim is the first gain a channel meets — it is what a preamp knob
            // is — so everything that reads the strip reads it corrected: the
            // meter, the pre-fader chain, every route, and the take recorded at
            // the first of the four points.
            //
            // The capture and the injection are therefore taken *after* this
            // pass rather than before it, and the pair is what makes the point
            // mean one thing. Before it, `PreFader` meant two: the meter and the
            // chain saw the trimmed signal and a take recorded there did not,
            // and a take played back at the same point was put through the trim
            // on the way out — so recording and playing one back was not the
            // identity it is at every other point, it was the trim applied once.
            //
            // What this gives up is the knob still acting on a take already on
            // the disk. That is the ordinary consequence of recording *after* a
            // stage, and it is the relationship the other three points have with
            // the fader and the chains: a take holds what it was recorded
            // through, and is heard through what is left.
            let (trim_start, trim_end) = trim.ramp();
            let count = channels.len();

            for (channel, c) in channels.iter_mut().enumerate() {
                let (balance_start, balance_end) = balance.ramp(channel, count);
                let (sign_start, sign_end) = polarity.ramp(channel);

                let start = trim_start * balance_start * sign_start;
                let end = trim_end * balance_end * sign_end;

                if start == 1.0 && end == 1.0 {
                    continue;
                }

                math::scale_ramp(&mut c.buffer, start, end);
            }

            // Capture reads before injection here as everywhere, so a lane
            // parked on this point cannot record its own playback.
            let track = TrackTarget::Port { id: *port_id };

            capture_channels(captures, track, channels, duration, Insertion::PreFader);
            play_channels(playbacks, track, channels, Insertion::PreFader, 1.0);
        }

        for d in inputs.iter_mut() {
            let InputPort {
                id,
                channels,
                active,
                dynamics,
                analysis,
                inserts,
                dry,
                dry_ready,
                post,
                post_ready,
                post_at,
                ..
            } = d;

            if !*active {
                continue;
            }

            let host = ChainHost::Port { id: *id };
            let track = TrackTarget::Port { id: *id };
            let count = channels.len();

            // Capture reads what arrived at a point and playback sums in after
            // it, so a track can never record itself; see [`Captures`].
            //
            // An input port is the one host where these cannot ride the tap loop
            // below. Its four points are visited *inline* here, and the loop
            // runs afterwards over whatever they left — which is right for a
            // meter, because a meter shows what the strip is carrying, playback
            // included. A capture has to read what *reached* the point.
            //
            // Concretely: an injection at `PreFader` lands in the block before
            // the `dry` copy is taken, so a capture reading `dry` afterwards
            // would be reading its own playback back.
            //
            // Three of the four points are here. `PreFader` is the exception and
            // is taken in the head-of-strip pass above, *after* trim, polarity
            // and balance, so that a take recorded there holds them and one
            // played back there is not put through them a second time; see that
            // pass.

            // The pre-fader chain sits where trim and balance leave off, so a
            // tap that sits after it, and every route that injects after it,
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
                inserts
                    .pre
                    .process(host, &mut blocks, sidechains, taps, &ctx, bypass, spectrum);
            }

            // After the pre-fader chain, and still ahead of the fader.
            capture_channels(
                captures,
                track,
                channels,
                duration,
                Insertion::PreFaderEffects,
            );
            play_channels(playbacks, track, channels, Insertion::PreFaderEffects, 1.0);

            let (fader_start, fader_end) = dynamics.ramp();

            // Between the fader and the post-fader chain is the one point in the
            // whole mixer that is never written anywhere: the fader is folded
            // into each route's own gain when the mix runs, so there is no faded
            // block to read. A capture there therefore applies the fader as it
            // copies, and as a *ramp* rather than as the block's end value —
            // `Analysis::tap` hands out `gain.abs()`, which is exact for a peak
            // and would record a polarity flip as though it were not one, and a
            // fader move quantized to the block boundary is an audible step in
            // something that is going to be listened to.
            capture_faded(
                captures,
                track,
                channels,
                duration,
                Insertion::PostFader,
                fader_start,
                fader_end,
            );

            // The input fader is otherwise never written into a block. It is
            // folded into each route's gain when the mix runs, so a post-fader
            // insert has nothing to process until the faded signal is
            // materialized. That only happens when there is something to do with
            // it; without that, nothing here costs anything and every route reads
            // the block exactly as it always did.
            //
            // A track *playing into* either post-fader point is the second such
            // thing. It has to be materialized for the same reason a chain does:
            // what is injected past the fader must not then be scaled by it, and
            // the only way to say that is to write the faded signal down and let
            // `post_ready` tell every route to read it instead.
            let wants_post = inserts.post.is_active()
                || playbacks.injects(track, Insertion::PostFader)
                || playbacks.injects(track, Insertion::PostFaderEffects);

            if wants_post {
                post.begin_overwrite(count, duration);

                for (channel, c) in channels.iter().enumerate() {
                    let Some(out) = post.channels.get_mut(channel) else {
                        continue;
                    };

                    math::copy_ramp(out, &c.buffer, fader_start, fader_end);
                }

                // Said before the injection rather than after the chain, so that
                // everything downstream reads the block that is about to be
                // played into rather than the one behind it.
                *post_ready = true;

                // What `post` will hold once this block is finished. A chain, or
                // a take played in after one, puts the later point in it; with
                // neither, the two post-fader points are the same signal and a
                // route tapping between the fader and an absent chain has to
                // read it, or a take played in at `PostFader` is inaudible to
                // everything downstream.
                *post_at = if inserts.post.is_active()
                    || playbacks.injects(track, Insertion::PostFaderEffects)
                {
                    Insertion::PostFaderEffects
                } else {
                    Insertion::PostFader
                };

                for playback in playbacks.at(track, Insertion::PostFader) {
                    playback.inject_scratch(post, 1.0);
                }

                if inserts.post.is_active() {
                    inserts.post.process(
                        host,
                        &mut post.blocks(),
                        sidechains,
                        taps,
                        &ctx,
                        bypass,
                        spectrum,
                    );
                }

                capture_scratch(captures, track, post, duration, Insertion::PostFaderEffects);

                for playback in playbacks.at(track, Insertion::PostFaderEffects) {
                    playback.inject_scratch(post, 1.0);
                }
            } else {
                // With nothing materialized, the two post-fader points are the
                // same signal, so a tap at either reads the block with the fader
                // still to be folded in — exactly what `source_block` answers.
                capture_faded(
                    captures,
                    track,
                    channels,
                    duration,
                    Insertion::PostFaderEffects,
                    fader_start,
                    fader_end,
                );
            }

            // The port's own tap resolves exactly as a route's does (see
            // [`InputPort::source_block`]), with the one point that is never
            // written anywhere, between the fader and the post-fader chain,
            // reading the block and folding the fader in as the tap
            // accumulates. Mute rides in the fader, so a pre-fader tap keeps
            // reading a muted channel and a post-fader one follows it down.
            //
            // Every point is offered rather than only the meter's, because the
            // meter is no longer the only thing reading: a plugin's analyzer
            // taps where the *plugin* sits. That is what keeps a pre-fader
            // effect's spectrum alive on a muted strip, and what stops it being
            // drawn over a signal taken after itself.
            let fader = fader_end;

            for index in 0..Insertion::TAPS {
                let at = Insertion::from_tap_index(index);

                if !analysis.taps(at) {
                    continue;
                }

                let (source, scale) = if at.taps_dry() && *dry_ready {
                    (Some(&*dry), 1.0)
                } else if at.has_effects() && at.is_post_fader() && *post_ready {
                    (Some(&*post), 1.0)
                } else {
                    (None, analysis.tap(at, fader))
                };

                for channel in 0..count {
                    let block = match source {
                        Some(scratch) => scratch.get(channel),
                        None => channels.get(channel).map(|c| c.buffer.as_slice()),
                    };

                    let Some(block) = block else {
                        continue;
                    };

                    analysis.feed(at, channel, block, scale, spectrum);
                }
            }
        }

        // Resolve every sidechain link now that all four of a source's tap
        // points exist, for the same reason the solo pass below is its own: the
        // walk above holds every field of a port borrowed apart, and
        // `source_block` is the whole port answering where one of its points
        // ended up. See [`Sidechains`] for which consumers this is in time for,
        // and which read it one block late.
        if !sidechains.is_empty() {
            sidechains.capture(inputs, duration);
        }

        // A soloed input is copied into the cue at whichever of the four points
        // the setting names, read as a route into a bus reads its source except
        // that the cue does not follow a mute; see [`InputPort::source_cue`].
        // Solo is a way of finding a signal rather than of hearing the mix
        // twice, and a channel you have muted is exactly the one you reach for
        // solo to identify.
        //
        // A pass of its own because the walk above holds every field of a port
        // borrowed apart, and `source_block` is the whole port answering where
        // one of its four points ended up.
        if solo.cues() {
            let insertion = solo.insertion;

            for d in inputs.iter().filter(|d| d.active && d.dynamics.cued()) {
                let count = d.channels.len();

                for channel in 0..count {
                    let Some((block, start, end)) =
                        d.source_cue(insertion, channel, solo.ignores_mute)
                    else {
                        continue;
                    };

                    solo.feed(channel, count, block, start, end);
                }
            }
        }

        Ok(())
    }

    /// Re-establish which ports anything is keyed off.
    pub(crate) fn refresh_sidechains(&mut self) {
        let wanted = self
            .inputs
            .iter()
            .map(|d| &d.inserts)
            .chain(self.outputs.iter().map(|d| &d.inserts))
            .chain(self.buses.iter().map(|b| &b.inserts))
            .flat_map(|inserts| inserts.sidechain_sources())
            .collect::<Vec<_>>();

        self.sidechains.want(wanted);
    }

    /// Re-establish which plugin outputs have to be rendered, and where each of
    /// them is delivered.
    pub(crate) fn refresh_taps(&mut self) {
        let hosts = || {
            let inputs = self
                .inputs
                .iter()
                .map(|d| (ChainHost::Port { id: d.id }, &d.inserts));

            let outputs = self
                .outputs
                .iter()
                .map(|d| (ChainHost::Port { id: d.id }, &d.inserts));

            let buses = self
                .buses
                .iter()
                .map(|b| (ChainHost::Bus { id: b.id }, &b.inserts));

            inputs.chain(outputs).chain(buses)
        };

        let rendered = hosts()
            .flat_map(|(host, inserts)| inserts.chain_outputs(host))
            .collect::<Vec<_>>();

        let routes = hosts()
            .flat_map(|(host, inserts)| inserts.tap_routes(host))
            .collect::<Vec<_>>();

        // What a rendered view is reading joins the set exactly as a chain's
        // own needs do: an output being drawn is rendered for as long as it is
        // on a screen, and stops costing anything the moment it is not.
        let views = &self.plugin_out_views;
        let watched = hosts()
            .flat_map(|(host, inserts)| {
                inserts.watched_outputs(host, move |id| {
                    views.values().any(|&(h, p)| h == host && p == id)
                })
            })
            .collect::<Vec<_>>();

        self.taps.want(rendered.into_iter().chain(watched), routes);
    }

    /// Say which plugin one rendered view is reading the outputs of, and render
    /// them for as long as it is.
    pub(crate) fn set_plugin_out_view(
        &mut self,
        client_id: usize,
        view_id: u32,
        host: ChainHost,
        plugin_id: PluginId,
    ) {
        if self
            .plugin_out_views
            .insert((client_id, view_id), (host, plugin_id))
            == Some((host, plugin_id))
        {
            return;
        }

        self.refresh_taps();
    }

    /// Forget one view's watch. Control plane only, like every other
    /// re-establishment here.
    pub(crate) fn remove_plugin_out_view(&mut self, client_id: usize, view_id: u32) {
        if self
            .plugin_out_views
            .remove(&(client_id, view_id))
            .is_none()
        {
            return;
        }

        self.refresh_taps();
    }

    /// Re-establish which output ports anything can reach.
    pub(crate) fn refresh_feeds(&mut self) {
        let Processor {
            inputs,
            outputs,
            buses,
            taps,
            playbacks,
            ..
        } = self;

        for d in outputs.iter_mut() {
            d.fed = playbacks.points_at(TrackTarget::Port { id: d.id });
        }

        // Both sides are keyed on port slot, so a destination is a direct index
        // rather than a search; see [`BusData`].
        for bus in buses.iter() {
            for &slot in bus.output_slots.iter() {
                if let Some(d) = outputs.get_mut(slot) {
                    d.fed = true;
                }
            }
        }

        // A direct out reaches an output port without a bus, and so is a reason
        // to walk one exactly as a bus destination is. Keyed on output slot for
        // the same reason.
        for input in inputs.iter() {
            for &slot in input.output_slots.iter() {
                if let Some(d) = outputs.get_mut(slot) {
                    d.fed = true;
                }
            }
        }

        // A tap names its destination by api identifier, since it is aimed at a
        // port rather than at whatever slot that port happens to occupy.
        for port in taps.destinations() {
            for d in outputs.iter_mut().filter(|d| d.id == port) {
                d.fed = true;
            }
        }
    }

    /// Phase 3¼: sum every direct out into the output port it names.
    pub(crate) fn deliver_direct(&mut self) {
        let Processor {
            inputs, outputs, ..
        } = self;

        for input in inputs.iter() {
            if input.output_slots.is_empty() || !input.active {
                continue;
            }

            // A muted source contributes nothing anywhere, including through its
            // pre-fader routes, which is the rule `BusData::mix` states for a
            // send. One still fading into a mute is not muted yet and keeps
            // being delivered, so what leaves is the fade rather than a cut.
            if input.dynamics.is_muted() {
                continue;
            }

            let source_channels = input.channels.len();

            for &slot in input.output_slots.iter() {
                let (Some(output), Some(direct)) = (outputs.get_mut(slot), input.outputs.get(slot))
                else {
                    continue;
                };

                // An output that takes no part in this cycle — its buffer was
                // busy, or nothing can reach it at all — is skipped, exactly as
                // a bus destination is; see [`OutputPort::ready`].
                if !output.ready {
                    continue;
                }

                // The link's own, resolved on the control plane; see
                // `DirectOutMix::insertion`. A route reading somewhere earlier
                // than the end of the strip is the ordinary pre-fader send, and
                // it costs nothing here because `source_ramp` and `source_block`
                // have always taken the point as an argument.
                let at = direct.insertion;
                let (start, end) = input.source_ramp(at);
                let output_channels = output.channels.len();
                let delivery = direct.channels.resolve(source_channels, output_channels);

                for d in 0..output_channels {
                    let Some(out) = output.channels.get_mut(d) else {
                        continue;
                    };

                    if !out.active {
                        continue;
                    }

                    // A MIDI route shares none of this and is delivered in a
                    // pass of its own; see `deliver_direct_events`.
                    if carries_events(out.format) {
                        continue;
                    }

                    for s in (0..source_channels).filter(|&s| delivery.get(s, d)) {
                        let Some(block) = input.source_block(at, s) else {
                            continue;
                        };

                        math::add_ramp(&mut out.buffer, block, start, end);
                    }
                }
            }
        }
    }

    /// Every MIDI direct out, carried and accounted for.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph has a MIDI port to panic")
    )]
    #[inline]
    pub(crate) fn arm_midi_panic(&mut self) {
        self.midi_panic = true;
    }

    /// Make the ears match the control ports, answering nothing: what is
    /// wanted is the whole set, so this compares rather than being told about
    /// one.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph has a port to listen on")
    )]
    pub(crate) fn set_ears(&mut self, wanted: &[ApiPortId]) {
        self.ears.retain(|ear| wanted.contains(&ear.port));

        for &port in wanted {
            if !self.ears.iter().any(|ear| ear.port == port) {
                self.ears.push(Ear::new(port));
            }
        }
    }

    /// Queue one message for a feedback port, dropping it where there is
    /// nothing to say it on.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph has a port to speak on")
    )]
    pub(crate) fn tell(&mut self, port: ApiPortId, data: &[u8]) -> bool {
        // Only where there is something to say it on, which is what the caller
        // compares its own bookkeeping against: a value it believes it has sent
        // and has not would be a fader that never gets told again.
        let carries = self
            .outputs
            .iter()
            .find(|d| d.id == port)
            .and_then(|d| d.channels.first())
            .is_some_and(|c| carries_events(c.format));

        if !carries {
            return false;
        }

        let events = match self.told.iter_mut().find(|(held, _)| *held == port) {
            Some((_, events)) => events,
            None => {
                self.told.push((port, Events::default()));
                let (_, events) = self.told.last_mut().expect("just pushed");
                events
            }
        };

        // **The push's own answer, not `true`.** Saying yes to a message the
        // queue refused is the exact failure the doc above names: `control.rs`
        // writes `feedback.told.insert(id, value)` on a yes, so the desk records
        // a fader as being where it never told it, and never tells it again.
        // A refusal here is not silent -- `acquire_outputs` collects the count
        // this leaves behind into `output_events_dropped`.
        events.push(super::ear::told(data))
    }

    /// Hand what every ear heard to the control plane.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph has a port to listen on")
    )]
    pub(crate) fn drain_ears(&mut self, sink: &mut dyn FnMut(ApiPortId, &[u8])) {
        for ear in self.ears.iter_mut() {
            ear.drain(sink);

            let dropped = ear.take_dropped();

            if dropped > 0 {
                tracing::warn!(
                    port = %ear.port,
                    dropped,
                    "controller sent more than an ear could hold"
                );
            }
        }
    }

    pub(crate) fn deliver_direct_events(&mut self) {
        let Processor {
            inputs,
            outputs,
            midi_panic,
            midi_pending,
            ..
        } = self;

        // **What a route that no longer exists left sounding.** Drained before
        // anything else this cycle, for the reason a carried message leads one:
        // it is older than everything about to happen. A destination that has
        // gone too takes its entry with it, and there was nothing to send.
        for (slot, mut notes) in midi_pending.drain(..) {
            let Some(out) = outputs
                .get_mut(slot)
                .filter(|o| o.ready)
                .and_then(|o| o.channels.first_mut())
            else {
                continue;
            };

            if carries_events(out.format) && out.active {
                notes.release(&mut out.events);
            }
        }

        // **First, and to every destination that can hear it.** A panic is
        // reached for when something is already wrong, so it goes out ahead of
        // whatever this cycle was going to carry and independently of any route:
        // a destination whose source has been unplugged has no route left to
        // walk, and is exactly the one holding a stuck note.
        if core::mem::take(midi_panic) {
            for output in outputs.iter_mut() {
                let Some(out) = output.channels.first_mut() else {
                    continue;
                };

                if output.ready && out.active && carries_events(out.format) {
                    panic_into(&mut out.events);
                }
            }

            // What every route believed is now wrong in the one direction that
            // is safe: the receivers have been told to stop, so finishing those
            // notes later would be offs for notes nothing is holding.
            for input in inputs.iter_mut() {
                for direct in input.outputs.iter_mut() {
                    direct.notes.forget();
                }
            }
        }

        for input in inputs.iter_mut() {
            if input.output_slots.is_empty() {
                continue;
            }

            // Destructured so the source's messages and each route's tracker are
            // separate borrows; see the note above.
            let InputPort {
                channels,
                outputs: directs,
                dynamics,
                active,
                ..
            } = input;

            // **The switch, not the fade.** `Dynamics::is_muted` answers once
            // the gain has actually reached zero, which is the right question
            // for audio — a strip still fading into a mute is still being heard,
            // and cutting it there is the click the smoother exists to prevent.
            // A MIDI strip has no gain to fade, so there is nothing to wait for
            // and waiting would mean a chord going on sounding for as long as
            // the smoother takes.
            let muted = dynamics.mute;

            for (slot, direct) in directs.iter_mut().enumerate() {
                if !direct.routed {
                    continue;
                }

                let Some(output) = outputs.get_mut(slot) else {
                    continue;
                };

                // The first channel is the whole of a MIDI port; a sequence has
                // no sides.
                let Some(out) = output.channels.first_mut() else {
                    continue;
                };

                if !carries_events(out.format) {
                    continue;
                }

                // A destination taking no part in the cycle has nowhere to put
                // anything, including a release — so the tracker is left alone
                // and finishes when the port comes back rather than being
                // silently emptied.
                if !output.ready || !out.active {
                    continue;
                }

                // **Unticked in the matrix is a path closing too**, and it is
                // not a row that goes: unrouting a direct out is a channel map
                // that assigns nothing, which the audio path resolves per cycle
                // for the reason `DirectOutMix::channels` gives. Both ends of a
                // MIDI route are one channel, so the whole of that map is its
                // one bit — but reading it is what makes unticking a MIDI route
                // actually stop it, and the tracker is what makes the note it
                // was holding stop with it.
                let delivering = direct.channels.resolve(1, 1).get(0, 0);

                // **Muted, gone, or no longer routed.** Each is this path
                // closing, and what it started is finished into the destination
                // once: releasing empties the tracker, so a strip that stays
                // muted says nothing more after the first cycle.
                if muted || !*active || !delivering {
                    // Asked before releasing, because a strip stays muted for as
                    // long as somebody leaves it muted: without this every cycle
                    // of that walks the whole table to find nothing in it.
                    if !direct.notes.is_empty() {
                        direct.notes.release(&mut out.events);
                    }

                    continue;
                }

                let Some(src) = channels.first() else {
                    continue;
                };

                for event in src.events.iter() {
                    // Noted as it passes, so that closing this path later knows
                    // what it has to finish. Per route, so one keyboard feeding
                    // two synths keeps the two apart; see `DirectOutMix::notes`.
                    direct.notes.observe(event.kind, event.data);
                    out.event_peak = out.event_peak.max(event_velocity(event.kind, event.data));
                    out.events.push(event);
                }
            }
        }
    }

    /// Phase 3½: sum every rendered plugin tap into the output port it names.
    #[inline]
    pub(crate) fn deliver_taps(&mut self) {
        if self.taps.is_empty() {
            return;
        }

        let Processor { taps, outputs, .. } = self;
        taps.deliver(outputs);
    }

    /// Phase 2: acquire a PipeWire buffer for every output port that is
    /// instantly ready, and zero the mix accumulator of every port that takes
    /// part in this cycle.
    pub(crate) fn acquire_outputs(
        &mut self,
        alloc: &bumpalo::Bump,
        transport: &mut dyn Transport,
        acquired: &mut bumpalo::collections::Vec<'_, Output>,
    ) -> Result<()> {
        let duration = self.duration;
        let graph_rate = self.graph_rate;
        let cycle = self.cycle;

        let Processor {
            outputs,
            output_channels,
            told,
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

        // Enumerated first because acquiring borrows the transport mutably.
        // Bounded by the channels this mixer actually has, so the arena never
        // grows a second chunk from the callback.
        let mut ports = bumpalo::collections::Vec::with_capacity_in(
            outputs.iter().map(|d| d.channels.len()).sum(),
            alloc,
        );

        transport.output_ports(&mut |port| ports.push(port));

        for port in ports.drain(..) {
            let Some((slot, channel)) = output_channels.get(port) else {
                // Not a strip's, and there is nothing else it could be. A
                // feedback port is a MIDI output strip, so what livemix tells a
                // controller is queued into that channel and published by the
                // ordinary pass below; the port of its own that used to be
                // acquired here went with the mouth. See `Processor::tell`.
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
            let has_peers = transport.has_peers(port);

            // Counted rather than skipped in silence: the port has peers, and
            // every cycle it sits out is a cycle in which they re-read the block
            // they already have. Brief during link setup, but sustained counts
            // mean a port that never finished negotiating -- which is otherwise
            // inaudible in every other counter.
            if !format_matches(d.format, graph_rate) {
                if has_peers {
                    window.output_inactive += 1;
                }

                continue;
            }

            let (handle, capacity) = match transport.acquire(port, cycle) {
                Ok(acquired) => acquired,
                // Gated for the reason every other arm here is, and the reason
                // the device path gates the identical condition (`cross_channel`
                // on `listening`): a port nobody is reading has no peer to
                // re-read a stale block, so a cycle it sits out cost nothing.
                Err(Acquire::Busy) => {
                    if has_peers {
                        window.output_xruns += 1;
                    }

                    continue;
                }
                // A port whose buffers have not been negotiated yet cannot
                // produce anything, but that is a setup state rather than a
                // missed cycle and must not be reported as an xrun.
                Err(Acquire::Unnegotiated) => {
                    if has_peers {
                        window.output_inactive += 1;
                    }

                    continue;
                }
            };

            // The region is a capacity rather than a length, so it may be larger
            // than the quantum; only a region too small to hold a whole cycle is
            // a fault, and it would silently truncate the tail of the block.
            if capacity < duration {
                window.output_size_mismatch += 1;
            }

            d.begin(duration);
            d.active = true;

            acquired.push(Output {
                slot,
                channel,
                acquired: handle,
            });
        }

        // A port takes part in the cycle if a buffer was acquired for any of its
        // channels — something out in the graph is reading it — **or** if
        // anything inside livemix can reach it, which is the whole of what
        // `fed` says. Only a port with neither is left out, and that one is
        // provably silent: nothing routed in, nothing to publish to.
        for d in outputs.iter_mut() {
            d.ready = d.fed || d.channels.iter().any(|c| c.active);

            // **What the control plane queued for a feedback port, merged in
            // after every channel has begun** — which is the whole reason it
            // was queued rather than written straight at the channel. A
            // `begin` empties the events, so anything put there between cycles
            // would go out as a publish carrying nothing.
            //
            // Taken whether or not the port is ready, and only *given* to a
            // ready one: a message to a controller nothing can reach is stale by
            // the next pass anyway, and holding it would be a queue that grows
            // for as long as the cable is out.
            if let Some((_, queued)) = told.iter_mut().find(|(port, _)| *port == d.id) {
                if d.ready
                    && let Some(c) = d.channels.first_mut()
                    && carries_events(c.format)
                {
                    for event in queued.iter() {
                        c.events.push(event);
                    }
                }

                // **Collected here, because here is where the message died.**
                // A feedback message too large for any buffer never reaches the
                // channel at all -- `Processor::tell` refuses it into this queue
                // between cycles -- so the channel's own count can never see it
                // and this is the only place that can. `begin` below clears what
                // was said, never what was given up on, so an uncollected count
                // would sit here for the life of the process.
                window.output_events_dropped += u64::from(queued.take_dropped());

                queued.begin();
            }

            if !d.ready {
                continue;
            }

            // Plugins process the port as a whole, so a missing side of a
            // partially ready stereo output must still be presented as silence,
            // and a port with no buffers at all needs every channel made.
            for c in d.channels.iter_mut().filter(|c| !c.active) {
                c.begin(duration);

                // **A channel is active because it has a block, not because it
                // has somewhere to publish one.** Where the block goes is the
                // `acquired` list, which is untouched by this — so an unlinked
                // port accumulates, is metered and runs its chains, and simply
                // has nothing to hand back at the end. Left inactive, every
                // route and every tap aimed at it skipped it channel by channel
                // (`BusData::mix`, `Taps::deliver`) and the strip was walked
                // over silence it had zeroed itself.
                c.active = true;
            }
        }

        Ok(())
    }

    /// Phase 3: sum every enabled route into the accumulator of the output port
    /// it feeds.
    pub(crate) fn mix_buses(&mut self, spectrum: &SpectrumConfig) {
        let duration = self.duration;

        let Processor {
            inputs,
            outputs,
            buses,
            bypass,
            solo,
            sidechains,
            taps,
            captures,
            playbacks,
            ..
        } = self;

        for bus in buses.iter_mut() {
            // A MIDI bus is merged rather than mixed, in a pass of its own after
            // the direct outs; see `merge_buses`.
            if bus.signal.is_midi() {
                continue;
            }

            bus.mix(
                inputs, outputs, duration, spectrum, bypass, solo, sidechains, taps, captures,
                playbacks,
            );
        }
    }

    /// Every MIDI bus: its sources merged into it, and it merged into its
    /// destinations.
    pub(crate) fn merge_buses(&mut self) {
        let Processor {
            inputs,
            outputs,
            buses,
            ..
        } = self;

        for bus in buses.iter_mut() {
            if !bus.signal.is_midi() {
                continue;
            }

            bus.events.begin();

            // **In.** A muted bus takes nothing, which is where a mute on a
            // merge point means anything at all: there is no fader to fade, so
            // muting is the path closing and the destinations are finished
            // below.
            let muted = bus.dynamics.mute;

            if !muted {
                for &slot in bus.input_slots.iter() {
                    let Some(link) = bus.inputs.get(slot) else {
                        continue;
                    };

                    // Unticked in the matrix. A send carries this as a flag of
                    // its own rather than as an empty map, which is the one
                    // place the two sides of a bus differ.
                    if !link.enabled {
                        continue;
                    }

                    let Some(input) = inputs.get(slot) else {
                        continue;
                    };

                    // A source that is itself muted contributes nothing, which
                    // is the rule a send already follows.
                    if !input.active || input.dynamics.mute {
                        continue;
                    }

                    let Some(src) = input.channels.first() else {
                        continue;
                    };

                    for event in src.events.iter() {
                        bus.events.push(event);
                    }
                }
            }

            // The bus's own meter reads what met at it, whether or not anything
            // is routed onward — which is what a bus's meter means on the audio
            // side too. The hardest of the merged run, for the reason a port
            // takes its loudest channel: a merge point shows what met at it.
            let velocity = bus
                .events
                .iter()
                .fold(0.0f32, |peak, e| peak.max(event_velocity(e.kind, e.data)));

            if velocity > 0.0 {
                bus.analysis.mark_event(velocity);
            }

            // **Out.** Every destination gets the whole merged run, tracked per
            // route so that closing one of them finishes what *it* was sent.
            for &slot in bus.output_slots.iter() {
                let Some(output) = outputs.get_mut(slot) else {
                    continue;
                };

                let Some(out) = output.channels.first_mut() else {
                    continue;
                };

                if !carries_events(out.format) || !output.ready || !out.active {
                    continue;
                }

                // Unticked, said the way the output side of a bus says it; see
                // the direct out's own note.
                let delivering = bus
                    .outputs
                    .get(slot)
                    .is_some_and(|o| o.routed && o.channels.resolve(1, 1).get(0, 0));

                let notes = entry(&mut bus.notes, slot);

                if muted || !delivering {
                    if !notes.is_empty() {
                        notes.release(&mut out.events);
                    }

                    continue;
                }

                for event in bus.events.iter() {
                    notes.observe(event.kind, event.data);
                    out.event_peak = out.event_peak.max(event_velocity(event.kind, event.data));
                    out.events.push(event);
                }
            }
        }
    }

    /// Phase 4: run the output chains, apply the fader, meter, mute, and hand
    /// each acquired buffer back to PipeWire.
    pub(crate) fn write_outputs(
        &mut self,
        transport: &mut dyn Transport,
        acquired: &mut bumpalo::collections::Vec<'_, Output>,
        spectrum: &SpectrumConfig,
    ) -> Result<()> {
        let duration = self.duration;
        let graph_rate = self.graph_rate;

        let Processor {
            outputs,
            window,
            bypass,
            solo,
            sidechains,
            taps,
            captures,
            playbacks,
            ..
        } = self;

        let ctx = Ctx {
            rate: graph_rate as f32,
            frames: duration,
        };

        for d in outputs.iter_mut().filter(|d| !d.monitor) {
            finish_output(
                d, &ctx, sidechains, taps, bypass, spectrum, solo, captures, playbacks, duration,
            );
        }

        for d in outputs.iter_mut().filter(|d| d.monitor) {
            // The cue goes over whatever was mixed into this port, which by
            // default replaces it outright: while something is soloed, a monitor
            // is not carrying the mix. A cue that nothing actually fed is still
            // the cue, and the monitor carries that silence, because solo is
            // engaged and silence is what it sounds like.
            if d.ready && solo.cues() {
                solo.deliver(&mut d.channels);
            }

            finish_output(
                d, &ctx, sidechains, taps, bypass, spectrum, solo, captures, playbacks, duration,
            );
        }

        for Output {
            slot,
            channel,
            acquired,
        } in acquired.drain(..)
        {
            let Some(d) = outputs.get_mut(slot) else {
                continue;
            };

            let Some(c) = d.channels.get_mut(channel) else {
                continue;
            };

            // Peers that had not read the block they were given before this one
            // replaced it. Nothing else observes that: a buffer was free and the
            // publish succeeded, so every other counter stays at zero.
            let stalled = if carries_events(c.format) {
                // **Nothing to say is not something empty to say.** The buffer
                // goes back untouched rather than carrying a sequence with no
                // messages in it, which is the ordinary state of a MIDI port:
                // nobody has pressed anything. See `Transport::release` for what
                // publishing one used to cost.
                if c.events.is_empty() {
                    // **Nothing to collect here, and that is provable rather
                    // than hopeful.** A channel drops only what it cannot fit,
                    // and it cannot fail to fit the first message into an empty
                    // buffer -- every source has already refused anything larger
                    // than one (`Events::push`, and `tell` before it). So an
                    // empty channel's count is always zero, and the two places a
                    // drop can actually happen collect it themselves: the `told`
                    // merge in `acquire_outputs`, and `publish_events` below.
                    transport.release(acquired);
                    continue;
                }

                // What did not fit leads the next cycle rather than being lost;
                // `commit` is where that is decided, and the count is the whole
                // reason `publish_events` answers with one.
                let published = transport.publish_events(acquired, &c.events);
                c.events.commit(published.sent);

                // **A head no buffer of this port's will ever carry.** Carrying
                // it is what carrying is *for* everywhere else, and here it is
                // the one wrong answer: the port would publish an empty sequence
                // every cycle, every message behind it would wait with it, and
                // because nothing was dropped the counter below would never
                // move. A head-of-line block reporting itself as perfect health.
                if published.unsendable {
                    c.events.drop_head();
                }

                // A message this channel gave up on: too large for any buffer, or
                // arriving at a channel already full. Counted with the xruns, being
                // signal that went in and did not come out.
                window.output_events_dropped += u64::from(c.events.take_dropped());
                published.stalled
            } else {
                transport.publish(acquired, &c.buffer)
            };

            window.output_stalled += u64::from(stalled);
        }

        Ok(())
    }

    /// Publish each target's current meter level to its shared cell for the UI.
    pub(crate) fn publish_meters(&self) {
        for d in &self.inputs {
            d.analysis.publish();
        }

        for d in &self.outputs {
            d.analysis.publish();
        }

        for bus in &self.buses {
            bus.analysis.publish();

            for link in bus.inputs.iter() {
                link.analysis.publish();
            }
        }
    }

    /// Publish any analyzed target whose filter bank has advanced by a hop.
    pub(crate) fn compute_spectra(&mut self, config: &SpectrumConfig) {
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

        // Every plugin chain is walked alongside its host strip: a bank runs down to
        // silence for the reasons a strip's does, and one left holding its last
        // frame would draw a spectrum of a signal that stopped.
        for d in inputs.iter_mut() {
            d.analysis.idle(duration, config);
            d.analysis.compute(spectrum);
            d.inserts.idle(duration, config);
            d.inserts.compute(spectrum);
        }

        for d in outputs.iter_mut() {
            d.analysis.idle(duration, config);
            d.analysis.compute(spectrum);
            d.inserts.idle(duration, config);
            d.inserts.compute(spectrum);
        }

        for bus in buses.iter_mut() {
            bus.analysis.idle(duration, config);
            bus.analysis.compute(spectrum);
            bus.inserts.idle(duration, config);
            bus.inserts.compute(spectrum);

            for link in bus.inputs.iter_mut() {
                link.analysis.idle(duration, config);
                link.analysis.compute(spectrum);
            }
        }
    }

    /// Apply transient single-view analyzer requirements without changing the
    /// persistent RTA toggles carried by ports and buses.
    pub(crate) fn sync_analyzer_requests(&mut self) {
        let Processor {
            spectrum,
            inputs,
            outputs,
            buses,
            ..
        } = self;

        // A plugin's own bank is asked for by identity rather than by point:
        // there is one place to read a plugin, so the only question is whether
        // anything has it open. See [`SpectrumEngine::wants`].
        for port in inputs {
            port.analysis
                .set_taps(spectrum.requests(SampleTarget::Port { id: port.id }));

            let host = ChainHost::Port { id: port.id };
            port.inserts
                .set_taps(|id| spectrum.wants(SampleTarget::Plugin { host, id }));
        }

        for port in outputs {
            port.analysis
                .set_taps(spectrum.requests(SampleTarget::Port { id: port.id }));

            let host = ChainHost::Port { id: port.id };
            port.inserts
                .set_taps(|id| spectrum.wants(SampleTarget::Plugin { host, id }));
        }

        for bus in buses {
            bus.analysis
                .set_taps(spectrum.requests(SampleTarget::Bus { id: bus.id }));

            let host = ChainHost::Bus { id: bus.id };
            bus.inserts
                .set_taps(|id| spectrum.wants(SampleTarget::Plugin { host, id }));

            for link in bus.inputs.iter_mut() {
                link.analysis
                    .set_taps(spectrum.requests(SampleTarget::BusInput {
                        bus: bus.id,
                        port: link.port,
                    }));
            }
        }
    }

    /// Process one graph cycle.
    #[cfg_attr(feature = "timings", tracing::instrument(skip(self, alloc, transport)))]
    pub(crate) fn process(
        &mut self,
        alloc: &bumpalo::Bump,
        transport: &mut dyn Transport,
    ) -> Result<()> {
        // A cycle we were not triggered for is not ours to run or to end: the
        // previous cycle's buffers are not recycled, so anything acquired here
        // would be stranded. See `ClientNode::end_process`.
        if !transport.start_cycle()? {
            return Ok(());
        }

        let _flush_denormals = FlushDenormals::new();

        // A cycle livemix cannot run is skipped, not fatal: neither an unreported
        // clock nor a quantum past `MAX_BLOCK_FRAMES` (PipeWire's default
        // `clock.quantum-limit`) is a structural fault, and both clear themselves
        // when the graph comes back. Counted rather than logged, per the rule for
        // the realtime path: a log line per cycle is formatting at a kilohertz.
        let Some(clock) = transport.clock() else {
            self.window.cycles_skipped += 1;
            transport.end_cycle()?;
            return Ok(());
        };

        let duration = clock.duration;

        if duration > crate::MAX_BLOCK_FRAMES {
            // Buffers are advertised against this same limit, so growing every
            // accumulator from the realtime callback is not on offer.
            self.window.cycles_skipped += 1;
            transport.end_cycle()?;
            return Ok(());
        }

        self.duration = duration;
        // The graph cycle counter, whose low bit selects the reader slot of an
        // async input IO area.
        self.cycle = clock.cycle;
        self.graph_rate = clock.rate;

        // The wall-clock time this cycle represents. Advances the gain
        // smoothers and releases the meters by exactly one cycle.
        let cycle_nanos = clock.nanos.unwrap_or(FALLBACK_CYCLE_NANOS);
        let spectrum_config = self.spectrum.config(self.graph_rate);

        self.advance_dynamics(cycle_nanos);

        // Pace the input diagnostics to roughly one emission per second so a
        // troubleshooting session (`RUST_LOG=livemix::mixer=debug`) gets a
        // readable per-port picture instead of one line per cycle.
        self.report_accum_nanos = self.report_accum_nanos.saturating_add(cycle_nanos);
        self.report_diag = self.report_accum_nanos >= 1_000_000_000;

        let mut acquired = bumpalo::collections::Vec::with_capacity_in(
            self.outputs.iter().map(|d| d.channels.len()).sum(),
            alloc,
        );

        time_it!(read_inputs, self.read_inputs(transport, &spectrum_config))?;
        time_it!(
            acquire_outputs,
            self.acquire_outputs(alloc, transport, &mut acquired)
        )?;
        time_it!(mix_buses, self.mix_buses(&spectrum_config));
        time_it!(deliver_direct, self.deliver_direct());
        // Timed with the audio direct outs, which is the phase it belongs to:
        // one number for "what left a strip without going through a bus",
        // whichever of the two it carried.
        time_it!(deliver_direct, self.deliver_direct_events());
        time_it!(deliver_direct, self.merge_buses());
        time_it!(deliver_taps, self.deliver_taps());
        time_it!(
            write_outputs,
            self.write_outputs(transport, &mut acquired, &spectrum_config)
        )?;

        // Publish the meter envelopes (decayed this cycle, attacked during
        // processing) to their shared cells for the UI to read.
        time_it!(publish_meters, self.publish_meters());

        // Publish any due analyzer frames. Skipped entirely for targets without
        // analysis enabled.
        time_it!(compute_spectra, self.compute_spectra(&spectrum_config));

        // What the disk cost this cycle, beside the faults the graph causes.
        // Counted where they happen and read here, so there is one place the window
        // is assembled. Xruns in the same sense the others are, and counted rather
        // than logged for the same reason.
        self.window.track_overruns = self
            .window
            .track_overruns
            .saturating_add(self.captures.dropped());

        self.window.track_underruns = self
            .window
            .track_underruns
            .saturating_add(self.playbacks.starved());

        // The playhead moves by what this cycle processed, and after the cycle: what
        // was captured and played belongs at the position the block started at.
        // Published unconditionally, so a seek while stopped is reported at once.
        if let Some(tape) = &self.tape {
            if self.transport.playing {
                self.position = self.position.saturating_add(duration as u64);
            }

            tape.publish(self.position);
        }

        // Roughly once per second, fold the window's health into the cumulative
        // counters published to shared state. These only ever go up: a reset moves
        // a baseline `get_timings` subtracts, so a clear cannot race a cycle.
        if self.report_diag {
            self.report_accum_nanos = 0;
            self.report_diag = false;
            self.publish_timings = true;

            self.health.merge(&self.window);

            if tracing::enabled!(tracing::Level::DEBUG) {
                tracing::debug!(
                    duration = self.duration,
                    graph_rate = self.graph_rate,
                    input_xruns = self.window.input_xruns,
                    input_inactive = self.window.input_inactive,
                    output_xruns = self.window.output_xruns,
                    input_size_mismatch = self.window.input_size_mismatch,
                    output_size_mismatch = self.window.output_size_mismatch,
                    output_stalled = self.window.output_stalled,
                    output_inactive = self.window.output_inactive,
                    track_overruns = self.window.track_overruns,
                    track_underruns = self.window.track_underruns,
                    "dsp health (last ~1s)"
                );
            }

            self.window = Health::default();
        }

        if let Some(timing) = transport.end_cycle()? {
            // Pop before pushing so a full VecDeque never transiently grows to
            // 129 elements and reallocates inside the callback.
            if self.timings.len() == TIMING_SAMPLES {
                self.timings.pop_front();
            }

            self.timings.push_back(timing);
        }

        Ok(())
    }
}
