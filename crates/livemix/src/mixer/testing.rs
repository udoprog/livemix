//! A vector-backed [`Transport`], and a rig that assembles the mixer state to
//! drive through it.
//!
//! This is the other half of the point of [`Transport`]: a whole cycle, from
//! reading inputs through mixing buses and running strips to publishing
//! outputs, can be run with no PipeWire graph, no realtime thread, and no
//! control plane. Tests assert on exact output samples; benchmarks measure
//! `process` itself.
//!
//! Nothing here needs to be allocation-free: it is not the realtime path.

use std::sync::Arc;

use anyhow::Result;
use std::collections::BTreeMap;

use api::{
    BusId as ApiBusId, ChainHost, ChannelMap, Insertion, Kind, MeterLevels, MidiDeviceId, PluginId,
    PluginKind, PluginTap, Polarity, PortId as ApiPortId, Sidechain, Signal, Value,
};

use crate::plugins::ConfigKey;
use crate::shared::{
    AtomicMeter, AtomicPolarity, AtomicSpectrum, AtomicState, AtomicValue, Plugin, State,
};

use super::{
    Acquire, Acquired, Analysis, Balance, BusData, BusId, Clock, Deliveries, Delivery, Dynamics,
    Event, EventSource, Events, Format, PortChannel, PortIndex, Processor, Scratch, Transport,
    entry,
};

/// `SPA_CONTROL_Midi`, which is what a rig feeds unless a test is specifically
/// about the kind. Spelled here rather than reached for from `protocol`, which
/// this file cannot name on every target.
const MIDI_CONTROL: u32 = 2;

/// What one source hands an input port for a cycle.
#[derive(Default)]
enum Feed {
    /// A block of samples.
    Block(Vec<f32>),
    /// A run of MIDI messages, each an offset into the cycle and its bytes.
    ///
    /// Owned here where the real transport lends its own buffer, because a rig
    /// has no buffer to lend: what a test writes has to outlive the call that
    /// hands it over.
    Events(Vec<(u32, u32, Vec<u8>)>),
    /// A source that did not hand over in time.
    #[default]
    Missed,
    /// A source that has nothing to hand over yet: still negotiating, never
    /// started, or handing over an empty block.
    Inactive,
}

/// Whether an output port can give up a buffer this cycle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// A buffer is free.
    Ready,
    /// Peers are not keeping up.
    Busy,
    /// Buffers have not been negotiated.
    Unnegotiated,
}

struct FakeOutput {
    capacity: usize,
    has_peers: bool,
    availability: Availability,
    /// How many peers to report as having missed the previous block.
    stalled: u32,
    /// The block most recently published here.
    published: Vec<f32>,
    /// The messages most recently published here, in the order they went out.
    published_events: Vec<(u32, Vec<u8>)>,
    /// How many messages this port will take in one cycle, which is what makes
    /// the carry testable: a real buffer is bounded in bytes by what was
    /// negotiated, and a rig has to be able to say "only this many fit".
    event_capacity: usize,
    /// How many times this port has been published to across all cycles.
    publishes: usize,
}

/// A [`Transport`] backed by plain vectors.
pub struct Fake {
    rate: u32,
    duration: usize,
    cycle: u32,
    /// Whether the node owns the coming cycle at all.
    triggered: bool,
    /// Per input transport-port, the sources feeding it this cycle.
    inputs: Vec<Vec<Feed>>,
    /// Ports the graph never visits at all.
    ///
    /// **Not the same as a port that is fed silence**, which is the distinction
    /// this exists to draw: a livemix input with no links is a port PipeWire
    /// never schedules, so the mixer is not called about it and the strip is
    /// never walked. Every rig port is delivered silence by default, so without
    /// this there is no way to write a test about the case that is not the
    /// default in a real graph.
    unplugged: Vec<bool>,
    outputs: Vec<FakeOutput>,
    /// Maps an [`Acquired`] handle back to the output port it came from.
    acquired: Vec<usize>,
    /// Whether a cycle reports how long it took.
    ///
    /// A [`Transport`] is allowed to say it cannot tell, and one that did left
    /// the mixer's window of cycle times empty — which used to suppress the
    /// whole published reading, health counters and all. See
    /// [`Transport::end_cycle`].
    timed: bool,
}

impl Fake {
    /// Replace what one source hands an input port next cycle.
    ///
    /// `source` lets a port be fed by more than one, which is what exercises
    /// the summing path.
    pub fn feed(&mut self, port: usize, source: usize, samples: &[f32]) {
        let feeds = entry(&mut self.inputs, port);
        let feed = entry(feeds, source);
        *feed = Feed::Block(samples.to_vec());
    }

    /// Replace the messages one source hands a MIDI input port next cycle.
    ///
    /// `source` lets a port be fed by more than one, which is what exercises the
    /// merge — the same argument [`Fake::feed`] makes about summing.
    /// Every message is raw MIDI, which covers everything a test here is about;
    /// what a *kind* does is exercised in `mixer::events`, where it is the only
    /// subject.
    pub fn feed_events(&mut self, port: usize, source: usize, events: &[(u32, &[u8])]) {
        let feeds = entry(&mut self.inputs, port);

        *entry(feeds, source) = Feed::Events(
            events
                .iter()
                .map(|&(offset, data)| (offset, MIDI_CONTROL, data.to_vec()))
                .collect(),
        );
    }

    /// Bound how many messages an output port will take in one cycle, so the
    /// carry can be exercised. Unbounded by default.
    pub fn set_event_capacity(&mut self, port: usize, capacity: usize) {
        entry(&mut self.outputs, port).event_capacity = capacity;
    }

    /// The messages most recently published to an output port, as offset and
    /// bytes: what a rig test is ever about. The kind is asserted where it is
    /// the subject, in `mixer::events`.
    pub fn published_events(&self, port: usize) -> &[(u32, Vec<u8>)] {
        self.outputs
            .get(port)
            .map(|o| o.published_events.as_slice())
            .unwrap_or_default()
    }

    /// Have one source miss its handover next cycle.
    pub fn miss(&mut self, port: usize, source: usize) {
        let feeds = entry(&mut self.inputs, port);
        *entry(feeds, source) = Feed::Missed;
    }

    /// Have one source take no part in the next cycle without having dropped
    /// anything: still negotiating, not started, or handing over an empty block.
    pub fn inactive(&mut self, port: usize, source: usize) {
        let feeds = entry(&mut self.inputs, port);
        *entry(feeds, source) = Feed::Inactive;
    }

    /// The block most recently published to an output port.
    pub fn published(&self, port: usize) -> &[f32] {
        self.outputs
            .get(port)
            .map(|o| o.published.as_slice())
            .unwrap_or_default()
    }

    /// How many times an output port has been published to.
    pub fn publishes(&self, port: usize) -> usize {
        self.outputs.get(port).map(|o| o.publishes).unwrap_or(0)
    }

    pub fn set_availability(&mut self, port: usize, availability: Availability) {
        if let Some(o) = self.outputs.get_mut(port) {
            o.availability = availability;
        }
    }

    /// Whether anything out in the graph is reading this port.
    pub fn set_peers(&mut self, port: usize, has_peers: bool) {
        if let Some(o) = self.outputs.get_mut(port) {
            o.has_peers = has_peers;
        }
    }

    pub fn set_stalled(&mut self, port: usize, stalled: u32) {
        if let Some(o) = self.outputs.get_mut(port) {
            o.stalled = stalled;
        }
    }

    /// Whether the node is handed the coming cycle at all.
    pub fn set_triggered(&mut self, triggered: bool) {
        self.triggered = triggered;
    }

    /// Whether a cycle can say how long it took.
    pub fn set_timed(&mut self, timed: bool) {
        self.timed = timed;
    }
}

impl Transport for Fake {
    fn clock(&self) -> Option<Clock> {
        Some(Clock {
            rate: self.rate,
            duration: self.duration,
            cycle: self.cycle,
            nanos: Some(
                (self.duration as u64)
                    .saturating_mul(1_000_000_000)
                    .checked_div(u64::from(self.rate))
                    .unwrap_or(0),
            ),
        })
    }

    fn start_cycle(&mut self) -> Result<bool> {
        Ok(self.triggered)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        self.acquired.clear();
        self.cycle = self.cycle.wrapping_add(1);
        Ok(self.timed.then_some(0))
    }

    fn inputs(
        &mut self,
        _: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        for (index, feeds) in self.inputs.iter().enumerate() {
            if self.unplugged.get(index).copied().unwrap_or(false) {
                continue;
            }

            let mut deliveries = FakeDeliveries {
                feeds: feeds.iter(),
                events: FakeEvents::default(),
                told: false,
            };

            visit(PortIndex::new(index as u32), &mut deliveries);
        }

        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for index in 0..self.outputs.len() {
            visit(PortIndex::new(index as u32));
        }
    }

    fn has_peers(&self, port: PortIndex) -> bool {
        self.outputs.get(port.index()).is_some_and(|o| o.has_peers)
    }

    fn acquire(&mut self, port: PortIndex, _: u32) -> Result<(Acquired, usize), Acquire> {
        let Some(out) = self.outputs.get(port.index()) else {
            return Err(Acquire::Unnegotiated);
        };

        match out.availability {
            Availability::Ready => {}
            Availability::Busy => return Err(Acquire::Busy),
            Availability::Unnegotiated => return Err(Acquire::Unnegotiated),
        }

        let handle = Acquired::new(self.acquired.len() as u32);
        let capacity = out.capacity;
        self.acquired.push(port.index());
        Ok((handle, capacity))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(&index) = self.acquired.get(acquired.index()) else {
            return 0;
        };

        let Some(out) = self.outputs.get_mut(index) else {
            return 0;
        };

        let len = out.capacity.min(samples.len());
        out.published.clear();
        out.published.extend_from_slice(&samples[..len]);
        out.publishes += 1;
        out.stalled
    }

    fn publish_events(&mut self, acquired: Acquired, events: &Events) -> (usize, u32) {
        let Some(&index) = self.acquired.get(acquired.index()) else {
            return (0, 0);
        };

        let Some(out) = self.outputs.get_mut(index) else {
            return (0, 0);
        };

        out.published_events.clear();

        // A whole number of messages off the front, which is what a real buffer
        // takes: there is no representation for half of one.
        for event in events.iter().take(out.event_capacity) {
            out.published_events
                .push((event.offset, event.data.to_vec()));
        }

        out.publishes += 1;
        (out.published_events.len(), out.stalled)
    }
}

struct FakeDeliveries<'a> {
    feeds: std::slice::Iter<'a, Feed>,
    /// The source currently being handed over, where it is a run of messages.
    events: FakeEvents<'a>,
    /// Whether the mixer said this port carries messages.
    ///
    /// **The rig does as it is told rather than knowing better**, and that is
    /// the whole point of the field. It used to hand over whichever kind the
    /// test had put in it, on the reasoning that it knew before the mixer said
    /// — which is true, and which meant every mixer test passed whether or not
    /// the code under test said anything at all. The one transport that has to
    /// be told (`PipeWireDeliveries`) was never told, for months, and no test
    /// could fail: `Delivery::Events` was never constructed outside this file
    /// and MIDI was silent on the whole graph backend.
    ///
    /// So the rig now models the transport it stands for. Take the call out of
    /// `Processor::process` and the tests that read messages go red, which is
    /// the property that was missing.
    told: bool,
}

impl Deliveries for FakeDeliveries<'_> {
    fn carries_events(&mut self, events: bool) {
        self.told = events;
    }

    fn next(&mut self) -> Option<Delivery<'_>> {
        Some(match self.feeds.next()? {
            Feed::Block(samples) => Delivery::Block(samples),
            // **It says what happened rather than reproducing the silence.**
            //
            // The faithful model would be `Delivery::Block`: an untold port in
            // the real transport reads its buffer as audio, and MIDI bytes read
            // as `f32` are whatever they happen to be. But a rig's job is to
            // make a fault legible, not to reproduce the confusion — handed
            // back silently, a forgotten call fails a test as *no events
            // arrived*, which is the exact sentence the real bug produced and
            // which took a day to get to the bottom of.
            //
            // So it names the fault instead. This is unreachable from any
            // correct caller: the mixer knows what every port carries from the
            // negotiated format, and saying so is one line at each of the two
            // places that read messages.
            Feed::Events(_) if !self.told => panic!(
                "the rig was fed messages for a port the mixer never called \
                 `Deliveries::carries_events(true)` for. The real transport \
                 reads such a port as samples, so the messages would be \
                 silently discarded; see `Processor::process`, which must say \
                 what a port carries before pulling from it."
            ),
            Feed::Events(events) => {
                self.events = FakeEvents {
                    events: events.iter(),
                };

                // Borrowed out of the struct rather than built here, because the
                // mixer is handed a `&mut dyn` that has to outlive this call.
                Delivery::Events(&mut self.events)
            }
            Feed::Missed => Delivery::Missed,
            Feed::Inactive => Delivery::Inactive,
        })
    }
}

/// One source's messages, as the rig lends them.
#[derive(Default)]
struct FakeEvents<'a> {
    events: std::slice::Iter<'a, (u32, u32, Vec<u8>)>,
}

impl EventSource for FakeEvents<'_> {
    fn drain(&mut self, sink: &mut dyn FnMut(Event<'_>)) {
        for (offset, kind, data) in self.events.by_ref() {
            sink(Event {
                offset: *offset,
                kind: *kind,
                data,
            });
        }
    }
}

/// Which target a control call refers to.
#[derive(Clone, Copy)]
pub enum Target {
    Input(usize),
    Bus(usize),
    Output(usize),
}

/// The shared cells a target was attached to, so a test can move its controls
/// and read its meter the same way the UI does.
struct Controls {
    slot: usize,
    channels: usize,
    state: Arc<AtomicState>,
    trim: Arc<AtomicValue>,
    /// Only an input port ever attaches this; it is held for every target so
    /// that one struct describes them all.
    polarity: Arc<AtomicPolarity>,
    balance: Arc<AtomicValue>,
    meter: Arc<AtomicMeter>,
    spectra: [Arc<AtomicSpectrum>; Insertion::TAPS],
}

/// A mixer wired up against a [`Fake`] transport.
pub struct Rig {
    pub(crate) mixer: Processor,
    pub(crate) transport: Fake,
    alloc: bumpalo::Bump,
    inputs: Vec<Controls>,
    buses: Vec<Controls>,
    outputs: Vec<Controls>,
    builtins: Vec<(Target, Insertion, PluginKind, PluginId, f32)>,
    /// The last plugin attached after the rig was built, whole, so that engaging
    /// or bypassing it restates it rather than reducing it to one field.
    attached: Attached,
    /// How many tracks the rig has handed out, so each gets its own identifier.
    tracks: usize,
    /// The tracks the rig is recording, held whole so that adding one restates
    /// the set rather than replacing it — which is what the control plane does,
    /// and what keeps the rings already claimed.
    captures: Vec<TestCapture>,
    playbacks: Vec<TestPlayback>,
    /// Where each control surface's ear was given a transport index, so a test
    /// can feed the port livemix is listening on without knowing how indices
    /// are handed out.
    ears: Vec<(MidiDeviceId, usize)>,
    /// The same for the ports livemix speaks on, for a surface with motors.
    mouths: Vec<(MidiDeviceId, usize)>,
}

/// One recording track the rig has armed, as `want` needs it restated.
///
/// The ring is an `Option` for the reason the real one is: it is claimed once,
/// and a restatement after that carries `None` because the mixer already has it.
type TestCapture = (
    api::TrackId,
    api::TrackTarget,
    Insertion,
    Arc<crate::shared::AtomicTrack>,
    Option<crate::tracks::Producer>,
);

/// One track the rig is playing back, likewise.
type TestPlayback = (
    api::TrackId,
    api::TrackTarget,
    Insertion,
    usize,
    Arc<crate::shared::AtomicTrack>,
    Option<crate::tracks::Consumer>,
    Arc<std::sync::atomic::AtomicU64>,
);

/// Everything the rig needs to restate a plugin it attached itself.
type Attached = Option<(
    Target,
    PluginKind,
    BTreeMap<ConfigKey, Value>,
    Sidechain,
    u8,
    Vec<PluginTap>,
)>;

impl Rig {
    pub fn builder() -> Builder {
        Builder {
            rate: 48_000,
            duration: 128,
            inputs: Vec::new(),
            outputs: Vec::new(),
            midi_inputs: std::collections::HashSet::new(),
            midi_outputs: std::collections::HashSet::new(),
            surfaces: Vec::new(),
            motorised: Vec::new(),
            buses: Vec::new(),
            midi_buses: std::collections::HashSet::new(),
            routes: Vec::new(),
            sends: Vec::new(),
            directs: Vec::new(),
            analyzed: Vec::new(),
            plugins: Vec::new(),
            active: Vec::new(),
            builtins: Vec::new(),
        }
    }

    /// Run one cycle.
    pub fn cycle(&mut self) -> Result<()> {
        self.alloc.reset();
        self.mixer.process(&self.alloc, &mut self.transport)
    }

    /// What a track on `target` taps and injects at, as [`TrackTarget`] names
    /// it.
    fn track_target(&self, target: Target) -> api::TrackTarget {
        match target {
            Target::Input(i) => api::TrackTarget::Port {
                id: self.mixer.inputs[self.inputs[i].slot].id,
            },
            Target::Output(i) => api::TrackTarget::Port {
                id: self.mixer.outputs[self.outputs[i].slot].id,
            },
            Target::Bus(i) => api::TrackTarget::Bus {
                id: self.mixer.buses[self.buses[i].slot].id,
            },
        }
    }

    /// Arm a recording track on `target`, tapping at `at`.
    ///
    /// Answers the disk side's end of its ring, which is what the writer would
    /// hold: a test reads it to see what the cycle captured. Both arms are set,
    /// because both have to be for anything to be captured at all.
    pub fn record(&mut self, target: Target, at: Insertion) -> crate::tracks::Consumer {
        let track = self.track_target(target);
        let channels = self.controls(target).channels;
        let id = api::TrackId::new(self.tracks as u64 + 1);
        self.tracks += 1;

        let (tx, rx) =
            crate::tracks::Ring::with_seconds(48_000, channels, crate::tracks::RING_SECONDS);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: true,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.captures.push((id, track, at, control, Some(tx)));
        self.restate_tracks();
        rx
    }

    /// Play a recording track back into `target` at `at`.
    ///
    /// Answers the disk side's end, which a test writes into to stand in for
    /// audio read off a file.
    pub fn play(&mut self, target: Target, at: Insertion) -> crate::tracks::Producer {
        let track = self.track_target(target);
        let channels = self.controls(target).channels;
        let id = api::TrackId::new(self.tracks as u64 + 1);
        self.tracks += 1;

        let (tx, rx) =
            crate::tracks::Ring::with_seconds(48_000, channels, crate::tracks::RING_SECONDS);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: false,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.playbacks.push((
            id,
            track,
            at,
            channels,
            control,
            Some(rx),
            // The rig drives the arrangement by hand where a test needs to; see
            // `Rig::rearrange`.
            Arc::new(std::sync::atomic::AtomicU64::new(0)),
        ));

        self.restate_tracks();
        tx
    }

    /// Silence one of the lanes being played back, or solo it.
    ///
    /// Written straight into the lock-free cell, which is exactly what the
    /// control plane does: a lane's switches are knob-rate, so nothing is
    /// restated and the audio thread simply reads the new value on its next
    /// poll. `lane` counts the calls to [`Rig::play`], in order.
    pub fn lane_state(&self, lane: usize, muted: bool, soloed: bool) {
        let Some(playback) = self.playbacks.get(lane) else {
            return;
        };

        let mut state = playback.4.load();
        state.muted = muted;
        state.soloed = soloed;
        playback.4.store(state);
    }

    /// Hand the mixer the tracks the rig has been given, as the control plane
    /// does.
    fn restate_tracks(&mut self) {
        let captures = self.captures.iter_mut().map(|c| super::WantedCapture {
            id: c.0,
            target: c.1,
            insertion: c.2,
            channels: ChannelMap::AUTO,
            control: c.3.clone(),
            ring: c.4.take(),
        });

        self.mixer.captures.want(captures.collect::<Vec<_>>());

        let playbacks = self.playbacks.iter_mut().map(|p| super::WantedPlayback {
            id: p.0,
            target: p.1,
            insertion: p.2,
            channels: ChannelMap::AUTO,
            control: p.4.clone(),
            arrangement: p.6.clone(),
            width: p.3,
            ring: p.5.take(),
        });

        self.mixer.playbacks.want(playbacks.collect::<Vec<_>>());

        // A lane is one of the three things that can reach an output port, so
        // restating the lanes restates that too, exactly as the control plane
        // does after `refresh_tracks`.
        self.mixer.refresh_feeds();
    }

    /// Roll the tape, and say whether it is recording.
    ///
    /// A rig has no shared transport behind it, so this writes what one would
    /// have been polled into — which is all the cycle reads.
    pub fn set_transport(&mut self, playing: bool, recording: bool) {
        self.mixer.transport = crate::shared::Running { playing, recording };
    }

    /// Say that the playhead has been moved.
    ///
    /// Only the *generation* — what a seek is, as far as the audio thread is
    /// concerned. Where it went is the disk side's business, and a rig has no
    /// disk side.
    pub fn seek(&mut self) {
        self.mixer.generation = self.mixer.generation.wrapping_add(1);
    }

    fn controls(&self, target: Target) -> &Controls {
        match target {
            Target::Input(i) => &self.inputs[i],
            Target::Bus(i) => &self.buses[i],
            Target::Output(i) => &self.outputs[i],
        }
    }

    /// Engage or bypass a builtin, as the control plane does when the toggle is
    /// flipped in the UI: the chain is rebuilt with the same plugin identity, so
    /// the slot keeps its state.
    pub fn set_builtin_enabled(&mut self, index: usize, enabled: bool) {
        let (target, insertion, kind, id, makeup_db) = self.builtins[index];
        let mut settings = BTreeMap::new();

        // Everything but the toggle stays as it was: the control plane rebuilds
        // a chain from the whole stored plugin, not from one field of it.
        if makeup_db != 0.0 {
            settings.insert(
                "makeup".parse::<ConfigKey>().expect("descriptor key"),
                Value::f64(makeup_db as f64),
            );
        }

        let chain = [Plugin::from_state(
            id,
            kind,
            insertion,
            0,
            enabled,
            settings,
            Sidechain::NONE,
            dsp::OUTPUT_MAIN as u8,
            true,
            Vec::new(),
        )];

        let inserts = match target {
            Target::Input(i) => &mut self.mixer.inputs[self.inputs[i].slot].inserts,
            Target::Bus(i) => &mut self.mixer.buses[i].inserts,
            Target::Output(i) => &mut self.mixer.outputs[self.outputs[i].slot].inserts,
        };

        inserts.attach(&chain);
    }

    /// Attach one builtin to a target with its detector keyed off an input port,
    /// tapped at `insertion`.
    ///
    /// Does what the control plane does: the chain carries the link, and the set
    /// of links worth resolving is re-established from every chain there is.
    pub fn key_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        source: usize,
        insertion: Insertion,
    ) {
        let source = self.mixer.inputs[self.inputs[source].slot].id;
        let link = Sidechain::new(source, insertion, ChannelMap::AUTO);

        self.attach_builtin(target, kind, settings, link);
    }

    /// Attach one builtin to a target with nothing keying it, so its detector
    /// reads its own input.
    pub fn attach_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        sidechain: Sidechain,
    ) {
        self.attach_routed_builtin(
            target,
            kind,
            settings,
            sidechain,
            dsp::OUTPUT_MAIN as u8,
            Vec::new(),
            true,
            true,
        );
    }

    /// Attach one builtin with its chain pointed at `output`, and each of
    /// `taps` (an output and the rig output port it is delivered to)
    /// delivering.
    ///
    /// Does what the control plane does: the chain carries the routing, and the
    /// set of outputs worth rendering is re-established from every chain there
    /// is.
    pub fn tap_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        output: u8,
        taps: impl IntoIterator<Item = (u8, usize, ChannelMap)>,
    ) {
        let taps = taps
            .into_iter()
            .map(|(from, to, channels)| {
                let port = self.mixer.outputs[self.outputs[to].slot].id;
                PluginTap::new(from, port, channels)
            })
            .collect();

        self.attach_routed_builtin(
            target,
            kind,
            settings,
            Sidechain::NONE,
            output,
            taps,
            true,
            true,
        );
    }

    /// The same, with the chain **not** carrying on with what the plugin
    /// produced: it runs, its taps deliver, and the strip goes on with what it
    /// was carrying. See [`api::SetPluginInChainRequest`].
    pub fn tap_builtin_out_of_chain(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        output: u8,
        taps: impl IntoIterator<Item = (u8, usize, ChannelMap)>,
    ) {
        let taps = taps
            .into_iter()
            .map(|(from, to, channels)| {
                let port = self.mixer.outputs[self.outputs[to].slot].id;
                PluginTap::new(from, port, channels)
            })
            .collect();

        self.attach_routed_builtin(
            target,
            kind,
            settings,
            Sidechain::NONE,
            output,
            taps,
            true,
            false,
        );
    }

    /// Engage or bypass whatever [`Rig::tap_builtin`] or [`Rig::attach_builtin`]
    /// last attached, exactly as the control plane does: the chain is rebuilt
    /// from the same stored plugin with one field changed, so the slot keeps its
    /// identity and its state.
    pub fn set_attached_builtin_enabled(&mut self, enabled: bool) {
        let Some((target, kind, settings, sidechain, output, taps)) = self.attached.clone() else {
            panic!("nothing has been attached to engage or bypass");
        };

        self.attach_routed_builtin(
            target, kind, settings, sidechain, output, taps, enabled, true,
        );
    }

    /// Watch or stop watching the attached plugin's outputs, exactly as a
    /// rendered view drawing their meters does
    /// ([`api::SetPluginOutViewRequest`]): watched outputs are rendered whether
    /// or not anything is routed from them, for as long as the watch stands.
    pub fn watch_attached_outputs(&mut self, watching: bool) {
        let Some((target, ..)) = self.attached.clone() else {
            panic!("nothing has been attached to watch");
        };

        let host = match target {
            Target::Input(i) => ChainHost::Port {
                id: self.mixer.inputs[self.inputs[i].slot].id,
            },
            Target::Bus(i) => ChainHost::Bus {
                id: self.mixer.buses[self.buses[i].slot].id,
            },
            Target::Output(i) => ChainHost::Port {
                id: self.mixer.outputs[self.outputs[i].slot].id,
            },
        };

        if watching {
            self.mixer
                .set_plugin_out_view(0, 0, host, PluginId::new(9_000));
        } else {
            self.mixer.remove_plugin_out_view(0, 0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn attach_routed_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        sidechain: Sidechain,
        output: u8,
        taps: Vec<PluginTap>,
        enabled: bool,
        in_chain: bool,
    ) {
        // Kept so that engaging or bypassing it later restates the whole plugin,
        // which is what the control plane does and what keeps a slot's identity.
        self.attached = Some((
            target,
            kind,
            settings.clone(),
            sidechain,
            output,
            taps.clone(),
        ));

        let chain = [Plugin::from_state(
            PluginId::new(9_000),
            kind,
            Insertion::PreFader,
            0,
            enabled,
            settings,
            sidechain,
            output,
            in_chain,
            taps,
        )];

        let inserts = match target {
            Target::Input(i) => &mut self.mixer.inputs[self.inputs[i].slot].inserts,
            Target::Bus(i) => &mut self.mixer.buses[i].inserts,
            Target::Output(i) => &mut self.mixer.outputs[self.outputs[i].slot].inserts,
        };

        inserts.attach(&chain);
        self.mixer.refresh_sidechains();
        self.mixer.refresh_taps();
        self.mixer.refresh_feeds();
    }

    /// Ask for this target to be analysed at `insertion`, as a rendered view
    /// does when it names a point of its own.
    pub fn request_tap(&mut self, target: Target, insertion: Insertion) {
        let mut wanted = [false; Insertion::TAPS];
        wanted[insertion.tap_index()] = true;

        self.analysis_of(target).set_taps(wanted);
    }

    /// The magnitudes one point of a target published, as the UI would read
    /// them.
    pub fn spectrum_at(&self, target: Target, insertion: Insertion) -> (Vec<f32>, usize, usize) {
        let mut out = Vec::new();
        let cell = &self.controls(target).spectra[insertion.tap_index()];
        let (channels, bands, _) = cell.extend_into(&mut out);
        (out, channels, bands)
    }

    fn analysis_of(&mut self, target: Target) -> &mut Analysis {
        match target {
            Target::Input(i) => &mut self.mixer.inputs[self.inputs[i].slot].analysis,
            Target::Bus(i) => &mut self.mixer.buses[i].analysis,
            Target::Output(i) => &mut self.mixer.outputs[self.outputs[i].slot].analysis,
        }
    }

    pub fn set_gain(&mut self, target: Target, gain: f32) {
        let c = self.controls(target);
        c.state.store(State {
            gain,
            ..State::default()
        });
    }

    /// Store a target's whole control state at once.
    ///
    /// The helpers below each clear the switch they are not about, which is
    /// convenient until a test needs two of them at the same time, muted *and*
    /// soloed being exactly the case the cue exists for.
    pub fn set_state(&mut self, target: Target, state: State) {
        self.controls(target).state.store(state);
    }

    pub fn set_mute(&mut self, target: Target, gain: f32, mute: bool) {
        let c = self.controls(target);
        c.state.store(State {
            gain,
            mute,
            ..State::default()
        });
    }

    pub fn set_solo(&mut self, target: Target, gain: f32, solo: bool) {
        let c = self.controls(target);
        c.state.store(State {
            gain,
            solo,
            ..State::default()
        });
    }

    /// Reassign which of an input's channels feed a direct out, which is what
    /// the routing matrix does to one.
    ///
    /// **Unticking a route is an empty map and not a removed row**, which is the
    /// thing about it worth having a helper for: the row stays, `routed` stays
    /// true, and what changes is that nothing is assigned. A cycle asking only
    /// whether the row is there would go on delivering down it.
    pub fn set_direct_channels(&mut self, input: usize, output: usize, channels: ChannelMap) {
        // The same three the builder resolves them from, so a test that says
        // `direct(0, 0)` and then reassigns `(0, 0)` is talking about one route.
        let from = self.inputs[input].slot;
        let slot = self.outputs[output].slot;
        let port = ApiPortId::new(output as u64 + 1);

        attach_direct(&mut self.mixer, from, slot, port, channels);
    }

    /// Exempt a strip from an in-place solo, and put it in the cue whenever
    /// anything is soloed.
    pub fn set_solo_safe(&mut self, target: Target, gain: f32, solo_safe: bool) {
        let c = self.controls(target);
        c.state.store(State {
            gain,
            solo_safe,
            ..State::default()
        });
    }

    /// Solo one source feeding a bus, which has no [`Target`] of its own: it is
    /// addressed by the bus it feeds and the slot it arrives on.
    pub fn set_send_solo(&mut self, bus: usize, input: usize, gain: f32, solo: bool) {
        self.set_send_state(
            bus,
            input,
            State {
                gain,
                solo,
                ..State::default()
            },
        );
    }

    /// Store a send's whole control state at once. See [`Rig::set_state`].
    pub fn set_send_state(&mut self, bus: usize, input: usize, state: State) {
        let slot = self.inputs[input].slot;

        if let Some(link) = self
            .mixer
            .buses
            .get_mut(bus)
            .and_then(|b| b.inputs.get_mut(slot))
            && let Some(control) = &link.dynamics.control
        {
            control.store(state);
        }
    }

    /// Make an output port a monitor, or stop it being one. The control plane's
    /// job in the real backend; here it is set directly, as every other
    /// non-knob property of a port is.
    pub fn set_monitor(&mut self, output: usize, monitor: bool) {
        let slot = self.outputs[output].slot;

        if let Some(d) = self.mixer.outputs.get_mut(slot) {
            d.monitor = monitor;
        }
    }

    /// Where a soloed strip is tapped.
    pub fn set_solo_insertion(&mut self, insertion: Insertion) {
        self.mixer.solo.insertion = insertion;
    }

    /// Whether the cue is heard through a mute, as `SoloConfig` sets globally.
    pub fn set_solo_ignores_mute(&mut self, ignores_mute: bool) {
        self.mixer.solo.ignores_mute = ignores_mute;
    }

    /// What a solo does: hand the cue to the monitors, or move the mix.
    ///
    /// Already resolved, exactly as the audio thread finds it: the backend
    /// settles [`api::SoloMode::Auto`] against whether anything is a monitor
    /// before the process path ever sees it, so there is nothing here for a
    /// test to resolve either.
    pub fn set_solo_routing(&mut self, routing: api::SoloRouting) {
        self.mixer.solo.routing = routing;
    }

    /// How far the material that was not soloed drops, as a linear gain. Zero,
    /// which is what a bare solo has always done, is the default.
    pub fn set_solo_dim(&mut self, dim: f32) {
        self.mixer.solo.dim = dim;
    }

    /// The linear gain the cue is handed to a monitor at.
    pub fn set_solo_level(&mut self, level: f32) {
        self.mixer.solo.level = level;
    }

    /// Put a strip under a DCA, returning the cell that moves it.
    ///
    /// The backend rebuilds a strip's whole list on any membership change, so
    /// this does the same: it hands over the list rather than appending to it.
    /// Takes the whole [`State`] rather than a parameter per switch: a DCA now
    /// carries four of them, and four positional booleans is three ways to pass
    /// the wrong one.
    pub fn attach_dca(&mut self, targets: &[Target], state: State) -> Arc<AtomicState> {
        let dca = AtomicState::shared(state);

        for &target in targets {
            let dynamics = match target {
                Target::Input(i) => &mut self.mixer.inputs[self.inputs[i].slot].dynamics,
                Target::Bus(i) => &mut self.mixer.buses[i].dynamics,
                Target::Output(i) => &mut self.mixer.outputs[self.outputs[i].slot].dynamics,
            };

            let mut dcas = dynamics.dcas.clone();
            dcas.push(dca.clone());
            dynamics.set_dcas(&dcas);
        }

        dca
    }

    pub fn set_trim(&mut self, target: Target, trim: f32) {
        self.controls(target).trim.store(trim);
    }

    /// Invert or restore one channel of a target, as the polarity buttons on a
    /// strip do.
    pub fn set_polarity(&mut self, target: Target, channel: usize, inverted: bool) {
        let cell = &self.controls(target).polarity;
        cell.store(cell.load().with(channel, inverted));
    }

    pub fn set_balance(&mut self, target: Target, balance: f32) {
        self.controls(target).balance.store(balance);
    }

    pub fn meter(&self, target: Target) -> MeterLevels {
        self.controls(target).meter.load()
    }

    /// What one of the attached plugin's outputs last published, which is what
    /// the routing matrix draws beside that output's name.
    ///
    /// Only what is *rendered*: an output nothing carries on with and nothing
    /// taps is not computed at all, and reads the silence it is producing.
    pub fn plugin_meter(&self, output: u8) -> MeterLevels {
        let Some((target, ..)) = self.attached.as_ref() else {
            panic!("nothing has been attached to meter");
        };

        let inserts = match target {
            Target::Input(i) => &self.mixer.inputs[self.inputs[*i].slot].inserts,
            Target::Bus(i) => &self.mixer.buses[self.buses[*i].slot].inserts,
            Target::Output(i) => &self.mixer.outputs[self.outputs[*i].slot].inserts,
        };

        inserts.pre.plugin_meter(output)
    }

    /// The spectrum this target last published, as magnitudes per band, along
    /// with how many channels and bands it covers.
    pub fn spectrum(&self, target: Target) -> (Vec<f32>, usize, usize) {
        let mut out = Vec::new();
        // The rig attaches every target with its meter at the default point, so
        // that is the tap its own analyzer publishes to.
        let cell = &self.controls(target).spectra[Insertion::PostFaderEffects.tap_index()];
        let (channels, bands, _) = cell.extend_into(&mut out);
        (out, channels, bands)
    }

    /// The transport port index an input port's channel sits at, which is what
    /// [`Fake::feed`] is keyed on.
    pub fn input_port(&self, index: usize, channel: usize) -> usize {
        self.inputs[index].slot + channel.min(self.inputs[index].channels - 1)
    }

    /// The transport port index an output port's channel sits at.
    pub fn output_port(&self, index: usize, channel: usize) -> usize {
        self.outputs[index].slot + channel.min(self.outputs[index].channels - 1)
    }

    /// Feed every channel of an input port the same block.
    /// Take a port out of the graph, as a livemix port with no links is.
    ///
    /// It stops being *visited* rather than being fed silence; see
    /// `FakeTransport::unplugged` for why those are different questions.
    pub fn unplug(&mut self, index: usize) {
        let channels = self.inputs[index].channels;
        let slot = self.inputs[index].slot;

        for channel in 0..channels {
            let port = slot + channel;

            if self.transport.unplugged.len() <= port {
                self.transport.unplugged.resize(port + 1, false);
            }

            self.transport.unplugged[port] = true;
        }
    }

    /// Take an output port out of the graph, as a livemix output with no links
    /// is: nobody reads it, so no buffers were ever negotiated for it.
    ///
    /// The output-side counterpart of [`Rig::unplug`], and it says the same
    /// thing from the other end. What it must *not* do is stop the port being
    /// mixed into; see [`super::Processor::refresh_feeds`].
    pub fn unlink(&mut self, index: usize) {
        for channel in 0..self.outputs[index].channels {
            let port = self.output_port(index, channel);
            self.transport
                .set_availability(port, Availability::Unnegotiated);
            self.transport.set_peers(port, false);
        }
    }

    pub fn feed(&mut self, index: usize, samples: &[f32]) {
        for channel in 0..self.inputs[index].channels {
            let port = self.input_port(index, channel);
            self.transport.feed(port, 0, samples);
        }
    }

    /// The block last published for one channel of an output port.
    pub fn published(&self, index: usize, channel: usize) -> &[f32] {
        self.transport.published(self.output_port(index, channel))
    }

    /// The transport port one surface's mouth was given, so a test can read what
    /// livemix said on it.
    pub fn mouth(&self, device: MidiDeviceId) -> usize {
        self.mouths
            .iter()
            .find(|&&(d, _)| d == device)
            .map(|&(_, index)| index)
            .expect("no mouth for that device")
    }

    /// The transport port one control surface's ear was given, so a test can
    /// feed the port livemix is listening on.
    pub fn ear(&self, device: MidiDeviceId) -> usize {
        self.ears
            .iter()
            .find(|&&(d, _)| d == device)
            .map(|&(_, index)| index)
            .expect("no ear for that device")
    }

    /// Stop listening to one control surface, as taking its Surface role away
    /// does.
    pub fn remove_surface(&mut self, device: MidiDeviceId) {
        self.mixer.remove_ear(device);
        self.ears.retain(|&(d, _)| d != device);
    }

    /// Stop telling one surface where its controls are, as switching its motors
    /// off does.
    pub fn remove_motors(&mut self, device: MidiDeviceId) {
        self.mixer.remove_mouth(device);
        self.mouths.retain(|&(d, _)| d != device);
    }

    /// Everything every ear heard, as the pass between cycles takes it.
    pub fn heard(&mut self) -> Vec<(MidiDeviceId, Vec<u8>)> {
        let mut out = Vec::new();
        self.mixer
            .drain_ears(&mut |device, data| out.push((device, data.to_vec())));
        out
    }

    /// Whether an output port took part in the last cycle: mixed into, metered,
    /// and its chains run.
    ///
    /// Deliberately not the same question as whether anything was published to
    /// it; see [`super::OutputPort::ready`].
    pub fn walked(&self, index: usize) -> bool {
        self.mixer.outputs[self.outputs[index].slot].ready
    }
}

/// Describes a topology to build a [`Rig`] from.
pub struct Builder {
    rate: u32,
    duration: usize,
    inputs: Vec<Kind>,
    outputs: Vec<Kind>,
    /// Which of the ports above carry a sequence rather than samples, by index.
    ///
    /// Beside the layouts rather than folded into them, because a signal and a
    /// layout are two different facts about a port and only one of them is a
    /// `Kind`; see `api::Signal`.
    midi_inputs: std::collections::HashSet<usize>,
    midi_outputs: std::collections::HashSet<usize>,
    /// Control surfaces livemix is listening to. Not ports of the desk: see
    /// [`super::Ear`].
    surfaces: Vec<MidiDeviceId>,
    /// Those of them livemix also *tells* where the controls are.
    motorised: Vec<MidiDeviceId>,
    buses: Vec<Kind>,
    midi_buses: std::collections::HashSet<usize>,
    routes: Vec<(usize, usize, ChannelMap, Insertion)>,
    sends: Vec<(usize, usize, ChannelMap)>,
    /// Direct outs: an input straight to an output, no bus in between.
    directs: Vec<(usize, usize, ChannelMap)>,
    analyzed: Vec<Target>,
    plugins: Vec<(Target, Insertion)>,
    active: Vec<(Target, Insertion, usize)>,
    builtins: Vec<(Target, Insertion, PluginKind, f32)>,
}

impl Builder {
    pub fn rate(mut self, rate: u32) -> Self {
        self.rate = rate;
        self
    }

    pub fn duration(mut self, duration: usize) -> Self {
        self.duration = duration;
        self
    }

    pub fn input(mut self, kind: Kind) -> Self {
        self.inputs.push(kind);
        self
    }

    pub fn output(mut self, kind: Kind) -> Self {
        self.outputs.push(kind);
        self
    }

    /// An input port carrying MIDI rather than samples.
    ///
    /// Always mono, which is what a MIDI port is: a sequence has no channel
    /// layout, and holding that here rather than taking a `Kind` keeps a test
    /// from asking for something the model refuses. See `api::Signal`.
    pub fn midi_input(mut self) -> Self {
        self.midi_inputs.insert(self.inputs.len());
        self.inputs.push(Kind::Mono);
        self
    }

    /// An output port carrying MIDI rather than samples.
    pub fn midi_output(mut self) -> Self {
        self.midi_outputs.insert(self.outputs.len());
        self.outputs.push(Kind::Mono);
        self
    }

    /// A MIDI device in the Surface role, which livemix listens to on an ear of
    /// its own rather than on a strip.
    pub fn surface(mut self, device: MidiDeviceId) -> Self {
        self.surfaces.push(device);
        self
    }

    /// A surface livemix also tells where the controls are, which is a port on
    /// the output side beside the ear on the input one.
    pub fn motorised(mut self, device: MidiDeviceId) -> Self {
        self.surfaces.push(device);
        self.motorised.push(device);
        self
    }

    /// A bus that merges MIDI rather than summing audio.
    pub fn midi_bus(mut self) -> Self {
        self.midi_buses.insert(self.buses.len());
        self.buses.push(Kind::Mono);
        self
    }

    pub fn bus(mut self, kind: Kind) -> Self {
        self.buses.push(kind);
        self
    }

    /// Route an input port into a bus.
    pub fn route(mut self, input: usize, bus: usize) -> Self {
        self.routes
            .push((input, bus, ChannelMap::default(), Insertion::PostFader));
        self
    }

    /// Route an input port into a bus, tapping it at `insertion`.
    pub fn route_at(mut self, input: usize, bus: usize, insertion: Insertion) -> Self {
        self.routes
            .push((input, bus, ChannelMap::default(), insertion));
        self
    }

    /// Route an input port into a bus with an explicit channel assignment.
    pub fn route_map(mut self, input: usize, bus: usize, map: ChannelMap) -> Self {
        self.routes.push((input, bus, map, Insertion::PostFader));
        self
    }

    /// Deliver a bus to an output port.
    pub fn send(mut self, bus: usize, output: usize) -> Self {
        self.sends.push((bus, output, ChannelMap::default()));
        self
    }

    /// Deliver a bus to an output port with an explicit channel assignment.
    pub fn send_map(mut self, bus: usize, output: usize, map: ChannelMap) -> Self {
        self.sends.push((bus, output, map));
        self
    }

    /// Deliver an input port straight to an output port, with no bus in
    /// between.
    pub fn direct(mut self, input: usize, output: usize) -> Self {
        self.directs.push((input, output, ChannelMap::default()));
        self
    }

    /// The same with an explicit channel assignment.
    pub fn direct_map(mut self, input: usize, output: usize, map: ChannelMap) -> Self {
        self.directs.push((input, output, map));
        self
    }

    /// Turn on this target's filter bank, as its persistent RTA toggle would.
    pub fn analyze(mut self, target: Target) -> Self {
        self.analyzed.push(target);
        self
    }

    /// Put an equalizer with `bands` engaged bands in a target's chain.
    ///
    /// The default equalizer is transparent, every band off, which is what
    /// makes it useful as a control, but it also means no biquad ever runs. This
    /// engages bands so the cascade is actually walked, which is what a loaded
    /// channel strip really costs.
    pub fn active_eq(mut self, target: Target, insertion: Insertion, bands: usize) -> Self {
        self.active.push((target, insertion, bands));
        self
    }

    /// A compressor with a specific makeup gain, to show what bypassing one
    /// with output gain applied actually does to the signal.
    pub fn compressor_with_makeup(self, target: Target, insertion: Insertion, db: f32) -> Self {
        self.builtin_with(target, insertion, PluginKind::Compressor, db)
    }

    /// Put a builtin plugin in a target's chain, at its defaults.
    ///
    /// Unlike the equalizer, whose defaults are deliberately transparent, the
    /// dynamics and reverb defaults all engage on an ordinary signal (a
    /// compressor threshold of -18 dB at 3:1, for instance), so these are doing
    /// real work from the first cycle.
    pub fn builtin(self, target: Target, insertion: Insertion, kind: PluginKind) -> Self {
        self.builtin_with(target, insertion, kind, 0.0)
    }

    fn builtin_with(
        mut self,
        target: Target,
        insertion: Insertion,
        kind: PluginKind,
        makeup_db: f32,
    ) -> Self {
        self.builtins.push((target, insertion, kind, makeup_db));
        self
    }

    /// Put one plugin in the given chain of a target.
    ///
    /// A default equalizer, which is exactly transparent because every band and
    /// both shelves are off and its output gain is unity, so a chain can be
    /// present, active, and materializing the signals around it without
    /// changing a sample. That is what lets the tests around it assert exact
    /// values.
    pub fn plugin(mut self, target: Target, insertion: Insertion) -> Self {
        self.plugins.push((target, insertion));
        self
    }

    pub fn build(self) -> Rig {
        let mut mixer = Processor::new();
        let format = Some(Format::Audio { rate: self.rate });

        let mut transport = Fake {
            rate: self.rate,
            duration: self.duration,
            cycle: 1,
            triggered: true,
            inputs: Vec::new(),
            unplugged: Vec::new(),
            outputs: Vec::new(),
            acquired: Vec::new(),
            timed: true,
        };

        // Transport port indices are handed out densely per direction, so a
        // port's slot is the index of its first channel, exactly as PipeWire
        // ends up assigning them.
        let mut inputs = Vec::new();
        let mut next = 0usize;

        for (index, &kind) in self.inputs.iter().enumerate() {
            let channels = kind.channels();
            let slot = next;
            let controls = attach_input(
                &mut mixer,
                slot,
                channels,
                index,
                if self.midi_inputs.contains(&index) {
                    Some(Format::Midi)
                } else {
                    format
                },
            );

            for channel in 0..channels {
                mixer
                    .input_channels
                    .insert(PortIndex::new((slot + channel) as u32), slot, channel);
                entry(&mut transport.inputs, slot + channel)
                    .push(Feed::Block(vec![0.0; self.duration]));
            }

            inputs.push(controls);
            next += channels;
        }

        let mut outputs = Vec::new();
        let mut next = 0usize;

        for (index, &kind) in self.outputs.iter().enumerate() {
            let channels = kind.channels();
            let slot = next;
            let controls = attach_output(
                &mut mixer,
                slot,
                channels,
                index,
                if self.midi_outputs.contains(&index) {
                    Some(Format::Midi)
                } else {
                    format
                },
            );

            for channel in 0..channels {
                mixer.output_channels.insert(
                    PortIndex::new((slot + channel) as u32),
                    slot,
                    channel,
                );

                entry(&mut transport.outputs, slot + channel);
            }

            outputs.push(controls);
            next += channels;
        }

        let mut builtins = Vec::new();
        let mut buses = Vec::new();

        for (index, &kind) in self.buses.iter().enumerate() {
            let id = ApiBusId::new(index as u64 + 1);
            let controls = attach_bus(
                &mut mixer,
                index,
                id,
                kind,
                if self.midi_buses.contains(&index) {
                    Signal::Midi
                } else {
                    Signal::Audio
                },
            );
            mixer.to_bus.insert(id, BusId(index));
            buses.push(controls);
        }

        for (input, bus, map, insertion) in self.routes {
            let slot = inputs[input].slot;
            let port = ApiPortId::new(input as u64 + 1);
            attach_route(&mut mixer, bus, slot, port, map, insertion);
        }

        for (bus, output, map) in self.sends {
            let slot = outputs[output].slot;
            let port = ApiPortId::new(output as u64 + 1);
            attach_send(&mut mixer, bus, slot, port, map);
        }

        for (input, output, map) in self.directs {
            let from = inputs[input].slot;
            let slot = outputs[output].slot;
            let port = ApiPortId::new(output as u64 + 1);
            attach_direct(&mut mixer, from, slot, port, map);
        }

        for (index, (target, insertion, kind, makeup_db)) in self.builtins.iter().enumerate() {
            let mut settings = BTreeMap::new();

            if *makeup_db != 0.0 {
                settings.insert(
                    "makeup".parse::<ConfigKey>().expect("descriptor key"),
                    Value::f64(*makeup_db as f64),
                );
            }

            let chain = [Plugin::from_state(
                PluginId::new(2_000 + index as u64),
                *kind,
                *insertion,
                0,
                true,
                settings,
                Sidechain::NONE,
                dsp::OUTPUT_MAIN as u8,
                true,
                Vec::new(),
            )];

            let inserts = match target {
                Target::Input(i) => &mut mixer.inputs[inputs[*i].slot].inserts,
                Target::Bus(i) => &mut mixer.buses[*i].inserts,
                Target::Output(i) => &mut mixer.outputs[outputs[*i].slot].inserts,
            };

            inserts.attach(&chain);
            builtins.push((
                *target,
                *insertion,
                *kind,
                PluginId::new(2_000 + index as u64),
                *makeup_db,
            ));
        }

        for bus in mixer.buses.iter_mut() {
            bus.rebuild_routes();
        }

        // Analyzers and plugins are applied last, so they can name any target
        // the topology declared regardless of the order it was declared in.
        for target in &self.analyzed {
            let controls = match target {
                Target::Input(i) => &inputs[*i],
                Target::Bus(i) => &buses[*i],
                Target::Output(i) => &outputs[*i],
            };

            let analysis = match target {
                Target::Input(i) => &mut mixer.inputs[inputs[*i].slot].analysis,
                Target::Bus(i) => &mut mixer.buses[*i].analysis,
                Target::Output(i) => &mut mixer.outputs[outputs[*i].slot].analysis,
            };

            analysis.attach(
                &controls.meter,
                &controls.spectra,
                Insertion::PostFaderEffects,
                true,
            );
        }

        for (index, (target, insertion)) in self.plugins.iter().enumerate() {
            let chain = [Plugin::new(
                PluginId::new(index as u64 + 1),
                PluginKind::Eq,
                *insertion,
                0,
            )];

            let inserts = match target {
                Target::Input(i) => &mut mixer.inputs[inputs[*i].slot].inserts,
                Target::Bus(i) => &mut mixer.buses[*i].inserts,
                Target::Output(i) => &mut mixer.outputs[outputs[*i].slot].inserts,
            };

            inserts.attach(&chain);
        }

        for (index, (target, insertion, bands)) in self.active.iter().enumerate() {
            let mut settings = BTreeMap::new();

            for band in 0..*bands {
                let key = |name: &str| {
                    format!("band[{band}].{name}")
                        .parse::<ConfigKey>()
                        .expect("descriptor key")
                };

                settings.insert(key("enabled"), Value::i64(1));
                settings.insert(key("gain"), Value::f64(3.0));
            }

            let chain = [Plugin::from_state(
                PluginId::new(1_000 + index as u64),
                PluginKind::Eq,
                *insertion,
                0,
                true,
                settings,
                Sidechain::NONE,
                dsp::OUTPUT_MAIN as u8,
                true,
                Vec::new(),
            )];

            let inserts = match target {
                Target::Input(i) => &mut mixer.inputs[inputs[*i].slot].inserts,
                Target::Bus(i) => &mut mixer.buses[*i].inserts,
                Target::Output(i) => &mut mixer.outputs[outputs[*i].slot].inserts,
            };

            inserts.attach(&chain);
        }

        // The ears come after every strip's channels, which is what the graph
        // does too: a transport index is handed out when the port is made, and
        // an ear is made after the desk it listens to.
        let mut ears = Vec::new();
        let mut mouths = Vec::new();

        for &device in &self.surfaces {
            let index = transport.inputs.len();
            transport.inputs.push(Vec::new());
            mixer.attach_ear(device, PortIndex::new(index as u32));
            ears.push((device, index));
        }

        // On the output side, and after every strip's channels for the same
        // reason the ears are: an index is handed out when the port is made.
        for &device in &self.motorised {
            let index = transport.outputs.len();
            transport.outputs.push(FakeOutput::default());
            mixer.attach_mouth(device, PortIndex::new(index as u32));
            mouths.push((device, index));
        }

        // Last, once every route and every chain the topology declared is in
        // place; the control plane asks it at the same point for the same
        // reason.
        mixer.refresh_feeds();

        Rig {
            ears,
            mouths,
            mixer,
            transport,
            builtins,
            attached: None,
            tracks: 0,
            captures: Vec::new(),
            playbacks: Vec::new(),
            alloc: bumpalo::Bump::with_capacity(super::PROCESS_ARENA_BYTES),
            inputs,
            buses,
            outputs,
        }
    }
}

impl Default for FakeOutput {
    fn default() -> Self {
        Self {
            capacity: crate::MAX_BLOCK_FRAMES,
            has_peers: true,
            availability: Availability::Ready,
            stalled: 0,
            published: Vec::new(),
            published_events: Vec::new(),
            // Everything fits unless a test says otherwise, which is what a
            // negotiated buffer does in every ordinary cycle.
            event_capacity: usize::MAX,
            publishes: 0,
        }
    }
}

/// The shared cells one target is attached to.
type Cells = (
    Arc<AtomicState>,
    Arc<AtomicValue>,
    Arc<AtomicPolarity>,
    Arc<AtomicValue>,
    Arc<AtomicMeter>,
    [Arc<AtomicSpectrum>; Insertion::TAPS],
);

fn cells() -> Cells {
    (
        AtomicState::shared(State::default()),
        AtomicValue::shared(1.0),
        AtomicPolarity::shared(Polarity::FLAT),
        AtomicValue::shared(0.0),
        AtomicMeter::shared(MeterLevels::default()),
        std::array::from_fn(|_| AtomicSpectrum::shared()),
    )
}

fn attach_input(
    mixer: &mut Processor,
    slot: usize,
    channels: usize,
    index: usize,
    format: Option<Format>,
) -> Controls {
    let (state, trim, polarity, balance, meter, spectra) = cells();
    let d = entry(&mut mixer.inputs, slot);

    d.id = ApiPortId::new(index as u64 + 1);
    d.channels.clear();

    for _ in 0..channels {
        d.channels.push(PortChannel {
            format,
            ..PortChannel::default()
        });
    }

    d.dynamics.attach(&state, State::default(), true);
    d.trim.attach(&trim, 1.0, true);
    d.polarity.attach(&polarity, Polarity::FLAT, true);
    d.balance.attach(&balance, 0.0, true);
    d.analysis
        .attach(&meter, &spectra, Insertion::PostFaderEffects, false);
    d.dry.reserve_limit();
    d.post.reserve_limit();

    Controls {
        slot,
        channels,
        state,
        trim,
        polarity,
        balance,
        meter,
        spectra,
    }
}
/// Where the rig's output port identifiers start.
///
/// A real database holds both directions in one `ports` table, so no input and
/// no output ever share a [`PortId`]. The rig numbers each side from its own
/// ordinal, so without this an input and an output would collide — and anything
/// keyed on a port alone, [`api::TrackTarget::Port`] and [`ChainHost::Port`]
/// among them, would treat the two as one strip. That is not a bug in the mixer
/// and it must not be one a test can conjure.
const OUTPUT_ID_BASE: u64 = 0x1000;

fn attach_output(
    mixer: &mut Processor,
    slot: usize,
    channels: usize,
    index: usize,
    format: Option<Format>,
) -> Controls {
    let (state, trim, polarity, balance, meter, spectra) = cells();
    let d = entry(&mut mixer.outputs, slot);

    d.id = ApiPortId::new(OUTPUT_ID_BASE + index as u64 + 1);
    d.channels.clear();

    for _ in 0..channels {
        d.channels.push(PortChannel {
            format,
            ..PortChannel::default()
        });
    }

    d.dynamics.attach(&state, State::default(), true);
    d.balance.attach(&balance, 0.0, true);
    d.analysis
        .attach(&meter, &spectra, Insertion::PostFaderEffects, false);

    Controls {
        slot,
        channels,
        state,
        trim,
        polarity,
        balance,
        meter,
        spectra,
    }
}

fn attach_bus(
    mixer: &mut Processor,
    index: usize,
    id: ApiBusId,
    kind: Kind,
    signal: Signal,
) -> Controls {
    let (state, trim, polarity, balance, meter, spectra) = cells();

    while mixer.buses.len() <= index {
        mixer.buses.push(BusData {
            id,
            inputs: Vec::new(),
            input_slots: Vec::new(),
            outputs: Vec::new(),
            output_slots: Vec::new(),
            scratch: Scratch::preallocated(),
            inserts: Default::default(),
            dynamics: Dynamics::default(),
            balance: Balance::default(),
            analysis: Analysis::default(),
            kind,
            signal,
            events: Events::default(),
            notes: Vec::new(),
        });
    }

    let bus = &mut mixer.buses[index];
    bus.id = id;
    bus.kind = kind;
    bus.signal = signal;
    bus.dynamics.attach(&state, State::default(), true);
    bus.balance.attach(&balance, 0.0, true);
    bus.analysis
        .attach(&meter, &spectra, Insertion::PostFaderEffects, false);

    Controls {
        slot: index,
        channels: kind.channels(),
        state,
        trim,
        polarity,
        balance,
        meter,
        spectra,
    }
}

fn attach_route(
    mixer: &mut Processor,
    bus: usize,
    slot: usize,
    port: ApiPortId,
    channels: ChannelMap,
    insertion: Insertion,
) {
    let (state, _, _, balance, meter, spectra) = cells();
    let Some(bus) = mixer.buses.get_mut(bus) else {
        return;
    };

    let link = entry(&mut bus.inputs, slot);
    link.port = port;
    link.enabled = true;
    link.insertion = insertion;
    link.channels = channels;
    link.dynamics.attach(&state, State::default(), true);
    link.balance.attach(&balance, 0.0, true);
    link.analysis.attach(&meter, &spectra, insertion, false);
}

fn attach_send(
    mixer: &mut Processor,
    bus: usize,
    slot: usize,
    port: ApiPortId,
    channels: ChannelMap,
) {
    let Some(bus) = mixer.buses.get_mut(bus) else {
        return;
    };

    let dest = entry(&mut bus.outputs, slot);
    dest.port = port;
    dest.routed = true;
    dest.channels = channels;
}

/// A direct out: the same as [`attach_send`] with the bus taken out.
fn attach_direct(
    mixer: &mut Processor,
    from: usize,
    slot: usize,
    port: ApiPortId,
    channels: ChannelMap,
) {
    let Some(input) = mixer.inputs.get_mut(from) else {
        return;
    };

    let dest = entry(&mut input.outputs, slot);
    dest.port = port;
    dest.routed = true;
    dest.channels = channels;
    input.rebuild_direct();
}

/// **What the rig itself promises**, named rather than left to be inferred from
/// eleven tests about note-offs and interleaving.
///
/// Delete `Processor::process`'s two `carries_events` calls and those eleven go
/// red — which is the property that matters, and is exactly what was missing
/// while `Delivery::Events` went unconstructed for months. But a run of failures
/// about MIDI buses says nothing about *why*, so the contract is stated here in
/// one place, in both directions, against the rig directly.
#[cfg(test)]
mod tests {
    use super::{FakeDeliveries, FakeEvents, Feed};
    use crate::mixer::{Deliveries, Delivery};

    fn deliveries(feeds: &[Feed]) -> FakeDeliveries<'_> {
        FakeDeliveries {
            feeds: feeds.iter(),
            events: FakeEvents::default(),
            told: false,
        }
    }

    /// Told, and the messages arrive.
    #[test]
    fn a_port_told_it_carries_messages_is_handed_them() {
        let feeds = [Feed::Events(vec![(0, 2, vec![0xb0, 7, 64])])];
        let mut deliveries = deliveries(&feeds);

        deliveries.carries_events(true);

        let Some(Delivery::Events(source)) = deliveries.next() else {
            panic!("a port told it carries messages was handed something else");
        };

        let mut out = Vec::new();
        source.drain(&mut |event| out.push(event.data.to_vec()));

        assert_eq!(out, [vec![0xb0, 7, 64]]);
    }

    /// **Not told, and the rig says so rather than going quiet.**
    ///
    /// The real transport reads such a port as samples and discards the
    /// messages without a word, which is the fault this exists to catch; a rig
    /// that reproduced the silence would reproduce the day it took to find.
    #[test]
    #[should_panic(expected = "carries_events")]
    fn a_port_never_told_is_a_fault_the_rig_names() {
        let feeds = [Feed::Events(vec![(0, 2, vec![0xb0, 7, 64])])];
        let mut deliveries = deliveries(&feeds);

        let _ = deliveries.next();
    }
}
