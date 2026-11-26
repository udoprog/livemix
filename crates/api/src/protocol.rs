//! The vocabulary two protocols are spoken in: every request a browser makes,
//! every event the desk broadcasts, and the bodies and responses that go with
//! them.

use core::fmt;
use core::str::FromStr;

use musli::{Decode, Encode};

use crate::*;

/// An acknowledgement carrying nothing.
#[derive(Debug, Encode, Decode)]
pub struct Empty;

/// Set the state of a control target.
#[derive(Debug, Encode, Decode)]
pub struct UpdateStateRequest {
    pub target: ControlTarget,
    pub gain: f32,
    pub mute: bool,
    pub solo: bool,
}

impl UpdateStateRequest {
    /// Create an empty update link request.
    #[inline]
    pub fn empty(target: ControlTarget) -> Self {
        Self {
            target,
            gain: 1.0,
            mute: false,
            solo: false,
        }
    }
}

/// Acknowledges a solo change.
#[derive(Debug, Encode, Decode)]
pub struct SetSoloResponse;

/// Port state update event.
#[derive(Debug, Encode, Decode)]
pub struct PortUpdatedEvent {
    pub direction: Direction,
    pub port_id: PortId,
    pub order: u32,
    pub kind: Kind,
    #[musli(default)]
    pub midi_enabled: bool,
    #[musli(default)]
    pub carries: Carries,
    /// The controllers that read this port, where it is one a MIDI surface is
    /// reached through. **A port may be read by more than one** - each reads
    /// what crosses it in its own protocol.
    #[musli(default)]
    pub controllers: Vec<ControllerId>,
    pub gain: f32,
    pub trim: f32,
    /// The post-effects trim an output port applies on the way to its device.
    /// An input port has none; a port that has never been trimmed is at unity.
    #[musli(default = default_output_gain)]
    pub output_gain: f32,
    /// How many milliseconds an output port holds its signal back on the way
    /// to its device. Nothing on an input port, or on an output never delayed.
    #[musli(default)]
    pub output_delay: u32,
    /// Whether an output port hands its device's latency back to what plays
    /// into the strips routed to it: `None` follows the desk's latency
    /// compensation, `Some` overrides it. `None` on an input port.
    #[musli(default)]
    pub report_latency: Option<bool>,
    #[musli(default)]
    pub auto_output_delay: bool,
    pub polarity: Polarity,
    pub balance: f32,
    pub mute: bool,
    pub solo: bool,
    pub analyze: bool,
    pub meter: MeterTaps,
    pub monitor: bool,
    pub record: bool,
}

/// One source feeding a bus has changed.
#[derive(Debug, Encode, Decode)]
pub struct BusInputUpdatedEvent {
    pub bus_id: BusId,
    pub from_port: PortId,
    pub enabled: bool,
    pub gain: f32,
    pub balance: f32,
    pub mute: bool,
    pub solo: bool,
    pub analyze: bool,
    pub meter: Insertion,
    pub insertion: Insertion,
    pub channels: ChannelMap,
}

/// One destination the bus mix is delivered to has changed.
#[derive(Debug, Encode, Decode)]
pub struct BusOutputUpdatedEvent {
    pub bus_id: BusId,
    pub to_port: PortId,
    pub channels: ChannelMap,
}

/// One **direct out** — an input delivered straight to an output, with no bus in
/// between — has changed.
#[derive(Debug, Encode, Decode)]
pub struct PortOutputUpdatedEvent {
    pub from_port: PortId,
    pub to_port: PortId,
    pub channels: ChannelMap,
    pub insertion: Insertion,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct PortRemovedEvent {
    pub port_id: PortId,
}

/// Update a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusUpdatedEvent {
    pub bus_id: BusId,
    pub order: u32,
    pub kind: Kind,
    #[musli(default)]
    pub midi_enabled: bool,
    #[musli(default)]
    pub carries: Carries,
    pub gain: f32,
    pub balance: f32,
    pub mute: bool,
    pub solo: bool,
    pub meter: MeterTaps,
    pub analyze: bool,
    pub record: bool,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct BusRemovedEvent {
    pub bus_id: BusId,
}

/// Update the order of a collection of ports.
#[derive(Debug, Encode, Decode)]
pub struct PortsOrderedEvent {
    pub orders: Vec<(PortId, u32)>,
}

/// Update the order of a collection of buses.
#[derive(Debug, Encode, Decode)]
pub struct BusesOrderedEvent {
    pub orders: Vec<(BusId, u32)>,
}

/// One published window of cycle timings, as accumulated rather than as
/// averaged.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct TimingSample {
    pub sum: u64,
    pub sum_squares: u64,
    pub count: u64,
    pub min: u64,
    pub max: u64,
    pub health: HealthEvent,
    #[musli(skip_default)]
    pub devices: Vec<DeviceWindow>,
}

impl TimingSample {
    /// Whether anything was measured. A window of zeroes is not a machine with
    /// nothing to do, it is a machine that has not reported.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Fold another window into this one, giving the window that spans both.
    pub fn merge(&mut self, other: &TimingSample) {
        self.health.merge(&other.health);
        self.merge_devices(&other.devices);

        if other.is_empty() {
            return;
        }

        if self.is_empty() {
            let health = self.health;
            let devices = mem::take(&mut self.devices);

            self.clone_from(other);

            self.health = health;
            self.devices = devices;
            return;
        }

        self.sum = self.sum.saturating_add(other.sum);
        self.sum_squares = self.sum_squares.saturating_add(other.sum_squares);
        self.count = self.count.saturating_add(other.count);
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    /// Fold another window's devices into these, **matched by name**.
    fn merge_devices(&mut self, others: &[DeviceWindow]) {
        for other in others {
            match self
                .devices
                .iter_mut()
                .find(|device| device.device == other.device)
            {
                Some(device) => device.merge(other),
                None => self.devices.push(other.clone()),
            }
        }
    }

    /// The mean cycle across the window.
    #[inline]
    pub fn average(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }

        self.sum / self.count
    }

    /// How far a typical cycle in the window sat from its average.
    #[inline]
    pub fn deviation(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }

        let count = self.count as f64;
        let mean = self.sum as f64 / count;
        let variance = (self.sum_squares as f64 / count) - (mean * mean);
        variance.max(0.0).sqrt() as u64
    }
}

/// Every window the server is still keeping, oldest first.
#[derive(Debug, Default, Encode, Decode)]
pub struct TimingsHistoryEvent {
    pub first: u64,
    pub samples: Vec<TimingSample>,
}

impl TimingsHistoryEvent {
    /// Encode for the `cache` table.
    pub fn to_storage(&self) -> Result<Vec<u8>, musli::storage::Error> {
        musli::storage::to_vec(self)
    }

    /// Decode what [`Self::to_storage`] wrote.
    pub fn from_storage(bytes: &[u8]) -> Result<Self, musli::storage::Error> {
        musli::storage::from_slice(bytes)
    }
}

/// The windows published since the last of these, to be appended to the history
/// the client was handed on connect.
#[derive(Debug, Default, Encode, Decode)]
pub struct TimingsWindowsEvent {
    pub first: u64,
    pub samples: Vec<TimingSample>,
}

/// What one device livemix has open has had to put up with, and put the desk
/// through, since it was opened.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DeviceHealth {
    pub device: String,
    pub role: Role,
    pub period: u32,
    pub buffer: u32,
    pub short: u64,
    pub late: u64,
    pub discontinuities: u64,
    pub missed: u64,
    pub dropped: u64,
    pub starved: u64,
    pub slack: Option<u32>,
}

/// One device's troubles **over one published window**, which is what puts it
/// on the same chart as everything else.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DeviceWindow {
    pub device: String,
    pub role: Role,
    pub period: u32,
    pub buffer: u32,
    pub slack: Option<u32>,
    pub short: u64,
    pub late: u64,
    pub discontinuities: u64,
    pub missed: u64,
    pub dropped: u64,
    pub starved: u64,
}

impl DeviceWindow {
    /// Every counter added up, which is what a bar's height is drawn from.
    #[inline]
    pub fn total(&self) -> u64 {
        let DeviceWindow {
            device: _,
            role: _,
            period: _,
            buffer: _,
            slack: _,
            short,
            late,
            discontinuities,
            missed,
            dropped,
            starved,
        } = *self;

        short
            .saturating_add(late)
            .saturating_add(discontinuities)
            .saturating_add(missed)
            .saturating_add(dropped)
            .saturating_add(starved)
    }

    /// This device's totals relative to where they stood at the end of the last
    /// window, which is what one window's worth of trouble *is*.
    pub fn since(health: &DeviceHealth, baseline: Option<&DeviceHealth>) -> DeviceWindow {
        let zero = DeviceHealth {
            device: health.device.clone(),
            role: health.role,
            period: health.period,
            buffer: health.buffer,
            short: 0,
            late: 0,
            discontinuities: 0,
            missed: 0,
            dropped: 0,
            starved: 0,
            slack: None,
        };

        let baseline = baseline.unwrap_or(&zero);

        DeviceWindow {
            device: health.device.clone(),
            role: health.role,
            period: health.period,
            buffer: health.buffer,
            slack: health.slack,
            short: health.short.saturating_sub(baseline.short),
            late: health.late.saturating_sub(baseline.late),
            discontinuities: health
                .discontinuities
                .saturating_sub(baseline.discontinuities),
            missed: health.missed.saturating_sub(baseline.missed),
            dropped: health.dropped.saturating_sub(baseline.dropped),
            starved: health.starved.saturating_sub(baseline.starved),
        }
    }

    /// Fold another window of the **same device** into this one.
    #[inline]
    pub fn merge(&mut self, other: &DeviceWindow) {
        self.short = self.short.saturating_add(other.short);
        self.late = self.late.saturating_add(other.late);
        self.discontinuities = self.discontinuities.saturating_add(other.discontinuities);
        self.missed = self.missed.saturating_add(other.missed);
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.starved = self.starved.saturating_add(other.starved);

        self.period = other.period;
        self.buffer = other.buffer;
        self.role = other.role;

        self.slack = match (self.slack, other.slack) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

/// What every device livemix has open is doing, published together because they
/// are read together: the question is which of them is the problem.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct DevicesHealthEvent {
    pub devices: Vec<DeviceHealth>,
}

/// A coarse, plain-language reason the periodic save of configuration to
/// disk is failing. Not every failure fits one of the named cases; those are
/// [`Other`](Self::Other), told apart from a success only by existing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum PersistProblem {
    /// The database could not be locked for writing, likely because
    /// something else is holding it.
    Locked,
    /// The disk that holds the database has no room left.
    Full,
    /// Some other failure, not one of the above.
    Other,
}

/// Whether saving configuration to disk is currently failing, and roughly
/// why. `None` once a save succeeds again.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct PersistEvent {
    pub problem: Option<PersistProblem>,
}

/// An event emitted to provide diagnostics to the connected client about the
/// state of the DSP by how long it takes to process audio samples.
#[derive(Debug, Encode, Decode)]
pub struct TimingsEvent {
    pub sum: u64,
    pub sum_squares: u64,
    pub count: u64,
    pub min: u64,
    pub max: u64,
    pub health: HealthEvent,
}

/// How many published windows [`TimingsEvent::health`] covers.
pub const HEALTH_WINDOW: usize = 60;

/// DSP health counters. Any non-zero value [`HealthEvent::total`] counts is an
/// audible glitch.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct HealthEvent {
    pub input_xruns: u64,
    pub input_inactive: u64,
    pub output_xruns: u64,
    pub input_size_mismatch: u64,
    pub output_size_mismatch: u64,
    pub output_stalled: u64,
    pub output_inactive: u64,
    #[musli(default)]
    pub output_events_dropped: u64,
    pub track_overruns: u64,
    pub track_underruns: u64,
    pub cycles_skipped: u64,
    pub drift_dropped: u64,
    pub drift_starved: u64,
}

impl HealthEvent {
    /// Whether nothing went wrong. Zero across the board is the reading this is
    /// consulted for, so it is worth a name.
    #[inline]
    pub fn is_clean(&self) -> bool {
        self.total() == 0
    }

    /// Every counter that names a *fault*, added up — which is what anything
    /// reporting whether something went wrong wants rather than what.
    #[inline]
    pub fn total(&self) -> u64 {
        let HealthEvent {
            input_xruns,
            input_inactive: _,
            output_xruns,
            input_size_mismatch,
            output_size_mismatch,
            output_stalled,
            output_inactive,
            output_events_dropped,
            track_overruns,
            track_underruns,
            cycles_skipped,
            drift_dropped,
            drift_starved,
        } = *self;

        input_xruns
            .saturating_add(output_xruns)
            .saturating_add(input_size_mismatch)
            .saturating_add(output_size_mismatch)
            .saturating_add(output_stalled)
            .saturating_add(output_inactive)
            .saturating_add(output_events_dropped)
            .saturating_add(track_overruns)
            .saturating_add(track_underruns)
            .saturating_add(cycles_skipped)
            .saturating_add(drift_dropped)
            .saturating_add(drift_starved)
    }

    /// These counters relative to an earlier `baseline`, per counter, saturating
    /// at zero.
    #[inline]
    pub fn since(&self, baseline: &HealthEvent) -> HealthEvent {
        HealthEvent {
            input_xruns: self.input_xruns.saturating_sub(baseline.input_xruns),
            input_inactive: self.input_inactive.saturating_sub(baseline.input_inactive),
            output_xruns: self.output_xruns.saturating_sub(baseline.output_xruns),
            input_size_mismatch: self
                .input_size_mismatch
                .saturating_sub(baseline.input_size_mismatch),
            output_size_mismatch: self
                .output_size_mismatch
                .saturating_sub(baseline.output_size_mismatch),
            output_stalled: self.output_stalled.saturating_sub(baseline.output_stalled),
            output_inactive: self
                .output_inactive
                .saturating_sub(baseline.output_inactive),
            output_events_dropped: self
                .output_events_dropped
                .saturating_sub(baseline.output_events_dropped),
            cycles_skipped: self.cycles_skipped.saturating_sub(baseline.cycles_skipped),
            track_overruns: self.track_overruns.saturating_sub(baseline.track_overruns),
            track_underruns: self
                .track_underruns
                .saturating_sub(baseline.track_underruns),
            drift_dropped: self.drift_dropped.saturating_sub(baseline.drift_dropped),
            drift_starved: self.drift_starved.saturating_sub(baseline.drift_starved),
        }
    }

    /// Add another window's counters to these.
    #[inline]
    pub fn merge(&mut self, other: &HealthEvent) {
        self.input_xruns = self.input_xruns.saturating_add(other.input_xruns);
        self.input_inactive = self.input_inactive.saturating_add(other.input_inactive);
        self.output_xruns = self.output_xruns.saturating_add(other.output_xruns);
        self.input_size_mismatch = self
            .input_size_mismatch
            .saturating_add(other.input_size_mismatch);
        self.output_size_mismatch = self
            .output_size_mismatch
            .saturating_add(other.output_size_mismatch);
        self.output_stalled = self.output_stalled.saturating_add(other.output_stalled);
        self.output_inactive = self.output_inactive.saturating_add(other.output_inactive);
        self.output_events_dropped = self
            .output_events_dropped
            .saturating_add(other.output_events_dropped);
        self.cycles_skipped = self.cycles_skipped.saturating_add(other.cycles_skipped);
        self.track_overruns = self.track_overruns.saturating_add(other.track_overruns);
        self.track_underruns = self.track_underruns.saturating_add(other.track_underruns);
        self.drift_dropped = self.drift_dropped.saturating_add(other.drift_dropped);
        self.drift_starved = self.drift_starved.saturating_add(other.drift_starved);
    }
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddPortRequest {
    pub direction: Direction,
    pub kind: Kind,
    #[musli(default)]
    pub midi_enabled: bool,
}

/// One of a port's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct PortConfigUpdatedEvent {
    pub port_id: PortId,
    pub key: ConfigKey,
    pub value: Value,
}

/// One of a bus's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct BusConfigUpdatedEvent {
    pub bus_id: BusId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct RemovePortRequest {
    pub direction: Direction,
    pub port_id: PortId,
}

/// Rename a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortConfigRequest {
    pub port_id: PortId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Set a port's channel layout, which is a column rather than a configuration
/// value: how wide a port is decides how much of the graph it occupies.
#[derive(Debug, Encode, Decode)]
pub struct SetPortKindRequest {
    pub port_id: PortId,
    pub kind: Kind,
}

/// Remove a port.
#[derive(Debug, Encode, Decode)]
pub struct ReorderPortRequest {
    pub direction: Direction,
    pub port_id: PortId,
    pub delta: i32,
}

/// Add a new port.
#[derive(Debug, Encode, Decode)]
pub struct AddBusRequest {
    pub kind: Kind,
    #[musli(default)]
    pub midi_enabled: bool,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct RemoveBusRequest {
    pub bus_id: BusId,
}

/// Rename a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusConfigRequest {
    pub bus_id: BusId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Set a bus's channel layout, which is a column rather than a configuration
/// value: how wide the mix is decides what every route through it carries.
#[derive(Debug, Encode, Decode)]
pub struct SetBusKindRequest {
    pub bus_id: BusId,
    pub kind: Kind,
}

/// Remove a bus.
#[derive(Debug, Encode, Decode)]
pub struct ReorderBusRequest {
    pub bus_id: BusId,
    pub delta: i32,
}

/// Add a DCA.
#[derive(Debug, Encode, Decode)]
pub struct AddDcaRequest;

/// Remove a DCA.
#[derive(Debug, Encode, Decode)]
pub struct RemoveDcaRequest {
    pub dca_id: DcaId,
}

/// Rename a DCA, or recolour it.
#[derive(Debug, Encode, Decode)]
pub struct SetDcaConfigRequest {
    pub dca_id: DcaId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Move a DCA within the DCAs.
#[derive(Debug, Encode, Decode)]
pub struct ReorderDcaRequest {
    pub dca_id: DcaId,
    pub delta: i32,
}

/// Put a strip under a DCA, or take it back out.
#[derive(Debug, Encode, Decode)]
pub struct AssignDcaRequest {
    pub dca_id: DcaId,
    pub target: DcaTarget,
    pub assigned: bool,
}

/// Designate an output port as a monitor, or stop it being one.
#[derive(Debug, Encode, Decode)]
pub struct SetPortMonitorRequest {
    pub port_id: PortId,
    pub monitor: bool,
}

/// Arm a strip for recording, or disarm it.
#[derive(Debug, Encode, Decode)]
pub struct SetStripRecordRequest {
    pub target: TrackTarget,
    pub record: bool,
}

/// Add a recording track bound to one strip.
#[derive(Debug, Encode, Decode)]
pub struct AddTrackRequest {
    pub target: Option<TrackTarget>,
    pub insertion: Insertion,
}

/// Rename a track, or recolour it.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackConfigRequest {
    pub track_id: TrackId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Point a track at a different strip, or a different point on one.
///
/// `insertion` carries [`Insertion::Unknown`] to mean "put it where a fresh
/// track on that strip would go", which is what a reset sends; the desk
/// resolves it per strip rather than to any one point. So a server must pass
/// this through as it arrives -- narrowing it with [`Insertion::to_tap`] folds
/// the sentinel onto post-fader before anything can resolve it.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackTapRequest {
    pub track_id: TrackId,
    pub target: Option<TrackTarget>,
    pub insertion: Insertion,
    pub channels: ChannelMap,
}

/// Point a track's playback somewhere other than the strip it taps.
///
/// The feed's `insertion` carries the sentinel for the same reason and with the
/// same requirement as [`SetTrackTapRequest::insertion`].
#[derive(Debug, Encode, Decode)]
pub struct SetTrackFeedRequest {
    pub track_id: TrackId,
    pub feed: Option<TrackFeed>,
}

/// Say what a track does with a take that does not fit where it feeds.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackFoldRequest {
    pub track_id: TrackId,
    pub fold: Fold,
}

/// Say which kinds a track's tap takes: samples, messages, or both.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackCaptureRequest {
    pub track_id: TrackId,
    pub capture: TrackCapture,
}

/// Arm a track, or disarm it.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackArmRequest {
    pub track_id: TrackId,
    pub armed: bool,
}

/// Move a track's playback fader, mute it, or solo it.
#[derive(Debug, Encode, Decode)]
pub struct SetTrackStateRequest {
    pub track_id: TrackId,
    pub gain: f32,
    pub muted: bool,
    pub soloed: bool,
}

/// Remove a track, and every take on it.
#[derive(Debug, Encode, Decode)]
pub struct RemoveTrackRequest {
    pub track_id: TrackId,
}

/// Why a track or snippet edit could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum TrackActionRefusal {
    Missing,
    Recording,
    NotAdjacent,
    Outside,
    DifferentTrack,
}

/// Result of one track or snippet edit.
#[derive(Debug, Encode, Decode)]
pub struct TrackActionResponse {
    pub applied: bool,
    pub refusal: Option<TrackActionRefusal>,
}

/// Result of a batch edit, including items refused while others landed.
#[derive(Debug, Encode, Decode)]
pub struct TrackBatchResponse {
    pub applied: u32,
    pub refused: u32,
    pub refusals: Vec<TrackActionRefusal>,
}

/// Move a track within the tracks.
#[derive(Debug, Encode, Decode)]
pub struct ReorderTrackRequest {
    pub track_id: TrackId,
    pub delta: i32,
}

/// Slide a snippet along its lane.
#[derive(Debug, Encode, Decode)]
pub struct MoveSnippetRequest {
    pub snippet_id: SnippetId,
    pub at: u64,
    pub track_id: Option<TrackId>,
}

/// Move a selection in one history step.
#[derive(Debug, Encode, Decode)]
pub struct MoveSnippetsRequest {
    pub snippets: Vec<MoveSnippetRequest>,
    pub restack: Option<ReorderSnippetRequest>,
}

/// Paste a selection in one history step.
#[derive(Debug, Encode, Decode)]
pub struct CopySnippetsRequest {
    pub snippets: Vec<CopySnippetRequest>,
}

/// Remove a selection in one history step.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSnippetsRequest {
    pub snippets: Vec<SnippetId>,
}

/// Edit the parts touched by one quantize gesture in one history step.
#[derive(Debug, Encode, Decode)]
pub struct EditNotesBatchRequest {
    pub edits: Vec<EditNotesRequest>,
}

/// Admission for each edit, in request order. Successful edits undo together.
#[derive(Debug, Encode, Decode)]
pub struct EditNotesBatchResponse {
    pub taken: Vec<bool>,
}

/// Cut a snippet in two at a point on the transport.
#[derive(Debug, Encode, Decode)]
pub struct CutSnippetRequest {
    pub snippet_id: SnippetId,
    pub at: u64,
}

/// Remove a snippet.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSnippetRequest {
    pub snippet_id: SnippetId,
}

/// Play, stop, record or seek.
#[derive(Debug, Encode, Decode)]
pub struct SetTransportRequest {
    pub command: TransportCommand,
}

/// Load a WAV into a channel's transient player, initially stopped. An active
/// recording starts near its published head and follows until finalized.
/// Relative paths resolve beneath the configured recordings directory.
///
/// `insertion` is where on `target`'s own chain playback is summed in --
/// [`Insertion::Unknown`] resolves to [`TAKE_PLAYER_INSERTION`], so a load with
/// no explicit feed choice lands pre-fader, ahead of everything capturing that
/// channel.
#[derive(Debug, Encode, Decode)]
pub struct LoadTakePlayerRequest {
    pub target: TrackTarget,
    pub path: String,
    pub insertion: Insertion,
}

#[derive(Debug, Encode, Decode)]
pub struct TakePlayerRequest {
    pub target: TrackTarget,
}

#[derive(Debug, Clone, Copy, Encode, Decode)]
pub enum TakePlayerCommand {
    Play,
    /// Pause at the current frame; Play resumes there.
    Stop,
    /// Play from frame zero, independently of the track transport.
    Restart,
    Unload,
    /// Jump to a frame, clamped to what has been recorded so far. Leaves
    /// playing/paused as it was, except that it un-finishes a take that had
    /// played to its end.
    Seek(u64),
    /// Move where on the destination's own chain playback sums in, without
    /// touching position or the playing/paused state.
    SetInsertion(Insertion),
}

/// `revision` is the load this command answers to, echoed back from the
/// [`TakePlayerState`] a load or a previous command last read. A target whose
/// player has since been reloaded, moved or unloaded carries a different
/// revision, so a command for an older one is a stale no-op rather than
/// acting on a replaced player. Zero accepts whatever is there, for a client
/// that has not yet read a revision back.
#[derive(Debug, Encode, Decode)]
pub struct ControlTakePlayerRequest {
    pub target: TrackTarget,
    pub command: TakePlayerCommand,
    pub revision: u64,
}

/// Relocate an already-loaded player to a different destination without
/// unloading it, so its position and playing/paused state ride along instead
/// of restarting. See [`ControlTakePlayerRequest::revision`] for what
/// `revision` guards against.
#[derive(Debug, Encode, Decode)]
pub struct MoveTakePlayerRequest {
    pub from: TrackTarget,
    pub to: TrackTarget,
    pub revision: u64,
}

#[derive(Debug, Encode, Decode)]
pub struct TakePlayerState {
    pub path: String,
    pub rate: u32,
    pub channels: u8,
    pub frames: u64,
    pub position: u64,
    pub playing: bool,
    /// Playback waits while the graph runs at a different sample rate.
    pub rate_mismatch: bool,
    /// Where on the destination's own chain playback is currently summed in.
    pub insertion: Insertion,
    /// The load this state answers to; echo it back on
    /// [`ControlTakePlayerRequest::revision`] or [`MoveTakePlayerRequest::revision`].
    pub revision: u64,
}

#[derive(Debug, Encode, Decode)]
pub struct TakePlayerResponse {
    pub player: Option<TakePlayerState>,
    pub error: Option<TakePlayerError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum TakePlayerError {
    Missing,
    Busy,
    Unreadable,
    NoAudio,
    UnsupportedChannels,
    TooLong,
    Failed,
}

/// Ask for a take's waveform, from `from` onwards.
#[derive(Debug, Encode, Decode)]
pub struct ReorderSnippetRequest {
    pub snippet_id: SnippetId,
    pub delta: i32,
}

/// Pull one edge of a take in or out.
///
/// `at` is where the take begins on the transport and `offset`/`len` are the
/// stretch of the recording it plays. **`lead` is how far into the take that
/// stretch begins**, which is what lets a take be longer than the material it
/// holds: a MIDI take is a container of notes and the empty stretch before
/// them is meaningful. It is `SnippetPart::start` and is zero for every take
/// that begins where its material does.
#[derive(Debug, Encode, Decode)]
pub struct ResizeSnippetRequest {
    pub snippet_id: SnippetId,
    pub at: u64,
    #[musli(default)]
    pub lead: u64,
    pub offset: u64,
    pub len: u64,
}

/// **Join two takes into one, crossfading where they overlap.**
#[derive(Debug, Encode, Decode)]
pub struct JoinSnippetsRequest {
    pub snippets: Vec<SnippetId>,
    pub shape: FadeShape,
}

/// **Take a crossfaded take apart again**, leaving one take per part where each
/// part played.
#[derive(Debug, Encode, Decode)]
pub struct PartSnippetRequest {
    pub snippet_id: SnippetId,
}

/// How a fade travels, on one seam of one take. `part` is the part being
/// crossed *into*, or the part whose own head or tail fade is being shaped.
#[derive(Debug, Encode, Decode)]
pub struct ShapeSnippetRequest {
    pub snippet_id: SnippetId,
    pub part: u32,
    pub shape: FadeShape,
    #[musli(skip_default)]
    pub fade: bool,
}

/// **How long the fade at one end of a take is**, in frames.
#[derive(Debug, Encode, Decode)]
pub struct FadeSnippetRequest {
    pub snippet_id: SnippetId,
    pub part: u32,
    pub tail: bool,
    pub frames: u64,
}

/// **Where one part of a take sits inside it**, which is what dragging a
/// crossfade's control points moves: sliding the later part against the earlier
/// is how the overlap - and so the crossfade - is made longer or shorter.
#[derive(Debug, Encode, Decode)]
pub struct SlidePartRequest {
    pub snippet_id: SnippetId,
    pub part: u32,
    pub start: u64,
}

/// Copy a take.
#[derive(Debug, Encode, Decode)]
pub struct CopySnippetRequest {
    pub snippet_id: SnippetId,
    pub at: u64,
    pub track_id: Option<TrackId>,
}

/// Silence one take, or let it play again.
#[derive(Debug, Encode, Decode)]
pub struct SetSnippetMuteRequest {
    pub snippet_id: SnippetId,
    pub muted: bool,
}

/// Call a take something, or take the name off again -- which falls back to
/// naming it after the recording it plays.
#[derive(Debug, Encode, Decode)]
pub struct SetSnippetNameRequest {
    pub snippet_id: SnippetId,
    pub name: String,
}

/// Step back or forward through the history of take edits.
#[derive(Debug, Encode, Decode)]
pub struct UndoRequest {
    pub redo: bool,
}

/// Reports how much of a history step the desk could apply.
#[derive(Debug, Encode, Decode)]
pub struct UndoResponse {
    pub applied: bool,
    pub partial: bool,
}

#[derive(Debug, Encode, Decode)]
pub struct SnippetPeaksRequest {
    pub from: u32,
    pub to: u32,
    pub snippet_id: SnippetId,
    #[musli(default)]
    pub recording_id: RecordingId,
    pub part: u32,
    pub bucket: u32,
    pub offset: u64,
    pub len: u64,
}

/// How many frames one bucket of the **finest** waveform summary covers.
pub const PEAK_BUCKET: u32 = 64;

/// How many resolutions a waveform summary is kept at.
pub const PEAK_LEVELS: u32 = 12;

/// The resolution a summary is answered at for a client that wants a bucket of
/// `want` frames.
pub fn peak_level(want: u32) -> u32 {
    let want = u64::from(want.max(1));
    let mut level = 0;

    while level + 1 < PEAK_LEVELS && u64::from(PEAK_BUCKET) << (level + 1) <= want {
        level += 1;
    }

    level
}

/// How many frames a bucket covers at [`peak_level`] of `want`.
#[inline]
pub fn peak_bucket(want: u32) -> u32 {
    PEAK_BUCKET
        .checked_shl(peak_level(want))
        .unwrap_or(u32::MAX)
}

/// A take's waveform, from [`SnippetPeaksRequest::from`] onwards.
#[derive(Debug, Encode, Decode)]
pub struct SnippetPeaksResponse {
    pub bucket: u32,
    pub channels: u8,
    pub first: u32,
    pub origin: u64,
    pub min: Vec<f32>,
    pub max: Vec<f32>,
    /// **Whether the desk had anything to answer from.** A take really can be
    /// silent over the stretch asked about, and until this said so a lane could
    /// not tell that apart from a desk that had no directory yet, no such take,
    /// or a summary it could not read - all of which came back as a window of no
    /// samples and drew flat for ever.
    #[musli(default)]
    pub answered: bool,
}

/// **One note of a MIDI take**: where it sounds, for how long, on which
/// channel, and how hard it was struck.
///
/// `at` is counted in frames from the start of the *recording*, not from the
/// start of the take, so a note keeps the same name however the take that shows
/// it is moved or trimmed. That is what lets an editor hand a note straight
/// back in [`EditNotesRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct Note {
    pub at: u64,
    pub len: u64,
    pub channel: u8,
    pub note: u8,
    pub velocity: u8,
}

impl Note {
    /// A shared recording's note belongs to the part containing its onset.
    /// A clipped continuation is visible in later parts but cannot edit the
    /// physical note whose head belongs elsewhere.
    pub fn starts_in(&self, offset: u64, len: u64) -> bool {
        self.at >= offset && self.at < offset.saturating_add(len)
    }

    /// Where the note stops sounding.
    #[inline]
    pub fn end(&self) -> u64 {
        self.at.saturating_add(self.len)
    }

    /// **What names this note and nothing else**: two note-ons of one pitch on
    /// one channel cannot start on the same frame, because the first has to be
    /// released before the second can be struck.
    #[inline]
    pub fn key(&self) -> (u8, u8, u64) {
        (self.channel, self.note, self.at)
    }
}

/// The notes of one take, over the stretch a piano roll asked about.
///
/// Shaped after [`SnippetPeaksRequest`] and for the same reason: the answer is
/// about the stretch the question named, so a reply cannot be about a moment
/// that has since moved. `from` and `to` are frames of the recording.
#[derive(Debug, Encode, Decode)]
pub struct SnippetNotesRequest {
    pub snippet_id: SnippetId,
    pub part: u32,
    #[musli(default)]
    pub recording_id: RecordingId,
    pub offset: u64,
    pub len: u64,
    pub from: u64,
    pub to: u64,
}

/// A take's notes, over the stretch that was asked for.
#[derive(Debug, Encode, Decode)]
pub struct SnippetNotesResponse {
    pub notes: Vec<Note>,
    /// **Whether the desk had anything to answer from**, for the same reason
    /// [`SnippetPeaksResponse::answered`] carries one: a take really can be
    /// empty over the stretch, and until this said so a roll could not tell
    /// that apart from a take it could not read and drew nothing for ever.
    #[musli(default)]
    pub answered: bool,
}

/// **Change what a MIDI take plays.** One request carries a whole gesture - a
/// drag that moved nine notes is nine removals and nine additions - so it is
/// one step of the undo history and one rewrite of the file.
///
/// Every edit an editor can make is this shape. Deleting is a removal with
/// nothing added; moving, resizing and setting a velocity are a removal and an
/// addition of the same note changed.
#[derive(Debug, Encode, Decode)]
pub struct EditNotesRequest {
    pub snippet_id: SnippetId,
    pub part: u32,
    pub remove: Vec<Note>,
    pub add: Vec<Note>,
}

/// **Whether the edit was taken.** A take still being written, a part that is
/// not there, and a file that would not read are all refusals, and an editor
/// that could not tell one from success would leave a gesture drawn that the
/// desk never made. `taken` is false in every one of those cases and the file
/// is unchanged.
#[derive(Debug, Encode, Decode)]
pub struct EditNotesResponse {
    #[musli(default)]
    pub taken: bool,
}

/// Draw a MIDI take, optionally with its first notes. Creating the take and
/// those notes together makes a double-click in an empty editor one undo step.
#[derive(Debug, Encode, Decode)]
pub struct DrawTakeRequest {
    pub track_id: TrackId,
    pub at: u64,
    pub len: u64,
    #[musli(default)]
    pub notes: Vec<Note>,
}

/// **Whether the take was made.** A lane that has gone, a desk with nowhere to
/// keep recordings and a file that would not be written are all refusals, and a
/// pointer told only that the request arrived would leave a stretch drawn that
/// the desk never made.
#[derive(Debug, Encode, Decode)]
pub struct DrawTakeResponse {
    #[musli(default)]
    pub taken: bool,
}

/// Place an existing library recording on a track without copying its file.
#[derive(Debug, Encode, Decode)]
pub struct PlaceLibraryTakeRequest {
    pub recording_id: RecordingId,
    pub track_id: TrackId,
    pub at: u64,
}

/// Whether the library recording was placed on the requested track.
#[derive(Debug, Encode, Decode)]
pub struct PlaceLibraryTakeResponse {
    #[musli(default)]
    pub taken: bool,
}

/// A DCA, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct DcaUpdatedEvent {
    pub dca_id: DcaId,
    pub order: u32,
    pub gain: f32,
    pub mute: bool,
    pub solo: bool,
}

/// One of a DCA's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct DcaConfigUpdatedEvent {
    pub dca_id: DcaId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A DCA has been removed.
#[derive(Debug, Encode, Decode)]
pub struct DcaRemovedEvent {
    pub dca_id: DcaId,
}

/// Update the order of a collection of DCAs.
#[derive(Debug, Encode, Decode)]
pub struct DcasOrderedEvent {
    pub orders: Vec<(DcaId, u32)>,
}

/// One strip has been put under a DCA, or taken back out.
#[derive(Debug, Encode, Decode)]
pub struct DcaAssignedEvent {
    pub dca_id: DcaId,
    pub target: DcaTarget,
    pub assigned: bool,
}

/// Enable or disable spectrum analysis for a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortAnalyzeRequest {
    pub port_id: PortId,
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusAnalyzeRequest {
    pub bus_id: BusId,
    pub analyze: bool,
}

/// Enable or disable spectrum analysis for one source feeding a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputAnalyzeRequest {
    pub bus_id: BusId,
    pub from_port: PortId,
    pub analyze: bool,
}

/// Set the taps a port's meters read. The analyzer reads the one nearest the
/// output.
#[derive(Debug, Encode, Decode)]
pub struct SetPortMeterRequest {
    pub port_id: PortId,
    pub meter: MeterTaps,
}

/// Set the taps a bus's meters read. The analyzer reads the one nearest the
/// output.
#[derive(Debug, Encode, Decode)]
pub struct SetBusMeterRequest {
    pub bus_id: BusId,
    pub meter: MeterTaps,
}

/// The quietest an input trim can be set to, in decibels.
pub const MIN_TRIM_DB: f32 = -24.0;

/// The loudest an input trim can be set to, in decibels. See [`MIN_TRIM_DB`].
pub const MAX_TRIM_DB: f32 = 24.0;

/// [`MIN_TRIM_DB`] as a linear gain.
#[allow(clippy::excessive_precision)]
pub const MIN_TRIM: f32 = 0.063_095_734;

/// [`MAX_TRIM_DB`] as a linear gain. See [`MIN_TRIM`].
pub const MAX_TRIM: f32 = 15.848_932;

/// How wide a strip is, in units. One unit is what the stylesheet calls
/// `$strip-unit`; a strip that has never been resized is [`STRIP_UNITS`] of
/// them, which is the width every strip used to be.
pub const STRIP_UNITS: u32 = 2;

/// Narrow enough that a fader and a meter still fit, and wide enough that a
/// name band is worth reading.
pub const STRIP_UNITS_MIN: u32 = 1;
pub const STRIP_UNITS_MAX: u32 = 8;

/// Coerce a strip width into the supported range.
#[inline]
pub fn clamp_strip_units(units: u32) -> u32 {
    units.clamp(STRIP_UNITS_MIN, STRIP_UNITS_MAX)
}

/// Coerce a linear trim gain into the supported range.
#[inline]
pub fn clamp_trim(trim: f32) -> f32 {
    if trim.is_nan() {
        return 1.0;
    }

    trim.clamp(MIN_TRIM, MAX_TRIM)
}

/// Set the input trim of a port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortTrimRequest {
    pub port_id: PortId,
    pub trim: f32,
}

/// What an output port's gain is when nothing has ever been stored for it:
/// unity, the signal leaving exactly as the strip built it. The documented
/// sentinel for a missing `output-gain` row, not a generic default.
pub const DEFAULT_OUTPUT_GAIN: f32 = 1.0;

/// [`DEFAULT_OUTPUT_GAIN`], for a wire field that arrived without one.
#[inline]
pub fn default_output_gain() -> f32 {
    DEFAULT_OUTPUT_GAIN
}

/// Coerce a linear output gain into the supported range, which is the travel
/// the input trim has: symmetric around unity, so one knob serves both.
#[inline]
pub fn clamp_output_gain(gain: f32) -> f32 {
    if gain.is_nan() {
        return DEFAULT_OUTPUT_GAIN;
    }

    gain.clamp(MIN_TRIM, MAX_TRIM)
}

/// Set the gain an output port applies on the way out to its device, after
/// everything on the strip including its effects.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputGainRequest {
    pub port_id: PortId,
    pub output_gain: f32,
}

/// The longest an output port can hold its signal back, in milliseconds.
pub const MAX_OUTPUT_DELAY_MS: u32 = 2000;

/// Coerce an output delay into the supported range.
#[inline]
pub fn clamp_output_delay(ms: u32) -> u32 {
    ms.min(MAX_OUTPUT_DELAY_MS)
}

/// Set how long an output port holds its signal back on the way to its device.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputDelayRequest {
    pub port_id: PortId,
    pub output_delay: u32,
}

/// Set whether an output port hands its device's latency back upstream, or
/// with `None`, leave it to the desk's latency compensation.
#[derive(Debug, Encode, Decode)]
pub struct SetPortReportLatencyRequest {
    pub port_id: PortId,
    pub report_latency: Option<bool>,
}

/// Set which of a port's channels are inverted.
#[derive(Debug, Encode, Decode)]
pub struct SetPortPolarityRequest {
    pub port_id: PortId,
    pub polarity: Polarity,
}

/// Fully left: the right channel of a stereo target is silent.
pub const MIN_BALANCE: f32 = -1.0;

/// Fully right: the left channel of a stereo target is silent.
pub const MAX_BALANCE: f32 = 1.0;

/// Coerce a balance into the supported range, centring anything unusable.
#[inline]
pub fn clamp_balance(balance: f32) -> f32 {
    if balance.is_nan() {
        return 0.0;
    }

    balance.clamp(MIN_BALANCE, MAX_BALANCE)
}

/// The gain a `balance` applies to one of the two channels it sits between.
#[inline]
pub fn balance_gain(balance: f32, channel: usize) -> f32 {
    match channel {
        0 => (1.0 - balance).min(1.0),
        1 => (1.0 + balance).min(1.0),
        _ => 1.0,
    }
}

/// Set the balance of a stereo port.
#[derive(Debug, Encode, Decode)]
pub struct SetPortBalanceRequest {
    pub port_id: PortId,
    pub balance: f32,
}

/// Set the balance of a bus, across its own channels.
#[derive(Debug, Encode, Decode)]
pub struct SetBusBalanceRequest {
    pub bus_id: BusId,
    pub balance: f32,
}

/// Set the balance of one source feeding a bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputBalanceRequest {
    pub bus_id: BusId,
    pub from_port: PortId,
    pub balance: f32,
}

/// Set the pre/post-fader tap point for a bus input's meter (and its analyzer).
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputMeterRequest {
    pub bus_id: BusId,
    pub from_port: PortId,
    pub meter: Insertion,
}

/// Set which source channels feed which channels of the bus.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputChannelsRequest {
    pub bus_id: BusId,
    pub from_port: PortId,
    pub channels: ChannelMap,
}

/// Set which bus channels feed which channels of a destination port.
#[derive(Debug, Encode, Decode)]
pub struct SetBusOutputChannelsRequest {
    pub bus_id: BusId,
    pub to_port: PortId,
    pub channels: ChannelMap,
}

/// Set which source channels feed which channels of an output port, straight,
/// with no bus in between. See [`PortOutputUpdatedEvent`].
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputChannelsRequest {
    pub from_port: PortId,
    pub to_port: PortId,
    pub channels: ChannelMap,
}

/// Set the point a direct out reads its source strip at.
#[derive(Debug, Encode, Decode)]
pub struct SetPortOutputInsertionRequest {
    pub from_port: PortId,
    pub to_port: PortId,
    pub insertion: Insertion,
}

/// Set the pre/post-fader point a bus input reads its source at.
#[derive(Debug, Encode, Decode)]
pub struct SetBusInputInsertionRequest {
    pub bus_id: BusId,
    pub from_port: PortId,
    pub insertion: Insertion,
}

/// Instantiate a plugin at the end of one of a host's two chains.
#[derive(Debug, Encode, Decode)]
pub struct AddPluginRequest {
    pub host: ChainHost,
    pub kind: PluginKind,
    pub insertion: Insertion,
    pub position: u32,
}

/// Remove a plugin and everything it had configured.
#[derive(Debug, Encode, Decode)]
pub struct RemovePluginRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
}

/// What a drop does with the plugin it is carrying.
#[derive(Debug, Encode, Decode, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    #[musli(Text, name = "move")]
    Move,
    #[musli(Text, name = "copy")]
    Copy,
}

/// Put a plugin in an exact gap of an exact chain.
#[derive(Debug, Encode, Decode)]
pub struct PlacePluginRequest {
    pub from: ChainHost,
    pub plugin_id: PluginId,
    pub to: ChainHost,
    pub insertion: Insertion,
    pub position: u32,
    pub transfer: Transfer,
}

/// Bypass or engage a plugin, leaving it in its chain either way.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginEnabledRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub enabled: bool,
}

/// Read one of a plugin's inputs off another port, or off nothing again.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginKeyRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub key: PluginKey,
}

/// Join one of a plugin's own ports to the chain it stands in, or take it off.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginChainPortRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub side: Direction,
    pub index: u8,
    pub joined: bool,
}

/// Wire the chain to one of a plugin's own ports channel by channel.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginChainChannelsRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub side: Direction,
    pub index: u8,
    pub channels: ChannelMap,
}

/// Run a plugin at a width of its own, or at the strip's again.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginWidthRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub width: PluginWidth,
}

/// Call a plugin something, or take the name off again.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginNameRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub name: String,
}

/// Deliver one of a plugin's outputs to an output port, or stop delivering it.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginTapRequest {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub output: u8,
    pub to: TapTarget,
    pub channels: ChannelMap,
}

/// Set one of a plugin's settings.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginSettingRequest<'de> {
    pub host: ChainHost,
    pub plugin_id: PluginId,
    pub key: &'de str,
    pub value: Value,
}

/// Incrementally configure one rendered analyzer view.
#[derive(Debug, Encode, Decode)]
pub struct SetAnalyzerSettingRequest<'de> {
    pub view_id: u32,
    pub target: Option<SampleTarget>,
    pub insertion: Insertion,
    pub key: &'de str,
    pub value: Value,
}

/// Start or stop receiving what arrives at every strip, as
/// [`SampleTarget::Arriving`] samples.
#[derive(Debug, Encode, Decode)]
pub struct WatchArrivingRequest {
    pub watch: bool,
}

/// Stop considering a rendered analyzer view's requirements.
#[derive(Debug, Encode, Decode)]
pub struct RemoveAnalyzerViewRequest {
    pub view_id: u32,
}

/// Say that a rendered view is reading what one plugin's outputs are producing.
#[derive(Debug, Encode, Decode)]
pub struct SetPluginOutViewRequest {
    pub view_id: u32,
    pub host: ChainHost,
    pub plugin_id: PluginId,
    /// Whether the view also draws the plugin's live plot, which is the only
    /// thing its [`PluginLevels`] are taken for.
    pub levels: bool,
}

/// Stop rendering outputs for one view's sake.
#[derive(Debug, Encode, Decode)]
pub struct RemovePluginOutViewRequest {
    pub view_id: u32,
}

/// Store one application-level JSON configuration value.
#[derive(Debug, Encode, Decode)]
pub struct SetConfigRequest {
    pub key: ConfigKey,
    pub value: Value,
    pub scope: ConfigScope,
    pub seq: u64,
}

/// Forget one application-level configuration value.
#[derive(Debug, Encode, Decode)]
pub struct RemoveConfigRequest {
    pub seq: u64,
    pub key: ConfigKey,
    pub scope: ConfigScope,
}

/// Ask what one keyed table's row actually holds.
#[derive(Debug, Encode, Decode)]
pub struct RawConfigRequest {
    pub target: RawTarget,
}

/// Delete one row of a raw view: forget an optional setting, or put one that
/// always has a value back to its default. See [`RawTarget::removal`].
#[derive(Debug, Encode, Decode)]
pub struct RemoveRawRequest {
    pub target: RawTarget,
    pub key: ConfigKey,
}

/// One stored setting: the key it is keyed by, and the payload kept against it.
#[derive(Debug, Encode, Decode)]
pub struct RawEntry {
    pub key: ConfigKey,
    pub value: Value,
}

/// What [`RawConfigRequest`] found.
#[derive(Debug, Encode, Decode)]
pub struct RawConfigResponse {
    pub present: bool,
    pub entries: Vec<RawEntry>,
}

/// Write the chosen sections of the desk out as a desk file. What the session
/// holds for itself is read from the session that asked.
#[derive(Debug, Encode, Decode)]
pub struct ExportDeskRequest {
    pub sections: Vec<DeskSection>,
    /// The mixers to write, where not every one: the file then says it holds
    /// only some of them.
    pub mixers: Option<Vec<MixId>>,
}

/// The file [`ExportDeskRequest`] asked for, as text.
#[derive(Debug, Encode, Decode)]
pub struct ExportDeskResponse {
    pub json: String,
}

/// Bring the chosen sections of a desk file into the desk.
#[derive(Debug, Encode, Decode)]
pub struct ImportDeskRequest {
    pub json: String,
    pub sections: Vec<DeskSection>,
    pub mode: DeskImportMode,
    /// The mixer the import was opened from. Replacing with a file that
    /// holds exactly one mixer puts that mixer here, leaving every other one.
    pub into: Option<MixId>,
}

/// Whether [`ImportDeskRequest`] was taken; nothing of a refused file is.
#[derive(Debug, Encode, Decode)]
pub struct ImportDeskResponse {
    pub refused: Option<DeskImportRefusal>,
    /// The whole desk as it stood just before the import, as a desk file to
    /// put it back with by replacing every section. Empty where nothing was
    /// imported.
    pub undo: String,
}

/// Why a desk file was not imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum DeskImportRefusal {
    Malformed,
    Newer,
}

impl From<DeskFileError> for DeskImportRefusal {
    #[inline]
    fn from(error: DeskFileError) -> Self {
        match error {
            DeskFileError::Malformed => Self::Malformed,
            DeskFileError::Newer => Self::Newer,
        }
    }
}

/// Create a session.
#[derive(Debug, Encode, Decode)]
pub struct AddSessionRequest;

/// The one response in the API that is not [`Empty`]: whoever made a session is
/// about to join it, and the identifier is not something they could work out
/// from the events that follow.
#[derive(Debug, Encode, Decode)]
pub struct AddSessionResponse {
    pub session_id: SessionId,
}

/// Store one of a session's configuration values: its name, or one of its two
/// colours.
#[derive(Debug, Encode, Decode)]
pub struct SetSessionConfigRequest {
    pub session_id: SessionId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Why a session action could not be applied.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum SessionRefusal {
    /// Another client removed the requested session first.
    Missing,
    /// The request did not name a usable session item or setting.
    Invalid,
    /// The default session is always present and cannot be removed.
    Protected,
}

/// Whether a session setting changed, and why not when the session was stale.
#[derive(Debug, Encode, Decode)]
pub struct SetSessionConfigResponse {
    pub changed: bool,
    pub refusal: Option<SessionRefusal>,
}

/// Put one made thing — a mixer, a control surface — into another session.
#[derive(Debug, Encode, Decode)]
pub struct SendToSessionRequest {
    pub session_id: SessionId,
    pub item: SessionItem,
    pub value: Value,
}

/// Where the item landed, or that it did not.
#[derive(Debug, Encode, Decode)]
pub struct SendToSessionResponse {
    pub landed: Option<SessionItem>,
    pub refusal: Option<SessionRefusal>,
}

/// Remove a session, and everything it was showing with it.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSessionRequest {
    pub session_id: SessionId,
}

/// Whether a session was removed, and why not when its id was stale.
#[derive(Debug, Encode, Decode)]
pub struct RemoveSessionResponse {
    pub removed: bool,
    pub refusal: Option<SessionRefusal>,
}

/// Join a session, leaving whichever one the client was in.
#[derive(Debug, Encode, Decode)]
pub struct JoinSessionRequest {
    pub session_id: SessionId,
}

/// Whether the requested session was joined, and why not when it was stale.
#[derive(Debug, Encode, Decode)]
pub struct JoinSessionResponse {
    pub joined: bool,
    pub refusal: Option<SessionRefusal>,
}

/// Write the graph's forced quantum and rate now, once.
#[derive(Debug, Encode, Decode)]
pub struct ForceQuantumRequest {
    pub quantum: Option<u32>,
    #[musli(default)]
    pub rate: Option<u32>,
}

/// Wait for the next thing a controller sends, and map it onto a control.
#[derive(Debug, Encode, Decode)]
pub struct SetMidiLearnRequest {
    #[musli(default)]
    pub control: Option<ControlAddress>,
    #[musli(skip_default)]
    pub binding: Option<MidiBindingId>,
}

/// How long an arming lasts before it lapses, in milliseconds.
pub const MIDI_LEARN_TIMEOUT_MS: u64 = 30_000;

/// What livemix is waiting to learn, if anything.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct MidiLearnEvent {
    #[musli(default)]
    pub control: Option<ControlAddress>,
}

/// Tell every MIDI destination to stop, now.
#[derive(Debug, Encode, Decode)]
pub struct MidiPanicRequest;

/// Turn the virtual instrument's fake input device on or off. On, the desk
/// carries an input port named for it, and it is offered everywhere a real
/// input port is; off, it is nowhere.
#[derive(Debug, Encode, Decode)]
pub struct SetVirtualInstrumentRequest {
    pub enabled: bool,
}

/// Virtual-instrument strike: nonzero velocity is MIDI 1.0 note-on, zero note-off.
/// `channel` is the zero-based MIDI channel, retained for the matching release.
/// The server owns keys by connection and releases only that connection's keys
/// on disconnect, including browser reloads and network loss.
#[derive(Debug, Encode, Decode)]
pub struct VirtualNoteRequest {
    pub channel: u8,
    pub note: u8,
    pub velocity: u8,
}

/// Piano-roll audition on MIDI channel zero, matching the notes the roll writes.
/// Nonzero velocity strikes; zero releases. Only the lane is named: the server
/// owns routing and matching releases even when the destination changes. Keys
/// belong to the connection and are released on disconnect.
#[derive(Debug, Encode, Decode)]
pub struct AuditionNoteRequest {
    pub track_id: TrackId,
    pub note: u8,
    pub velocity: u8,
}

/// Stop this server and start it again from the executable on disk.
#[derive(Debug, Encode, Decode)]
pub struct RestartRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RestartRefusal {
    LaunchFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct RestartResponse {
    pub refusal: Option<RestartRefusal>,
}

/// Show the server's log directory in its own machine's file browser.
#[derive(Debug, Encode, Decode)]
pub struct OpenLogsRequest;

/// **The folders inside one folder on the desk's own machine**, for picking a
/// folder from a browser that may be on another machine. A folder is named
/// with forward slashes and without a leading one, the same as a Library
/// folder: `home/me/Music` on Linux, `C:/Users/me` on Windows, and the empty
/// name for the top of the machine. Only folders are listed, never files.
#[derive(Debug, Encode, Decode)]
pub struct ListFoldersRequest {
    pub folder: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ListFoldersRefusal {
    /// The folder could be found but not read.
    Unreadable,
}

/// A folder of the desk's user that a picker offers as a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum PlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
}

impl PlaceKind {
    /// Every place, in the order a picker offers them.
    pub const ALL: [PlaceKind; 7] = [
        PlaceKind::Home,
        PlaceKind::Desktop,
        PlaceKind::Documents,
        PlaceKind::Downloads,
        PlaceKind::Music,
        PlaceKind::Pictures,
        PlaceKind::Videos,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct FolderPlace {
    pub kind: PlaceKind,
    pub folder: String,
}

/// The folder that was listed, which is the nearest one that exists when the
/// asked-for folder does not, where it is on the desk's machine, the folders
/// inside it by their full names, and the user's own folders that exist, as
/// shortcuts.
#[derive(Debug, Clone, Default, PartialEq, Encode, Decode)]
pub struct ListFoldersResponse {
    pub folder: String,
    pub path: String,
    pub folders: Vec<String>,
    pub places: Vec<FolderPlace>,
    pub refusal: Option<ListFoldersRefusal>,
}

/// How serious one line of the log is.
#[derive(Debug, Default, Encode, Decode, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    #[musli(Text, name = "error")]
    Error,
    #[musli(Text, name = "warn")]
    Warn,
    #[musli(Text, name = "info")]
    #[default]
    Info,
    #[musli(Text, name = "debug")]
    Debug,
    #[musli(Text, name = "trace")]
    Trace,
}

impl LogLevel {
    /// Every level, most serious first, which is the order a filter offers them
    /// in: the answers below one are the ones it also lets through.
    pub const ALL: [LogLevel; 5] = [
        LogLevel::Error,
        LogLevel::Warn,
        LogLevel::Info,
        LogLevel::Debug,
        LogLevel::Trace,
    ];

    /// What this level is called where a name is wanted rather than a
    /// translation: the `data-level` a browser test reads, and the word the
    /// stylesheet colours a row by.
    pub const fn key(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }
}

/// One line the running server has logged.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct LogEntry {
    pub seq: u64,
    pub at: u64,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
}

/// Ask for whatever the running server has logged since [`LogsRequest::after`].
#[derive(Debug, Encode, Decode)]
pub struct LogsRequest {
    pub after: u64,
}

/// The tail of the log, and what is no longer in it.
#[derive(Debug, Default, Encode, Decode)]
pub struct LogsResponse {
    pub entries: Vec<LogEntry>,
    pub missed: u64,
    pub next: u64,
}

/// An error the editor could not handle itself, reported so it becomes part
/// of the server's own log rather than a mechanism of its own.
#[derive(Debug, Encode, Decode)]
pub struct ClientErrorRequest {
    pub message: String,
}

/// Where [`ClientErrorRequest`] landed, so the browser that sent it can point
/// back at the row.
#[derive(Debug, Encode, Decode)]
pub struct ClientErrorResponse {
    pub seq: u64,
}

/// How many bytes of one message are kept.
pub const MIDI_EVENT_BYTES: usize = 16;

/// **What a line of MIDI traffic is filed under.**
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum MidiSubject {
    Controller { id: ControllerId },
    Port { id: PortId },
    Bus { id: BusId },
}

impl MidiSubject {
    /// The controller this is, where it is one. What reads a message in a
    /// vocabulary rather than as bytes; a port has none and is drawn raw.
    #[inline]
    pub fn controller(self) -> Option<ControllerId> {
        match self {
            MidiSubject::Controller { id } => Some(id),
            MidiSubject::Port { .. } | MidiSubject::Bus { .. } => None,
        }
    }
}

/// Written so a window narrowed to one subject can be stored and read back.
impl fmt::Display for MidiSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MidiSubject::Controller { id } => write!(f, "controller:{id}"),
            MidiSubject::Port { id } => write!(f, "port:{id}"),
            MidiSubject::Bus { id } => write!(f, "bus:{id}"),
        }
    }
}

/// A subject that is not one of the two kinds, or whose id does not parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseMidiSubjectError;

impl fmt::Display for ParseMidiSubjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a MIDI subject")
    }
}

impl core::error::Error for ParseMidiSubjectError {}

impl FromStr for MidiSubject {
    type Err = ParseMidiSubjectError;

    fn from_str(string: &str) -> Result<Self, Self::Err> {
        let (kind, id) = string.split_once(':').ok_or(ParseMidiSubjectError)?;

        match kind {
            "controller" => Ok(MidiSubject::Controller {
                id: id.parse().map_err(|_| ParseMidiSubjectError)?,
            }),
            "port" => Ok(MidiSubject::Port {
                id: id.parse().map_err(|_| ParseMidiSubjectError)?,
            }),
            "bus" => Ok(MidiSubject::Bus {
                id: id.parse().map_err(|_| ParseMidiSubjectError)?,
            }),
            _ => Err(ParseMidiSubjectError),
        }
    }
}

/// One MIDI message a device on this desk sent.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiEvent {
    pub seq: u64,
    pub at: u64,
    pub subject: MidiSubject,
    pub port: PortId,
    pub data: Vec<u8>,
    pub len: u32,
}

/// What one control of one source is doing now.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiState {
    pub control: MidiControl,
    pub port: PortId,
    pub value: i32,
    pub held: bool,
    pub at: u64,
}

/// One source, and what it is doing.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct MidiSource {
    pub subject: MidiSubject,
    pub label: String,
    pub count: u64,
    pub at: u64,
    pub state: Vec<MidiState>,
}

/// Ask for whatever a device has sent since [`MidiMonitorRequest::after`].
#[derive(Debug, Encode, Decode)]
pub struct MidiMonitorRequest {
    pub after: u64,
}

/// Forget where one source's controls are, leaving every message it sent in the
/// log.
#[derive(Debug, Encode, Decode)]
pub struct ClearControllerStateRequest {
    pub subject: MidiSubject,
}

/// Throw away everything the desk has kept about what its devices have sent.
#[derive(Debug, Encode, Decode)]
pub struct ClearMidiMonitorRequest;

/// Where the desk's numbering stands now that it is keeping nothing.
#[derive(Debug, Default, Encode, Decode)]
pub struct ClearMidiMonitorResponse {
    pub next: u64,
}

/// What has been sent, and what is being sent.
#[derive(Debug, Default, Encode, Decode)]
pub struct MidiMonitorResponse {
    pub events: Vec<MidiEvent>,
    pub sources: Vec<MidiSource>,
    pub missed: bool,
    pub next: u64,
    pub now: u64,
}

/// Where this server is listening, and what it could listen on instead.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum PeerState {
    #[default]
    Connecting,
    Connected,
    Down,
    Refused,
}

impl PeerState {
    /// A short, stable word for it — what a browser test reaches for, and what a
    /// stylesheet colours by. Not what a person reads: that is localised.
    pub fn short(self) -> &'static str {
        match self {
            PeerState::Connecting => "connecting",
            PeerState::Connected => "connected",
            PeerState::Down => "down",
            PeerState::Refused => "refused",
        }
    }
}

/// Where every configured link stands.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct PeersEvent {
    pub peers: Vec<PeerLink>,
}

/// Where one configured link stands, and how it is carrying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct PeerLink {
    pub id: PeerId,
    pub state: PeerState,
    pub fast: bool,
    pub faults: PeerFaults,
}

/// What one link has failed to carry, counted since the conversation began.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct PeerFaults {
    pub lost: u64,
    pub late: u64,
    pub dropped: u64,
}

impl PeerFaults {
    /// Whether there is anything here to say.
    #[inline]
    pub fn any(&self) -> bool {
        self.lost > 0 || self.late > 0 || self.dropped > 0
    }

    /// Everything that did not arrive or was not taken, as one number.
    #[inline]
    pub fn total(&self) -> u64 {
        self.lost
            .saturating_add(self.late)
            .saturating_add(self.dropped)
    }
}

/// Reported rather than derived from the stored setting, and reported in three
/// parts, because those are three different questions: what is *in force*, what
/// this process was *launched* with, and what this machine can be reached *at*.
/// A client that only knew the stored row could not tell a setting that has been
/// applied from one that is waiting for a restart.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ServerEvent {
    pub bound: String,
    pub launched: Option<Bind>,
    #[musli(default)]
    pub binding: Option<Bind>,
    #[musli(default)]
    pub overridden: bool,
    pub addresses: Vec<ServerAddress>,
    pub satellite: bool,
    pub logs: Option<String>,
    #[musli(default)]
    pub datagrams: Option<u16>,
}

/// One address this machine can be reached at.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct ServerAddress {
    pub name: String,
    pub address: String,
    pub loopback: bool,
}

/// Install or remove livemix's autostart entry.
#[derive(Debug, Encode, Decode)]
pub struct SetAutostartRequest {
    pub enabled: bool,
}

/// Why an autostart entry could not be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum AutostartRefusal {
    Unsupported,
    ResolvingExecutable,
    CreatingDirectory,
    WritingEntry,
    RemovingEntry,
    Failed,
}

/// Whether an autostart change was applied, and its stable refusal category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct SetAutostartResponse {
    pub refusal: Option<AutostartRefusal>,
}

/// Whether livemix starts with the desktop session, as the platform currently
/// has it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct AutostartEvent {
    pub supported: bool,
    pub enabled: bool,
}

/// How livemix's audio thread came by the priority it is running at.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, tag = "type")]
pub enum Realtime {
    #[default]
    #[musli(Text, name = "normal")]
    Normal,
    #[musli(Text, name = "direct")]
    Direct,
    #[musli(Text, name = "rtkit")]
    Rtkit,
    #[musli(Text, name = "denied")]
    Denied,
    #[musli(Text, name = "pro-audio")]
    ProAudio,
}

/// A latency as the graph reports it: a range in each of the three units
/// PipeWire counts latency in, which add up.
#[derive(Debug, Default, Clone, Copy, PartialEq, Encode, Decode)]
pub struct LatencySpan {
    pub min_quantum: f32,
    pub max_quantum: f32,
    pub min_rate: i32,
    pub max_rate: i32,
    pub min_ns: i64,
    pub max_ns: i64,
}

impl LatencySpan {
    /// The range in nanoseconds, at a quantum of `quantum` frames and a rate
    /// of `rate`. A part counted in a unit the clock does not say is left out.
    pub fn nanos(&self, quantum: Option<u32>, rate: Option<u32>) -> (i64, i64) {
        let Some(rate) = rate.filter(|&rate| rate != 0) else {
            return (self.min_ns, self.max_ns);
        };

        let frames = |q: f32, r: i32| {
            let quantum = quantum.map_or(0.0, |quantum| f64::from(q) * f64::from(quantum));
            let frames = quantum + f64::from(r);
            (frames * 1e9 / f64::from(rate)) as i64
        };

        (
            self.min_ns
                .saturating_add(frames(self.min_quantum, self.min_rate)),
            self.max_ns
                .saturating_add(frames(self.max_quantum, self.max_rate)),
        )
    }
}

/// What the audio backend knows of one port's latency.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct PortLatency {
    #[musli(default)]
    pub automatic_delay_ms: f32,
    #[musli(default)]
    pub automatic_delay_available: bool,
    #[musli(default)]
    pub devices: Vec<LatencyDevice>,
    pub port_id: PortId,
    /// On an output, what the devices it is linked to report, or `None` where
    /// nothing linked has said.
    pub device: Option<LatencySpan>,
    /// On an output, whether its latency is handed back upstream, once its
    /// override and the desk's latency compensation have been settled.
    pub reported: bool,
    /// What this strip hands upstream, including selection, delay and policy.
    pub stated: Option<LatencySpan>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct LatencyDevice {
    /// Persistent PipeWire node name; numeric graph IDs change on reconnect.
    pub name: String,
    pub description: String,
    pub latency: Option<LatencySpan>,
}

/// Every port's latency, as the audio backend last worked it out.
#[derive(Debug, Default, Clone, PartialEq, Encode, Decode)]
pub struct LatencyEvent {
    pub ports: Vec<PortLatency>,
}

/// What the graph clock is doing, and what the daemon's settings say it may do.
#[derive(Debug, Default, Clone, PartialEq, Eq, Encode, Decode)]
pub struct GraphClockEvent {
    pub quantum: Option<u32>,
    pub rate: Option<u32>,
    pub format: Option<String>,
    pub default_quantum: Option<u32>,
    pub default_rate: Option<u32>,
    pub forced_quantum: Option<u32>,
    pub forced_rate: Option<u32>,
    pub min_quantum: Option<u32>,
    pub max_quantum: Option<u32>,
    pub quantum_limit: Option<u32>,
    pub writable: bool,
    pub realtime_supported: bool,
    pub realtime_wanted: bool,
    pub realtime: Realtime,
    pub backends: Vec<AudioBackendStatus>,
    pub backend_wanted: Option<AudioBackendKind>,
    pub backend: Option<AudioBackendKind>,
}

/// A plugin has been added, moved, or otherwise changed structurally.
#[derive(Debug, Encode, Decode)]
pub struct PluginUpdatedEvent {
    pub host: ChainHost,
    pub id: PluginId,
    pub kind: PluginKind,
    pub name: String,
    pub insertion: Insertion,
    pub order: u32,
    pub enabled: bool,
    pub width: PluginWidth,
    pub settings: Vec<(String, Value)>,
    pub keys: Vec<PluginKey>,
    pub ports: ChainPorts,
    pub taps: Vec<PluginTap>,
}

/// A plugin has been removed.
#[derive(Debug, Encode, Decode)]
pub struct PluginRemovedEvent {
    pub host: ChainHost,
    pub id: PluginId,
}

/// An application-level JSON configuration value was loaded or changed.
#[derive(Debug, Encode, Decode)]
pub struct ConfigUpdatedEvent {
    pub key: ConfigKey,
    pub value: Value,
    pub scope: ConfigScope,
}

/// An application-level configuration value is gone.
#[derive(Debug, Encode, Decode)]
pub struct ConfigRemovedEvent {
    pub key: ConfigKey,
    pub scope: ConfigScope,
}

/// A session exists, or has been created.
#[derive(Debug, Encode, Decode)]
pub struct SessionUpdatedEvent {
    pub session_id: SessionId,
}

/// One of a session's configuration values, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct SessionConfigUpdatedEvent {
    pub session_id: SessionId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A session has been removed. Any client that was in it has been moved to
/// [`SessionId::DEFAULT`] and told so with its own [`SessionJoinedEvent`].
#[derive(Debug, Encode, Decode)]
pub struct SessionRemovedEvent {
    pub session_id: SessionId,
}

/// The receiving client is now in this session.
#[derive(Debug, Encode, Decode)]
pub struct SessionJoinedEvent {
    pub session_id: SessionId,
}

/// How many clients are in each session.
#[derive(Debug, Encode, Decode)]
pub struct SessionsPresenceEvent {
    pub counts: Vec<(SessionId, u32)>,
}

/// What a dynamics plugin is doing to the signal right now, for the transfer
/// curve's operating point. Sent only for plugins some view is drawing the
/// live plot of ([`SetPluginOutViewRequest::levels`]).
#[derive(Debug, Default, Clone, Copy, Encode, Decode)]
pub struct PluginLevels {
    pub input: f32,
    pub output: f32,
    pub detector: f32,
    pub reduction: f32,
}

/// Add a persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Encode, Decode)]
pub struct AddGraphLinkRequest {
    pub port: PortId,
    pub target: LinkTarget,
    pub rule: Rule,
}

/// Change how a device rule lays its devices over its strip. Refused on a
/// port rule.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkLayoutRequest {
    pub id: GraphLinkId,
    pub layout: Layout,
}

/// Turn what a device rule wires for one device into port rules, toggling
/// the `(strip channel, device port)` wires named on the way. An empty toggle
/// writes the device rule's wires as they are.
#[derive(Debug, Encode, Decode)]
pub struct RemapGraphLinkRequest {
    pub id: GraphLinkId,
    pub node: GlobalId,
    pub toggle: Vec<(u32, GlobalId)>,
}

/// Change what an existing graph link is looking for.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkRuleRequest {
    pub id: GraphLinkId,
    pub rule: Rule,
}

/// Remove a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct RemoveGraphLinkRequest {
    pub id: GraphLinkId,
}

/// Take down every link this rule made and ask for them again.
#[derive(Debug, Encode, Decode)]
pub struct ReapplyGraphLinkRequest {
    pub id: GraphLinkId,
}

/// Enable or disable a persistent graph link.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkEnabledRequest {
    pub id: GraphLinkId,
    pub enabled: bool,
}

/// Make a persistent graph link exclusive, or not.
#[derive(Debug, Encode, Decode)]
pub struct SetGraphLinkExclusiveRequest {
    pub id: GraphLinkId,
    pub exclusive: bool,
}

/// A graph link has been added or updated.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkUpdatedEvent {
    pub id: GraphLinkId,
    pub port: PortId,
    pub target: LinkTarget,
    pub direction: Direction,
    pub rule: Rule,
    pub enabled: bool,
    pub exclusive: bool,
    /// Whether the daemon is currently refusing the link this rule asks for.
    pub failed: bool,
    /// Whether the app at the other end links there on its own, so the rule
    /// is not needed.
    pub links_itself: bool,
    /// The nodes the rule matches that are linked somewhere besides its
    /// strip.
    pub also_linked: Vec<AlsoLinked>,
}

/// A node a rule matches that is linked somewhere besides the rule's strip.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct AlsoLinked {
    pub node: GlobalId,
    pub elsewhere: Vec<Elsewhere>,
    /// Why livemix linked an app itself rather than moving it to the strip,
    /// which would have taken it off wherever else it plays. `None` for an app
    /// livemix moved and for anything that is not an app.
    pub unmoved: Option<Unmoved>,
}

/// Where else a node a rule matches is linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[musli(Text, tag = "type", name_all = "kebab-case")]
pub enum Elsewhere {
    /// Another livemix strip.
    Strip { port: PortId },
    /// A node outside livemix.
    Node { node: GlobalId },
}

/// Why livemix linked an app to a strip itself instead of moving it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum Unmoved {
    /// The strip is not a virtual device, and only a device can take an app.
    NotDevice,
    /// The app does not let itself be moved.
    Refuses,
    /// The rule takes only some of the app's channels.
    Partial,
    /// The strip is set to link apps directly.
    LinkDirectly,
}

/// A graph link has been removed.
#[derive(Debug, Encode, Decode)]
pub struct GraphLinkRemovedEvent {
    pub id: GraphLinkId,
}

/// A link somebody else made, joining one channel of a livemix port to a port
/// out in the graph.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct ForeignLink {
    pub id: GlobalId,
    pub port: PortId,
    pub channel: u32,
    pub peer: GlobalId,
}

/// Every foreign link livemix can currently see, as one set.
#[derive(Debug, Encode, Decode)]
pub struct ForeignLinksEvent {
    pub links: Vec<ForeignLink>,
}

/// One device another machine is sharing, as this one currently sees it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct SharedDevice {
    pub machine: MachineId,
    pub controller: ControllerId,
    pub name: String,
    pub feedback: bool,
    pub driven_by: Option<MachineId>,
}

/// Every device every joined machine is currently sharing, as one set.
#[derive(Debug, Encode, Decode)]
pub struct SharedDevicesEvent {
    pub devices: Vec<SharedDevice>,
}

/// An object has left the PipeWire graph.
#[derive(Debug, Encode, Decode)]
pub struct GraphObjectRemovedEvent {
    pub id: GlobalId,
}

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
#[derive(Debug, Encode, Decode)]
pub enum StateEvent {
    Connected,
    Started,
    PortUpdated(PortUpdatedEvent),
    #[musli(Text, name = "port-config-updated")]
    PortConfigUpdated(PortConfigUpdatedEvent),
    PortRemoved(PortRemovedEvent),
    BusUpdated(BusUpdatedEvent),
    #[musli(Text, name = "bus-config-updated")]
    BusConfigUpdated(BusConfigUpdatedEvent),
    BusRemoved(BusRemovedEvent),
    BusInputUpdated(BusInputUpdatedEvent),
    BusOutputUpdated(BusOutputUpdatedEvent),
    #[musli(Text, name = "port-output-updated")]
    PortOutputUpdated(PortOutputUpdatedEvent),
    #[musli(Text, name = "dca-updated")]
    DcaUpdated(DcaUpdatedEvent),
    #[musli(Text, name = "dca-config-updated")]
    DcaConfigUpdated(DcaConfigUpdatedEvent),
    #[musli(Text, name = "dca-removed")]
    DcaRemoved(DcaRemovedEvent),
    #[musli(Text, name = "dca-assigned")]
    DcaAssigned(DcaAssignedEvent),
    PortsOrdered(PortsOrderedEvent),
    BusesOrdered(BusesOrderedEvent),
    #[musli(Text, name = "dcas-ordered")]
    DcasOrdered(DcasOrderedEvent),
    TimingsUpdated(TimingsEvent),
    #[musli(Text, name = "timings-history")]
    TimingsHistory(TimingsHistoryEvent),
    #[musli(Text, name = "timings-windows")]
    TimingsWindows(TimingsWindowsEvent),
    #[musli(Text, name = "devices-health")]
    DevicesHealthUpdated(DevicesHealthEvent),
    GraphLinkUpdated(GraphLinkUpdatedEvent),
    GraphLinkRemoved(GraphLinkRemovedEvent),
    #[musli(Text, name = "graph-node-updated")]
    GraphNodeUpdated(GraphNode),
    #[musli(Text, name = "graph-node-removed")]
    GraphNodeRemoved(GraphObjectRemovedEvent),
    #[musli(Text, name = "graph-port-updated")]
    GraphPortUpdated(GraphPort),
    #[musli(Text, name = "graph-port-removed")]
    GraphPortRemoved(GraphObjectRemovedEvent),
    #[musli(Text, name = "foreign-links-updated")]
    ForeignLinksUpdated(ForeignLinksEvent),
    SharedDevicesUpdated(SharedDevicesEvent),
    PluginUpdated(PluginUpdatedEvent),
    PluginRemoved(PluginRemovedEvent),
    ConfigUpdated(ConfigUpdatedEvent),
    #[musli(Text, name = "config-removed")]
    ConfigRemoved(ConfigRemovedEvent),
    #[musli(Text, name = "session-updated")]
    SessionUpdated(SessionUpdatedEvent),
    #[musli(Text, name = "session-config-updated")]
    SessionConfigUpdated(SessionConfigUpdatedEvent),
    #[musli(Text, name = "session-removed")]
    SessionRemoved(SessionRemovedEvent),
    #[musli(Text, name = "session-joined")]
    SessionJoined(SessionJoinedEvent),
    #[musli(Text, name = "session-stated")]
    SessionStated,
    #[musli(Text, name = "sessions-presence")]
    SessionsPresence(SessionsPresenceEvent),
    #[musli(Text, name = "midi-learn")]
    MidiLearn(MidiLearnEvent),
    #[musli(Text, name = "peers")]
    Peers(PeersEvent),
    #[musli(Text, name = "graph-clock-updated")]
    GraphClockUpdated(GraphClockEvent),
    #[musli(Text, name = "latency-updated")]
    LatencyUpdated(LatencyEvent),
    #[musli(Text, name = "autostart-updated")]
    AutostartUpdated(AutostartEvent),
    #[musli(Text, name = "server-updated")]
    ServerUpdated(ServerEvent),
    #[musli(Text, name = "track-updated")]
    TrackUpdated(TrackUpdatedEvent),
    #[musli(Text, name = "track-config-updated")]
    TrackConfigUpdated(TrackConfigUpdatedEvent),
    #[musli(Text, name = "track-removed")]
    TrackRemoved(TrackRemovedEvent),
    #[musli(Text, name = "tracks-ordered")]
    TracksOrdered(TracksOrderedEvent),
    #[musli(Text, name = "snippet-updated")]
    SnippetUpdated(SnippetUpdatedEvent),
    #[musli(Text, name = "snippet-removed")]
    SnippetRemoved(SnippetRemovedEvent),
    RecordingUpdated(RecordingUpdatedEvent),
    RecordingRemoved(RecordingRemovedEvent),
    RecordingOperations(RecordingOperationsEvent),
    LibraryFolders,
    /// The open project changed, and with it what the Library lists.
    #[musli(Text, name = "library")]
    Library(LibraryRecordingsResponse),
    #[musli(Text, name = "transport-updated")]
    TransportUpdated(TransportEvent),
    #[musli(Text, name = "persist-updated")]
    PersistUpdated(PersistEvent),
    #[musli(Text, name = "project-updated")]
    ProjectUpdated(LibraryProject),
    #[musli(Text, name = "project-removed")]
    ProjectRemoved(ProjectRemovedEvent),
    #[musli(Text, name = "current-project-updated")]
    CurrentProjectUpdated(CurrentProjectEvent),
    #[musli(Text, name = "project-folders")]
    ProjectFolders,
}

impl StateEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            StateEvent::Connected => "connected",
            StateEvent::RecordingOperations(_) => "recording-operations",
            StateEvent::LibraryFolders => "library-folders",
            StateEvent::Library(_) => "library",
            StateEvent::Started => "started",
            StateEvent::PortUpdated(_) => "port-updated",
            StateEvent::PortConfigUpdated(_) => "port-config-updated",
            StateEvent::PortRemoved(_) => "port-removed",
            StateEvent::BusUpdated(_) => "bus-updated",
            StateEvent::BusConfigUpdated(_) => "bus-config-updated",
            StateEvent::BusRemoved(_) => "bus-removed",
            StateEvent::BusInputUpdated(_) => "bus-input-updated",
            StateEvent::BusOutputUpdated(_) => "bus-output-updated",
            StateEvent::PortOutputUpdated(_) => "port-output-updated",
            StateEvent::DcaUpdated(_) => "dca-updated",
            StateEvent::DcaConfigUpdated(_) => "dca-config-updated",
            StateEvent::DcaRemoved(_) => "dca-removed",
            StateEvent::DcaAssigned(_) => "dca-assigned",
            StateEvent::PortsOrdered(_) => "ports-ordered",
            StateEvent::BusesOrdered(_) => "buses-ordered",
            StateEvent::DcasOrdered(_) => "dcas-ordered",
            StateEvent::TimingsUpdated(_) => "timings-updated",
            StateEvent::TimingsHistory(_) => "timings-history",
            StateEvent::TimingsWindows(_) => "timings-windows",
            StateEvent::DevicesHealthUpdated(_) => "devices-health",
            StateEvent::GraphLinkUpdated(_) => "graph-link-updated",
            StateEvent::GraphLinkRemoved(_) => "graph-link-removed",
            StateEvent::GraphNodeUpdated(_) => "graph-node-updated",
            StateEvent::GraphNodeRemoved(_) => "graph-node-removed",
            StateEvent::GraphPortUpdated(_) => "graph-port-updated",
            StateEvent::GraphPortRemoved(_) => "graph-port-removed",
            StateEvent::ForeignLinksUpdated(_) => "foreign-links-updated",
            StateEvent::SharedDevicesUpdated(_) => "shared-devices-updated",
            StateEvent::PluginUpdated(_) => "plugin-updated",
            StateEvent::PluginRemoved(_) => "plugin-removed",
            StateEvent::ConfigUpdated(_) => "config-updated",
            StateEvent::ConfigRemoved(_) => "config-removed",
            StateEvent::SessionUpdated(_) => "session-updated",
            StateEvent::SessionConfigUpdated(_) => "session-config-updated",
            StateEvent::SessionRemoved(_) => "session-removed",
            StateEvent::SessionJoined(_) => "session-joined",
            StateEvent::SessionStated => "session-stated",
            StateEvent::SessionsPresence(_) => "sessions-presence",
            StateEvent::MidiLearn(_) => "midi-learn",
            StateEvent::Peers(_) => "peers",
            StateEvent::GraphClockUpdated(_) => "graph-clock-updated",
            StateEvent::LatencyUpdated(_) => "latency-updated",
            StateEvent::AutostartUpdated(_) => "autostart-updated",
            StateEvent::ServerUpdated(_) => "server-updated",
            StateEvent::TrackUpdated(_) => "track-updated",
            StateEvent::TrackConfigUpdated(_) => "track-config-updated",
            StateEvent::TrackRemoved(_) => "track-removed",
            StateEvent::TracksOrdered(_) => "tracks-ordered",
            StateEvent::SnippetUpdated(_) => "snippet-updated",
            StateEvent::SnippetRemoved(_) => "snippet-removed",
            StateEvent::RecordingUpdated(_) => "recording-updated",
            StateEvent::RecordingRemoved(_) => "recording-removed",
            StateEvent::TransportUpdated(_) => "transport-updated",
            StateEvent::PersistUpdated(_) => "persist-updated",
            StateEvent::ProjectUpdated(_) => "project-updated",
            StateEvent::ProjectRemoved(_) => "project-removed",
            StateEvent::CurrentProjectUpdated(_) => "current-project-updated",
            StateEvent::ProjectFolders => "project-folders",
        }
    }
}

/// A recording track, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct TrackUpdatedEvent {
    pub track_id: TrackId,
    pub order: u32,
    pub target: Option<TrackTarget>,
    pub insertion: Insertion,
    pub playback_insertion: Insertion,
    pub audio_layout: crate::TrackAudioLayout,
    pub channels: ChannelMap,
    pub feed: Option<TrackFeed>,
    pub fold: Fold,
    pub capture: TrackCapture,
    pub armed: bool,
    pub gain: f32,
    pub muted: bool,
    pub soloed: bool,
}

impl TrackUpdatedEvent {
    /// Where this lane's playback is summed in: its feed, or its own playback
    /// point on the strip it taps -- independent of `insertion`, which is
    /// where it *records* from.
    #[inline]
    pub fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.playback_insertion)),
        }
    }
}

/// One of a track's configuration values.
#[derive(Debug, Encode, Decode)]
pub struct TrackConfigUpdatedEvent {
    pub track_id: TrackId,
    pub key: ConfigKey,
    pub value: Value,
}

/// A track is gone.
#[derive(Debug, Encode, Decode)]
pub struct TrackRemovedEvent {
    pub track_id: TrackId,
}

/// The order of the tracks, as [`PortsOrderedEvent`] states a port's.
#[derive(Debug, Encode, Decode)]
pub struct TracksOrderedEvent {
    pub orders: Vec<(TrackId, u32)>,
}

/// One take, as the server now holds it.
#[derive(Debug, Encode, Decode)]
pub struct SnippetUpdatedEvent {
    pub snippet_id: SnippetId,
    pub track_id: TrackId,
    pub at: u64,
    pub ord: u32,
    pub recording: bool,
    pub muted: bool,
    pub parts: Vec<SnippetPart>,
    #[musli(default)]
    pub name: String,
}

/// One stretch of one recording inside a take, as it crosses the wire. See
/// `shared::Part`, which is the same thing where it is kept.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct SnippetPart {
    pub recording_id: RecordingId,
    pub start: u64,
    pub offset: u64,
    pub len: u64,
    pub fade_in: u64,
    pub fade_out: u64,
    pub shape: FadeShape,
    #[musli(default)]
    pub fade_shape: FadeShape,
}

/// One recording: a file on the disk, and what it holds.
#[derive(Debug, Encode, Decode)]
pub struct RecordingUpdatedEvent {
    pub recording_id: RecordingId,
    pub file: String,
    pub rate: u32,
    #[musli(default)]
    pub signal: Signal,
    pub channels: u8,
    pub format: SampleFormat,
    pub frames: u64,
    /// **How many times this recording's notes have been edited.** A note edit
    /// moves nothing a take says about itself, so without a number that changes
    /// there is nothing for a piano roll to notice: its question would be word
    /// for word the one it already asked and it would never ask again.
    #[musli(default)]
    pub revision: u64,
    /// When this recording was made, in epoch milliseconds.
    #[musli(default)]
    pub started: u64,
    /// What the Library calls it, the same name [`LibraryRecording::name`]
    /// lists. Empty while a live take has no file.
    #[musli(default)]
    pub name: String,
    /// The Library folder it is filed in. Empty means the top.
    #[musli(default)]
    pub folder: String,
    /// **Whether this recording already looks broken**, checked once as this
    /// event itself is built rather than left for a reader to discover by
    /// trying to play, rebuild, or check it. `None` most of the time; a live
    /// take (still being written) never carries one, since its file is
    /// naturally still growing. See [`ActionRefusal`].
    #[musli(default)]
    pub problem: Option<ActionRefusal>,
    /// Whether the recording was removed from the library into Trash, where
    /// it keeps everything else it says here until restored or deleted.
    #[musli(default)]
    pub removed: bool,
    /// The project whose Library lists it, `None` for an unowned recording.
    #[musli(default)]
    pub project: Option<ProjectId>,
}

/// A recording is gone, and so is its file.
#[derive(Debug, Encode, Decode)]
pub struct RecordingRemovedEvent {
    pub recording_id: RecordingId,
}

/// One operation performed on a recording's file.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RecordingHistoryAction {
    Checked,
    Repaired,
    Rebuilt,
    Renamed,
    Retired,
    Restored,
    Relinked,
    Converted,
}

/// Whether an operation completed and, when it did not, why.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RecordingHistoryOutcome {
    Succeeded,
    Refused(ActionRefusal),
    Failed,
}

/// Measured audio frames read, using the file's actual length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct RecordingOperationProgress {
    pub frames: u64,
    pub total_frames: u64,
}

/// The latest file operation for a recording. No outcome means it is running.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct RecordingOperation {
    pub id: u64,
    /// A label for file work without a Library recording row yet.
    pub file: Option<String>,
    pub recording_id: RecordingId,
    pub action: RecordingHistoryAction,
    pub started: u64,
    pub progress: Option<RecordingOperationProgress>,
    pub outcome: Option<RecordingHistoryOutcome>,
    pub detail: Option<RecordingHistoryDetail>,
}

/// An ordered snapshot, sent on connection and whenever file work changes.
#[derive(Debug, Clone, Default, PartialEq, Encode, Decode)]
pub struct RecordingOperationsEvent {
    pub revision: u64,
    pub operations: Vec<RecordingOperation>,
}

/// A durable operation record for one recording's file.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct RecordingHistoryEntry {
    pub at: u64,
    pub action: RecordingHistoryAction,
    pub outcome: RecordingHistoryOutcome,
    /// Optional operation detail, such as check findings or repair outcomes;
    /// refusal and failure reasons are carried by [`RecordingHistoryOutcome`].
    pub detail: Option<RecordingHistoryDetail>,
}

#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RecordingHistoryDetail {
    Check {
        issues: Vec<FileIssue>,
    },
    Repair {
        file: FileOutcome,
        waveform: WaveformOutcome,
        /// **What an explicit, loss-accepting repair actually discarded**,
        /// in bytes -- `None` for an ordinary repair that preserved
        /// everything. Repair always achieves exactly the plan a caller
        /// accepted (see [`FileIssue::UnsupportedForRewrite`]), so accepted
        /// and actual are always the same number; this is that number.
        #[musli(default)]
        accepted_loss_bytes: Option<u64>,
    },
    /// The take went louder than full scale, which a FLAC cannot hold, so
    /// it was kept as a WAV.
    TooLoud,
    /// The take was recorded straight to FLAC and went louder than full
    /// scale, so the overs were cut off at full scale.
    Clipped,
}

#[derive(Debug, Encode, Decode)]
pub struct RecordingHistoryRequest {
    pub recording_id: RecordingId,
}

#[derive(Debug, Encode, Decode)]
pub struct RecordingHistoryResponse {
    pub entries: Vec<RecordingHistoryEntry>,
}

/// A take is gone.
#[derive(Debug, Encode, Decode)]
pub struct SnippetRemovedEvent {
    pub snippet_id: SnippetId,
    pub track_id: TrackId,
}

/// What the playhead is doing.
#[derive(Debug, Encode, Decode)]
pub struct TransportEvent {
    pub transport: TransportState,
    pub directory: String,
    #[musli(default)]
    pub pinned: bool,
    /// Where waveform summaries are kept, and whether the command line chose it.
    #[musli(default)]
    pub peaks_directory: String,
    #[musli(default)]
    pub peaks_pinned: bool,
}

/// Output samples send.
#[derive(Debug, Encode, Decode)]
pub struct SamplesBody {
    pub samples: Vec<(SampleTarget, MeterLevels)>,
    pub plugins: Vec<(PluginId, PluginLevels)>,
    pub transport: TransportState,
}

/// A frame of frequency-domain (spectrum) magnitudes for the targets that have
/// analysis enabled.
#[derive(Debug, Encode, Decode)]
pub struct SpectraBody {
    pub sample_rate: u32,
    pub bands: Vec<SpectrumBand>,
    pub spectra: Vec<Spectrum>,
}

pub const DEFAULT_SPECTRUM_BANDS: usize = 60;
pub const MAX_SPECTRUM_BANDS: usize = 160;
pub const MIN_SPECTRUM_BANDS: usize = 16;
pub const MIN_LOG_FREQUENCY: f32 = 20.0;

/// One native analyzer band's frequency range.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
pub struct SpectrumBand {
    pub lower_hz: f32,
    pub upper_hz: f32,
}

/// Construct one of the analyzer's equal-width display bands.
pub fn spectrum_band(index: usize, bands: usize, sample_rate: u32) -> SpectrumBand {
    let bands = bands.clamp(MIN_SPECTRUM_BANDS, MAX_SPECTRUM_BANDS);
    let index = index.min(bands - 1);
    let nyquist = sample_rate as f32 * 0.5;

    if nyquist <= MIN_LOG_FREQUENCY {
        let width = nyquist / bands as f32;
        return SpectrumBand {
            lower_hz: index as f32 * width,
            upper_hz: (index + 1) as f32 * width,
        };
    }

    if index == 0 {
        return SpectrumBand {
            lower_hz: 0.0,
            upper_hz: MIN_LOG_FREQUENCY,
        };
    }

    let logarithmic = bands - 1;
    let ratio = nyquist / MIN_LOG_FREQUENCY;
    let at = |edge: usize| MIN_LOG_FREQUENCY * ratio.powf(edge as f32 / logarithmic as f32);

    SpectrumBand {
        lower_hz: at(index - 1),
        upper_hz: at(index),
    }
}

/// One analyzed target's magnitudes for a single frame.
#[derive(Debug, Encode, Decode)]
pub struct Spectrum {
    pub target: SampleTarget,
    pub insertion: Insertion,
    pub channels: u32,
    pub magnitudes: Vec<f32>,
}

/// **What set a take aside.**
///
/// Only [`Self::LibraryRemoved`] is still written: the desk no longer sets a
/// recording aside by itself. The other three name the automatic passes that
/// earlier versions ran, and stay so that what they set aside is still listed,
/// restorable and removable.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RetiredPass {
    /// Found unnamed when the desk started.
    #[default]
    Startup,
    /// Found unnamed when a recording finished.
    AfterRecording,
    /// Set aside the moment the undo step that named it fell out of the
    /// history.
    Forgotten,
    /// Removed straight from the library, by name, while a take may still
    /// have been playing it. Unlike the other three, restoring one of these
    /// goes back into the library under its own id rather than onto a fresh
    /// lane, so whatever still named it plays again.
    LibraryRemoved,
    /// A WAV replaced by the FLAC its recording was converted to. Restoring
    /// one brings it back as a recording of its own, beside the FLAC one.
    Converted,
}

/// Ask for the open project's Trash, or the unowned recordings' Trash (with
/// the audio no recording names) when none is open.
#[derive(Debug, Encode, Decode)]
pub struct RetiredTakesRequest;

/// One entry in Trash: a recording taken out of its Library, or a take's
/// audio set aside with no recording left to name it.
#[derive(Debug, Clone, Encode, Decode)]
pub struct RetiredTake {
    pub file: String,
    /// The recording this entry is, `None` for audio no recording names.
    /// Several recordings on one file are an entry each.
    #[musli(default)]
    pub recording_id: Option<RecordingId>,
    /// Where the file is: beside every other take, or in the folder an
    /// earlier desk moved set-aside takes into.
    pub path: String,
    pub pass: RetiredPass,
    pub at: u64,
    pub bytes: u64,
    /// Its audio was already gone when it was removed, so only its name,
    /// history and where it was used are kept.
    #[musli(default)]
    pub missing: bool,
}

/// Every one of them, newest first, and where they are being kept.
#[derive(Debug, Encode, Decode)]
pub struct RetiredTakesResponse {
    pub directory: String,
    pub takes: Vec<RetiredTake>,
}

/// **Bring one set-aside take back**, onto a lane of its own. The audio is
/// written afresh under a new name and the set-aside copy goes, so what comes
/// back is an ordinary take that ordinary undo and removal apply to.
#[derive(Debug, Encode, Decode)]
pub struct RestoreRetiredTakeRequest {
    pub file: String,
    /// The entry's recording, which alone comes back.
    #[musli(default)]
    pub recording_id: Option<RecordingId>,
}

/// Result of restoring or removing one retired take. A refusal is returned
/// in-band so the row that asked can show the reason instead of losing it to a
/// generic websocket error.
#[derive(Debug, Encode, Decode)]
pub struct RetiredTakeResponse {
    pub refusal: Option<ActionRefusal>,
}

/// Remove one set-aside take from disk, for good. With a recording, only
/// that recording goes, and its file only when nothing else names it.
#[derive(Debug, Encode, Decode)]
pub struct RemoveRetiredTakeRequest {
    pub file: String,
    #[musli(default)]
    pub recording_id: Option<RecordingId>,
}

/// Remove everything in the open project's Trash for good, or the unowned
/// recordings' Trash with none open.
#[derive(Debug, Encode, Decode)]
pub struct RemoveRetiredTakesRequest;

/// **Show one take's recording in this machine's file browser.** The client
/// names the take and never a path - the server is the one that turns
/// `recording_id` into a file and reveals the directory it sits in, so a
/// request here can only ever open a folder some take actually lives in, not
/// wherever a client asks for.
#[derive(Debug, Encode, Decode)]
pub struct RevealTakeRequest {
    pub recording_id: RecordingId,
}

/// Show where set-aside takes are kept in this machine's file browser. Every
/// one of them lives in the same directory, so unlike [`RevealTakeRequest`]
/// nothing here needs to name which.
#[derive(Debug, Encode, Decode)]
pub struct RevealRetiredTakesRequest;

#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RevealRefusal {
    MissingDirectory,
    MissingRecording,
    LaunchFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
pub struct RevealResponse {
    pub revealed: bool,
    pub refusal: Option<RevealRefusal>,
}

/// **Recompute one take's waveform from its audio, discarding whatever
/// summary is already there.** Named by recording rather than by take, since
/// the file a summary is drawn from belongs to the recording and every take
/// sharing it draws from the same one.
#[derive(Debug, Encode, Decode)]
pub struct RebuildPeaksRequest {
    pub recording_id: RecordingId,
}

/// Why a rebuild, check, or repair did not run, or did not finish --
/// [`RebuildPeaksResponse`], [`CheckRecordingResponse`] and
/// [`RepairRecordingResponse`] all name their refusal this same way, so one
/// mark and one set of reasons cover every place that can start one of these.
/// Also what [`RecordingUpdatedEvent::problem`] carries when a recording
/// already looks broken before anyone tries one of these at all -- from the
/// checks cheap enough to run on every sync: whether the file is there, and
/// whether the row itself is marked removed.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ActionRefusal {
    /// The recording is still being written.
    Recording,
    /// The recording names no take, or its file is nowhere to be found on
    /// disk. Fixed only by restoring it from the retired list, or by
    /// removing the take -- never by a rebuild, check, or repair, which all
    /// need a file to read.
    Missing,
    /// The file is there, but could not be opened or read as a WAV.
    Unreadable,
    /// The same action on this file is already running -- started by this
    /// same request racing another, or a second one arriving while this one
    /// was still in flight.
    Busy,
    /// The action itself failed partway.
    Failed,
    /// The recording was taken out of the library on purpose
    /// (`RemoveRecordingRequest`), and its file set aside rather than
    /// deleted -- unlike [`Self::Missing`], the file did not simply go
    /// missing, and the fix is not to put one back in the takes folder but
    /// to restore this recording from the retired list, or to remove the
    /// take.
    Removed,
    /// [`RepairRecordingRequest::accept_loss`] named a loss preview that no
    /// longer matches this file -- it was taken from an earlier check, or
    /// the file changed since (another repair, an edit from outside
    /// livemix). Check it again before repairing.
    Stale,
}

/// Whether a rebuild ran, and why not when it did not. `rebuilt: false` with
/// no `refusal` named a recording still being written or one naming no take
/// before this carried a reason; now it always carries one when `rebuilt` is
/// `false`.
#[derive(Debug, Encode, Decode)]
pub struct RebuildPeaksResponse {
    pub operation_id: Option<u64>,
    pub rebuilt: bool,
    pub refusal: Option<ActionRefusal>,
}

impl Default for RebuildPeaksResponse {
    fn default() -> Self {
        Self {
            operation_id: None,
            rebuilt: false,
            refusal: Some(ActionRefusal::Failed),
        }
    }
}

/// **Check a recording's file for problems that would shorten its waveform,
/// or corrupt playback outside livemix.** Named by recording rather than by
/// take, the same as [`RebuildPeaksRequest`].
#[derive(Debug, Encode, Decode)]
pub struct CheckRecordingRequest {
    pub recording_id: RecordingId,
}

/// What kind of content an ancillary chunk a rewrite would discard is
/// generally understood to hold, for a plain-language description --
/// [`ChunkKind::Other`] covers anything not recognized by its four-byte id.
/// Never guessed at from a chunk's actual content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ChunkKind {
    /// `LIST`: descriptive metadata such as a title, artist or note.
    Info,
    /// `bext`: broadcast-wave origination metadata.
    Broadcast,
    /// `cue `: cue points.
    Cue,
    /// `smpl`: sampler/loop metadata.
    Sampler,
    /// `fact`: a sample-count field some encoders add alongside compressed
    /// data.
    Fact,
    /// `id3 `/`ID3 `: an embedded ID3 tag.
    Id3,
    /// Anything not recognized by id.
    Other,
}

/// One item an explicit, loss-accepting repair would discard or alter --
/// never a fabricated estimate: everything here is either a whole chunk this
/// crate's own writer never places, a genuine channel mask it has nowhere to
/// carry through, or bytes honestly reported as unidentified rather than
/// guessed at.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RepairLossItem {
    /// A whole chunk -- its header plus content, evenly padded -- found
    /// before or after the audio. `id` is its four-character chunk id
    /// exactly as the file spells it (trailing spaces trimmed).
    Chunk {
        id: String,
        kind: ChunkKind,
        bytes: u64,
    },
    /// Bytes past the last chunk this crate recognizes that do not
    /// themselves parse as one: not claimed to be audio, and not claimed to
    /// be anything else either.
    UnrecognizedTrailingBytes { bytes: u64 },
    /// A genuine `WAVEFORMATEXTENSIBLE` channel/speaker mask, replaced by an
    /// unspecified default order every rewrite carries -- semantic loss
    /// regardless of how few bytes describe it.
    ChannelMask { mask: u32 },
}

/// One thing wrong with a recording's file, found by checking it.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum FileIssue {
    /// The WAV header's own declared length disagrees with the audio really
    /// in the file, in frames -- a 32-bit RIFF size a take past 4 GiB
    /// wrapped before RF64 existed, or one a crash left stale before it was
    /// ever patched to the real size. Fixed only by rewriting the audio file
    /// itself -- the destructive half of a repair -- unless
    /// [`FileIssue::UnsupportedForRewrite`] is also present, in which case
    /// an ordinary repair cannot fix it without losing something else, and
    /// an explicit, loss-accepting one is needed instead.
    HeaderLength {
        declared_frames: u64,
        actual_frames: u64,
    },
    /// The recording's own frame count, tracked apart from the file,
    /// disagrees with what the file holds. Fixed by storing the file's own
    /// count back, never by touching the file.
    FrameCount {
        recorded_frames: u64,
        actual_frames: u64,
    },
    /// The waveform summary beside the audio is missing, cannot be read, or
    /// covers fewer frames than the take really holds. Fixed by an ordinary
    /// rebuild, never by touching the file.
    Peaks,
    /// Ancillary chunks or format fields an ordinary header rewrite would drop.
    /// Only accompanies [`FileIssue::HeaderLength`]. `items` and `discarded_bytes`
    /// quantify that loss, not the header mismatch or output-size difference; audio
    /// bytes are always copied unchanged. Return the file-bound `token` as
    /// [`RepairRecordingRequest::accept_loss`] to authorize the explicit repair.
    UnsupportedForRewrite {
        items: Vec<RepairLossItem>,
        discarded_bytes: u64,
        token: u64,
    },
}

/// What checking a recording's file found. `checked` is `false` for a
/// recording still being written, one naming no take, or a file that could
/// not even be opened as a WAV -- any of which means the rest of this is not
/// meaningful, and `refusal` says which.
#[derive(Debug, Encode, Decode)]
pub struct CheckRecordingResponse {
    pub operation_id: Option<u64>,
    pub checked: bool,
    pub refusal: Option<ActionRefusal>,
    pub issues: Vec<FileIssue>,
    /// Whether fixing what was found means rewriting the audio file itself
    /// -- the destructive half of a repair, which the interface has to warn
    /// about before it runs.
    pub needs_rewrite: bool,
    /// Whether there is anything at all to fix, rewrite or not.
    pub repairable: bool,
}

impl Default for CheckRecordingResponse {
    fn default() -> Self {
        Self {
            operation_id: None,
            checked: false,
            refusal: Some(ActionRefusal::Failed),
            issues: Vec::new(),
            needs_rewrite: false,
            repairable: false,
        }
    }
}

/// **Fix whatever a check finds wrong with a recording's file.** Named by
/// recording rather than by take, the same as [`RebuildPeaksRequest`].
/// Destructive only when the file's header itself needs rewriting (see
/// [`CheckRecordingResponse::needs_rewrite`]) -- fixing a stored frame count
/// or rebuilding the waveform summary alone never touches the file, and the
/// interface should not ask for the same confirmation it does before a
/// rewrite. Refused the same way [`RebuildPeaksRequest`] is: a recording
/// still being written, or one naming no take.
#[derive(Debug, Encode, Decode)]
pub struct RepairRecordingRequest {
    pub recording_id: RecordingId,
    /// **Explicit authorization to lose what [`FileIssue::UnsupportedForRewrite`]
    /// last previewed for this file** -- its own `token`, echoed back. `None`
    /// asks for an ordinary, data-preserving repair only: a `HeaderLength`
    /// issue paired with `UnsupportedForRewrite` is then left unrewritten,
    /// exactly as it always was. A token that does not match this file's
    /// current preview (taken from an older check, or a file that changed
    /// since) is refused with [`ActionRefusal::Stale`] rather than honored
    /// against a plan that no longer describes what is really there.
    #[musli(default)]
    pub accept_loss: Option<u64>,
}

/// What happened to a recording's audio file.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum FileOutcome {
    /// Nothing about the file needed to change.
    Unchanged,
    /// The file's header was rewritten from its real audio -- the
    /// destructive half of a repair.
    Rewritten,
    Refused(ActionRefusal),
}

/// What happened to a recording's waveform summary.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum WaveformOutcome {
    /// Nothing needed rebuilding.
    Unchanged,
    Rebuilt,
    Refused(ActionRefusal),
}

/// **The file outcome and the waveform outcome, reported separately** -- a
/// rewrite can succeed while the rebuild that follows it is refused (another
/// one already running, say), and the row needs to say which half actually
/// happened rather than a single `false` covering both.
#[derive(Debug, Encode, Decode)]
pub struct RepairRecordingResponse {
    pub operation_id: Option<u64>,
    pub file: FileOutcome,
    pub waveform: WaveformOutcome,
    /// **What an explicit, loss-accepting repair actually discarded**, in
    /// bytes -- `Some` only when [`RepairRecordingRequest::accept_loss`] was
    /// honored and the file was rewritten because of it; `None` for an
    /// ordinary, data-preserving repair.
    #[musli(default)]
    pub accepted_loss_bytes: Option<u64>,
}

impl Default for RepairRecordingResponse {
    fn default() -> Self {
        Self {
            operation_id: None,
            file: FileOutcome::Refused(ActionRefusal::Unreadable),
            waveform: WaveformOutcome::Refused(ActionRefusal::Unreadable),
            accepted_loss_bytes: None,
        }
    }
}

/// Rename a recording, or move it into a different library folder.
#[derive(Debug, Encode, Decode)]
pub struct SetRecordingConfigRequest {
    pub recording_id: RecordingId,
    pub key: ConfigKey,
    pub value: Value,
}

/// Whether a recording rename or filing was applied, and why not when the
/// recording disappeared or the requested field/value was rejected.
#[derive(Debug, Encode, Decode)]
pub struct SetRecordingConfigResponse {
    pub changed: bool,
    pub refusal: Option<ActionRefusal>,
    /// What the disk said, where renaming or moving the file was refused.
    pub library: Option<LibraryRefusal>,
}

impl Default for SetRecordingConfigResponse {
    fn default() -> Self {
        Self {
            changed: false,
            refusal: Some(ActionRefusal::Failed),
            library: None,
        }
    }
}

/// Ask for the open project's Library, or the unowned recordings' with no
/// project open, whether or not a live take still plays them.
#[derive(Debug, Encode, Decode)]
pub struct LibraryRecordingsRequest;

/// Ask for one project's Library, or the unowned recordings' with `None`, to
/// pick a recording to import from.
#[derive(Debug, Encode, Decode)]
pub struct ProjectRecordingsRequest {
    pub project: Option<ProjectId>,
}

/// **Give the open project its own copy of `recording_id`**, a recording of
/// `project` (or unowned with `None`). The copy has its own name, folder and
/// edits and plays the same audio file.
#[derive(Debug, Encode, Decode)]
pub struct ImportFromProjectRequest {
    pub project: Option<ProjectId>,
    pub recording_id: RecordingId,
}

/// Why a recording was not imported from another project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ImportFromProjectRefusal {
    /// No project is open to import into.
    NoProject,
    /// The recording is not in that project's Library any more.
    Missing,
    /// The recording is already the open project's.
    Same,
}

/// The open project's new copy, or the reason there is none.
#[derive(Debug, Default, Encode, Decode)]
pub struct ImportFromProjectResponse {
    pub recording_id: Option<RecordingId>,
    pub refusal: Option<ImportFromProjectRefusal>,
}

/// One take that plays a library recording, named for display without a
/// second round trip: the client already has every track synced, but a
/// recording's own takes are only ever pushed to it reactively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct LibraryUse {
    pub track_id: TrackId,
    pub snippet_id: SnippetId,
}

/// One recording, as the library browses it.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct LibraryRecording {
    pub recording_id: RecordingId,
    pub file: String,
    pub name: String,
    pub folder: String,
    pub rate: u32,
    pub signal: Signal,
    pub channels: u8,
    pub format: SampleFormat,
    pub frames: u64,
    pub started: u64,
    /// When what the recording holds last changed, in epoch milliseconds:
    /// recorded into, repaired or relinked. Renaming or moving it does not
    /// count. Zero when that is not known.
    pub modified: u64,
    pub uses: Vec<LibraryUse>,
    /// Kept as a WAV because it was too loud for a FLAC: its latest
    /// conversion said so, and none has succeeded since.
    #[musli(default)]
    pub too_loud: bool,
    /// Recorded straight to FLAC and clipped at full scale where it went
    /// louder than that.
    #[musli(default)]
    pub clipped: bool,
}

/// Every recording in one Library.
#[derive(Debug, Encode, Decode)]
pub struct LibraryRecordingsResponse {
    /// Whose Library this is, `None` for the unowned recordings'.
    #[musli(default)]
    pub project: Option<ProjectId>,
    pub recordings: Vec<LibraryRecording>,
    /// Every Library folder, as a path spelled with `/`, empty ones
    /// included.
    pub folders: Vec<String>,
}

/// **Why the desk would not rename or move a recording, or make, rename or
/// remove a folder**, in words somebody mixing can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum LibraryRefusal {
    /// No name was given.
    Empty,
    /// The name holds a character a file name cannot, or is one no file may
    /// have.
    Reserved,
    /// The name is longer than a file name can be.
    TooLong,
    /// Something of that name is already there.
    Exists,
    /// The recording or folder is not there any more.
    Missing,
    /// The folder still holds recordings or folders.
    NotEmpty,
    /// A folder cannot be moved into itself or a folder inside it.
    Inside,
    /// The recording is being recorded or played into right now.
    Busy,
    /// The disk refused: this user may not change it.
    PermissionDenied,
    /// The disk can only be read.
    ReadOnly,
    /// The disk refused, for a reason with no plainer word.
    Failed,
}

/// Make a Library folder: `folder` is its path, spelled with `/`.
#[derive(Debug, Encode, Decode)]
pub struct CreateLibraryFolderRequest {
    pub folder: String,
}

/// Give the folder at `folder` the name `name`, where it is.
#[derive(Debug, Encode, Decode)]
pub struct RenameLibraryFolderRequest {
    pub folder: String,
    pub name: String,
}

/// Move the folder at `folder`, with all it holds, into the folder `into`
/// (empty for the top), keeping its name.
#[derive(Debug, Encode, Decode)]
pub struct MoveLibraryFolderRequest {
    pub folder: String,
    pub into: String,
}

/// What becomes of the recordings in a Library folder being removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum FolderContents {
    /// Each goes to Trash, as [`RemoveRecordingRequest`] sends one.
    Trash,
    /// Each has its audio deleted for good, as [`DeleteRecordingRequest`]
    /// deletes one.
    Delete,
}

/// **Remove the folder at `folder` of the open project's Library**, with
/// every folder inside it and every recording filed anywhere under it, those
/// going as `contents` says. Refused as [`LibraryRefusal::Busy`], with
/// nothing changed, while any of them is being recorded.
#[derive(Debug, Encode, Decode)]
pub struct RemoveLibraryFolderRequest {
    pub folder: String,
    pub contents: FolderContents,
}

/// Whether a folder change was made, and why not when it was not.
#[derive(Debug, Default, Encode, Decode)]
pub struct LibraryFolderResponse {
    pub refusal: Option<LibraryRefusal>,
}

/// **Remove one recording from the library**, warning first when
/// [`LibraryRecording::uses`] is not empty -- the browser is the one that
/// warns, from that same field, before this is ever sent. The audio is set
/// aside under [`RetiredPass::LibraryRemoved`] rather than deleted, so it can
/// still be brought back from the retired list. Refused the same way
/// [`RebuildPeaksRequest`] is: a recording still being written, or one naming
/// no take.
#[derive(Debug, Encode, Decode)]
pub struct RemoveRecordingRequest {
    pub recording_id: RecordingId,
}

/// **Delete one recording's file from the disk, for good**: a recording in the
/// Library, or one already removed from it. Its row goes too unless a take,
/// an undo step or a saved project still names it. Answered as
/// [`RetiredTakeResponse`].
#[derive(Debug, Encode, Decode)]
pub struct DeleteRecordingRequest {
    pub recording_id: RecordingId,
}

/// A file format a recording can be converted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RecordingFormat {
    Flac,
}

/// **Convert a WAV recording in the Library to another format.** The new
/// file is checked against the WAV before the recording is pointed at it,
/// and the WAV is then put in Trash under [`RetiredPass::Converted`].
/// Refused for a recording still being written, removed, or naming no file.
#[derive(Debug, Encode, Decode)]
pub struct ConvertRecordingRequest {
    pub recording_id: RecordingId,
    pub format: RecordingFormat,
}

/// Whether a conversion ran, and why not when it did not.
#[derive(Debug, Encode, Decode)]
pub struct ConvertRecordingResponse {
    pub converted: bool,
    pub refusal: Option<ActionRefusal>,
    /// The conversion failed because the take is louder than full scale.
    pub too_loud: bool,
}

impl Default for ConvertRecordingResponse {
    fn default() -> Self {
        Self {
            converted: false,
            refusal: Some(ActionRefusal::Failed),
            too_loud: false,
        }
    }
}

/// Whether a removal ran, and why not when it did not.
#[derive(Debug, Encode, Decode)]
pub struct RemoveRecordingResponse {
    pub removed: bool,
    pub refusal: Option<ActionRefusal>,
}

impl Default for RemoveRecordingResponse {
    fn default() -> Self {
        Self {
            removed: false,
            refusal: Some(ActionRefusal::Failed),
        }
    }
}

/// **Point a recording whose audio file is missing at another file**, by a
/// path on the desk's machine. The file is copied into the takes folder under
/// the recording's own name, the same way an import stores audio, so the
/// recording keeps its id and every take that names it plays the new audio.
///
/// A file of a different length is not taken on the first ask: the answer
/// carries [`RelinkRecordingResponse::length`] instead, and the request is
/// sent again with `accept_frames` naming the length that was shown, so a
/// file that changed in between is asked about again rather than taken.
#[derive(Debug, Encode, Decode)]
pub struct RelinkRecordingRequest {
    pub recording_id: RecordingId,
    pub path: String,
    pub accept_frames: Option<u64>,
}

/// Why a relink did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum RelinkRefusal {
    /// The recording is still being written.
    Recording,
    /// No such recording.
    Missing,
    /// The recording was taken out of the library; restore it instead.
    Removed,
    /// The recording's own file is still in the takes folder, so there is
    /// nothing to relink.
    Present,
    /// Nothing is at the path given.
    NotFound,
    /// The file at the path is not audio livemix can read.
    Unreadable,
    /// The file's sample rate differs from the recording's, which would play
    /// every take at the wrong speed.
    Rate,
    /// Another operation on this recording is already running.
    Busy,
    /// Copying the file failed partway.
    Failed,
}

/// What relinking to a file of a different length does to the takes that
/// play the recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct RelinkLength {
    /// How long the recording was, in frames.
    pub expected_frames: u64,
    /// How long the new file is, in frames.
    pub found_frames: u64,
    pub rate: u32,
    /// Takes that run past the new end and are cut to it.
    pub shortened: u32,
    /// Takes that start past the new end, left in place and marked broken.
    pub stranded: u32,
}

/// Whether a relink ran. Neither `relinked` nor a `refusal` means the file's
/// length differs and `length` says how, waiting on a second request that
/// accepts it.
#[derive(Debug, Encode, Decode)]
pub struct RelinkRecordingResponse {
    pub relinked: bool,
    pub refusal: Option<RelinkRefusal>,
    pub length: Option<RelinkLength>,
}

impl Default for RelinkRecordingResponse {
    fn default() -> Self {
        Self {
            relinked: false,
            refusal: Some(RelinkRefusal::Failed),
            length: None,
        }
    }
}

/// One project, as the library lists it: what it is called, when it was last
/// saved, and how much is in it.
///
/// **What it holds is deliberately not here.** A project's lanes and takes only
/// ever go to the desk and back; a browser listing twenty projects has no use
/// for twenty arrangements, and opening one is the desk's work rather than a
/// replay the browser drives.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct LibraryProject {
    pub project_id: ProjectId,
    pub name: String,
    /// The folder the project is filed in, empty when it is filed in none.
    pub folder: String,
    /// When this project was last saved, in epoch milliseconds.
    pub saved: u64,
    pub tracks: u32,
    pub takes: u32,
}

/// Ask for every project the desk holds.
#[derive(Debug, Encode, Decode)]
pub struct ProjectsRequest;

#[derive(Debug, Encode, Decode)]
pub struct ProjectsResponse {
    pub projects: Vec<LibraryProject>,
    /// Every folder the desk keeps, in order and once each, the empty ones
    /// among them. A folder outlives what is filed in it, so this is the list
    /// the window draws and not something read back off `projects`.
    pub folders: Vec<String>,
}

/// **Save what is on the timeline right now under `name`.** Saving under a name
/// something is already saved under replaces that project rather than making a
/// second one of the same name, which is what somebody pressing save twice
/// means; a new name makes a new project.
#[derive(Debug, Encode, Decode)]
pub struct SaveProjectRequest {
    pub name: String,
}

/// Which project the save landed in, new or replaced. Empty when the name was
/// blank, which is the one thing a save refuses.
#[derive(Debug, Default, Encode, Decode)]
pub struct SaveProjectResponse {
    pub project_id: ProjectId,
}

/// **Put a saved project on the timeline, replacing everything on it.** The
/// browser warns first: whatever is there and unsaved is gone once this is
/// sent.
#[derive(Debug, Encode, Decode)]
pub struct OpenProjectRequest {
    pub project_id: ProjectId,
}

#[derive(Debug, Encode, Decode)]
pub struct RenameProjectRequest {
    pub project_id: ProjectId,
    pub name: String,
}

#[derive(Debug, Encode, Decode)]
pub struct RemoveProjectRequest {
    pub project_id: ProjectId,
}

/// **File a project under a folder**, or under none with an empty one. A
/// folder the desk has not heard of is made by filing something into it, so
/// this does not have to be preceded by a [`CreateProjectFolderRequest`];
/// filing the last project out of a folder leaves the folder behind.
#[derive(Debug, Encode, Decode)]
pub struct FileProjectRequest {
    pub project_id: ProjectId,
    pub folder: String,
}

/// **Make a project folder with nothing in it.** The folder is the desk's
/// from then on: it is sent to every client and survives a restart, so a
/// second window and a reopened one both see it.
#[derive(Debug, Encode, Decode)]
pub struct CreateProjectFolderRequest {
    pub folder: String,
}

/// Call the project folder `folder` `name` instead, taking every project
/// filed in it along.
#[derive(Debug, Encode, Decode)]
pub struct RenameProjectFolderRequest {
    pub folder: String,
    pub name: String,
}

/// **Forget a project folder.** Only an empty one: the projects filed in a
/// folder are not moved or deleted on its behalf.
#[derive(Debug, Encode, Decode)]
pub struct RemoveProjectFolderRequest {
    pub folder: String,
}

/// Why the desk would not make, rename or remove a project folder.
///
/// Separate from [`ProjectRefusal`] because a folder can be refused for a
/// reason a project cannot: there is only ever one folder of a given name,
/// and filing is what makes a folder rather than a thing done to one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ProjectFolderRefusal {
    /// The name was blank once trimmed, and a folder with no name at all
    /// cannot be told from the projects filed in none.
    Empty,
    /// A folder of that name is already there.
    Exists,
    /// No folder of that name is there any more -- another window removed or
    /// renamed it since this list was drawn.
    Missing,
    /// Projects are still filed in the folder, so removing it would leave
    /// them filed in a folder that is not there.
    NotEmpty,
}

/// Whether a project folder change was made, and why not when it was not.
#[derive(Debug, Default, Encode, Decode)]
pub struct ProjectFolderResponse {
    pub ok: bool,
    pub refusal: Option<ProjectFolderRefusal>,
}

impl From<Result<(), ProjectFolderRefusal>> for ProjectFolderResponse {
    fn from(result: Result<(), ProjectFolderRefusal>) -> Self {
        match result {
            Ok(()) => Self {
                ok: true,
                refusal: None,
            },
            Err(refusal) => Self {
                ok: false,
                refusal: Some(refusal),
            },
        }
    }
}

/// **Clear the timeline for a new project**, leaving the saved projects and
/// the recordings alone. The browser warns first: whatever is there and
/// unsaved is gone once this is sent. The desk is on no project afterwards,
/// so the first save asks for a name.
#[derive(Debug, Encode, Decode)]
pub struct NewProjectRequest {
    /// Keep every lane as it is set up, with its takes taken off it, rather
    /// than clearing the lanes too.
    pub keep_layout: bool,
}

/// Why a project was not opened, started, filed, renamed or removed --
/// [`ProjectResponse`] carries one whenever it says the desk did not do the
/// thing, so the browser can say which of these it was rather than only that
/// nothing happened.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ProjectRefusal {
    /// A lane is still writing a take. Opening would pull the timeline out
    /// from under it and leave a file nothing names, so the whole open is
    /// refused rather than half of it.
    Recording,
    /// No project on the desk has that id -- it was removed, by this browser
    /// or another, since the list this request came from was drawn.
    Missing,
    /// The new name was blank once trimmed, and a project with no name at all
    /// cannot be told apart from the others in the list.
    Name,
}

/// Whether the desk found the project the request named and did the thing,
/// and why not when it did not.
#[derive(Debug, Default, Encode, Decode)]
pub struct ProjectResponse {
    pub ok: bool,
    pub refusal: Option<ProjectRefusal>,
}

impl From<Result<(), ProjectRefusal>> for ProjectResponse {
    fn from(result: Result<(), ProjectRefusal>) -> Self {
        match result {
            Ok(()) => Self {
                ok: true,
                refusal: None,
            },
            Err(refusal) => Self {
                ok: false,
                refusal: Some(refusal),
            },
        }
    }
}

/// **Write what is on the timeline out as a project file**: versioned JSON
/// holding the lanes, their takes and settings, with each take naming the
/// recordings it plays by id and name rather than carrying them.
#[derive(Debug, Encode, Decode)]
pub struct ExportProjectRequest;

/// The project file, and the name of the project the timeline came from --
/// empty when it came from none, which the browser names for itself.
#[derive(Debug, Default, Encode, Decode)]
pub struct ExportProjectResponse {
    pub name: String,
    pub json: String,
}

/// **Make a new project out of a project file.** Never writes over one: a
/// name already taken gets a number after it. `name` is used when the file
/// names no project.
#[derive(Debug, Encode, Decode)]
pub struct ImportProjectRequest {
    pub name: String,
    pub json: String,
}

/// Why a project file was not imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ProjectImportRefusal {
    /// Not a project file this desk can read at all.
    Malformed,
    /// A project file written by a newer livemix, in a version this one does
    /// not know.
    Newer,
}

/// The project the file became, or empty with the reason it was refused.
#[derive(Debug, Default, Encode, Decode)]
pub struct ImportProjectResponse {
    pub project_id: ProjectId,
    pub refusal: Option<ProjectImportRefusal>,
}

/// A project is gone.
#[derive(Debug, Encode, Decode)]
pub struct ProjectRemovedEvent {
    pub project_id: ProjectId,
}

/// **Save over the project that is open, without being told which one it is.**
///
/// The desk saves by identifier rather than by name, so a project that was
/// renamed since it was opened is still the one written over; saving by name
/// would quietly mint a second project under the old name instead.
#[derive(Debug, Encode, Decode)]
pub struct SaveCurrentProjectRequest;

/// Ask which project is open.
#[derive(Debug, Encode, Decode)]
pub struct CurrentProjectRequest;

/// Which project is open, or `None` when the timeline came from nowhere: a
/// fresh desk, or one whose project was removed out from under it.
#[derive(Debug, Default, Encode, Decode)]
pub struct CurrentProjectResponse {
    pub project: Option<LibraryProject>,
}

/// The open project changed -- another was opened, this one was saved under a
/// new name, or the one that was open is gone.
#[derive(Debug, Encode, Decode)]
pub struct CurrentProjectEvent {
    pub project: Option<LibraryProject>,
}
