//! The realtime processing state and the four phases of a cycle.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use anyhow::Result;
use api::{
    BusId as ApiBusId, Carries, ChainHost, Direction, Insertion, PluginId, PortId as ApiPortId,
    SampleTarget, TrackTarget,
};

use crate::audio_math::{self as math, FlushDenormals};
use crate::gain_smoother::{DEFAULT_SMOOTHING_NANOS, GainSmoother};
use crate::meter::PeakMeter;
use crate::plugins::{Blocks, Bypass, Ctx, Messages};
use crate::shared::{Health, PluginView, Running, Transport as SharedTransport};
use crate::spectrum::{SpectrumConfig, SpectrumEngine};

use super::{
    Acquire, Acquired, Analysis, BusData, BusId, Captures, ChannelIndex, Delivery, Ear, Events,
    Format, InputPort, Keys, Notes, OutputPort, Playbacks, PortChannel, PortIndex, SoloBus, Taps,
    Transport, carries_events, event_message, event_velocity,
};

pub(crate) const TIMING_SAMPLES: usize = 128;
/// How many chain hosts one reconcile pass can adopt before noting another
/// grows [`Processor::adopting`] on the audio thread.
const ADOPTING: usize = 256;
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
    pub(crate) keys: Keys,
    pub(crate) taps: Taps,
    pub(crate) plugin_out_views: HashMap<(usize, u32), PluginView>,
    pub(crate) captures: Captures,
    pub(crate) playbacks: Playbacks,
    pub(crate) tape: Option<Arc<SharedTransport>>,
    pub(crate) transport: Running,
    pub(crate) position: u64,
    pub(crate) generation: u32,
    pub(crate) input_channels: ChannelIndex,
    pub(crate) output_channels: ChannelIndex,
    pub(crate) to_bus: HashMap<ApiBusId, BusId>,
    /// Buses whose [`Carries`] has moved since the surface was last told, and
    /// what it moved to. Filled by `refresh_feeds` and drained by
    /// `audio::control::publish_carries`, because what a bus carries is decided
    /// here and drawn there.
    pub(crate) carries_changed: Vec<(ApiBusId, Carries)>,
    /// The same for ports, on both sides. A port's answer is its negotiated
    /// format plus what its own chain makes out of nothing, and the second half
    /// is why the surface cannot work it out from the port's kind.
    pub(crate) port_carries_changed: Vec<(ApiPortId, Carries)>,
    pub(crate) timings: VecDeque<u64>,
    pub(crate) bypass: Bypass,
    pub(crate) spectrum: SpectrumEngine,
    pub(crate) graph_rate: u32,
    pub(crate) coefficient_nanos: u64,
    pub(crate) meter_decay: f32,
    pub(crate) smoothing_alpha: f32,
    pub(crate) report_accum_nanos: u64,
    pub(crate) midi_panic: bool,
    /// Notes a route left sounding when the route stopped existing, owed to a
    /// destination named by *both* its slot and its port. The port is half of
    /// the key because a slot is recycled the moment it is freed - deleting one
    /// strip and adding another inside a single pass reuses it - and the notes
    /// belong to the receiver that was told about them, not to the index it
    /// happened to sit at.
    pub(crate) midi_pending: Vec<(usize, ApiPortId, Notes)>,
    pub(crate) told: Vec<(ApiPortId, Events)>,
    pub(crate) ears: Vec<Ear>,
    /// Which buses the traffic window is listening to. Held here rather than
    /// asked of the desk per turn, because the drain runs once a loop and the
    /// answer only moves when somebody presses the button; see
    /// [`Processor::watch_buses`].
    pub(crate) watched_buses: Vec<ApiBusId>,
    /// The hosts a reconcile pass is to adopt chains for, kept between passes
    /// so that noting one does not allocate on the audio thread.
    pub(crate) adopting: Vec<ChainHost>,
    pub(crate) report_diag: bool,
    pub(crate) publish_timings: bool,
    pub(crate) window: Health,
    pub(crate) health: Health,
}

/// Walk one output port's strip: its chains, its fader, its taps and its mute.
#[allow(clippy::too_many_arguments)]
fn finish_output(
    d: &mut OutputPort,
    ctx: &Ctx,
    keys: &Keys,
    taps: &mut Taps,
    bypass: &mut Bypass,
    spectrum: &SpectrumConfig,
    solo: &mut SoloBus,
    captures: &mut Captures,
    playbacks: &mut Playbacks,
    duration: usize,
) {
    if d.retiring {
        return;
    }
    let OutputPort {
        id,
        channels,
        ready,
        monitor: _,
        dynamics,
        // Applied at the device in `write_outputs`, past every tap below.
        output_gain: _,
        delay: _,
        report_latency: _,
        auto_output_delay: _,
        balance,
        analysis,
        inserts,
        fed: _,
        carries: _,
        panic: _,
        retiring: _,
        take_player,
    } = d;

    if !*ready {
        return;
    }

    let track = TrackTarget::Port { id: *id };

    if let Some(c) = channels.iter_mut().find(|c| carries_events(c.format)) {
        captures.capture_events(track, &c.events);
        playbacks.play_events(track, &mut c.events);
    }

    if channels.iter().any(|c| carries_events(c.format)) {
        let velocity = channels
            .iter()
            .fold(0.0f32, |peak, c| peak.max(c.event_peak));

        if velocity > 0.0 {
            analysis.mark_event(velocity);
        }

        analysis.mark_message(last_message(channels));
    }

    let count = super::audio_channels(channels);
    let Some(channels) = channels.get_mut(..count) else {
        return;
    };

    if channels.is_empty() {
        return;
    }

    let host = ChainHost::Port { id: *id };

    let tap = |analysis: &mut Analysis, channels: &[PortChannel], at| {
        if !analysis.taps(at) {
            return;
        }

        for (channel, c) in channels.iter().enumerate() {
            analysis.feed(at, channel, &c.buffer, 1.0, spectrum);
        }
    };

    let soloed = dynamics.cued();

    let cue = |solo: &mut SoloBus, channels: &[PortChannel], at| {
        if !soloed || !solo.taps(at) {
            return;
        }

        for (channel, c) in channels.iter().enumerate() {
            solo.feed(channel, count, &c.buffer, 1.0, 1.0);
        }
    };

    let take_at = |player: &Option<crate::tracks::player::Playback>, at| {
        player
            .as_ref()
            .is_some_and(|player| player.player.insertion() == at)
    };

    for (channel, c) in channels.iter().enumerate() {
        analysis.feed_arriving(channel, &c.buffer);
    }

    tap(analysis, channels, Insertion::PreFader);
    cue(solo, channels, Insertion::PreFader);
    captures.capture_channels(track, channels, duration, Insertion::PreFader);
    playbacks.play_channels(track, channels, Insertion::PreFader, 1.0);
    if take_at(take_player, Insertion::PreFader)
        && let Some(player) = take_player
    {
        player.inject_channels(channels, spectrum.rate, duration);
    }

    if inserts.pre.is_active() {
        let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
        inserts.pre.process(
            host,
            &mut blocks,
            Messages::default(),
            keys,
            taps,
            ctx,
            bypass,
            spectrum,
        );
    }

    tap(analysis, channels, Insertion::PreFaderEffects);
    cue(solo, channels, Insertion::PreFaderEffects);
    captures.capture_channels(track, channels, duration, Insertion::PreFaderEffects);
    playbacks.play_channels(track, channels, Insertion::PreFaderEffects, 1.0);
    if take_at(take_player, Insertion::PreFaderEffects)
        && let Some(player) = take_player
    {
        player.inject_channels(channels, spectrum.rate, duration);
    }

    let (fader_start, fader_end) = dynamics.ramp();

    for (channel, c) in channels.iter_mut().enumerate() {
        let (balance_start, balance_end) = balance.ramp(channel, count);
        let gain_start = fader_start * balance_start;
        let gain_end = fader_end * balance_end;

        math::scale_ramp(&mut c.buffer, gain_start, gain_end);
    }

    tap(analysis, channels, Insertion::PostFader);
    cue(solo, channels, Insertion::PostFader);
    captures.capture_channels(track, channels, duration, Insertion::PostFader);
    playbacks.play_channels(track, channels, Insertion::PostFader, 1.0);
    if take_at(take_player, Insertion::PostFader)
        && let Some(player) = take_player
    {
        player.inject_channels(channels, spectrum.rate, duration);
    }

    if inserts.post.is_active() {
        let mut blocks = Blocks::new(channels.iter_mut().map(|c| c.buffer.as_mut_slice()));
        inserts.post.process(
            host,
            &mut blocks,
            Messages::default(),
            keys,
            taps,
            ctx,
            bypass,
            spectrum,
        );
    }

    tap(analysis, channels, Insertion::PostFaderEffects);
    cue(solo, channels, Insertion::PostFaderEffects);
    captures.capture_channels(track, channels, duration, Insertion::PostFaderEffects);
    playbacks.play_channels(track, channels, Insertion::PostFaderEffects, 1.0);
    if take_at(take_player, Insertion::PostFaderEffects)
        && let Some(player) = take_player
    {
        player.inject_channels(channels, spectrum.rate, duration);
    }

    if dynamics.is_muted() {
        for c in channels.iter_mut() {
            c.buffer.fill(0.0);
        }
    }
}

/// The last message any of a port's channels carried this cycle, which is what
/// the reading on a strip that carries notes shows.
#[inline]
fn last_message(channels: &[PortChannel]) -> api::MeterMessage {
    channels
        .iter()
        .fold(api::MeterMessage::default(), |last, c| {
            last.followed_by(c.event_last)
        })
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
    pub(crate) fn output_release_pending(&self, slot: usize, id: ApiPortId) -> bool {
        self.outputs
            .get(slot)
            .filter(|output| output.id == id)
            .is_some_and(|output| {
                output.panic.pending()
                    || output
                        .channels
                        .iter()
                        .any(|channel| !channel.events.is_empty())
            })
            || self
                .midi_pending
                .iter()
                .any(|(at, port, notes)| *at == slot && *port == id && !notes.is_empty())
    }

    /// An empty mixer: no ports, no buses, nothing routed.
    pub(crate) fn new() -> Self {
        Self {
            duration: 0,
            cycle: 0,
            midi_panic: false,
            midi_pending: Vec::new(),
            ears: Vec::new(),
            watched_buses: Vec::new(),
            adopting: Vec::with_capacity(ADOPTING),
            told: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            buses: Vec::new(),
            solo: SoloBus::default(),
            keys: Keys::default(),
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
            carries_changed: Vec::new(),
            port_carries_changed: Vec::new(),
            timings: VecDeque::with_capacity(TIMING_SAMPLES),
            bypass: {
                let mut bypass = Bypass::default();
                bypass.reserve_limit();
                bypass
            },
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
        }
    }

    /// Record the format negotiated for one transport port.
    pub(crate) fn set_format(
        &mut self,
        direction: Direction,
        port: PortIndex,
        format: Option<Format>,
    ) {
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
                    c.format = format.or(c.format.filter(|f| matches!(f, Format::Midi)));
                }

                // What a source carries is half of what says which passes a bus
                // takes part in, and negotiation lands after the routes do.
                self.refresh_feeds();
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
                    c.format = format.or(c.format.filter(|f| matches!(f, Format::Midi)));
                }

                self.refresh_feeds();
            }
        }
    }

    /// Poll every target's control state, advance its gain smoother and release
    /// its meter by the wall-clock time of a single process cycle.
    pub(crate) fn advance_dynamics(&mut self, cycle_nanos: u64) {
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

        if let Some(tape) = &self.tape {
            let (running, seek) = tape.poll(&mut self.generation);
            self.transport = running;

            if let Some(position) = seek {
                self.position = position;
            }
        }

        self.captures.poll(self.transport.captures(), self.position);

        self.playbacks.poll(
            self.transport.playing,
            self.generation,
            duration,
            cycle_nanos,
            smoothing_alpha,
            self.position,
        );

        let Processor {
            inputs,
            outputs,
            buses,
            solo,
            ..
        } = self;

        let mut soloed = false;

        for d in inputs.iter_mut() {
            d.dynamics.poll();
            soloed |= d.dynamics.solo;
        }

        for d in outputs.iter_mut() {
            d.dynamics.poll();
            soloed |= d.dynamics.solo && !d.retiring;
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

        for d in inputs.iter_mut() {
            d.dynamics.advance(cycle_nanos, smoothing_alpha);
            d.trim.advance(cycle_nanos, smoothing_alpha);
            d.polarity.advance(cycle_nanos, smoothing_alpha);
            d.balance.advance(cycle_nanos, smoothing_alpha);
            d.analysis.decay(meter_decay);
            d.inserts.advance(&ctx, cycle_nanos, smoothing_alpha);
        }

        for d in outputs.iter_mut() {
            d.dynamics.advance(cycle_nanos, smoothing_alpha);
            d.output_gain.advance(cycle_nanos, smoothing_alpha);
            d.balance.advance(cycle_nanos, smoothing_alpha);
            d.analysis.decay(meter_decay);
            d.inserts.advance(&ctx, cycle_nanos, smoothing_alpha);
        }

        for bus in buses.iter_mut() {
            bus.dynamics.advance(cycle_nanos, smoothing_alpha);
            bus.balance.advance(cycle_nanos, smoothing_alpha);
            bus.analysis.decay(meter_decay);
            bus.inserts.advance(&ctx, cycle_nanos, smoothing_alpha);

            for link in bus.inputs.iter_mut() {
                link.analysis.decay(meter_decay);
            }

            for &input_id in bus.input_slots.iter() {
                let Some(link) = bus.inputs.get_mut(input_id) else {
                    continue;
                };
                link.dynamics.advance(cycle_nanos, smoothing_alpha);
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
            keys,
            taps,
            captures,
            playbacks,
            ..
        } = self;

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
                return;
            };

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
                return;
            }

            let first = !d.active;

            if first {
                d.begin_overwrite(duration);
            }
            d.active = true;

            deliveries.carries_events(carries_events(d.format));

            let mut mixes = 0usize;
            let mut delivered = 0usize;
            let mut event_peak = 0.0f32;
            let mut event_last = api::MeterMessage::default();

            while let Some(delivery) = deliveries.next() {
                let input = match delivery {
                    Delivery::Block(input) => input,
                    Delivery::Events(source) => {
                        source.drain(&mut |event| {
                            event_peak = event_peak.max(event_velocity(event.kind, event.data));
                            event_last =
                                event_last.followed_by(event_message(event.kind, event.data));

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
                    Delivery::Inactive => {
                        window.input_inactive += 1;
                        continue;
                    }
                };

                if input.is_empty() {
                    window.input_inactive += 1;
                    continue;
                }

                mixes += 1;

                if input.len() != duration {
                    window.input_size_mismatch += 1;
                }

                delivered = delivered.max(input.len());

                if first && mixes == 1 {
                    let len = d.buffer.len().min(input.len());
                    d.buffer[..len].copy_from_slice(&input[..len]);
                    d.silence_from(len);
                } else {
                    math::add(&mut d.buffer, input);
                }
            }

            if first && mixes == 0 {
                d.silence_from(0);
            }

            if event_peak > 0.0 {
                d.event_peak = d.event_peak.max(event_peak);
            }

            d.event_last = d.event_last.followed_by(event_last);

            if report_diag && mixes > 0 {
                tracing::debug!(
                    port = port.index(),
                    channel,
                    mixes,
                    delivered,
                    duration,
                    fmt_rate = match d.format {
                        Some(Format::Audio { rate }) => rate,
                        Some(Format::Midi) | None => 0,
                    },
                    "input port cycle"
                );
            }
        })?;

        let ctx = Ctx {
            rate: graph_rate as f32,
            frames: duration,
        };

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
                inserts,
                ..
            } = d;

            *dry_ready = false;
            *post_ready = false;

            let velocity = channels
                .iter()
                .fold(0.0f32, |peak, c| peak.max(c.event_peak));

            if velocity > 0.0 {
                analysis.mark_event(velocity);
            }

            analysis.mark_message(last_message(channels));

            let delivered = channels.iter().any(|c| c.active);

            let track = TrackTarget::Port { id: *port_id };

            let played =
                !delivered && (playbacks.plays_into(track) || playbacks.plays_events_into(track));

            let notes = channels.iter().any(|c| carries_events(c.format));

            // PipeWire clears an audio port's format after its last unlink.
            // Its generator must keep running even when visits fail format_matches.
            *active = delivered
                || played
                || (super::audio_channels(channels) != 0 && inserts.produces_audio(notes));

            if !*active {
                continue;
            }

            for c in channels.iter_mut().filter(|c| !c.active) {
                c.begin(duration);

                c.active = played;
            }

            let (trim_start, trim_end) = trim.ramp();
            let count = super::audio_channels(channels);

            for (channel, c) in channels.iter().take(count).enumerate() {
                analysis.feed_arriving(channel, &c.buffer);
            }

            for (channel, c) in channels.iter_mut().take(count).enumerate() {
                let (balance_start, balance_end) = balance.ramp(channel, count);
                let (sign_start, sign_end) = polarity.ramp(channel);

                let start = trim_start * balance_start * sign_start;
                let end = trim_end * balance_end * sign_end;

                if start == 1.0 && end == 1.0 {
                    continue;
                }

                math::scale_ramp(&mut c.buffer, start, end);
            }

            if let Some(c) = channels.iter().find(|c| carries_events(c.format)) {
                captures.capture_events(track, &c.events);
            }

            if let Some(c) = channels.iter_mut().find(|c| carries_events(c.format)) {
                playbacks.play_events(track, &mut c.events);
            }

            if let Some(channels) = channels.get_mut(..count) {
                captures.capture_channels(track, channels, duration, Insertion::PreFader);
                playbacks.play_channels(track, channels, Insertion::PreFader, 1.0);
            }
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
            let count = super::audio_channels(channels);

            if count > channels.len() {
                continue;
            }

            // The audio prefix is the block the chain works; the MIDI endpoint
            // sits behind it and is what a synthesizer in this chain plays. The
            // split keeps both reachable at once.
            let (channels, suffix) = channels.split_at_mut(count);
            let suffix: &[PortChannel] = suffix;

            if channels.is_empty() {
                continue;
            }

            let notes = match suffix.iter().find(|c| carries_events(c.format)) {
                Some(c) => Messages::new(&c.events),
                None => Messages::default(),
            };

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
                    .process(host, &mut blocks, notes, keys, taps, &ctx, bypass, spectrum);
            }

            captures.capture_channels(track, channels, duration, Insertion::PreFaderEffects);
            playbacks.play_channels(track, channels, Insertion::PreFaderEffects, 1.0);

            let (fader_start, fader_end) = dynamics.ramp();

            captures.capture_faded(
                track,
                channels,
                duration,
                Insertion::PostFader,
                fader_start,
                fader_end,
            );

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

                *post_ready = true;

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
                        notes,
                        keys,
                        taps,
                        &ctx,
                        bypass,
                        spectrum,
                    );
                }

                captures.capture_scratch(track, post, duration, Insertion::PostFaderEffects);

                for playback in playbacks.at(track, Insertion::PostFaderEffects) {
                    playback.inject_scratch(post, 1.0);
                }
            } else {
                captures.capture_faded(
                    track,
                    channels,
                    duration,
                    Insertion::PostFaderEffects,
                    fader_start,
                    fader_end,
                );
            }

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

        if !keys.is_empty() {
            keys.capture(inputs, duration);
        }

        if solo.cues() {
            let insertion = solo.insertion;

            for d in inputs.iter().filter(|d| d.active && d.dynamics.cued()) {
                let count = d.audio_channels();
                let (start, end) = d.source_ramp(insertion);

                for channel in 0..count {
                    let Some(block) = d.source_block(insertion, channel) else {
                        continue;
                    };

                    solo.feed(channel, count, block, start, end);
                }
            }
        }

        Ok(())
    }

    /// Re-establish which ports anything is keyed off.
    pub(crate) fn refresh_keys(&mut self) {
        let Processor {
            inputs,
            outputs,
            buses,
            keys,
            ..
        } = self;

        let wanted = inputs
            .iter()
            .map(|d| &d.inserts)
            .chain(outputs.iter().map(|d| &d.inserts))
            .chain(buses.iter().map(|b| &b.inserts))
            .flat_map(|inserts| inserts.key_sources());

        keys.want(wanted);
    }

    /// Re-establish which plugin outputs have to be rendered, and where each of
    /// them is delivered.
    pub(crate) fn refresh_taps(&mut self) {
        let Processor {
            inputs,
            outputs,
            buses,
            taps,
            plugin_out_views,
            ..
        } = self;

        let views = &*plugin_out_views;

        {
            let hosts = || {
                let inputs = inputs
                    .iter()
                    .map(|d| (ChainHost::Port { id: d.id }, &d.inserts));

                let outputs = outputs
                    .iter()
                    .map(|d| (ChainHost::Port { id: d.id }, &d.inserts));

                let buses = buses
                    .iter()
                    .map(|b| (ChainHost::Bus { id: b.id }, &b.inserts));

                inputs.chain(outputs).chain(buses)
            };

            let rendered = hosts().flat_map(|(host, inserts)| inserts.chain_outputs(host));
            let routes = hosts().flat_map(|(host, inserts)| inserts.tap_routes(host));

            let watched = hosts().flat_map(|(host, inserts)| {
                inserts.watched_outputs(host, move |id| {
                    views.values().any(|v| v.host == host && v.plugin_id == id)
                })
            });

            taps.want(rendered.chain(watched), routes);
        }

        // The same demand, said to the chains themselves: a plugin nobody is
        // looking at does not read its own ports.
        let looking = |host: ChainHost| {
            move |id: PluginId| views.values().any(|v| v.host == host && v.plugin_id == id)
        };

        // **A live plot is a narrower demand than its ports**: the routing
        // matrix draws an effect's ports without its plot, and only an open
        // plot is worth the plugin taking a reading for.
        let plotting = |host: ChainHost| {
            move |id: PluginId| {
                views
                    .values()
                    .any(|v| v.levels && v.host == host && v.plugin_id == id)
            }
        };

        // **And the chain itself is read on the same demand.** Nothing draws a
        // strip's chain end without drawing the effects standing in it -- the
        // routing matrix asks for both from the one band -- so the watch a
        // plugin's ports already answer to is the watch the chain's two ends
        // answer to as well, rather than a second one saying the same thing.
        let watched = |host: ChainHost| views.values().any(|v| v.host == host);

        for port in inputs.iter_mut() {
            let host = ChainHost::Port { id: port.id };
            port.inserts.set_metered(looking(host));
            port.inserts.set_plotted(plotting(host));
            port.inserts.set_chain_metered(watched(host));
        }

        for port in outputs.iter_mut() {
            let host = ChainHost::Port { id: port.id };
            port.inserts.set_metered(looking(host));
            port.inserts.set_plotted(plotting(host));
            port.inserts.set_chain_metered(watched(host));
        }

        for bus in buses.iter_mut() {
            let host = ChainHost::Bus { id: bus.id };
            bus.inserts.set_metered(looking(host));
            bus.inserts.set_plotted(plotting(host));
            bus.inserts.set_chain_metered(watched(host));
        }
    }

    /// Say which plugin one rendered view is reading the outputs of, and render
    /// them for as long as it is.
    pub(crate) fn set_plugin_out_view(&mut self, client_id: usize, view_id: u32, view: PluginView) {
        if self.plugin_out_views.insert((client_id, view_id), view) == Some(view) {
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

    /// Re-establish which output ports anything can reach, and what each
    /// channel carries. Both are questions about routes, chains and negotiated
    /// formats, so both are settled here rather than asked inside a cycle; see
    /// [`Carries`].
    ///
    /// **A channel carries audio only where something can actually produce it.**
    /// That is a route handing it samples, a lane or a recording pointed at it,
    /// or an enabled plugin in its own chain that makes audio out of nothing.
    /// So an empty audio bus carries nothing, which is the honest reading: there
    /// is no signal there to fade, trim or analyze.
    ///
    /// **A bus's messages are not masked the way its audio is.** The audio
    /// answer is masked by the bus's own layout, but nothing masks the event
    /// one, because the mixer is never told whether a bus is set up to take
    /// messages at all: `attach_bus` copies the [`Kind`] and leaves the MIDI
    /// flag on the desk. So a bus with MIDI support off claims events the moment
    /// something routes them in, merges them, and delivers them to every
    /// destination that has a message endpoint - the flag says the bus was not
    /// laid out for messages, not that it refuses them. The surface follows this
    /// answer rather than the flag for the one control that listens to messages:
    /// `StripTarget::watchable` reads the `events` written here, so the Watch
    /// MIDI row stands on any bus this pass says is carrying.
    ///
    /// A channel whose answer moved is written down so the surface can be told.
    /// Everything else a strip draws still comes from `Carries::configured`,
    /// which does not come and go as sources are patched. This is the only place
    /// that has routes, chains and formats all in view.
    pub(crate) fn refresh_feeds(&mut self) {
        let Processor {
            inputs,
            outputs,
            buses,
            taps,
            captures,
            playbacks,
            carries_changed,
            port_carries_changed,
            ..
        } = self;

        for input in inputs.iter_mut().filter(|d| d.id != ApiPortId::EMPTY) {
            let track = TrackTarget::Port { id: input.id };
            let mut carries = input.read_carries();
            carries.audio |= input.carries_audio() && playbacks.points_audio_at(track);
            carries.events |= input.carries_events() && playbacks.points_events_at(track);

            if input.carries != carries {
                input.carries = carries;
                port_carries_changed.retain(|&(id, _)| id != input.id);
                port_carries_changed.push((input.id, carries));
            }
        }

        for bus in buses.iter_mut() {
            let track = TrackTarget::Bus { id: bus.id };

            let mut audio = false;
            let mut events = false;

            for &slot in bus.input_slots.iter() {
                let Some(input) = inputs.get(slot) else {
                    continue;
                };

                audio |= input.carries.audio;
                events |= input.carries.events;
            }

            // A lane, a plugin tap or an armed recording reaches the mix
            // without being routed in, so a bus with nothing but a keyboard
            // sent to it still has an audio pass to run where one of those
            // names it.
            let fed_audio = playbacks.points_audio_at(track)
                || bus.take_player.is_some()
                || captures.records_audio(track)
                || taps.feeds_bus(bus.id);

            let fed_events = playbacks.points_events_at(track);

            let events = events || fed_events;

            // **A bus with no audio layout has no channels to sum into**, so
            // nothing sent to it can make it carry audio however wide the
            // source is - the same mask an output port puts on its own answer
            // below, and one a bus needed the moment it could be made with no
            // layout at all. Unmasked, the claim travelled: every port the bus
            // fed inherited it, and both ends published audio the desk had
            // already measured as silence.
            let carries = Carries {
                audio: bus.kind.channels() != 0
                    && (audio || fed_audio || bus.inserts.produces_audio(events)),
                events,
            };

            if bus.carries != carries {
                // Only on the fall, and only here: re-arming while it is
                // already running would keep a bus with a reverb on it mixed
                // for ever, which is the cost the gate in `mix_buses` exists
                // to avoid.
                if bus.carries.audio && !carries.audio {
                    bus.tail = bus.inserts.tail();
                }

                bus.carries = carries;
                carries_changed.retain(|&(id, _)| id != bus.id);
                carries_changed.push((bus.id, carries));
            }
        }

        for (slot, d) in outputs.iter_mut().enumerate() {
            let track = TrackTarget::Port { id: d.id };
            d.fed = playbacks.points_at(track)
                || d.take_player.is_some()
                || (d.audio_channels() != 0 && d.inserts.produces_audio(false));

            if d.id == ApiPortId::EMPTY {
                continue;
            }

            let capability = d.capabilities();
            let mut carries = Carries {
                audio: playbacks.points_audio_at(track)
                    || d.take_player.is_some()
                    || d.inserts.produces_audio(false),
                events: playbacks.points_events_at(track),
            };

            for bus in buses.iter().filter(|bus| bus.output_slots.contains(&slot)) {
                carries.audio |= bus.carries.audio;
                carries.events |= bus.carries.events;
            }

            for input in inputs
                .iter()
                .filter(|input| input.output_slots.contains(&slot))
            {
                carries.audio |= input.carries.audio;
                carries.events |= input.carries.events;
            }

            carries.audio |= taps.destinations().any(|port| port == d.id);
            carries.audio &= capability.audio;
            carries.events &= capability.events;

            if d.carries != carries {
                d.carries = carries;
                port_carries_changed.retain(|&(id, _)| id != d.id);
                port_carries_changed.push((d.id, carries));
            }
        }

        for bus in buses.iter() {
            for &slot in bus.output_slots.iter() {
                if let Some(d) = outputs.get_mut(slot) {
                    d.fed = true;
                }
            }
        }

        for input in inputs.iter() {
            for &slot in input.output_slots.iter() {
                if let Some(d) = outputs.get_mut(slot) {
                    d.fed = true;
                }
            }
        }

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

            if input.dynamics.is_muted() {
                continue;
            }

            let source_channels = input.audio_channels();

            for &slot in input.output_slots.iter() {
                let (Some(output), Some(direct)) = (outputs.get_mut(slot), input.outputs.get(slot))
                else {
                    continue;
                };

                if output.retiring || !output.ready {
                    continue;
                }

                let at = direct.insertion;
                let (start, end) = input.source_ramp(at);
                let output_channels = output.audio_channels();
                let delivery = direct.channels.resolve(source_channels, output_channels);

                for d in 0..output_channels {
                    let Some(out) = output.channels.get_mut(d) else {
                        continue;
                    };

                    if !out.active {
                        continue;
                    }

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
        // Deliver outside the ordinary event merge: a full buffer, an idle
        // bus, or a bypassed instrument must not postpone emergency stop.
        // Captures and external destinations still see only their own events.
        for bus in &mut self.buses {
            bus.inserts.panic();
            // Clear before the next merge so a newly struck note keeps the
            // release bookkeeping it acquires in that cycle.
            for link in &mut bus.inputs {
                link.notes.forget();
            }
            for notes in &mut bus.notes {
                notes.forget();
            }
            bus.sounding = false;
            bus.holding = false;
        }
        for output in &mut self.outputs {
            if !output.retiring && output.id != ApiPortId::EMPTY && output.capabilities().events {
                output.panic.arm(output.id);
            }
        }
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

    /// Say which buses the traffic window is listening to, the whole set at
    /// once and for the same reason [`Processor::set_ears`] takes one.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph merges a bus to listen to")
    )]
    pub(crate) fn watch_buses(&mut self, wanted: &[ApiBusId]) {
        self.watched_buses.clear();
        self.watched_buses.extend_from_slice(wanted);
    }

    /// **Hand over what each watched bus merged this cycle.**
    ///
    /// The buffer read here is the one [`Processor::merge_buses`] filled and
    /// nothing after it touches, so a watch costs the event pass nothing at
    /// all: no copy taken on the audio thread, no second ring, and no lock
    /// where a lock may not be taken. The audio pass is not involved, which is
    /// the point - what a bus carries is a MIDI propagation and is read off the
    /// step that does it.
    ///
    /// Every bus is emptied, watched or not, so that a turn of the loop with no
    /// cycle behind it reports nothing rather than reporting the last cycle
    /// again. What that drops is a message nobody read, which is the same
    /// bargain [`Processor::drain_ears`] strikes.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph merges a bus to listen to")
    )]
    pub(crate) fn drain_bus_traffic(&mut self, sink: &mut dyn FnMut(ApiBusId, &[u8])) {
        for bus in self.buses.iter_mut() {
            if self.watched_buses.contains(&bus.id) {
                for event in bus.events.iter() {
                    if event.kind != super::notes::MIDI_1_0 {
                        continue;
                    }

                    sink(bus.id, event.data);
                }
            }

            bus.events.begin();
        }
    }

    /// Queue one message for a feedback port, dropping it where there is
    /// nothing to say it on.
    #[cfg_attr(
        not(any(unix, test, feature = "bench")),
        allow(dead_code, reason = "only a graph has a port to speak on")
    )]
    pub(crate) fn tell(&mut self, port: ApiPortId, data: &[u8]) -> bool {
        let carries = self
            .outputs
            .iter()
            .find(|d| d.id == port)
            .and_then(|d| d.channels.iter().find(|c| carries_events(c.format)))
            .is_some_and(|c| carries_events(c.format));

        if !carries {
            return false;
        }

        let index = match self.told.iter().position(|(held, _)| *held == port) {
            Some(index) => index,
            None => {
                self.told.push((port, Events::default()));
                self.told.len() - 1
            }
        };

        self.told[index].1.push(super::ear::told(data))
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

        midi_pending.retain_mut(|(slot, port, notes)| {
            let Some(output) = outputs.get_mut(*slot).filter(|o| o.id == *port) else {
                // A removed transport is not a new port's debt.
                return false;
            };
            if !output.ready {
                return true;
            }
            let Some(out) = output
                .channels
                .iter_mut()
                .find(|c| carries_events(c.format))
            else {
                return true;
            };

            if out.active {
                notes.release(&mut out.events);
            }
            !notes.is_empty()
        });

        if core::mem::take(midi_panic) {
            for input in inputs.iter_mut() {
                for direct in input.outputs.iter_mut() {
                    direct.notes.forget();
                }
            }
        }

        for output in outputs.iter_mut() {
            let Some(out) = output
                .channels
                .iter_mut()
                .find(|c| carries_events(c.format))
            else {
                output.panic = Default::default();
                continue;
            };
            if output.ready && out.active {
                output.panic.flush(output.id, &mut out.events);
            }
        }

        for input in inputs.iter_mut() {
            if input.output_slots.is_empty() {
                continue;
            }

            let InputPort {
                channels,
                outputs: directs,
                dynamics,
                active,
                carries,
                ..
            } = input;

            let src = channels.iter().find(|c| carries_events(c.format));
            let carrying = *active && carries.events && src.is_some() && !dynamics.mute;

            for (slot, direct) in directs.iter_mut().enumerate() {
                if !direct.routed {
                    continue;
                }

                let Some(output) = outputs.get_mut(slot).filter(|output| !output.retiring) else {
                    continue;
                };

                let Some(out) = output
                    .channels
                    .iter_mut()
                    .find(|c| carries_events(c.format))
                else {
                    continue;
                };

                if !carries_events(out.format) {
                    continue;
                }

                if !output.ready || !out.active {
                    continue;
                }

                let delivering = direct.channels.resolve(1, 1).get(0, 0);

                if !carrying || !delivering {
                    if !direct.notes.is_empty() {
                        direct.notes.release(&mut out.events);
                    }

                    continue;
                }

                let Some(src) = src else {
                    continue;
                };

                direct.notes.flush(&mut out.events);
                for event in src.events.iter() {
                    if !direct.notes.forward(event, &mut out.events) {
                        continue;
                    }
                    out.event_peak = out.event_peak.max(event_velocity(event.kind, event.data));
                    out.event_last = out
                        .event_last
                        .followed_by(event_message(event.kind, event.data));
                }
            }
        }
    }

    /// A removed internal source finishes only notes that source contributed;
    /// other keyboards feeding the same strip keep their own held notes.
    pub(crate) fn release_input_notes(&mut self, id: ApiPortId, source: &Notes) {
        let Some((slot, input)) = self
            .inputs
            .iter_mut()
            .enumerate()
            .find(|(_, input)| input.id == id)
        else {
            return;
        };

        for (output, direct) in input.outputs.iter_mut().enumerate() {
            let notes = direct.notes.take(source);
            if !notes.is_empty() {
                self.midi_pending.push((output, direct.port, notes));
            }
        }

        for bus in &mut self.buses {
            let Some(link) = bus.inputs.get_mut(slot) else {
                continue;
            };
            let notes = link.notes.take(source);
            if !notes.is_empty() {
                bus.released.extend(notes);
                bus.sounding = true;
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

        for d in outputs.iter_mut() {
            d.ready = false;

            for c in d.channels.iter_mut() {
                c.active = false;
            }
        }

        let mut ports = bumpalo::collections::Vec::with_capacity_in(
            outputs.iter().map(|d| d.channels.len()).sum(),
            alloc,
        );

        transport.output_ports(&mut |port| ports.push(port));

        for port in ports.drain(..) {
            let Some((slot, channel)) = output_channels.get(port) else {
                continue;
            };

            let Some(d) = outputs
                .get_mut(slot)
                .and_then(|d| d.channels.get_mut(channel))
            else {
                continue;
            };

            let has_peers = transport.has_peers(port);

            if !format_matches(d.format, graph_rate) {
                if has_peers {
                    window.output_inactive += 1;
                }

                continue;
            }

            let (handle, capacity) = match transport.acquire(port, cycle) {
                Ok(acquired) => acquired,
                Err(Acquire::Busy) => {
                    if has_peers {
                        window.output_xruns += 1;
                    }

                    continue;
                }
                Err(Acquire::Unnegotiated) => {
                    if has_peers {
                        window.output_inactive += 1;
                    }

                    continue;
                }
            };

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

        for d in outputs.iter_mut() {
            d.ready =
                d.fed || (!d.retiring && d.dynamics.cued()) || d.channels.iter().any(|c| c.active);

            if let Some((_, queued)) = told.iter_mut().find(|(port, _)| *port == d.id) {
                if !d.retiring
                    && d.ready
                    && let Some(c) = d.channels.iter_mut().find(|c| carries_events(c.format))
                    && carries_events(c.format)
                {
                    for event in queued.iter() {
                        c.events.push(event);
                    }
                }

                window.output_events_dropped += u64::from(queued.take_dropped());

                queued.begin();
            }

            if !d.ready {
                continue;
            }

            for c in d.channels.iter_mut().filter(|c| !c.active) {
                c.begin(duration);

                c.active = true;
            }
        }

        Ok(())
    }

    /// Phase 3: sum every enabled route into the accumulator of the output port
    /// it feeds.
    ///
    /// **Only buses anything audio reaches**, which is a question about what is
    /// routed in rather than about what kind the bus was made as; see
    /// [`Carries`]. A bus carrying only messages is merged in `merge_buses` and
    /// costs this pass nothing.
    ///
    /// **Except while its chain still owes a tail.** What a bus carries and
    /// which buses this pass walks are the same value, and they part company
    /// the moment the last source is unrouted from a bus with a reverb or a
    /// delay on it: nothing reaches it any more, so its strip is right to grey,
    /// but its chain has seconds of audio left to hand its destinations. So the
    /// bus goes on being mixed for the length of that tail and then stops. See
    /// `BusData::tail`.
    pub(crate) fn mix_buses(&mut self, spectrum: &SpectrumConfig) {
        let duration = self.duration;

        let Processor {
            inputs,
            outputs,
            buses,
            bypass,
            solo,
            keys,
            taps,
            captures,
            playbacks,
            ..
        } = self;

        for bus in buses.iter_mut() {
            if !bus.carries.audio {
                // A bounded release can arrive after the tail armed by route
                // retirement has elapsed. Let that last batch reach the
                // instrument, and give its newly released voices their tail.
                if !bus.events.is_empty() {
                    bus.tail = bus.tail.max(bus.inserts.tail());
                }
                if bus.tail == 0 {
                    continue;
                }

                bus.tail = bus.tail.saturating_sub(duration);
            }

            bus.mix(
                inputs, outputs, duration, spectrum, bypass, solo, keys, taps, captures, playbacks,
            );
        }
    }

    /// Every bus anything event reaches: its sources merged into it.
    ///
    /// **Separate from `mix_buses` and separately timed.** A bus is walked here
    /// because messages are routed into it, not because of what kind it was
    /// made as, and a bus carrying a microphone and a keyboard side by side is
    /// walked by both passes over accumulators that never meet; see `Carries`.
    /// A bus nothing event reaches costs this pass nothing, unless it is still
    /// holding a note somebody has to be told to stop.
    ///
    /// **It runs before `mix_buses`, and that ordering is what a synthesizer
    /// stands on.** The merge is the block a note-driven plugin renders from,
    /// so it has to be settled before the audio pass consumes it - the event
    /// pass first and the audio pass second, each still doing its own work in
    /// its own shape.
    pub(crate) fn merge_bus_sources(&mut self) {
        let Processor {
            inputs,
            buses,
            captures,
            playbacks,
            ..
        } = self;

        for bus in buses.iter_mut() {
            if !bus.carries.events
                && !bus.sounding
                && !playbacks.plays_events_into(TrackTarget::Bus { id: bus.id })
            {
                // This accumulator has no carry. Leaving last cycle's offs
                // here would keep rearming the audio tail after debt is paid.
                bus.events.begin();
                bus.holding = false;
                continue;
            }

            bus.merge_sources(inputs, captures, playbacks);
        }
    }

    /// The other half of `merge_bus_sources`: this cycle's merge handed to
    /// every destination that carries messages. It keeps its place after the
    /// direct-out deliveries so that what an output port publishes is in the
    /// order it always was, whatever the audio pass did in between.
    pub(crate) fn deliver_bus_events(&mut self) {
        let Processor { outputs, buses, .. } = self;

        for bus in buses.iter_mut() {
            if !bus.carries.events && !bus.sounding && bus.events.is_empty() {
                continue;
            }

            bus.deliver_events(outputs);
        }
    }

    /// Every output slot the input at `input` is heard at, directly or through
    /// a bus, into `out`.
    pub(crate) fn reached_outputs(&self, input: usize, out: &mut Vec<usize>) {
        out.clear();

        let Some(port) = self.inputs.get(input) else {
            return;
        };
        let channels = port.audio_channels();

        // Sparse route lists also include MIDI-only routes. A route with no
        // audio channels must not contribute to an audio stream's latency.
        out.extend(port.output_slots.iter().copied().filter(|&slot| {
            self.outputs.get(slot).is_some_and(|output| {
                !port.outputs[slot]
                    .channels
                    .resolve(channels, output.audio_channels())
                    .is_empty(channels, output.audio_channels())
            })
        }));

        for bus in &self.buses {
            let bus_channels = bus.kind.channels();
            if bus.input_slots.contains(&input)
                && !bus.inputs[input]
                    .channels
                    .resolve(channels, bus_channels)
                    .is_empty(channels, bus_channels)
            {
                out.extend(bus.output_slots.iter().copied().filter(|&slot| {
                    self.outputs.get(slot).is_some_and(|output| {
                        !bus.outputs[slot]
                            .channels
                            .resolve(bus_channels, output.audio_channels())
                            .is_empty(bus_channels, output.audio_channels())
                    })
                }));
            }
        }

        out.sort_unstable();
        out.dedup();
    }

    /// Phase 4: run the output chains, apply the fader, meter, mute, and hand
    /// each acquired buffer back to PipeWire.
    ///
    /// **The output gain is applied here and not in `finish_output`**, because
    /// it trims what leaves for the device and nothing else. Every tap on the
    /// strip's own walk -- the meter, the analyzer, the solo cue, the recorder
    /// and the take players -- has already read the mix by this point, so they
    /// keep reading what was built rather than what the socket is fed. It is
    /// the last arithmetic before `publish`, whether what is published is this
    /// port's own mix or the listening mix substituted for it.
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
            keys,
            taps,
            captures,
            playbacks,
            ..
        } = self;

        let ctx = Ctx {
            rate: graph_rate as f32,
            frames: duration,
        };

        for d in outputs.iter_mut() {
            finish_output(
                d, &ctx, keys, taps, bypass, spectrum, solo, captures, playbacks, duration,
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

            let count = d.audio_channels();
            let trim = d.output_gain.ramp();
            let Some(c) = d.channels.get_mut(channel) else {
                continue;
            };

            let stalled = if carries_events(c.format) {
                if c.events.is_empty() {
                    window.output_events_dropped += u64::from(c.events.take_dropped());
                    transport.release(acquired);
                    continue;
                }

                let published = transport.publish_events(acquired, &c.events);
                c.events.commit(published.sent);

                if published.unsendable && !d.retiring {
                    c.events.drop_head();
                }

                window.output_events_dropped += u64::from(c.events.take_dropped());
                published.stalled
            } else if solo.cues() && !d.retiring && d.monitor {
                // Normal chains, captures and taps have all run exactly once.
                // Listening substitutes or sums into what leaves the device,
                // never the normal graph buffers or the MIDI beside this
                // channel -- and only on a port marked as a monitor. Every
                // other output keeps publishing its own mix, solo or not.
                let cue = solo.deliver(channel, count, &c.buffer, duration, trim);

                if !d.delay.is_active() {
                    transport.publish(acquired, cue)
                } else {
                    c.buffer.clear();
                    c.buffer.extend_from_slice(cue);
                    d.delay.apply(channel, &mut c.buffer, ctx.rate);
                    transport.publish(acquired, &c.buffer)
                }
            } else {
                let (start, end) = trim;

                if start != 1.0 || end != 1.0 {
                    math::scale_ramp(&mut c.buffer, start, end);
                }

                d.delay.apply(channel, &mut c.buffer, ctx.rate);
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
            d.inserts.publish();
        }

        for d in &self.outputs {
            d.analysis.publish();
            d.inserts.publish();
        }

        for bus in &self.buses {
            bus.analysis.publish();
            bus.inserts.publish();

            for link in bus.inputs.iter() {
                link.analysis.publish();
            }
        }
    }

    /// Publish any analyzed target whose filter bank has advanced by a hop.
    pub(crate) fn compute_spectra(&mut self, config: &SpectrumConfig) {
        let duration = self.duration;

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
        if !transport.start_cycle()? {
            return Ok(());
        }

        let _flush_denormals = FlushDenormals::new();

        let Some(clock) = transport.clock() else {
            self.window.cycles_skipped += 1;
            transport.end_cycle()?;
            return Ok(());
        };

        let duration = clock.duration;

        if duration > crate::MAX_BLOCK_FRAMES {
            self.window.cycles_skipped += 1;
            transport.end_cycle()?;
            return Ok(());
        }

        self.duration = duration;
        self.cycle = clock.cycle;
        self.graph_rate = clock.rate;

        let cycle_nanos = clock.nanos.unwrap_or(FALLBACK_CYCLE_NANOS);
        let spectrum_config = self.spectrum.config(self.graph_rate);

        self.advance_dynamics(cycle_nanos);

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
        time_it!(merge_bus_sources, self.merge_bus_sources());
        time_it!(mix_buses, self.mix_buses(&spectrum_config));
        time_it!(deliver_direct, self.deliver_direct());
        time_it!(deliver_direct_events, self.deliver_direct_events());
        time_it!(deliver_bus_events, self.deliver_bus_events());
        time_it!(deliver_taps, self.deliver_taps());
        time_it!(
            write_outputs,
            self.write_outputs(transport, &mut acquired, &spectrum_config)
        )?;

        time_it!(publish_meters, self.publish_meters());

        time_it!(compute_spectra, self.compute_spectra(&spectrum_config));

        self.window.track_overruns = self
            .window
            .track_overruns
            .saturating_add(self.captures.dropped());

        self.window.track_underruns = self
            .window
            .track_underruns
            .saturating_add(self.playbacks.starved());

        if self.transport.playing {
            self.position = self.position.saturating_add(duration as u64);
        }

        if let Some(tape) = &self.tape {
            tape.publish(self.position);
        }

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
            if self.timings.len() == TIMING_SAMPLES {
                self.timings.pop_front();
            }

            self.timings.push_back(timing);
        }

        Ok(())
    }
}
