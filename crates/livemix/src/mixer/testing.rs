//! A vector-backed [`Transport`], and a rig that assembles the mixer state to
//! drive through it.

use std::sync::Arc;

use anyhow::Result;
use std::collections::BTreeMap;

use api::{
    BusId as ApiBusId, ChainHost, ChainPorts, ChannelMap, Direction, Insertion, Kind, MeterLevels,
    MeterTaps, PluginId, PluginKey, PluginKind, PluginTap, Polarity, PortId as ApiPortId, Value,
};

use crate::plugins::ConfigKey;
use crate::shared::{
    AtomicChainMeters, AtomicMeter, AtomicPolarity, AtomicSpectrum, AtomicState, AtomicValue,
    Plugin, PluginView, State, StoredPlugin,
};

use super::{
    Acquire, Acquired, Analysis, Balance, BusData, BusId, Clock, Deliveries, Delivery, Dynamics,
    Event, EventSource, Events, Format, Injection, PortChannel, PortIndex, Processor, Published,
    Scratch, Transport, entry,
};

/// `SPA_CONTROL_Midi`, which is what a rig feeds unless a test is specifically
/// about the kind. Spelled here rather than reached for from `protocol`, which
/// this file cannot name on every target.
const MIDI_CONTROL: u32 = 2;

/// A builtin's stored parameters, as `StoredPlugin` holds them.
type Settings = BTreeMap<ConfigKey, Value>;

/// A plugin of a chain: its kind, settings, keys, ports and whether it is engaged.
type ChainPlugin = (PluginKind, Settings, Vec<PluginKey>, ChainPorts, bool);

/// Parse descriptor keys into the map a stored plugin carries.
// Invalid fixture keys must fail the test/benchmark instead of changing its inputs.
pub(crate) fn values(settings: &[(&str, Value)]) -> Settings {
    settings
        .iter()
        .map(|(key, value)| {
            (
                key.parse::<ConfigKey>().expect("descriptor key"),
                value.clone(),
            )
        })
        .collect()
}

/// What one source hands an input port for a cycle.
#[derive(Default)]
enum Feed {
    Block(Vec<f32>),
    Events(Vec<(u32, u32, Vec<u8>)>),
    #[default]
    Missed,
    Inactive,
}

/// Whether an output port can give up a buffer this cycle.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Ready,
    Busy,
    Unnegotiated,
}

struct FakeOutput {
    capacity: usize,
    has_peers: bool,
    availability: Availability,
    stalled: u32,
    published: Vec<f32>,
    published_events: Vec<(u32, Vec<u8>)>,
    event_capacity: usize,
    event_bytes: usize,
    publishes: usize,
    releases: usize,
}

/// A [`Transport`] backed by plain vectors.
pub struct Fake {
    rate: u32,
    duration: usize,
    cycle: u32,
    triggered: bool,
    inputs: Vec<Vec<Feed>>,
    unplugged: Vec<bool>,
    outputs: Vec<FakeOutput>,
    acquired: Vec<usize>,
    timed: bool,
    inject: Option<Injection>,
}

impl Fake {
    /// Replace what one source hands an input port next cycle.
    pub fn feed(&mut self, port: usize, source: usize, samples: &[f32]) {
        let feeds = entry(&mut self.inputs, port);
        let feed = entry(feeds, source);
        *feed = Feed::Block(samples.to_vec());
    }

    /// Replace the messages one source hands a MIDI input port next cycle.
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

    /// How many **bytes** of message this port's buffer can serialise in one
    /// cycle, which is a different limit from how many messages it can hold.
    pub fn set_event_bytes(&mut self, port: usize, bytes: usize) {
        entry(&mut self.outputs, port).event_bytes = bytes;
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

    /// How many buffers this port was handed and gave straight back, which is
    /// what a cycle with nothing to say does.
    pub fn releases(&self, port: usize) -> usize {
        self.outputs.get(port).map(|o| o.releases).unwrap_or(0)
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

    /// **Wire the virtual instrument's strike queue to an input port**, the way
    /// `Bridge::reconcile_feeds` wires it once a rule names the device on a
    /// channel. `rx` is the reading end `SharedState::take_virtual_inject`
    /// hands over, so what a test drives here is the queue itself rather than a
    /// stand-in for one.
    ///
    /// Held rather than replaced each cycle, because that is what the real one
    /// is: a standing queue read until its writer stops or its reader is
    /// dropped, not a hand-over arranged per cycle.
    pub fn inject(&mut self, port: usize, rx: crate::network::Receiver) {
        self.inject = Some(Injection::new(vec![PortIndex::new(port as u32)], rx));
    }

    /// Let go of the strike queue's reading end, which is what a bridge rebuilt
    /// under a standing device does.
    pub fn drop_inject(&mut self) {
        self.inject = None;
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

        // The same block `PipeWire::inputs` ends with, and for the same reason:
        // the strike queue is nobody's port, so it is offered as a source in
        // its own right at the index a rule put it on.
        if let Some(inject) = self.inject.as_mut() {
            inject.visit(visit);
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

    fn publish_events(&mut self, acquired: Acquired, events: &Events) -> Published {
        let Some(&index) = self.acquired.get(acquired.index()) else {
            return Published::default();
        };

        let Some(out) = self.outputs.get_mut(index) else {
            return Published::default();
        };

        out.published_events.clear();

        let mut used = 0usize;

        for event in events.iter().take(out.event_capacity) {
            let Some(remaining) = out.event_bytes.checked_sub(used) else {
                break;
            };

            if event.data.len() > remaining {
                break;
            }

            used += event.data.len();

            out.published_events
                .push((event.offset, event.data.to_vec()));
        }

        out.publishes += 1;

        let sent = out.published_events.len();

        let unsendable = sent == 0
            && out.event_capacity > 0
            && events
                .iter()
                .next()
                .is_some_and(|head| head.data.len() > out.event_bytes);

        Published {
            sent,
            stalled: out.stalled,
            unsendable,
        }
    }

    fn release(&mut self, acquired: Acquired) {
        let Some(&index) = self.acquired.get(acquired.index()) else {
            return;
        };

        let Some(out) = self.outputs.get_mut(index) else {
            return;
        };

        out.published_events.clear();
        out.releases += 1;
    }
}

struct FakeDeliveries<'a> {
    feeds: std::slice::Iter<'a, Feed>,
    events: FakeEvents<'a>,
    told: bool,
}

impl Deliveries for FakeDeliveries<'_> {
    fn carries_events(&mut self, events: bool) {
        self.told = events;
    }

    fn next(&mut self) -> Option<Delivery<'_>> {
        Some(match self.feeds.next()? {
            Feed::Block(samples) => Delivery::Block(samples),
            // This assertion also protects benchmark runs of the synthetic transport.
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
#[derive(Debug, Clone, Copy)]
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
    /// The non-fader gain cell this target was attached to: an input port's
    /// trim, or an output port's gain on the way to its device.
    trim: Arc<AtomicValue>,
    polarity: Arc<AtomicPolarity>,
    balance: Arc<AtomicValue>,
    meter: Arc<AtomicMeter>,
    tap_meters: [Arc<AtomicMeter>; Insertion::TAPS],
    arriving: Arc<AtomicMeter>,
    chain_meters: Arc<AtomicChainMeters>,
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
    builtins: Vec<(Target, Insertion, PluginKind, PluginId, Settings)>,
    attached: Attached,
    tracks: usize,
    captures: Vec<TestCapture>,
    playbacks: Vec<TestPlayback>,
}

/// One recording track the rig has armed, as `want` needs it restated.
struct TestCapture {
    id: api::TrackId,
    target: api::TrackTarget,
    insertion: Insertion,
    width: usize,
    audio: bool,
    notes: bool,
    control: Arc<crate::shared::AtomicTrack>,
    ring: Option<crate::tracks::Producer>,
    events: Option<crate::tracks::EventProducer>,
}

/// One track the rig is playing back, likewise.
struct TestPlayback {
    id: api::TrackId,
    target: api::TrackTarget,
    insertion: Insertion,
    audio: bool,
    notes: bool,
    width: usize,
    fold: api::Fold,
    control: Arc<crate::shared::AtomicTrack>,
    ring: Option<crate::tracks::Consumer>,
    events: Option<crate::tracks::EventConsumer>,
    arrangement: Arc<std::sync::atomic::AtomicU64>,
}

/// A plugin whose chain carries on with one output alone, which is what a rig
/// pointing a chain at an output is asking for.
fn carrying(output: u8) -> ChainPorts {
    ChainPorts {
        outputs: 0,
        ..ChainPorts::DEFAULT
    }
    .join(Direction::Output, usize::from(output), true)
}

/// Everything the rig needs to restate a plugin it attached itself.
type Attached = Option<(
    Target,
    PluginKind,
    BTreeMap<ConfigKey, Value>,
    Vec<PluginKey>,
    ChainPorts,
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
            control_ports: std::collections::HashSet::new(),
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

    fn audio_width(&self, target: Target) -> usize {
        match target {
            Target::Input(i) => self.mixer.inputs[self.inputs[i].slot].audio_channels(),
            Target::Output(i) => self.mixer.outputs[self.outputs[i].slot].audio_channels(),
            Target::Bus(i) => self.mixer.buses[self.buses[i].slot].kind.channels(),
        }
        .max(1)
    }

    /// Arm a recording track on `target`, tapping at `at`.
    pub fn record(&mut self, target: Target, at: Insertion) -> crate::tracks::Consumer {
        let track = self.track_target(target);
        let channels = self.audio_width(target);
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

        self.captures.push(TestCapture {
            id,
            target: track,
            insertion: at,
            width: channels,
            audio: true,
            notes: false,
            control,
            ring: Some(tx),
            events: None,
        });

        self.restate_tracks();
        rx
    }

    /// **Arm one recording track that takes both kinds off `target`**, tapping
    /// at `at`. What comes back is the disk side's two ends: where its samples
    /// arrive and where its messages do.
    pub fn record_both(
        &mut self,
        target: Target,
        at: Insertion,
    ) -> (crate::tracks::Consumer, crate::tracks::EventConsumer) {
        let track = self.track_target(target);
        let channels = self.audio_width(target);
        let id = api::TrackId::new(self.tracks as u64 + 1);
        self.tracks += 1;

        let (tx, rx) =
            crate::tracks::Ring::with_seconds(48_000, channels, crate::tracks::RING_SECONDS);

        let (events_tx, events_rx) =
            crate::tracks::EventRing::with_bytes(crate::tracks::EVENT_RING_BYTES);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: true,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.captures.push(TestCapture {
            id,
            target: track,
            insertion: at,
            width: channels,
            audio: true,
            notes: true,
            control,
            ring: Some(tx),
            events: Some(events_tx),
        });

        self.restate_tracks();
        (rx, events_rx)
    }

    /// **Play one track back into `target` at `at` as both kinds at once.**
    /// What comes back is the disk side's two ends: where its samples are
    /// written and where its messages are.
    pub fn play_both(
        &mut self,
        target: Target,
        at: Insertion,
    ) -> (crate::tracks::Producer, crate::tracks::EventProducer) {
        let channels = self.audio_width(target);
        self.play_both_with_format(target, at, channels, api::Fold::Refuse)
    }

    /// Play track-owned audio width and policy independently of its destination.
    pub fn play_both_with_format(
        &mut self,
        target: Target,
        at: Insertion,
        channels: usize,
        fold: api::Fold,
    ) -> (crate::tracks::Producer, crate::tracks::EventProducer) {
        let track = self.track_target(target);
        let id = api::TrackId::new(self.tracks as u64 + 1);
        self.tracks += 1;

        let (tx, rx) =
            crate::tracks::Ring::with_seconds(48_000, channels, crate::tracks::RING_SECONDS);

        let (events_tx, events_rx) =
            crate::tracks::EventRing::with_bytes(crate::tracks::EVENT_RING_BYTES);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: false,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.playbacks.push(TestPlayback {
            fold,
            id,
            target: track,
            insertion: at,
            audio: true,
            notes: true,
            width: channels,
            control,
            ring: Some(rx),
            events: Some(events_rx),
            arrangement: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        });

        self.restate_tracks();
        (tx, events_tx)
    }

    /// Arm a recording track on a MIDI `target`, tapping at `at`. What comes
    /// back is where the messages it captures arrive.
    pub fn record_events(&mut self, target: Target, at: Insertion) -> crate::tracks::EventConsumer {
        let track = self.track_target(target);
        let id = api::TrackId::new(self.tracks as u64 + 1);
        self.tracks += 1;

        let (tx, rx) = crate::tracks::EventRing::with_bytes(crate::tracks::EVENT_RING_BYTES);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: true,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.captures.push(TestCapture {
            id,
            target: track,
            insertion: at,
            width: 0,
            audio: false,
            notes: true,
            control,
            ring: None,
            events: Some(tx),
        });

        self.restate_tracks();
        rx
    }

    /// Play messages back into a MIDI `target` at `at`.
    pub fn play_events(&mut self, target: Target, at: Insertion) -> crate::tracks::EventProducer {
        let id = api::TrackId::new(self.tracks as u64 + 1);
        self.play_events_as(id, target, at)
    }

    /// The same, under an identifier the caller already has. For a test that
    /// has to name the same lane on both sides of the websocket, where the
    /// desk minted the identifier and the rig has to agree with it.
    pub fn play_events_as(
        &mut self,
        id: api::TrackId,
        target: Target,
        at: Insertion,
    ) -> crate::tracks::EventProducer {
        let track = self.track_target(target);
        self.tracks += 1;

        let (tx, rx) = crate::tracks::EventRing::with_bytes(crate::tracks::EVENT_RING_BYTES);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: false,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.playbacks.push(TestPlayback {
            fold: api::Fold::Refuse,
            id,
            target: track,
            insertion: at,
            audio: false,
            notes: true,
            width: 1,
            control,
            ring: None,
            events: Some(rx),
            arrangement: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        });

        self.restate_tracks();
        tx
    }

    /// **Arm a recording track that takes messages off `target` under the
    /// identifier the desk knows it by**, which is what a test needs when the
    /// same lane has to be named on the desk and in the cycle: the piano roll
    /// presses a lane by identifier, and a rig that invented its own would be
    /// pressing something else.
    pub fn record_events_as(
        &mut self,
        id: api::TrackId,
        target: Target,
        at: Insertion,
    ) -> crate::tracks::EventConsumer {
        let track = self.track_target(target);
        self.tracks += 1;

        let (tx, rx) = crate::tracks::EventRing::with_bytes(crate::tracks::EVENT_RING_BYTES);

        let control = crate::shared::AtomicTrack::shared(crate::shared::TrackState {
            armed: true,
            gain: 1.0,
            muted: false,
            soloed: false,
        });

        self.captures.push(TestCapture {
            id,
            target: track,
            insertion: at,
            width: 0,
            audio: false,
            notes: true,
            control,
            ring: None,
            events: Some(tx),
        });

        self.restate_tracks();
        rx
    }

    /// **Arm one of the rig's recording tracks, or disarm it**, which is the
    /// lane's own half of what decides whether it captures. The transport's
    /// half is [`Rig::set_transport`].
    pub fn arm(&mut self, id: api::TrackId, armed: bool) {
        for capture in &self.captures {
            if capture.id == id {
                capture.control.store(crate::shared::TrackState {
                    armed,
                    gain: 1.0,
                    muted: false,
                    soloed: false,
                });
            }
        }
    }

    /// **Take a lane away**, which is what deleting a track does: the desk
    /// restates the whole set without it, and nothing else says it has gone.
    pub fn drop_lane(&mut self, lane: usize) {
        if lane < self.playbacks.len() {
            self.playbacks.remove(lane);
        }

        self.restate_tracks();
    }

    /// **Point a lane that has been playing audio at a MIDI point instead**,
    /// keeping the id it has always had — which is what moving a lane's feed
    /// from an audio strip to a MIDI one does, and the track's feed picker
    /// offers every strip whatever it carries.
    pub fn refeed_events(
        &mut self,
        lane: usize,
        target: Target,
        at: Insertion,
    ) -> Option<crate::tracks::EventProducer> {
        let track = self.track_target(target);
        let (tx, rx) = crate::tracks::EventRing::with_bytes(crate::tracks::EVENT_RING_BYTES);

        let playback = self.playbacks.get_mut(lane)?;

        playback.target = track;
        playback.insertion = at;
        playback.audio = false;
        playback.notes = true;
        playback.width = 1;
        playback.events = Some(rx);

        self.restate_tracks();
        Some(tx)
    }

    /// Play a recording track back into `target` at `at`.
    pub fn play(&mut self, target: Target, at: Insertion) -> crate::tracks::Producer {
        let track = self.track_target(target);
        let channels = self.audio_width(target);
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

        self.playbacks.push(TestPlayback {
            fold: api::Fold::Refuse,
            id,
            target: track,
            insertion: at,
            audio: true,
            notes: false,
            width: channels,
            control,
            ring: Some(rx),
            events: None,
            arrangement: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        });

        self.restate_tracks();
        tx
    }

    /// Silence one of the lanes being played back, or solo it.
    pub fn lane_state(&self, lane: usize, muted: bool, soloed: bool) {
        let Some(playback) = self.playbacks.get(lane) else {
            return;
        };

        let mut state = playback.control.load();
        state.muted = muted;
        state.soloed = soloed;
        playback.control.store(state);
    }

    /// Hand the mixer the tracks the rig has been given, as the control plane
    /// does.
    fn restate_tracks(&mut self) {
        let captures = self.captures.iter_mut().map(|c| super::WantedCapture {
            id: c.id,
            target: c.target,
            insertion: c.insertion,
            channels: ChannelMap::AUTO,
            width: c.width,
            fold: api::Fold::Refuse,
            audio: c.audio,
            notes: c.notes,
            control: c.control.clone(),
            ring: c.ring.take(),
            events: c.events.take(),
        });

        self.mixer.captures.want(captures.collect::<Vec<_>>());

        let playbacks = self.playbacks.iter_mut().map(|p| super::WantedPlayback {
            id: p.id,
            target: p.target,
            insertion: p.insertion,
            channels: ChannelMap::AUTO,
            audio: p.audio,
            notes: p.notes,
            control: p.control.clone(),
            arrangement: p.arrangement.clone(),
            width: p.width,
            fold: p.fold,
            ring: p.ring.take(),
            events: p.events.take(),
        });

        self.mixer.playbacks.want(playbacks.collect::<Vec<_>>());

        self.mixer.refresh_feeds();
    }

    /// Roll the tape, and say whether it is recording.
    pub fn set_transport(&mut self, playing: bool, recording: bool) {
        self.mixer.transport = crate::shared::Running { playing, recording };
    }

    /// Say that the playhead has been moved.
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
        let (target, insertion, kind, id, ref settings) = self.builtins[index];
        let settings = settings.clone();

        let chain = [Plugin::from_state(
            id,
            kind,
            StoredPlugin {
                enabled,
                settings,
                ..StoredPlugin::new(insertion, 0)
            },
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
    pub fn key_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        source: usize,
        insertion: Insertion,
    ) {
        let source = self.mixer.inputs[self.inputs[source].slot].id;
        let key = PluginKey::new(dsp::INPUT_KEY as u8, source, insertion, ChannelMap::AUTO);

        self.attach_builtin(target, kind, settings, vec![key]);
    }

    /// Attach one builtin to a target, reading off whatever `keys` say and off
    /// the chain everywhere else. A keyed input is taken off the chain here as
    /// the control plane's own `set_plugin_key` takes it off: the chain wins
    /// wherever it is joined, so a rig that left both on would be keying
    /// nothing.
    pub fn attach_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        keys: Vec<PluginKey>,
    ) {
        let ports = keys.iter().fold(ChainPorts::DEFAULT, |ports, key| {
            ports.join(Direction::Input, usize::from(key.input), false)
        });

        self.attach_routed_builtin(target, kind, settings, keys, ports, Vec::new(), true);
    }

    /// Attach one builtin with the chain carrying on with `output` alone, and
    /// each of `taps` (an output and the rig output port it is delivered to)
    /// delivering.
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
                PluginTap::to_port(from, port, channels)
            })
            .collect();

        self.attach_routed_builtin(
            target,
            kind,
            settings,
            Vec::new(),
            carrying(output),
            taps,
            true,
        );
    }

    /// **The same, delivering into a bus rather than an output port.** Only an
    /// input port's chain can, which is the cycle's doing rather than a rule
    /// anybody chose; see `Taps::deliver_bus`.
    pub fn tap_builtin_into_bus(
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
                let bus = self.mixer.buses[self.buses[to].slot].id;
                PluginTap::new(from, api::TapTarget::Bus { id: bus }, channels)
            })
            .collect();

        self.attach_routed_builtin(
            target,
            kind,
            settings,
            Vec::new(),
            carrying(output),
            taps,
            true,
        );
    }

    /// Attach one builtin with the chain running through exactly `outputs`,
    /// which is how a test asks for more than one of them at once and so for
    /// the sum of them.
    pub fn carry_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        outputs: impl IntoIterator<Item = u8>,
    ) {
        let ports = outputs.into_iter().fold(
            ChainPorts {
                outputs: 0,
                ..ChainPorts::DEFAULT
            },
            |ports, output| ports.join(Direction::Output, usize::from(output), true),
        );

        self.place_builtin(target, kind, settings, ports);
    }

    /// Attach one builtin standing in its chain exactly as `ports` says, which
    /// is what a test asks for when the inputs matter as much as the outputs.
    pub fn place_builtin(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        ports: ChainPorts,
    ) {
        self.attach_routed_builtin(target, kind, settings, Vec::new(), ports, Vec::new(), true);
    }

    /// The same, with the chain **not** carrying on with what the plugin
    /// produced: it runs, its taps deliver, and the strip goes on with what it
    /// was carrying. See [`api::SetPluginChainPortRequest`].
    pub fn tap_builtin_out_of_chain(
        &mut self,
        target: Target,
        kind: PluginKind,
        settings: BTreeMap<ConfigKey, Value>,
        taps: impl IntoIterator<Item = (u8, usize, ChannelMap)>,
    ) {
        let taps = taps
            .into_iter()
            .map(|(from, to, channels)| {
                let port = self.mixer.outputs[self.outputs[to].slot].id;
                PluginTap::to_port(from, port, channels)
            })
            .collect();

        self.attach_routed_builtin(
            target,
            kind,
            settings,
            Vec::new(),
            ChainPorts {
                outputs: 0,
                ..ChainPorts::DEFAULT
            },
            taps,
            true,
        );
    }

    /// Engage or bypass whatever [`Rig::tap_builtin`] or [`Rig::attach_builtin`]
    /// last attached, exactly as the control plane does: the chain is rebuilt
    /// from the same stored plugin with one field changed, so the slot keeps its
    /// identity and its state.
    pub fn set_attached_builtin_enabled(&mut self, enabled: bool) {
        let Some((target, kind, settings, keys, ports, taps)) = self.attached.clone() else {
            // An unattached plugin is a malformed test/benchmark fixture.
            panic!("nothing has been attached to engage or bypass");
        };

        self.attach_routed_builtin(target, kind, settings, keys, ports, taps, enabled);
    }

    /// Watch or stop watching the attached plugin's outputs, exactly as a
    /// rendered view drawing their meters does
    /// ([`api::SetPluginOutViewRequest`]): watched outputs are rendered whether
    /// or not anything is routed from them, for as long as the watch stands.
    pub fn watch_attached_outputs(&mut self, watching: bool) {
        self.watch_attached(watching, false);
    }

    /// Watch or stop watching the attached plugin's live plot, exactly as an
    /// open transfer curve does: its ports and its levels together.
    pub fn watch_attached_plot(&mut self, watching: bool) {
        self.watch_attached(watching, true);
    }

    fn watch_attached(&mut self, watching: bool, levels: bool) {
        let Some((target, ..)) = self.attached.clone() else {
            // An unattached plugin is a malformed test/benchmark fixture.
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
            self.mixer.set_plugin_out_view(
                0,
                0,
                PluginView {
                    host,
                    plugin_id: PluginId::new(9_000),
                    levels,
                },
            );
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
        keys: Vec<PluginKey>,
        ports: ChainPorts,
        taps: Vec<PluginTap>,
        enabled: bool,
    ) {
        self.attached = Some((
            target,
            kind,
            settings.clone(),
            keys.clone(),
            ports,
            taps.clone(),
        ));

        let chain = [Plugin::from_state(
            PluginId::new(9_000),
            kind,
            StoredPlugin {
                enabled,
                settings,
                keys,
                ports,
                taps,
                ..StoredPlugin::new(Insertion::PreFader, 0)
            },
        )];

        let inserts = match target {
            Target::Input(i) => &mut self.mixer.inputs[self.inputs[i].slot].inserts,
            Target::Bus(i) => &mut self.mixer.buses[i].inserts,
            Target::Output(i) => &mut self.mixer.outputs[self.outputs[i].slot].inserts,
        };

        inserts.attach(&chain);
        self.mixer.refresh_keys();
        self.mixer.refresh_taps();
        self.mixer.refresh_feeds();
    }

    /// **Attach a whole chain at once**, each plugin as its kind, settings,
    /// keys, ports and whether it is engaged, in the order they run. The
    /// plugins are numbered from 9 000 in that order, which is what a key off
    /// one of them names.
    pub fn attach_chain(&mut self, target: Target, plugins: Vec<ChainPlugin>) {
        let chain = plugins
            .into_iter()
            .enumerate()
            .map(|(index, (kind, settings, keys, ports, enabled))| {
                Plugin::from_state(
                    PluginId::new(9_000 + index as u64),
                    kind,
                    StoredPlugin {
                        enabled,
                        settings,
                        keys,
                        ports,
                        ..StoredPlugin::new(Insertion::PreFader, index as u32)
                    },
                )
            })
            .collect::<Vec<_>>();

        let inserts = match target {
            Target::Input(i) => &mut self.mixer.inputs[self.inputs[i].slot].inserts,
            Target::Bus(i) => &mut self.mixer.buses[i].inserts,
            Target::Output(i) => &mut self.mixer.outputs[self.outputs[i].slot].inserts,
        };

        inserts.attach(&chain);
        self.mixer.refresh_keys();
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

    /// Meter a target at `taps`, as picking them on its strip does.
    pub fn set_meter_taps(&mut self, target: Target, taps: MeterTaps) {
        let controls = self.controls(target);
        let meter = controls.meter.clone();
        let spectra = controls.spectra.clone();
        let cells = controls.tap_meters.clone();
        let analysis = self.analysis_of(target);
        let analyze = analysis.configured;
        analysis.attach(&meter, &spectra, taps, analyze);
        analysis.attach_taps(&cells);
    }

    /// What a target's meter at one tap last published.
    pub fn tap_meter(&self, target: Target, at: Insertion) -> MeterLevels {
        self.controls(target).tap_meters[at.tap_index()].load()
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
    pub fn set_direct_channels(&mut self, input: usize, output: usize, channels: ChannelMap) {
        let from = self.inputs[input].slot;
        let slot = self.outputs[output].slot;
        let port = ApiPortId::new(output as u64 + 1);

        attach_direct(&mut self.mixer, from, slot, port, channels);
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

    /// The linear gain the cue is handed to a monitor at.
    pub fn set_solo_level(&mut self, level: f32) {
        self.mixer.solo.level = level;
    }

    /// Whether the cue sums into a monitor's own mix rather than replacing it.
    pub fn set_solo_sum(&mut self, sum: bool) {
        self.mixer.solo.sum = sum;
    }

    /// The linear gain a monitor's own mix is scaled by while summing.
    pub fn set_solo_duck(&mut self, duck: f32) {
        self.mixer.solo.duck = duck;
    }

    /// Put a strip under a DCA, returning the cell that moves it.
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

    /// Move an output port's gain, the trim it applies on the way out to its
    /// device once everything else on the strip has run.
    pub fn set_output_gain(&mut self, target: Target, gain: f32) {
        self.controls(target).trim.store(gain);
    }

    /// Hold an output port's device feed back, as the control plane does when
    /// its delay setting moves.
    pub fn set_output_delay(&mut self, output: usize, ms: u32) {
        let Controls { slot, channels, .. } = self.outputs[output];
        self.mixer.outputs[slot].delay.configure(ms, channels);
    }

    pub fn set_automatic_output_delay(&mut self, output: usize, ms: f32) {
        let Controls { slot, channels, .. } = self.outputs[output];
        self.mixer.outputs[slot].delay.set_automatic(ms, channels);
    }

    /// Every output an input reaches, directly or through a bus, as the
    /// latency pass reads it.
    pub fn reached_outputs(&self, input: usize) -> Vec<usize> {
        let mut out = Vec::new();
        self.mixer
            .reached_outputs(self.inputs[input].slot, &mut out);
        out
    }

    /// Where an output sits in the mixer.
    pub fn output_slot(&self, output: usize) -> usize {
        self.outputs[output].slot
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

    /// What last arrived at a target, before anything it does to it.
    pub fn arriving(&self, target: Target) -> MeterLevels {
        self.controls(target).arriving.load()
    }

    /// What one end of a target's chain last published, which is what the
    /// routing matrix draws on the `In chain` line of that strip.
    pub fn chain_meter(&self, target: Target, side: api::Direction) -> MeterLevels {
        self.controls(target).chain_meters.load(side)
    }

    /// What one of the attached plugin's outputs last published, which is what
    /// the routing matrix draws beside that output's name.
    pub fn plugin_meter(&self, output: u8) -> MeterLevels {
        self.plugin_port_meter(api::Direction::Output, output)
    }

    /// What the attached plugin last stored for its live plot.
    pub fn plugin_levels(&self) -> api::PluginLevels {
        let Some((target, ..)) = self.attached.as_ref() else {
            // An unattached plugin is a malformed test/benchmark fixture.
            panic!("nothing has been attached to meter");
        };

        let inserts = match target {
            Target::Input(i) => &self.mixer.inputs[self.inputs[*i].slot].inserts,
            Target::Bus(i) => &self.mixer.buses[self.buses[*i].slot].inserts,
            Target::Output(i) => &self.mixer.outputs[self.outputs[*i].slot].inserts,
        };

        inserts.pre.plugin_levels()
    }

    /// What one of the attached plugin's ports is reading, either side.
    pub fn plugin_port_meter(&self, side: api::Direction, index: u8) -> MeterLevels {
        let Some((target, ..)) = self.attached.as_ref() else {
            // An unattached plugin is a malformed test/benchmark fixture.
            panic!("nothing has been attached to meter");
        };

        let inserts = match target {
            Target::Input(i) => &self.mixer.inputs[self.inputs[*i].slot].inserts,
            Target::Bus(i) => &self.mixer.buses[self.buses[*i].slot].inserts,
            Target::Output(i) => &self.mixer.outputs[self.outputs[*i].slot].inserts,
        };

        inserts.pre.plugin_meter(side, index)
    }

    /// The spectrum this target last published, as magnitudes per band, along
    /// with how many channels and bands it covers.
    pub fn spectrum(&self, target: Target) -> (Vec<f32>, usize, usize) {
        let mut out = Vec::new();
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

    /// Queue one message for a feedback port, as the control plane does between
    /// cycles, answering what `Processor::tell` answered.
    pub fn tell(&mut self, output: usize, data: &[u8]) -> bool {
        self.mixer
            .tell(ApiPortId::new(OUTPUT_ID_BASE + output as u64 + 1), data)
    }

    /// Take a port out of the graph, as a livemix port with no links is.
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

    /// **Stop one input port carrying events**, as a renegotiation that hands
    /// back an audio format does. The port goes on being delivered and goes on
    /// being active; what it delivers is no longer messages, which is the state
    /// a note held on it has to be finished from.
    pub fn stop_carrying_events(&mut self, index: usize) {
        let slot = self.inputs[index].slot;
        let rate = self.mixer.graph_rate;

        if let Some(c) = self.mixer.inputs[slot].channels.first_mut() {
            c.format = Some(super::Format::Audio { rate });
        }
    }

    /// **Hand an output slot to a different strip**, which is what the backend
    /// does when the strip that had it is deleted and the next port added takes
    /// the slot it freed: slots are recycled the moment they are released, so
    /// this is the ordinary case rather than a corner of one. Whatever the desk
    /// believes about the slot is left exactly as `remove_port` left it, which
    /// is the whole question this can be asked.
    pub(crate) fn reseat_output(&mut self, index: usize, id: ApiPortId, format: Option<Format>) {
        let slot = self.outputs[index].slot;
        let channels = self.outputs[index].channels;

        self.outputs[index] = attach_output(&mut self.mixer, slot, channels, id, format);
    }

    /// **Deliver a bus to an output port on a desk that is already running**,
    /// as `BusOutputUpdated` does, rather than as the builder's `send` does
    /// before the first cycle.
    pub fn send_to(&mut self, bus: usize, output: usize) {
        let slot = self.outputs[output].slot;
        let port = self.mixer.outputs[slot].id;

        attach_send(&mut self.mixer, bus, slot, port, ChannelMap::default());
        self.mixer.refresh_feeds();
    }

    /// Take an output port out of the graph, as a livemix output with no links
    /// is: nobody reads it, so no buffers were ever negotiated for it.
    pub fn unlink(&mut self, index: usize) {
        for channel in 0..self.outputs[index].channels {
            let port = self.output_port(index, channel);
            self.transport
                .set_availability(port, Availability::Unnegotiated);
            self.transport.set_peers(port, false);
        }
    }

    /// Report an inactive delivery on every endpoint instead of the default
    /// silent block. The transport still visits the input, so `read_inputs`
    /// keeps it active. Use `unplug` when the graph must not visit it at all.
    pub fn idle(&mut self, index: usize) {
        for channel in 0..self.inputs[index].channels {
            let port = self.input_port(index, channel);
            self.transport.inactive(port, 0);
        }
    }

    /// Feed every audio channel of an input port the same block.
    pub fn feed(&mut self, index: usize, samples: &[f32]) {
        for channel in 0..self.mixer.inputs[self.inputs[index].slot].audio_channels() {
            let port = self.input_port(index, channel);
            self.transport.feed(port, 0, samples);
        }
    }

    /// The id an input port is known by, as a key off it names it.
    pub fn input_id(&self, index: usize) -> ApiPortId {
        self.mixer.inputs[self.inputs[index].slot].id
    }

    /// Feed one audio channel of an input port a block of its own.
    pub fn feed_channel(&mut self, index: usize, channel: usize, samples: &[f32]) {
        let port = self.input_port(index, channel);
        self.transport.feed(port, 0, samples);
    }

    /// Feed one input port's first channel a run of MIDI messages.
    pub fn feed_midi(&mut self, index: usize, events: &[(u32, &[u8])]) {
        let channel = self.mixer.inputs[self.inputs[index].slot].audio_channels();
        let port = self.input_port(index, channel);
        self.transport.feed_events(port, 0, events);
    }

    /// **Name the virtual instrument on one input channel**, by wiring its
    /// strike queue there the way `Bridge::reconcile_feeds` does once a rule
    /// matches the device.
    pub(crate) fn inject(&mut self, index: usize, rx: crate::network::Receiver) {
        let channel = self.mixer.inputs[self.inputs[index].slot].audio_channels();
        let port = self.input_port(index, channel);
        self.transport.inject(port, rx);
    }

    pub(crate) fn inject_many(&mut self, inputs: &[usize], rx: crate::network::Receiver) {
        let ports = inputs
            .iter()
            .map(|&index| {
                let channel = self.mixer.inputs[self.inputs[index].slot].audio_channels();
                PortIndex::new(self.input_port(index, channel) as u32)
            })
            .collect();
        self.transport.inject = Some(Injection::new(ports, rx));
    }

    pub fn retarget_inject(&mut self, inputs: &[usize]) {
        let ports = inputs
            .iter()
            .map(|&index| {
                let channel = self.mixer.inputs[self.inputs[index].slot].audio_channels();
                PortIndex::new(self.input_port(index, channel) as u32)
            })
            .collect();
        if let Some(inject) = &mut self.transport.inject {
            for (port, notes) in inject.retarget(ports) {
                let id = self
                    .mixer
                    .input_channels
                    .get(port)
                    .and_then(|(slot, _)| self.mixer.inputs.get(slot))
                    .map(|input| input.id);
                if let Some(id) = id {
                    self.mixer.release_input_notes(id, &notes);
                }
            }
        }
    }

    pub(crate) fn exchange_injection(&mut self, injection: &mut Option<Injection>) {
        core::mem::swap(&mut self.transport.inject, injection);
    }

    pub fn resize_audio(&mut self, index: usize, kind: Kind) {
        let slot = self.inputs[index].slot;
        let old_count = self.mixer.inputs[slot].audio_channels();
        let old = PortIndex::new(self.input_port(index, old_count) as u32);
        if let Some(notes) = self
            .transport
            .inject
            .as_mut()
            .and_then(|inject| inject.take_notes(old))
        {
            let id = self.mixer.inputs[slot].id;
            self.mixer.release_input_notes(id, &notes);
        }
        for channel in 0..self.inputs[index].channels {
            self.mixer
                .input_channels
                .remove(PortIndex::new((slot + channel) as u32));
        }
        let count = kind.channels();
        self.inputs[index].channels = count + 1;
        let input = &mut self.mixer.inputs[slot];
        input.channels.truncate(count);
        input.channels.resize_with(count, PortChannel::default);
        for channel in &mut input.channels {
            channel.format = Some(Format::Audio {
                rate: self.transport.rate,
            });
        }
        input.channels.push(PortChannel {
            format: Some(Format::Midi),
            ..PortChannel::default()
        });
        input.connected.audio = count != 0;
        for channel in 0..=count {
            self.mixer.input_channels.insert(
                PortIndex::new((slot + channel) as u32),
                slot,
                channel,
            );
        }
        self.retarget_inject(&[index]);
        self.mixer.refresh_feeds();
    }

    /// Change the connection capabilities used to derive carries. Transport
    /// deliveries are unchanged; use `unplug` to stop visits to the input.
    pub fn connected(&mut self, index: usize, audio: bool, events: bool) {
        self.mixer.inputs[self.inputs[index].slot].connected = api::Carries { audio, events };
        self.mixer.refresh_feeds();
    }

    pub fn disable_midi(&mut self, index: usize) {
        let slot = self.inputs[index].slot;
        let input = &mut self.mixer.inputs[slot];
        let channels = input.audio_channels();
        input.channels.truncate(channels);
        input.connected.events = false;
        self.mixer.refresh_feeds();
    }

    /// Let the strike queue's reading end go, as a bridge rebuilt under a
    /// standing device does.
    pub fn drop_inject(&mut self) {
        self.transport.drop_inject();
    }

    /// What was last published on one output port's first channel, as messages.
    pub fn published_midi(&self, index: usize) -> &[(u32, Vec<u8>)] {
        let channel = self.mixer.outputs[self.outputs[index].slot].audio_channels();
        self.transport
            .published_events(self.output_port(index, channel))
    }

    /// How many times one output port has been published to, which is what
    /// tells a cycle that said nothing from one that said the same thing again.
    pub fn publishes_on(&self, index: usize) -> usize {
        self.transport.publishes(self.output_port(index, 0))
    }

    /// The block last published for one channel of an output port.
    pub fn normal_output(&self, index: usize, channel: usize) -> &[f32] {
        &self.mixer.outputs[self.outputs[index].slot].channels[channel].buffer
    }

    pub fn published(&self, index: usize, channel: usize) -> &[f32] {
        self.transport.published(self.output_port(index, channel))
    }

    /// Which ports the cycle copies control messages off, as marking and
    /// unmarking control ports does.
    pub fn set_ears(&mut self, ports: &[ApiPortId]) {
        self.mixer.set_ears(ports);
    }

    /// Everything every control port heard, as the pass between cycles takes
    /// it.
    pub fn heard(&mut self) -> Vec<(ApiPortId, Vec<u8>)> {
        let mut out = Vec::new();
        self.mixer
            .drain_ears(&mut |port, data| out.push((port, data.to_vec())));
        out
    }

    /// Whether an input port took part in the last cycle: its strip run and its
    /// chains processed. What `Processor::read_inputs` decided, which for a port
    /// the graph does not visit depends on playback and its chain.
    pub fn input_walked(&self, index: usize) -> bool {
        self.mixer.inputs[self.inputs[index].slot].active
    }

    /// Whether an output port took part in the last cycle: mixed into, metered,
    /// and its chains run.
    pub fn walked(&self, index: usize) -> bool {
        self.mixer.outputs[self.outputs[index].slot].ready
    }

    /// **Take a source off a bus**, as clearing the cell in the routing window
    /// does: the link is switched off and the bus's sparse route lists are
    /// rebuilt, which is `audio::control::attach_bus_input` handed a route that
    /// is no longer enabled, and then what everything carries is worked out
    /// again as the pass after it does.
    pub fn unroute(&mut self, input: usize, bus: usize) {
        let slot = self.inputs[input].slot;

        {
            let d = &mut self.mixer.buses[bus];

            if let Some(link) = d.inputs.get_mut(slot) {
                link.enabled = false;
            }

            d.rebuild_routes();
        }

        self.mixer.refresh_feeds();
    }

    /// **Leave a mark in a bus's mix so the next cycle can be asked whether it
    /// went there at all.** `BusData::mix` zeroes the scratch before it sums
    /// anything, so a mark that survives a cycle is a bus the audio pass
    /// skipped. Nothing a meter or an output port publishes can answer this:
    /// a bus that was walked with nothing reaching it and a bus that was not
    /// walked both put out silence.
    pub fn mark_bus(&mut self, bus: usize) {
        let duration = self.mixer.duration;
        let d = &mut self.mixer.buses[bus];
        let channels = d.kind.channels();

        d.scratch.begin(channels, duration);

        for c in d.scratch.channels.iter_mut().take(channels) {
            c.fill(MARK);
        }
    }

    /// Whether the last cycle mixed a bus, as [`Rig::mark_bus`] set it up to
    /// answer.
    pub fn bus_walked(&self, bus: usize) -> bool {
        let d = &self.mixer.buses[bus];

        (0..d.scratch.len)
            .filter_map(|c| d.scratch.get(c))
            .any(|block| block.iter().any(|&sample| sample != MARK))
    }
}

/// What [`Rig::mark_bus`] writes: a level no mix arrives at, so finding it
/// again is finding the cycle's own mark rather than a sample.
const MARK: f32 = -7_777.0;

/// Describes a topology to build a [`Rig`] from.
pub struct Builder {
    rate: u32,
    duration: usize,
    inputs: Vec<Kind>,
    outputs: Vec<Kind>,
    midi_inputs: std::collections::HashSet<usize>,
    midi_outputs: std::collections::HashSet<usize>,
    control_ports: std::collections::HashSet<usize>,
    buses: Vec<Kind>,
    midi_buses: std::collections::HashSet<usize>,
    routes: Vec<(usize, usize, ChannelMap, Insertion)>,
    sends: Vec<(usize, usize, ChannelMap)>,
    directs: Vec<(usize, usize, ChannelMap)>,
    analyzed: Vec<Target>,
    plugins: Vec<(Target, Insertion)>,
    active: Vec<(Target, Insertion, usize)>,
    builtins: Vec<(Target, Insertion, PluginKind, Settings)>,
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
    pub fn midi_input(mut self) -> Self {
        self.midi_inputs.insert(self.inputs.len());
        self.inputs.push(Kind::None);
        self
    }

    /// An output port carrying MIDI rather than samples.
    pub fn midi_output(mut self) -> Self {
        self.midi_outputs.insert(self.outputs.len());
        self.outputs.push(Kind::None);
        self
    }

    /// A MIDI input that is a **control port**: what a controller is patched into.
    pub fn control_input(mut self) -> Self {
        self.control_ports.insert(self.inputs.len());
        self.midi_inputs.insert(self.inputs.len());
        self.inputs.push(Kind::None);
        self
    }

    pub fn mixed_input(mut self, kind: Kind) -> Self {
        self.midi_inputs.insert(self.inputs.len());
        self.inputs.push(kind);
        self
    }

    pub fn mixed_output(mut self, kind: Kind) -> Self {
        self.midi_outputs.insert(self.outputs.len());
        self.outputs.push(kind);
        self
    }

    /// A MIDI output that is a **feedback port**: where a motorised controller is
    /// told where its controls are.
    pub fn feedback_output(self) -> Self {
        self.midi_output()
    }

    /// A bus that merges MIDI rather than summing audio: no audio layout and
    /// messages on, which is the pair `add_bus` is given for one. It used to be
    /// `Kind::Mono` because `add_bus` forced that on a bus of notes; forcing it
    /// here after that stopped would make a channel *configured* to carry audio
    /// it was never asked for.
    pub fn midi_bus(mut self) -> Self {
        self.midi_buses.insert(self.buses.len());
        self.buses.push(Kind::None);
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
    pub fn active_eq(mut self, target: Target, insertion: Insertion, bands: usize) -> Self {
        self.active.push((target, insertion, bands));
        self
    }

    /// A compressor with a specific makeup gain, to show what bypassing one
    /// with output gain applied actually does to the signal.
    pub fn compressor_with_makeup(self, target: Target, insertion: Insertion, db: f32) -> Self {
        self.configured_builtin(
            target,
            insertion,
            PluginKind::Compressor,
            &[("makeup", Value::f64(db as f64))],
        )
    }

    /// Put a builtin plugin in a target's chain, at its defaults.
    pub fn builtin(self, target: Target, insertion: Insertion, kind: PluginKind) -> Self {
        self.configured_builtin(target, insertion, kind, &[])
    }

    /// Put a builtin plugin in a target's chain with named parameters set, which
    /// is what reaches a plugin whose cost depends on which of its paths the
    /// stored configuration selects.
    pub fn configured_builtin(
        mut self,
        target: Target,
        insertion: Insertion,
        kind: PluginKind,
        settings: &[(&str, Value)],
    ) -> Self {
        self.builtins
            .push((target, insertion, kind, values(settings)));
        self
    }

    /// Put one plugin in the given chain of a target.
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
            inject: None,
        };

        let mut inputs = Vec::new();
        let mut next = 0usize;

        for (index, &kind) in self.inputs.iter().enumerate() {
            let channels = kind.channels() + usize::from(self.midi_inputs.contains(&index));
            let slot = next;
            let controls = attach_input(&mut mixer, slot, channels, index, format);

            if self.midi_inputs.contains(&index) {
                if let Some(c) = mixer.inputs[slot].channels.get_mut(kind.channels()) {
                    c.format = Some(Format::Midi);
                }
                mixer.inputs[slot].connected.events = true;
            }
            mixer.inputs[slot].connected.audio = kind.channels() != 0;

            for channel in 0..channels {
                mixer
                    .input_channels
                    .insert(PortIndex::new((slot + channel) as u32), slot, channel);
                entry(&mut transport.inputs, slot + channel)
                    .push(Feed::Block(vec![0.0; self.duration]));
            }

            inputs.push(controls);
            next += channels.max(1);
        }

        let mut outputs = Vec::new();
        let mut next = 0usize;

        for (index, &kind) in self.outputs.iter().enumerate() {
            let channels = kind.channels() + usize::from(self.midi_outputs.contains(&index));
            let slot = next;
            let controls = attach_output(
                &mut mixer,
                slot,
                channels,
                ApiPortId::new(OUTPUT_ID_BASE + index as u64 + 1),
                format,
            );

            if self.midi_outputs.contains(&index)
                && let Some(c) = mixer.outputs[slot].channels.get_mut(kind.channels())
            {
                c.format = Some(Format::Midi);
            }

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
                self.midi_buses.contains(&index),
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
            let port = ApiPortId::new(OUTPUT_ID_BASE + output as u64 + 1);
            attach_send(&mut mixer, bus, slot, port, map);
        }

        for (input, output, map) in self.directs {
            let from = inputs[input].slot;
            let slot = outputs[output].slot;
            let port = ApiPortId::new(OUTPUT_ID_BASE + output as u64 + 1);
            attach_direct(&mut mixer, from, slot, port, map);
        }

        for (index, (target, insertion, kind, settings)) in self.builtins.iter().enumerate() {
            let chain = [Plugin::from_state(
                PluginId::new(2_000 + index as u64),
                *kind,
                StoredPlugin {
                    settings: settings.clone(),
                    ..StoredPlugin::new(*insertion, 0)
                },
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
                settings.clone(),
            ));
        }

        for bus in mixer.buses.iter_mut() {
            bus.rebuild_routes();
        }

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

            analysis.attach(&controls.meter, &controls.spectra, MeterTaps::DEFAULT, true);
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
                // Both callers use valid descriptor fields, enabled and gain.
                let key = |name: &str| {
                    format!("band[{band}].{name}")
                        .parse::<ConfigKey>()
                        .expect("descriptor key")
                };

                settings.insert(key("enabled"), Value::from(true));
                settings.insert(key("gain"), Value::f64(3.0));
            }

            let chain = [Plugin::from_state(
                PluginId::new(1_000 + index as u64),
                PluginKind::Eq,
                StoredPlugin {
                    settings,
                    ..StoredPlugin::new(*insertion, 0)
                },
            )];

            let inserts = match target {
                Target::Input(i) => &mut mixer.inputs[inputs[*i].slot].inserts,
                Target::Bus(i) => &mut mixer.buses[*i].inserts,
                Target::Output(i) => &mut mixer.outputs[outputs[*i].slot].inserts,
            };

            inserts.attach(&chain);
        }

        let control = self
            .control_ports
            .iter()
            .map(|&index| ApiPortId::new(index as u64 + 1))
            .collect::<Vec<_>>();

        mixer.set_ears(&control);

        mixer.refresh_feeds();

        Rig {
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
            event_capacity: usize::MAX,
            event_bytes: usize::MAX,
            publishes: 0,
            releases: 0,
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
        .attach(&meter, &spectra, MeterTaps::DEFAULT, false);
    let arriving = AtomicMeter::shared(MeterLevels::default());
    d.analysis.attach_arriving(&arriving);
    d.dry.reserve_limit();
    d.post.reserve_limit();

    let chain_meters = AtomicChainMeters::shared();
    d.inserts.attach_meters(&chain_meters);

    Controls {
        tap_meters: std::array::from_fn(|_| AtomicMeter::shared(MeterLevels::default())),
        slot,
        channels,
        state,
        trim,
        polarity,
        balance,
        meter,
        arriving,
        chain_meters,
        spectra,
    }
}
/// Where the rig's output port identifiers start.
const OUTPUT_ID_BASE: u64 = 0x1000;

fn attach_output(
    mixer: &mut Processor,
    slot: usize,
    channels: usize,
    id: ApiPortId,
    format: Option<Format>,
) -> Controls {
    let (state, trim, polarity, balance, meter, spectra) = cells();
    let d = entry(&mut mixer.outputs, slot);

    d.id = id;
    d.channels.clear();

    for _ in 0..channels {
        d.channels.push(PortChannel {
            format,
            ..PortChannel::default()
        });
    }

    d.dynamics.attach(&state, State::default(), true);
    d.output_gain.attach(&trim, 1.0, true);
    d.balance.attach(&balance, 0.0, true);
    d.analysis
        .attach(&meter, &spectra, MeterTaps::DEFAULT, false);
    let arriving = AtomicMeter::shared(MeterLevels::default());
    d.analysis.attach_arriving(&arriving);

    let chain_meters = AtomicChainMeters::shared();
    d.inserts.attach_meters(&chain_meters);

    Controls {
        tap_meters: std::array::from_fn(|_| AtomicMeter::shared(MeterLevels::default())),
        slot,
        channels,
        state,
        trim,
        polarity,
        balance,
        meter,
        arriving,
        chain_meters,
        spectra,
    }
}

fn attach_bus(
    mixer: &mut Processor,
    index: usize,
    id: ApiBusId,
    kind: Kind,
    midi_enabled: bool,
) -> Controls {
    let (state, trim, polarity, balance, meter, spectra) = cells();

    while mixer.buses.len() <= index {
        mixer.buses.push(BusData {
            id,
            take_player: None,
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
            carries: api::Carries::configured(kind, midi_enabled),
            events: Events::default(),
            released: Default::default(),
            notes: Vec::new(),
            sounding: false,
            tail: 0,
            holding: false,
        });
    }

    let bus = &mut mixer.buses[index];
    bus.id = id;
    bus.kind = kind;
    bus.dynamics.attach(&state, State::default(), true);
    bus.balance.attach(&balance, 0.0, true);
    bus.analysis
        .attach(&meter, &spectra, MeterTaps::DEFAULT, false);
    let arriving = AtomicMeter::shared(MeterLevels::default());
    bus.analysis.attach_arriving(&arriving);

    let chain_meters = AtomicChainMeters::shared();
    bus.inserts.attach_meters(&chain_meters);

    Controls {
        tap_meters: std::array::from_fn(|_| AtomicMeter::shared(MeterLevels::default())),
        slot: index,
        channels: kind.channels(),
        state,
        trim,
        polarity,
        balance,
        meter,
        arriving,
        chain_meters,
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
    link.analysis.attach(
        &meter,
        &spectra,
        MeterTaps::single(insertion.to_tap()),
        false,
    );
}

fn attach_send(
    mixer: &mut Processor,
    bus: usize,
    slot: usize,
    port: ApiPortId,
    channels: ChannelMap,
) {
    let Some(id) = mixer.buses.get(bus).map(|b| b.id) else {
        return;
    };

    crate::audio::control::attach_bus_output(mixer, id, port, slot, channels);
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
    #[test]
    #[should_panic(expected = "carries_events")]
    fn a_port_never_told_is_a_fault_the_rig_names() {
        let feeds = [Feed::Events(vec![(0, 2, vec![0xb0, 7, 64])])];
        let mut deliveries = deliveries(&feeds);

        let _ = deliveries.next();
    }
}
