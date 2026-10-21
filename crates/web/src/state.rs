use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::rc::{Rc, Weak};

use yew::prelude::*;

use crate::components::{Stretch, StripLayoutConfig};
use crate::error::{Error, ErrorSink, Message, RcError, undo_message};
use crate::l10n::Phrases;

fn classify_track_response<T, E>(
    result: Result<T, E>,
    applied: impl FnOnce(&T) -> bool,
    message: Message,
) -> Result<T, Message> {
    result
        .map_err(|_| message)
        .and_then(|value| applied(&value).then_some(value).ok_or(message))
}

enum RevealClassification<E> {
    Success,
    Refused(Message),
    Transport(E),
}

fn classify_reveal_response<E>(result: Result<api::RevealResponse, E>) -> RevealClassification<E> {
    match result {
        Ok(response) if response.revealed => RevealClassification::Success,
        Ok(response) => RevealClassification::Refused(match response.refusal {
            Some(api::RevealRefusal::MissingRecording) => Message::RevealMissingRecording,
            Some(api::RevealRefusal::MissingDirectory) => Message::RevealMissingDirectory,
            Some(api::RevealRefusal::LaunchFailed) | None => Message::RevealLaunchFailed,
        }),
        Err(error) => RevealClassification::Transport(error),
    }
}

/// Turn a session response into either its value or an operation-specific
/// localized error, keeping transport and semantic refusals on one path.
fn classify_session_response<T, E>(
    result: Result<T, E>,
    refusal: impl FnOnce(&T) -> Option<api::SessionRefusal>,
    message: Message,
) -> Result<T, Message> {
    result
        .map_err(|_| message)
        .and_then(|value| refusal(&value).map_or(Ok(value), |_| Err(message)))
}

use api::{
    BusId, Carries, ChainHost, ChainPorts, Channel, ChannelMap, ConfigField, ConfigKey,
    ControlTarget, DcaId, DcaTarget, Direction, GlobalId, GraphLinkId, Insertion, Kind,
    MeterLevels, PluginId, PluginKey, PluginKind, PluginLevels, PluginTap, Polarity, PortId,
    RecordingId, Rule, SampleTarget, SessionId, Signal, SnippetId, Style, TrackId, TrackTarget,
    TransportState, ValueExt,
};
use musli_web::web03::prelude::*;

/// What moved in one part of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change<T> {
    One(T),
    All,
}

/// The listeners watching one part of the model.
pub(crate) struct Topic<T> {
    listeners: RefCell<HashMap<u64, Callback<T>>>,
    next: Cell<u64>,
}

impl<T> Topic<T> {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            listeners: RefCell::new(HashMap::new()),
            next: Cell::new(0),
        })
    }

    /// Watch this part of the model until the returned listener is dropped.
    fn listen(self: &Rc<Self>, callback: Callback<T>) -> Listener<T> {
        let key = self.next.get();
        self.next.set(key.wrapping_add(1));
        self.listeners.borrow_mut().insert(key, callback);

        Listener {
            topic: Rc::downgrade(self),
            key,
        }
    }

    /// Tell everyone watching that it moved.
    fn emit(&self, value: T)
    where
        T: Clone,
    {
        let listeners = self
            .listeners
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<_>>();

        for listener in listeners {
            listener.emit(value.clone());
        }
    }
}

/// A registration with a [`Topic`], which ends when this is dropped.
pub(crate) struct Listener<T> {
    topic: Weak<Topic<T>>,
    key: u64,
}

impl<T> Drop for Listener<T> {
    #[inline]
    fn drop(&mut self) {
        if let Some(topic) = self.topic.upgrade() {
            topic.listeners.borrow_mut().remove(&self.key);
        }
    }
}

/// Redraw a function component whenever the part of the model it subscribes to
/// moves.
///
/// A struct component holds its [`Listener`] in a field, which is what keeps it
/// watching. A function component has no fields, so the listener is kept in hook
/// storage for as long as the component is mounted and the redraw is a forced
/// update. Called once per part being watched:
///
/// ```ignore
/// use_changes(|on| global.on_timings(on));
/// use_changes(|on| global.on_clock(on));
/// ```
#[hook]
pub(crate) fn use_changes<T, F>(subscribe: F)
where
    T: 'static,
    F: FnOnce(Callback<T>) -> Listener<T>,
{
    let redraw = use_force_update();

    let _listener = use_memo((), move |()| {
        subscribe(Callback::from(move |_: T| redraw.force_update()))
    });
}

/// Replace a field with a decoded value, reporting whether it changed anything.
/// A stored strip width, as a count of units this build will draw. Out of
/// range is clamped rather than dropped: a strip is still a strip at whatever
/// somebody typed into the row.
fn strip_units(value: &api::Value) -> Option<u32> {
    let width = value.to_i64()?;

    Some(api::clamp_strip_units(
        u32::try_from(width).unwrap_or(api::STRIP_UNITS),
    ))
}

/// A stored layout, or the arrangement livemix ships where the row cannot be
/// read at all — a version this build does not know, or a row written by hand.
fn strip_layout(value: &api::Value) -> Option<Option<StripLayoutConfig>> {
    Some(StripLayoutConfig::decode(value))
}

/// The controllers a stored row names, dropping any id this build cannot read
/// rather than leaving the port with half of them. The desk writes the row as
/// the ids' own text so it stays readable.
fn read_controllers(value: &api::Value) -> Vec<api::ControllerId> {
    let Some(ids) = value.decode::<Vec<String>>() else {
        return Vec::new();
    };

    ids.iter().filter_map(|id| id.parse().ok()).collect()
}

/// How far a strip standing at `from` in its own run has to move to land where
/// a stored `ord` puts it. A row naming somewhere the run does not reach moves
/// it as far that way as there is room for, which is where a drag would have
/// left it.
fn order_delta(from: usize, order: i64) -> i32 {
    let from = i64::try_from(from).unwrap_or(i64::MAX);

    order
        .saturating_sub(from)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// What a picker goes on showing while a never-written insertion is on its
/// way to the server, which answers with the point it resolves to. The
/// sentinel itself is never shown: it draws a tap short of the chain, and a
/// reset that resolves to the point already stored is answered with no event
/// at all, so nothing would arrive to take it back off the screen.
fn shown_insertion(sent: Insertion, showing: Insertion) -> Insertion {
    match sent {
        Insertion::Unknown => showing,
        chosen => chosen,
    }
}

/// Whether one configuration write is a playback point left for the server to
/// resolve, which is held back from the mirror for the reason in
/// [`shown_insertion`].
fn unresolved_playback(key: &ConfigKey, value: &api::Value) -> bool {
    ConfigField::from_key(key) == Some(ConfigField::PlaybackInsertion)
        && value.to_i64().map(Insertion::from_stored) == Some(Insertion::Unknown)
}

fn set<T>(field: &mut T, value: Option<T>) -> bool
where
    T: PartialEq,
{
    match value {
        Some(value) if *field != value => {
            *field = value;
            true
        }
        _ => false,
    }
}

/// One saved way of looking at the mixer, as the picker lists it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    pub(crate) name: String,
    pub(crate) style: Style,
}

impl Session {
    /// A session as it stands before its name and colours have arrived.
    pub(crate) fn new(id: SessionId) -> Self {
        Self {
            id,
            name: String::new(),
            style: Style::default(),
        }
    }

    /// Apply one configuration value, reporting whether it changed anything.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &api::Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, value.as_str().map(String::from)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            _ => false,
        }
    }

    /// Where this session sits in the picker.
    pub(crate) fn order(&self) -> (bool, String, SessionId) {
        (!self.id.is_default(), self.name.to_lowercase(), self.id)
    }
}

#[derive(Debug)]
pub(crate) struct Bus {
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) kind: Kind,
    /// Whether this bus takes messages, beside whatever samples its [`Kind`]
    /// says it takes. **A bus answers the same two questions a port does**, and
    /// neither answer forces the other.
    pub(crate) midi_enabled: bool,
    /// What actually reaches this bus, as the desk works it out. Held so a
    /// window that wants to say what is arriving can, and so the strip can
    /// offer the traffic window on a bus that is carrying messages without
    /// being laid out for them; everything else a strip draws comes from
    /// [`Bus::capabilities`] - see [`Carries`].
    pub(crate) carries: Carries,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) balance: f32,
    pub(crate) fader: Fader,
    pub(crate) record: bool,
    pub(crate) desktop: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<StripLayoutConfig>,
    pub(crate) inputs: HashMap<PortId, BusInput>,
    pub(crate) outputs: HashMap<PortId, BusOutput>,
}

impl Bus {
    /// Apply one configuration value, reporting whether it changed anything.
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &api::Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, value.as_str().map(String::from)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set(&mut self.desktop, value.as_bool()),
            ConfigField::MidiEnabled => set(&mut self.midi_enabled, value.as_bool()),
            ConfigField::Width => set(&mut self.width, strip_units(value)),
            ConfigField::StripLayout => set(&mut self.layout, strip_layout(value)),
            _ => false,
        }
    }

    /// **What this bus is set up to carry**, which is what its strip is drawn
    /// from. The same question [`Port::capabilities`] answers, out of the same
    /// two fields.
    pub(crate) fn capabilities(&self) -> Carries {
        Carries::configured(self.kind, self.midi_enabled)
    }

    /// The assignments an input link shows in the routing matrix: what it
    /// actually delivers, or nothing at all when it is disabled.
    pub(crate) fn input_delivery(&self, from: &Port) -> ChannelMap {
        match self.inputs.get(&from.id) {
            Some(input) if input.enabled => input
                .channels
                .resolve(from.kind.channels().max(1), self.kind.channels().max(1)),
            _ => ChannelMap::NONE,
        }
    }

    /// The assignments an output link shows in the routing matrix. A
    /// destination that was never routed has no row, which is the same as one
    /// that assigns nothing.
    pub(crate) fn output_delivery(&self, to: &Port) -> ChannelMap {
        match self.outputs.get(&to.id) {
            Some(output) => output
                .channels
                .resolve(self.kind.channels().max(1), to.kind.channels().max(1)),
            None => ChannelMap::NONE,
        }
    }
}

/// A fader that carries no signal, only the strips assigned to it.
#[derive(Debug)]
pub(crate) struct Dca {
    pub(crate) id: DcaId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) targets: BTreeSet<DcaTarget>,
    pub(crate) fader: Fader,
    pub(crate) desktop: bool,
    pub(crate) width: u32,
    pub(crate) layout: Option<StripLayoutConfig>,
}

impl Dca {
    /// Apply one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &api::Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, value.as_str().map(String::from)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set(&mut self.desktop, value.as_bool()),
            ConfigField::Width => set(&mut self.width, strip_units(value)),
            ConfigField::StripLayout => set(&mut self.layout, strip_layout(value)),
            _ => false,
        }
    }
}

/// One recording track: a lane of takes, and where they come from and go back
/// to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Track {
    pub(crate) id: TrackId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) target: Option<TrackTarget>,
    pub(crate) insertion: Insertion,
    pub(crate) playback_insertion: Insertion,
    pub(crate) audio_layout: api::TrackAudioLayout,
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
    pub(crate) capture: api::TrackCapture,
    pub(crate) armed: bool,
    pub(crate) gain: f32,
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
    pub(crate) height: u32,
    pub(crate) snippets: BTreeMap<SnippetId, Snippet>,
}

impl Track {
    /// Apply one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &api::Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, value.as_str().map(String::from)),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Height => match value.to_i64() {
                Some(height) => set(
                    &mut self.height,
                    Some(height.clamp(0, i64::from(u32::MAX)) as u32),
                ),
                None => false,
            },
            ConfigField::AudioLayout => set(
                &mut self.audio_layout,
                value.to_i64().and_then(api::TrackAudioLayout::from_stored),
            ),
            ConfigField::PlaybackInsertion => match value.to_i64() {
                Some(insertion) => set(
                    &mut self.playback_insertion,
                    Some(Insertion::from_stored(insertion)),
                ),
                None => false,
            },
            _ => false,
        }
    }

    /// Where this lane's playback is summed in: its feed, or its own playback
    /// point on the strip it taps -- independent of `insertion`, which is
    /// where it *records* from.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.playback_insertion)),
        }
    }
}

/// Where a take's player attaches: wherever its track feeds, the same way a
/// track attaches to one -- a bus, or an output port, the same two
/// [`TrackTarget`] already knows. A feed that can't host one (an input port,
/// where nothing downstream ever plays audio back out, or no feed at all)
/// falls back to the desk's first bus -- any bus can host the transient
/// player, and this is the one already carrying everything else. `None` only
/// when the desk carries no bus at all.
///
/// Shared between `Tracks` (deciding whether a take's menu offers Play at
/// all) and the take player window (which channel a freshly opened player
/// actually loads onto).
pub(crate) fn player_target(global: &Global, track: &Track) -> Option<TrackTarget> {
    if let Some((target, _)) = track.feeds()
        && can_host_player(global, target)
    {
        return Some(target);
    }

    global
        .buses()
        .borrow()
        .values()
        .next()
        .map(|bus| TrackTarget::Bus { id: bus.id })
}

/// Where a recording's player attaches when it is played straight from the
/// library rather than from a take: wherever a track still playing it feeds,
/// the same as Play on that take, else the desk's first bus. A recording no
/// track uses lands on that bus; `None` only when there is nowhere at all.
pub(crate) fn recording_player_target(
    global: &Global,
    recording_id: RecordingId,
) -> Option<TrackTarget> {
    let fed = global
        .tracks()
        .borrow()
        .values()
        .filter(|track| {
            track
                .snippets
                .values()
                .any(|snippet| snippet.recording_id() == recording_id)
        })
        .filter_map(|track| track.feeds().map(|(target, _)| target))
        .find(|&target| can_host_player(global, target));

    if fed.is_some() {
        return fed;
    }

    global
        .buses()
        .borrow()
        .values()
        .next()
        .map(|bus| TrackTarget::Bus { id: bus.id })
}

/// Whether a channel can host the take player's transient playback. A bus
/// always can; an output port can too, since it is processed exactly like a
/// bus -- its own fader, its own chain -- but an input port cannot, since
/// nothing downstream of it plays audio back out.
fn can_host_player(global: &Global, target: TrackTarget) -> bool {
    match target {
        TrackTarget::Bus { .. } => true,
        TrackTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .is_some_and(|port| port.direction == Direction::Output),
    }
}

/// **One stretch of one recording inside a take.**
pub(crate) use api::SnippetPart as Part;

/// One take, or one piece of one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Snippet {
    pub(crate) id: SnippetId,
    pub(crate) at: u64,
    pub(crate) ord: u32,
    pub(crate) recording: bool,
    pub(crate) muted: bool,
    pub(crate) parts: Vec<Part>,
    /// Called something of its own, or empty to fall back to the name of the
    /// recording it plays.
    pub(crate) name: String,
}

impl Snippet {
    /// **How long the take is**, which is how far its longest part reaches.
    /// Derived rather than kept, exactly as it is on the desk: a length beside
    /// the parts is a length that can disagree with them.
    #[inline]
    pub(crate) fn len(&self) -> u64 {
        api::parts::len(&self.parts)
    }

    /// The recording the take begins in, which for a take of one part is the
    /// only one it plays.
    #[inline]
    pub(crate) fn recording_id(&self) -> RecordingId {
        api::parts::recording_id(&self.parts)
    }

    /// Where the take begins inside the recording it begins in.
    #[inline]
    pub(crate) fn offset(&self) -> u64 {
        api::parts::offset(&self.parts)
    }

    /// **Empty stretch before the take's material begins**, which is what lets
    /// a take be longer than what it plays. Zero for every take that begins
    /// where its material does, and for a crossfade, whose parts stand at
    /// their own offsets inside it.
    #[inline]
    pub(crate) fn lead(&self) -> u64 {
        self.parts.first().map(|p| p.start).unwrap_or(0)
    }

    /// How much of the take is material, which is all of it but the lead.
    #[inline]
    pub(crate) fn played(&self) -> u64 {
        self.len().saturating_sub(self.lead())
    }

    /// **Whether this take is a crossfade**, which is what more than one part
    /// means: two recordings heard at once over the stretch they share.
    #[inline]
    pub(crate) fn is_faded(&self) -> bool {
        self.parts.len() > 1
    }

    /// **Where two parts cross**, as `(from, to)` frames inside the take, for
    /// each seam that has an overlap. The crossfade *is* the overlap, so this is
    /// read rather than stored -- and a seam the parts have been pulled apart at
    /// answers nothing, which is what makes a gap a gap.
    pub(crate) fn crossings(&self) -> impl Iterator<Item = (usize, u64, u64)> + '_ {
        api::parts::crossings(&self.parts)
    }
}

/// Where a take lands in its lane's run when it is pushed `delta` places.
pub(crate) fn reordered(from: usize, len: usize, delta: i32) -> usize {
    (from as i64 + i64::from(delta)).clamp(0, len as i64 - 1) as usize
}

/// A stretch of a take's waveform, as it came off the wire.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PeaksTail {
    pub(crate) first: usize,
    pub(crate) bucket: u32,
    pub(crate) channels: u8,
    pub(crate) origin: u64,
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
    /// Whether the desk had anything to answer from. See
    /// [`api::SnippetPeaksResponse::answered`].
    pub(crate) answered: bool,
}

/// A take's waveform, as the lane draws it.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Peaks {
    pub(crate) bucket: u32,
    pub(crate) channels: u8,
    pub(crate) origin: u64,
    pub(crate) first: usize,
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
}

impl Peaks {
    /// How many buckets this holds.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.min.len() / usize::from(self.channels).max(1)
    }

    /// Append what the server sent, if it starts where this ends.
    pub(crate) fn absorb(
        &mut self,
        first: usize,
        bucket: u32,
        channels: u8,
        origin: u64,
        min: &[f32],
        max: &[f32],
    ) -> bool {
        let ends_at = self.origin + self.len() as u64 * u64::from(self.bucket.max(1));

        let carries_on = bucket == self.bucket
            && channels == self.channels
            && first == self.first + self.len()
            && origin == ends_at;

        if !carries_on {
            self.bucket = bucket;
            self.channels = channels;
            self.origin = origin;
            self.first = first;
            self.min.clear();
            self.max.clear();
        }

        self.min.extend_from_slice(min);
        self.max.extend_from_slice(max);
        carries_on
    }

    /// Whether there is anything to draw.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// One column of one channel.
    pub(crate) fn channel_column(&self, index: usize, channel: usize) -> Option<(f32, f32)> {
        let channels = usize::from(self.channels).max(1);
        let at = index * channels + channel.min(channels - 1);

        Some((*self.min.get(at)?, *self.max.get(at)?))
    }

    /// How many channels the summary holds, at least one.
    #[inline]
    pub(crate) fn channels(&self) -> usize {
        usize::from(self.channels).max(1)
    }
}

/// One recording: a file on the server, and what it holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Recording {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) rate: u32,
    pub(crate) signal: api::Signal,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    /// How many times its notes have been edited; see
    /// [`api::RecordingUpdatedEvent::revision`].
    pub(crate) revision: u64,
    /// When this recording was made, in epoch milliseconds.
    pub(crate) started: u64,
    /// See [`api::RecordingUpdatedEvent::name`]; read it through
    /// `library_names::synced_recording_name`.
    pub(crate) name: String,
    /// The folder `file` is in.
    pub(crate) folder: String,
    /// Whether it is in Trash rather than the library.
    pub(crate) removed: bool,
}

/// One entry of [`Global::recording_problems`].
#[derive(Debug, Clone)]
pub(crate) struct RecordingProblem {
    pub(crate) message: String,
    /// What `RecordingUpdatedEvent::problem` said, when this was reported by
    /// [`Global::report_synced_recording_problem`] (as the recording last
    /// synced) rather than by [`Global::report_recording_problem`] (an actual
    /// attempt to play, rebuild, check, or repair it). Only this kind is
    /// ever cleared by a later sync reporting none --
    /// [`Global::clear_synced_recording_problem`] leaves the other kind
    /// standing, since a sync is not the action whose failure it reported.
    /// Kept so a take can word it as a take's, whichever surface's words
    /// `message` was written in.
    pub(crate) synced: Option<api::ActionRefusal>,
}

impl Snippet {
    /// Where this take ends on the transport, in frames.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.at.saturating_add(self.len())
    }

    /// Whether this take covers `position`.
    #[inline]
    pub(crate) fn covers(&self, position: u64) -> bool {
        position >= self.at && position < self.end()
    }
}

#[derive(Debug)]
pub(crate) struct Port {
    pub(crate) direction: Direction,
    pub(crate) id: PortId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) channel: Channel,
    pub(crate) kind: Kind,
    pub(crate) midi_enabled: bool,
    /// What actually reaches this port, as the desk worked it out. Never
    /// derived here: a port's chain can make audio out of nothing, and only the
    /// desk has the chain and the negotiated format both in view.
    pub(crate) carries: Carries,
    pub(crate) style: Style,
    /// The controllers that read this port, where it is one a MIDI controller
    /// is reached through.
    pub(crate) controllers: Vec<api::ControllerId>,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) trim: f32,
    /// What an output port trims by on its way to the device, once the strip's
    /// effects have run. Unity on a port nobody has trimmed.
    pub(crate) output_gain: f32,
    /// Milliseconds an output port holds its signal back on its way to the
    /// device.
    pub(crate) output_delay: u32,
    /// An output's override of the desk's latency compensation, or `None`
    /// where it follows it.
    pub(crate) report_latency: Option<bool>,
    pub(crate) auto_output_delay: bool,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) monitor: bool,
    /// Whether the strip's rules make links; a disconnected strip makes none.
    pub(crate) connected: bool,
    /// Whether the strip offers to be disconnected at all.
    pub(crate) disconnectable: bool,
    pub(crate) record: bool,
    pub(crate) fader: Fader,
    pub(crate) desktop: bool,
    pub(crate) device: bool,
    /// How firmly the strip holds the apps its rules match.
    pub(crate) app_hold: api::AppHold,
    pub(crate) width: u32,
    pub(crate) layout: Option<StripLayoutConfig>,
    pub(crate) outputs: HashMap<PortId, PortOutput>,
}

/// One direct out, as this browser holds it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct PortOutput {
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
}

impl Port {
    pub(crate) fn capabilities(&self) -> Carries {
        Carries::configured(self.kind, self.midi_enabled)
    }

    pub(crate) fn endpoint_count(&self) -> usize {
        self.kind.channels() + usize::from(self.midi_enabled)
    }

    /// The assignments a direct out shows in the routing matrix: what it
    /// actually delivers, or nothing at all where there is no route.
    pub(crate) fn direct_delivery(&self, to: &Port) -> ChannelMap {
        match self.outputs.get(&to.id) {
            Some(output) => output
                .channels
                .resolve(self.kind.channels().max(1), to.kind.channels().max(1)),
            None => ChannelMap::NONE,
        }
    }

    /// Where a direct out into `to` reads this strip, resolved.
    pub(crate) fn direct_insertion(&self, to: PortId) -> Insertion {
        self.outputs
            .get(&to)
            .map_or(api::DIRECT_OUT_INSERTION, |output| {
                output.insertion.direct_out()
            })
    }

    /// Apply one configuration value. See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &api::Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, value.as_str().map(String::from)),
            ConfigField::Channel => set(&mut self.channel, value.decode::<Channel>()),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set(&mut self.desktop, value.as_bool()),
            ConfigField::Connected => set(&mut self.connected, value.as_bool()),
            ConfigField::Disconnectable => set(&mut self.disconnectable, value.as_bool()),
            ConfigField::AutoOutputDelay => set(&mut self.auto_output_delay, value.as_bool()),
            ConfigField::Device => set(&mut self.device, value.as_bool()),
            ConfigField::AppHold => set(&mut self.app_hold, api::AppHold::from_value(value)),
            ConfigField::MidiEnabled => set(&mut self.midi_enabled, value.as_bool()),
            ConfigField::Width => set(&mut self.width, strip_units(value)),
            ConfigField::StripLayout => set(&mut self.layout, strip_layout(value)),
            ConfigField::Controller => set(&mut self.controllers, Some(read_controllers(value))),
            _ => false,
        }
    }

    /// The label for one channel of this port.
    pub(crate) fn channel_label(&self, channel: usize) -> String {
        if self.midi_enabled && channel == self.kind.channels() {
            return format!("{} MIDI", self.name);
        }

        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The label for a channel this port does not have.
    ///
    /// The MIDI suffix survives disable and follows audio-width changes;
    /// removed audio rules do not. Other absent indices cannot use the current
    /// width to infer a mono/stereo label, so retain a positional fallback.
    pub(crate) fn absent_channel_label(&self, channel: usize) -> String {
        if channel == self.kind.channels() {
            return format!("{} MIDI", self.name);
        }

        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }
}

/// The state every fader carries, whatever it sits on.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Fader {
    pub(crate) gain: f32,
    pub(crate) mute: bool,
    pub(crate) solo: bool,
}

/// One source feeding a bus.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct BusInput {
    pub(crate) enabled: bool,
    pub(crate) fader: Fader,
    pub(crate) balance: f32,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
}

/// One destination the bus mix is delivered to.
#[derive(Debug, Default)]
pub(crate) struct BusOutput {
    pub(crate) channels: ChannelMap,
}

/// One instantiated plugin in a chain.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    /// What the user calls this one, empty where nothing has been typed.
    pub(crate) name: String,
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) width: api::PluginWidth,
    pub(crate) settings: BTreeMap<String, api::Value>,
    pub(crate) keys: Vec<PluginKey>,
    pub(crate) ports: ChainPorts,
    pub(crate) taps: Vec<PluginTap>,
}

/// The chain-arranging rules are `api`'s, shared with the server: this copy is
/// rearranged as a move is sent, and a move the two ends read differently is a
/// plugin that jumps back when the server's word arrives.
impl api::ChainPlugin for Plugin {
    #[inline]
    fn plugin_id(&self) -> PluginId {
        self.id
    }

    #[inline]
    fn insertion(&self) -> Insertion {
        self.insertion
    }

    #[inline]
    fn set_insertion(&mut self, insertion: Insertion) {
        self.insertion = insertion;
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

impl Plugin {
    /// **What to call this one wherever there is room for a word.** The name if
    /// there is one, and the kind's own short tag otherwise -- so a chain slot
    /// says which of two compressors it is once somebody has said. The kind
    /// names itself with a message key, so that tag comes from `l10n`.
    #[inline]
    pub(crate) fn tag(&self, l10n: &Phrases) -> AttrValue {
        match self.name.is_empty() {
            true => l10n.text(self.kind.tag()).into(),
            false => AttrValue::from(self.name.clone()),
        }
    }

    /// The same, where a whole name will fit. The kind names itself with a
    /// message key, so the word for it comes from `l10n` where nobody has named
    /// this plugin.
    #[inline]
    pub(crate) fn title(&self, l10n: &Phrases) -> AttrValue {
        match self.name.is_empty() {
            true => l10n.text(self.kind.label()).into(),
            false => AttrValue::from(self.name.clone()),
        }
    }

    /// This plugin's parameters, in the order the server indexes them.
    #[inline]
    pub(crate) fn params(&self) -> &'static [dsp::ParamDesc] {
        dsp::descriptor(self.kind).params
    }

    /// Every output this plugin has, in the order its descriptor declares them.
    #[inline]
    pub(crate) fn outputs(&self) -> &'static [dsp::OutputDesc] {
        dsp::descriptor(self.kind).outputs
    }

    /// Every input this plugin has, in the order its descriptor declares them.
    #[inline]
    pub(crate) fn inputs(&self) -> &'static [dsp::InputDesc] {
        dsp::descriptor(self.kind).inputs
    }

    /// How many ports this plugin declares on one side of itself.
    #[inline]
    pub(crate) fn port_count(&self, side: Direction) -> usize {
        match side {
            Direction::Input => self.inputs().len(),
            Direction::Output => self.outputs().len(),
        }
    }

    /// What the port at `index` on one side of this plugin is called, where the
    /// plugin declares one there.
    #[inline]
    pub(crate) fn port_name(&self, side: Direction, index: usize) -> Option<&'static str> {
        match side {
            Direction::Input => self.inputs().get(index).map(|input| input.name),
            Direction::Output => self.outputs().get(index).map(|out| out.name),
        }
    }

    /// **What the port at `index` on one side of this plugin carries.** An
    /// output is always audio; an input is whatever its role says, which is how
    /// a synthesizer's notes input is told from the audio beside it. A port the
    /// plugin does not declare reads as audio, which is what every caller
    /// already draws for one it cannot find.
    #[inline]
    pub(crate) fn port_signal(&self, side: Direction, index: usize) -> Signal {
        let midi = match side {
            Direction::Input => self
                .inputs()
                .get(index)
                .is_some_and(|input| input.role.is_midi()),
            Direction::Output => false,
        };

        match midi {
            true => Signal::Midi,
            false => Signal::Audio,
        }
    }

    /// What one of this plugin's inputs reads off a strip, where it reads off
    /// one at all.
    #[inline]
    pub(crate) fn key(&self, input: usize) -> Option<PluginKey> {
        let input = u8::try_from(input).ok()?;
        self.keys.iter().find(|key| key.input == input).copied()
    }

    /// Whether one of this plugin's inputs reads off a strip.
    #[inline]
    pub(crate) fn keyed(&self, input: usize) -> bool {
        self.key(input).is_some_and(PluginKey::is_keyed)
    }

    /// The current value of one parameter, as the number a control works in.
    #[inline]
    pub(crate) fn value(&self, param: &dsp::ParamDesc) -> f32 {
        match self.settings.get(param.key) {
            Some(value) => param.decode(value),
            None => param.default_f32(),
        }
    }

    /// The value of a parameter by its dense index.
    #[inline]
    pub(crate) fn at(&self, index: usize) -> f32 {
        match self.params().get(index) {
            Some(param) => self.value(param),
            None => 0.0,
        }
    }

    /// The current value of one parameter that counts.
    #[inline]
    pub(crate) fn count(&self, param: &dsp::ParamDesc) -> i64 {
        match self.settings.get(param.key) {
            Some(value) => param.decode_i64(value),
            None => param.default_i64(),
        }
    }

    /// Whether one switch parameter is on.
    #[inline]
    pub(crate) fn is_on(&self, param: &dsp::ParamDesc) -> bool {
        match self.settings.get(param.key) {
            Some(value) => param.decode_bool(value),
            None => param.default_bool(),
        }
    }

    /// The current value of one parameter, as the kind of thing it is.
    #[inline]
    pub(crate) fn setting(&self, param: &dsp::ParamDesc) -> dsp::Setting {
        match param.range {
            dsp::Range::Real { .. } => dsp::Setting::Real(self.value(param)),
            dsp::Range::Int { .. } => dsp::Setting::Int(self.count(param)),
            dsp::Range::Bool { .. } => dsp::Setting::Bool(self.is_on(param)),
        }
    }

    /// The value of a parameter that counts, by its dense index.
    #[inline]
    pub(crate) fn count_at(&self, index: usize) -> i64 {
        match self.params().get(index) {
            Some(param) => self.count(param),
            None => 0,
        }
    }

    /// Whether a toggle parameter is on.
    #[inline]
    pub(crate) fn flag(&self, index: usize) -> bool {
        match self.params().get(index) {
            Some(param) => self.is_on(param),
            None => false,
        }
    }

    /// How many bands an equalizer currently has.
    #[inline]
    pub(crate) fn bands(&self) -> usize {
        dsp::eq::bands(self.count_at(dsp::eq::BAND_COUNT))
    }
}

/// Every host's plugin chain, as the server describes them.
#[derive(Debug, Default)]
pub(crate) struct Plugins {
    chains: BTreeMap<ChainHost, Vec<Plugin>>,
}

impl Plugins {
    /// Every host that has a chain, with it.
    #[inline]
    pub(crate) fn all(&self) -> impl Iterator<Item = (ChainHost, &[Plugin])> {
        self.chains
            .iter()
            .map(|(host, chain)| (*host, chain.as_slice()))
    }

    /// Drop all cached chains before an initial snapshot is replayed.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.chains.clear();
    }

    /// Insert or replace a plugin, keeping its host's chain in order.
    pub(crate) fn update(&mut self, host: ChainHost, plugin: Plugin) -> bool {
        let chain = self.chains.entry(host).or_default();

        match chain.iter_mut().find(|p| p.id == plugin.id) {
            Some(existing) if *existing == plugin => return false,
            Some(existing) => *existing = plugin,
            None => chain.push(plugin),
        }

        chain.sort_by_key(|p| (p.order, p.id));
        true
    }

    /// Remove a plugin, and its host's chain if that was the last of it.
    pub(crate) fn remove(&mut self, host: ChainHost, id: PluginId) -> bool {
        let Some(chain) = self.chains.get_mut(&host) else {
            return false;
        };

        let before = chain.len();
        chain.retain(|p| p.id != id);

        if chain.len() == before {
            return false;
        }

        api::renumber_chain(chain);

        if chain.is_empty() {
            self.chains.remove(&host);
        }

        true
    }

    /// Move a plugin to one of the visible gaps around its host's fader.
    pub(crate) fn place(
        &mut self,
        host: ChainHost,
        id: PluginId,
        insertion: Insertion,
        position: u32,
    ) -> bool {
        let Some(chain) = self.chains.get_mut(&host) else {
            return false;
        };

        api::place_plugin(chain, id, insertion, position)
    }

    /// Carry a plugin from one host's chain into another's.
    pub(crate) fn transfer(
        &mut self,
        from: ChainHost,
        to: ChainHost,
        id: PluginId,
        insertion: Insertion,
        position: u32,
    ) -> bool {
        let Some(source) = self.chains.get_mut(&from) else {
            return false;
        };

        let Some(plugin) = api::detach_plugin(source, id) else {
            return false;
        };

        if source.is_empty() {
            self.chains.remove(&from);
        }

        let destination = self.chains.entry(to).or_default();
        api::attach_plugin(destination, plugin, insertion, position);
        true
    }

    /// Make room in a host's chain for a plugin the server has yet to name.
    pub(crate) fn open_gap(
        &mut self,
        host: ChainHost,
        insertion: Insertion,
        position: u32,
    ) -> bool {
        let Some(chain) = self.chains.get_mut(&host) else {
            return false;
        };

        api::open_chain_gap(chain, insertion, position);
        !chain.is_empty()
    }

    /// Drop everything a host had.
    pub(crate) fn remove_host(&mut self, host: ChainHost) {
        self.chains.remove(&host);
    }

    /// One plugin of a host's chain, to be edited in place.
    pub(crate) fn get_mut(&mut self, host: ChainHost, id: PluginId) -> Option<&mut Plugin> {
        self.chains
            .get_mut(&host)?
            .iter_mut()
            .find(|plugin| plugin.id == id)
    }

    /// A host's whole chain, in order.
    #[inline]
    pub(crate) fn chain(&self, host: ChainHost) -> &[Plugin] {
        self.chains
            .get(&host)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Number of engaged effects on a host, across both insertion points.
    #[inline]
    pub(crate) fn enabled_count(&self, host: ChainHost) -> usize {
        self.chain(host)
            .iter()
            .filter(|plugin| plugin.enabled)
            .count()
    }
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    pub(crate) port: PortId,
    pub(crate) target: api::LinkTarget,
    pub(crate) direction: Direction,
    pub(crate) rule: Rule,
    pub(crate) enabled: bool,
    /// Whether the daemon is currently refusing the link this rule asks for.
    pub(crate) failed: bool,
    /// Whether the app at the other end links there on its own.
    pub(crate) links_itself: bool,
    /// When this page first heard of the link, counting up. Ids are random, so
    /// this is what keeps a channel's rules in the order they were added: a
    /// new rule lands last, beside the press that added it. Kept across
    /// updates by [`Global::put_graph_link`].
    pub(crate) seen: u64,
}

impl GraphLink {
    /// The strip channel a port rule is wired to; a device rule has none.
    #[inline]
    pub(crate) fn channel(&self) -> Option<u32> {
        self.target.channel()
    }

    /// This link, as the matrix and the resolver read it.
    pub(crate) fn crossing(&self, id: GraphLinkId) -> api::crossing::Link<'_> {
        api::crossing::Link {
            id,
            port: self.port,
            target: self.target,
            direction: self.direction,
            rule: &self.rule,
            enabled: self.enabled,
        }
    }
}

/// One target's latest magnitudes, holding every analyzed channel end to end.
#[derive(Debug)]
struct TargetSpectrum {
    channels: usize,
    magnitudes: Vec<f32>,
}

impl TargetSpectrum {
    /// The magnitudes belonging to one channel.
    #[inline]
    fn channel(&self, channel: usize) -> Option<&[f32]> {
        if channel >= self.channels {
            return None;
        }

        let per = self.magnitudes.len().checked_div(self.channels)?;
        self.magnitudes
            .get(channel * per..channel.checked_add(1)? * per)
    }
}

#[derive(Debug)]
pub(crate) struct Samples {
    data: HashMap<SampleTarget, MeterLevels>,
    spectra: HashMap<(SampleTarget, usize), TargetSpectrum>,
    plugins: HashMap<PluginId, PluginLevels>,
    sample_rate: u32,
    spectrum_bands: Vec<api::SpectrumBand>,
}

impl Samples {
    fn new() -> Self {
        Self {
            data: HashMap::new(),
            spectra: HashMap::new(),
            plugins: HashMap::new(),
            sample_rate: 0,
            spectrum_bands: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn replace(&mut self, samples: &[(SampleTarget, MeterLevels)]) {
        for (id, value) in samples {
            self.data.insert(*id, *value);
        }
    }

    /// Replace the operating point of every plugin that reported one.
    #[inline]
    pub(crate) fn replace_plugins(&mut self, plugins: &[(PluginId, PluginLevels)]) {
        for (id, value) in plugins {
            self.plugins.insert(*id, *value);
        }
    }

    /// What a plugin is doing right now, at rest if it has not reported.
    #[inline]
    pub(crate) fn plugin(&self, id: PluginId) -> PluginLevels {
        self.plugins.get(&id).copied().unwrap_or_default()
    }

    /// The levels of every channel of a target, silent if it has not reported.
    #[inline]
    pub(crate) fn get(&self, id: SampleTarget) -> MeterLevels {
        self.data.get(&id).copied().unwrap_or_default()
    }

    /// Replace the per-target spectrum magnitudes for the targets in `spectra`,
    /// recording the graph sample rate the frame was measured at.
    #[inline]
    pub(crate) fn replace_spectra(
        &mut self,
        sample_rate: u32,
        bands: &[api::SpectrumBand],
        spectra: &[api::Spectrum],
    ) {
        self.sample_rate = sample_rate;
        self.spectrum_bands.clear();
        self.spectrum_bands.extend_from_slice(bands);
        self.spectra.clear();

        for s in spectra {
            self.spectra.insert(
                (s.target, s.insertion.tap_index()),
                TargetSpectrum {
                    channels: s.channels as usize,
                    magnitudes: s.magnitudes.clone(),
                },
            );
        }
    }

    /// How many channels the target published in its latest frame, or zero if it
    /// has not published one.
    #[inline]
    pub(crate) fn spectrum_channels(&self, id: SampleTarget, at: Insertion) -> usize {
        self.spectra
            .get(&(id, at.tap_index()))
            .map(|s| s.channels)
            .unwrap_or(0)
    }

    /// The latest magnitudes for one channel of a target, if it published that
    /// channel.
    #[inline]
    pub(crate) fn spectrum(
        &self,
        id: SampleTarget,
        at: Insertion,
        channel: usize,
    ) -> Option<&[f32]> {
        self.spectra.get(&(id, at.tap_index()))?.channel(channel)
    }

    /// The graph sample rate (Hz) of the latest spectra frame, or `0` if none
    /// has arrived yet.
    #[inline]
    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[inline]
    pub(crate) fn spectrum_bands(&self) -> &[api::SpectrumBand] {
        &self.spectrum_bands
    }
}

pub(crate) trait Identifiable<I> {
    /// Get the port id.
    fn id(&self) -> &I;

    /// Get the order specification for the item.
    fn order(&self) -> u32;

    /// Put the item at a new place in its run.
    fn set_order(&mut self, order: u32);
}

impl Identifiable<PortId> for Port {
    #[inline]
    fn id(&self) -> &PortId {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

impl Identifiable<BusId> for Bus {
    #[inline]
    fn id(&self) -> &BusId {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

impl Identifiable<DcaId> for Dca {
    #[inline]
    fn id(&self) -> &DcaId {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

impl Identifiable<TrackId> for Track {
    #[inline]
    fn id(&self) -> &TrackId {
        &self.id
    }

    #[inline]
    fn order(&self) -> u32 {
        self.order
    }

    #[inline]
    fn set_order(&mut self, order: u32) {
        self.order = order;
    }
}

pub(crate) struct Occupied<'a, T> {
    entry: &'a mut T,
}

impl<'a, T> Occupied<'a, T> {
    /// Coerce into the mutable entry.
    pub(crate) fn into_mut(self) -> &'a mut T {
        self.entry
    }
}

pub(crate) struct Vacant<'a, I, T> {
    collection: &'a mut ById<I, T>,
}

impl<'a, I, T> Vacant<'a, I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    pub(crate) fn insert(self, value: T) -> &'a mut T {
        let collection = self.collection;
        let id = *value.id();

        collection.data.push(value);
        collection.sort();

        let at = collection.mapping[&id];
        &mut collection.data[at]
    }
}

pub enum Entry<'a, I, T> {
    Occupied(Occupied<'a, T>),
    Vacant(Vacant<'a, I, T>),
}

#[derive(Debug)]
pub(crate) struct ById<I, T> {
    data: Vec<T>,
    mapping: HashMap<I, usize>,
}

impl<I, T> ById<I, T> {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            mapping: HashMap::new(),
        }
    }

    /// Clear the current collection.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.data.clear();
        self.mapping.clear();
    }

    /// Iterate over the collection, in the order its members are shown in.
    #[inline]
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.data.iter()
    }

    /// Iterate mutably over the collection. Order is fixed by [`Self::sort`], so
    /// this must not touch anything the ordering is derived from, which is why
    /// setting it is [`Identifiable::set_order`]'s and not a caller's.
    #[inline]
    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.data.iter_mut()
    }
}

impl<I, T> ById<I, T>
where
    T: Identifiable<I>,
    I: Copy + Hash + Eq + Ord,
{
    pub(crate) fn entry(&mut self, id: I) -> Entry<'_, I, T> {
        if let Some(&index) = self.mapping.get(&id) {
            Entry::Occupied(Occupied {
                entry: &mut self.data[index],
            })
        } else {
            Entry::Vacant(Vacant { collection: self })
        }
    }

    #[inline]
    pub(crate) fn get(&self, id: &I) -> Option<&T> {
        self.mapping.get(id).and_then(|&index| self.data.get(index))
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, id: &I) -> Option<&mut T> {
        self.mapping
            .get(id)
            .and_then(|&index| self.data.get_mut(index))
    }

    /// Put the collection back into the order it is read in, and the index of
    /// every member back with it.
    #[inline]
    pub(crate) fn sort(&mut self) {
        self.data.sort_by_key(|p| (p.order(), *p.id()));
        self.reindex();
    }

    /// Restate where each member sits in [`Self::data`].
    #[inline]
    fn reindex(&mut self) {
        self.mapping.clear();

        for (index, p) in self.data.iter().enumerate() {
            self.mapping.insert(*p.id(), index);
        }
    }

    /// Move one member `delta` places within the run it belongs to, renumbering
    /// the whole run, and report whether anything moved.
    pub(crate) fn reorder(&mut self, id: I, delta: i32, in_run: impl Fn(&T) -> bool) -> bool {
        let Ok(delta) = isize::try_from(delta) else {
            return false;
        };

        let mut run = self
            .data
            .iter()
            .filter(|&item| in_run(item))
            .map(|item| *item.id())
            .collect::<Vec<_>>();

        let Some(from) = run.iter().position(|other| *other == id) else {
            return false;
        };

        let to = from.saturating_add_signed(delta).min(run.len() - 1);
        let moved = run.remove(from);
        run.insert(to, moved);

        let mut changed = false;

        for (order, id) in run.into_iter().enumerate() {
            let order = order as u32;

            if let Some(item) = self.get_mut(&id)
                && item.order() != order
            {
                item.set_order(order);
                changed = true;
            }
        }

        if changed {
            self.sort();
        }

        changed
    }

    #[inline]
    pub(crate) fn remove(&mut self, id: &I) -> Option<T> {
        let index = *self.mapping.get(id)?;
        let removed = self.data.remove(index);
        self.reindex();
        Some(removed)
    }
}

struct GlobalSamplesState {
    samples: RefCell<Samples>,
    peak_resets: RefCell<HashMap<SampleTarget, u32>>,
}

impl GlobalSamplesState {
    pub(crate) fn new() -> Self {
        Self {
            samples: RefCell::new(Samples::new()),
            peak_resets: RefCell::new(HashMap::new()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct GlobalSamples {
    state: Rc<GlobalSamplesState>,
    version: u64,
}

impl GlobalSamples {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            state: Rc::new(GlobalSamplesState::new()),
            version: 0,
        }
    }

    #[inline]
    pub(crate) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    #[inline]
    pub(crate) fn samples(&self) -> &RefCell<Samples> {
        &self.state.samples
    }

    /// Drop the peak marker every meter reading `target` is holding.
    pub(crate) fn reset_peak(&self, target: SampleTarget) {
        let mut resets = self.state.peak_resets.borrow_mut();
        let epoch = resets.entry(target).or_default();
        *epoch = epoch.wrapping_add(1);
    }

    /// How many times `target`'s marker has been dropped. Compared rather than
    /// read: what a meter does about it is notice that the number has moved.
    #[inline]
    pub(crate) fn peak_epoch(&self, target: SampleTarget) -> u32 {
        self.state
            .peak_resets
            .borrow()
            .get(&target)
            .copied()
            .unwrap_or(0)
    }
}

impl PartialEq<GlobalSamples> for GlobalSamples {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}

/// How many published windows this client keeps, matching what the server keeps
/// (`shared::TIMINGS_HISTORY`): one a second, so an hour.
pub(crate) const TIMINGS_HISTORY: usize = 60 * 60;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlobalTimings {
    pub(crate) sum: u64,
    pub(crate) sum_squares: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
    pub(crate) health: GlobalHealth,
}

/// What the graph clock is doing, mirrored from the server.
pub(crate) type GlobalClock = api::GraphClockEvent;

/// Whether livemix starts with the desktop session, mirrored from the server.
pub(crate) type GlobalAutostart = api::AutostartEvent;

fn autostart_message(refusal: api::AutostartRefusal) -> Message {
    match refusal {
        api::AutostartRefusal::Unsupported => Message::AutostartUnsupported,
        api::AutostartRefusal::ResolvingExecutable => Message::AutostartResolvingExecutable,
        api::AutostartRefusal::CreatingDirectory => Message::AutostartCreatingDirectory,
        api::AutostartRefusal::WritingEntry => Message::AutostartWritingEntry,
        api::AutostartRefusal::RemovingEntry => Message::AutostartRemovingEntry,
        api::AutostartRefusal::Failed => Message::AutostartFailed,
    }
}

fn restart_message(refusal: Option<api::RestartRefusal>) -> Option<Message> {
    refusal.map(|_| Message::Restarting)
}

fn restart_outcome<E>(response: Result<api::RestartResponse, E>) -> Result<Option<Message>, E> {
    response.map(|response| restart_message(response.refusal))
}

/// The playhead, and where takes are written.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct GlobalTransport {
    pub(crate) transport: TransportState,
    seeking: Option<u32>,
    pub(crate) directory: String,
    pub(crate) pinned: bool,
    /// Where waveforms are kept, and whether the command line chose it.
    pub(crate) peaks_directory: String,
    pub(crate) peaks_pinned: bool,
}

impl GlobalTransport {
    /// Take a transport off the meter frame.
    pub(crate) fn absorb(&mut self, transport: TransportState) {
        let settled = match self.seeking {
            Some(was) => transport.generation != was,
            None => true,
        };

        if settled {
            self.seeking = None;
            self.transport = transport;
        }
    }

    /// Note that this browser has just asked the playhead to move.
    fn seeked(&mut self, served: u32) {
        self.seeking.get_or_insert(served);
    }
}

/// Where the server is listening and where else it could, mirrored from it.
pub(crate) type GlobalServer = api::ServerEvent;

/// DSP health counters, mirrored from the backend as the glitches counted over
/// the last [`api::HEALTH_WINDOW`] windows: the last minute.
pub(crate) type GlobalHealth = api::HealthEvent;

impl GlobalTimings {
    /// The accumulators on their own, which is the form everything reading this
    /// window wants it in.
    pub(crate) fn sample(&self) -> api::TimingSample {
        api::TimingSample {
            sum: self.sum,
            sum_squares: self.sum_squares,
            count: self.count,
            min: self.min,
            max: self.max,
            health: api::HealthEvent::default(),
            devices: Vec::new(),
        }
    }
}

/// Deliberately not `Debug`: it now holds the socket and the requests in flight
/// over it, neither of which has a useful rendering or wants one.
struct GlobalState {
    configs: RefCell<BTreeMap<ConfigKey, api::Value>>,
    session_configs: RefCell<BTreeMap<ConfigKey, api::Value>>,
    config_seq: RefCell<BTreeMap<(api::ConfigScope, ConfigKey), u64>>,
    sessions: RefCell<BTreeMap<SessionId, Session>>,
    session_presence: RefCell<BTreeMap<SessionId, u32>>,
    ports: RefCell<ById<PortId, Port>>,
    buses: RefCell<ById<BusId, Bus>>,
    dcas: RefCell<ById<DcaId, Dca>>,
    tracks: RefCell<ById<TrackId, Track>>,
    recordings: RefCell<HashMap<RecordingId, Recording>>,
    /// The last known reason a recording's take could not be played, its
    /// waveform rebuilt, or its file checked or repaired, kept so every place
    /// that shows one -- the take player, the tracks lane, the library row --
    /// agrees on which recordings have a problem, and none of them logs the
    /// same failure twice -- see `Global::recording_problems`.
    recording_problems: RefCell<HashMap<RecordingId, RecordingProblem>>,
    player_loading: Cell<Option<RecordingId>>,
    /// Where the open take player sums into its destination, for the views
    /// that draw a capture on that same destination. A capture at a stage runs
    /// before the player injects at that stage, so a capture can only hear a
    /// player fed in ahead of it, and the lane head is where that has to be
    /// said. Polled state rather than broadcast state: only the player window
    /// asks, so it publishes what it learns here for everybody else.
    player_feed: Cell<Option<(TrackTarget, api::Insertion)>>,
    recording_operations: RefCell<api::RecordingOperationsEvent>,
    recording_operations_changed: Rc<Topic<()>>,
    library_folders_changed: Rc<Topic<()>>,
    player_loading_changed: Rc<Topic<()>>,
    player_feed_changed: Rc<Topic<()>>,
    transport: RefCell<GlobalTransport>,
    timings: RefCell<GlobalTimings>,
    device_health: RefCell<Vec<api::DeviceHealth>>,
    persist_problem: RefCell<Option<api::PersistProblem>>,
    timings_history: RefCell<VecDeque<api::TimingSample>>,
    timings_first: Cell<u64>,
    clock: RefCell<GlobalClock>,
    latency: RefCell<api::LatencyEvent>,
    midi_learn: RefCell<Option<api::ControlAddress>>,
    midi_range_edit: RefCell<Option<api::MidiBindingId>>,
    peers: RefCell<Vec<api::PeerLink>>,
    shared_devices: RefCell<Vec<api::SharedDevice>>,
    autostart: RefCell<GlobalAutostart>,
    server: RefCell<GlobalServer>,
    graph_links: RefCell<BTreeMap<GraphLinkId, GraphLink>>,
    graph_links_seen: Cell<u64>,
    graph_nodes: RefCell<BTreeMap<GlobalId, api::GraphNode>>,
    graph_ports: RefCell<BTreeMap<GlobalId, api::GraphPort>>,
    foreign_links: RefCell<HashMap<(PortId, u32, GlobalId), GlobalId>>,
    plugins: RefCell<Plugins>,
    naming: Cell<Option<u64>>,
    channel: RefCell<ws::Channel>,
    pending: RefCell<VecDeque<Pending>>,
    ports_changed: Rc<Topic<Change<PortId>>>,
    order_changed: Rc<Topic<()>>,
    buses_changed: Rc<Topic<Change<BusId>>>,
    dcas_changed: Rc<Topic<Change<DcaId>>>,
    tracks_changed: Rc<Topic<Change<TrackId>>>,
    transport_changed: Rc<Topic<()>>,
    /// Fires whenever `recording_problems` changes, so a take's mark and its
    /// player's own box redraw on their own rather than waiting for whatever
    /// next redraws them for an unrelated reason.
    recording_problems_changed: Rc<Topic<()>>,
    /// Fires whenever the desk says a project was saved, renamed or removed.
    /// The list itself is never held here: the library asks for it, because
    /// nothing else in the app has any use for it.
    projects_changed: Rc<Topic<()>>,
    plugins_changed: Rc<Topic<Change<ChainHost>>>,
    graph_changed: Rc<Topic<()>>,
    sessions_changed: Rc<Topic<()>>,
    config_changed: Rc<Topic<Change<ConfigKey>>>,
    clock_changed: Rc<Topic<()>>,
    midi_learn_changed: Rc<Topic<()>>,
    midi_range_edit_changed: Rc<Topic<()>>,
    peers_changed: Rc<Topic<()>>,
    shared_devices_changed: Rc<Topic<()>>,
    autostart_changed: Rc<Topic<()>>,
    persist_changed: Rc<Topic<()>>,
    server_changed: Rc<Topic<()>>,
    timings_changed: Rc<Topic<()>>,
    connection_changed: Rc<Topic<()>>,
    requests: RefCell<HashMap<u64, ws::Request>>,
    next_request: Cell<u64>,
    stated: Cell<Stated>,
    errors: ErrorSink,
}

/// **How much of what this browser looks at the server has finished stating.**
///
/// Two replays fill the model and each ends with an event of its own: the
/// desk's and the joined session's. Until both have, an empty table says the
/// desk has not spoken yet rather than that it has nothing - a difference
/// anything reading the model has to make, and one no elapsed time can. A
/// dropped connection and a session change each put the halves they invalidate
/// back, so the answer is never stale in the direction that matters.
#[derive(Default, Clone, Copy)]
struct Stated {
    desk: bool,
    session: bool,
}

impl GlobalState {
    // Own-channel state echoes are suppressed, so successful replies must
    // publish the same flag change locally before their caller rereads Trash.
    fn removed_reply(&self, id: RecordingId, response: &api::RemoveRecordingResponse) {
        if response.removed && response.refusal.is_none() {
            self.set_removed(id, true);
        }
    }

    fn restored_reply(&self, file: &str, response: &api::RetiredTakeResponse) {
        if response.refusal.is_some() {
            return;
        }
        let id = self
            .recordings
            .borrow()
            .values()
            .find(|recording| recording.removed && recording.file == file)
            .map(|recording| recording.id);
        if let Some(id) = id {
            self.set_removed(id, false);
        }
    }

    fn set_removed(&self, id: RecordingId, removed: bool) {
        let changed = self
            .recordings
            .borrow_mut()
            .get_mut(&id)
            .is_some_and(|recording| {
                if recording.removed == removed {
                    return false;
                }
                recording.removed = removed;
                true
            });
        if changed {
            self.tracks_changed.emit(Change::All);
        }
    }

    /// Put one request on the wire, over the channel that must already be open.
    fn dispatch<T>(state: &Rc<GlobalState>, message: Message, body: T)
    where
        T: musli_web::api::Request,
    {
        let key = state.next_request.get();
        state.next_request.set(key.wrapping_add(1));

        let weak = Rc::downgrade(state);

        let request = state
            .channel
            .borrow()
            .request()
            .body(body)
            .on_raw_packet(Callback::from(
                move |result: Result<ws::RawPacket, ws::Error>| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };

                    state.requests.borrow_mut().remove(&key);

                    let failed = result.and_then(|packet| packet.decode::<api::Empty>());

                    if let Err(error) = failed {
                        state.errors.emit(Error::new(message, error));
                    }
                },
            ))
            .send();

        if request.is_pending() {
            state.requests.borrow_mut().insert(key, request);
        }
    }

    #[inline]
    pub(crate) fn new(errors: ErrorSink) -> Self {
        Self {
            channel: RefCell::new(ws::Channel::default()),
            pending: RefCell::new(VecDeque::new()),
            ports_changed: Topic::new(),
            order_changed: Topic::new(),
            buses_changed: Topic::new(),
            dcas_changed: Topic::new(),
            tracks_changed: Topic::new(),
            transport_changed: Topic::new(),
            recording_problems_changed: Topic::new(),
            projects_changed: Topic::new(),
            plugins_changed: Topic::new(),
            graph_changed: Topic::new(),
            sessions_changed: Topic::new(),
            config_changed: Topic::new(),
            clock_changed: Topic::new(),
            midi_learn_changed: Topic::new(),
            midi_range_edit_changed: Topic::new(),
            peers_changed: Topic::new(),
            shared_devices_changed: Topic::new(),
            autostart_changed: Topic::new(),
            persist_changed: Topic::new(),
            server_changed: Topic::new(),
            timings_changed: Topic::new(),
            connection_changed: Topic::new(),
            requests: RefCell::new(HashMap::new()),
            next_request: Cell::new(0),
            stated: Cell::new(Stated::default()),
            errors,
            configs: RefCell::new(BTreeMap::new()),
            session_configs: RefCell::new(BTreeMap::new()),
            config_seq: RefCell::new(BTreeMap::new()),
            sessions: RefCell::new(BTreeMap::new()),
            session_presence: RefCell::new(BTreeMap::new()),
            ports: RefCell::new(ById::new()),
            buses: RefCell::new(ById::new()),
            dcas: RefCell::new(ById::new()),
            tracks: RefCell::new(ById::new()),
            recordings: RefCell::new(HashMap::new()),
            recording_problems: RefCell::new(HashMap::new()),
            player_loading: Cell::new(None),
            player_feed: Cell::new(None),
            recording_operations: RefCell::default(),
            recording_operations_changed: Topic::new(),
            library_folders_changed: Topic::new(),
            player_loading_changed: Topic::new(),
            player_feed_changed: Topic::new(),
            transport: RefCell::new(GlobalTransport::default()),
            timings: RefCell::new(GlobalTimings::default()),
            device_health: RefCell::new(Vec::new()),
            persist_problem: RefCell::new(None),
            timings_history: RefCell::new(VecDeque::new()),
            timings_first: Cell::new(0),
            clock: RefCell::new(GlobalClock::default()),
            latency: RefCell::new(api::LatencyEvent::default()),
            midi_learn: RefCell::new(None),
            midi_range_edit: RefCell::new(None),
            peers: RefCell::new(Vec::new()),
            shared_devices: RefCell::new(Vec::new()),
            autostart: RefCell::new(GlobalAutostart::default()),
            server: RefCell::new(GlobalServer::default()),
            graph_links: RefCell::new(BTreeMap::new()),
            graph_links_seen: Cell::new(0),
            graph_nodes: RefCell::new(BTreeMap::new()),
            graph_ports: RefCell::new(BTreeMap::new()),
            foreign_links: RefCell::new(HashMap::new()),
            plugins: RefCell::new(Plugins::default()),
            naming: Cell::new(None),
        }
    }
}

/// One request held back until this client has a channel, as the call it will
/// make once it has one.
type Pending = Box<dyn FnOnce(&Rc<GlobalState>)>;

/// The model, and the only way anything changes it.
#[derive(Clone)]
pub(crate) struct Global {
    state: Rc<GlobalState>,
}

impl Global {
    #[inline]
    pub(crate) fn new(errors: ErrorSink) -> Self {
        Self {
            state: Rc::new(GlobalState::new(errors)),
        }
    }

    /// A model with nothing behind it, which names what it creates itself.
    #[inline]
    pub(crate) fn detached(errors: ErrorSink) -> Self {
        let state = GlobalState::new(errors);
        state.naming.set(Some(1));

        Self {
            state: Rc::new(state),
        }
    }

    /// Draw the next identifier, on a model that names its own.
    fn name_one(&self) -> Option<u64> {
        let next = self.state.naming.get()?;
        self.state.naming.set(Some(next + 1));
        Some(next)
    }

    /// Point the model at a freshly opened channel.
    pub(crate) fn set_channel(&mut self, channel: ws::Channel) {
        let open = channel.id() != ws::ChannelId::NONE;
        *self.state.channel.borrow_mut() = channel;

        let waiting = self
            .state
            .pending
            .borrow_mut()
            .drain(..)
            .collect::<Vec<_>>();

        if open {
            for send in waiting {
                send(&self.state);
            }

            self.state.connection_changed.emit(());
        }
    }

    /// The channel naming this browser, or [`ws::ChannelId::NONE`] before one
    /// has been opened.
    #[inline]
    pub(crate) fn channel(&self) -> ws::ChannelId {
        self.state.channel.borrow().id()
    }

    /// Watch one port changing, by identifier. Covers a port appearing, being
    /// reconfigured, and going away.
    #[inline]
    pub(crate) fn on_ports(&self, callback: Callback<Change<PortId>>) -> Listener<Change<PortId>> {
        self.state.ports_changed.listen(callback)
    }

    /// Watch strips being reordered, ports or buses. Moves all of them at once
    /// and so names none.
    #[inline]
    pub(crate) fn on_order(&self, callback: Callback<()>) -> Listener<()> {
        self.state.order_changed.listen(callback)
    }

    /// Watch one bus changing, by identifier. Covers its own settings and the
    /// routes into and out of it.
    #[inline]
    pub(crate) fn on_buses(&self, callback: Callback<Change<BusId>>) -> Listener<Change<BusId>> {
        self.state.buses_changed.listen(callback)
    }

    /// Watch one DCA changing, by identifier. Covers its fader, its settings,
    /// and the strips assigned to it.
    #[inline]
    pub(crate) fn on_dcas(&self, callback: Callback<Change<DcaId>>) -> Listener<Change<DcaId>> {
        self.state.dcas_changed.listen(callback)
    }

    /// Watch a recording track, or its takes, changing.
    #[inline]
    pub(crate) fn on_tracks(
        &self,
        callback: Callback<Change<TrackId>>,
    ) -> Listener<Change<TrackId>> {
        self.state.tracks_changed.listen(callback)
    }

    /// Watch the transport starting, stopping or being seeked.
    #[inline]
    pub(crate) fn on_transport(&self, callback: Callback<()>) -> Listener<()> {
        self.state.transport_changed.listen(callback)
    }

    /// Watch `recording_problems` change: a recording's take failed to play,
    /// its waveform failed to rebuild, or its file failed a check or repair --
    /// or one of those was tried again, or was fixed.
    #[inline]
    pub(crate) fn on_recording_problems(&self, callback: Callback<()>) -> Listener<()> {
        self.state.recording_problems_changed.listen(callback)
    }

    pub(crate) fn on_projects(&self, callback: Callback<()>) -> Listener<()> {
        self.state.projects_changed.listen(callback)
    }

    pub(crate) fn on_player_loading(&self, callback: Callback<()>) -> Listener<()> {
        self.state.player_loading_changed.listen(callback)
    }

    pub(crate) fn on_player_feed(&self, callback: Callback<()>) -> Listener<()> {
        self.state.player_feed_changed.listen(callback)
    }

    pub(crate) fn on_recording_operations(&self, callback: Callback<()>) -> Listener<()> {
        self.state.recording_operations_changed.listen(callback)
    }

    pub(crate) fn set_recording_operations(&self, snapshot: api::RecordingOperationsEvent) {
        let mut held = self.state.recording_operations.borrow_mut();
        if snapshot.revision < held.revision {
            return;
        }
        *held = snapshot;
        drop(held);
        self.state.recording_operations_changed.emit(());
    }

    /// Heard when a Library folder is made, renamed or removed, from this
    /// client or another.
    pub(crate) fn on_library_folders(&self, callback: Callback<()>) -> Listener<()> {
        self.state.library_folders_changed.listen(callback)
    }

    pub(crate) fn library_folders_changed(&self) {
        self.state.library_folders_changed.emit(());
    }

    pub(crate) fn recording_operations_revision(&self) -> u64 {
        self.state.recording_operations.borrow().revision
    }

    pub(crate) fn reset_recording_operations(&self) {
        *self.state.recording_operations.borrow_mut() = api::RecordingOperationsEvent::default();
        self.state.recording_operations_changed.emit(());
    }

    pub(crate) fn recording_operation(&self, id: RecordingId) -> Option<api::RecordingOperation> {
        self.state
            .recording_operations
            .borrow()
            .operations
            .iter()
            .find(|operation| operation.recording_id == id)
            .cloned()
    }

    /// Every recording operation the desk last reported, running or ended,
    /// oldest first.
    pub(crate) fn recording_operations(&self) -> Vec<api::RecordingOperation> {
        self.state.recording_operations.borrow().operations.clone()
    }

    pub(crate) fn rebuilding_recordings(&self) -> HashSet<RecordingId> {
        self.state
            .recording_operations
            .borrow()
            .operations
            .iter()
            .filter(|op| op.outcome.is_none() && op.action == api::RecordingHistoryAction::Rebuilt)
            .map(|op| op.recording_id)
            .collect()
    }

    pub(crate) fn recording_rebuilding(&self, id: RecordingId) -> bool {
        self.recording_operation(id).is_some_and(|op| {
            op.outcome.is_none() && op.action == api::RecordingHistoryAction::Rebuilt
        })
    }

    pub(crate) fn recording_running(
        &self,
        id: RecordingId,
        action: api::RecordingHistoryAction,
    ) -> bool {
        self.recording_operation(id)
            .is_some_and(|op| op.outcome.is_none() && op.action == action)
    }

    pub(crate) fn recording_busy(&self, id: RecordingId) -> bool {
        self.recording_operation(id)
            .is_some_and(|op| op.outcome.is_none())
    }

    pub(crate) fn rebuild_response_is_current(
        &self,
        id: RecordingId,
        response: &api::RebuildPeaksResponse,
    ) -> bool {
        self.recording_response_is_current(id, response.operation_id)
    }

    pub(crate) fn recording_response_is_current(
        &self,
        id: RecordingId,
        operation_id: Option<u64>,
    ) -> bool {
        self.recording_operation(id)
            .is_none_or(|op| match operation_id {
                Some(id) => id >= op.id,
                None => op.outcome.is_some(),
            })
    }

    pub(crate) fn player_loading(&self) -> Option<RecordingId> {
        self.state.player_loading.get()
    }

    pub(crate) fn set_player_loading(&self, recording: Option<RecordingId>) {
        if self.state.player_loading.replace(recording) != recording {
            self.state.player_loading_changed.emit(());
        }
    }

    /// What the open take player is feeding, and where into it; see
    /// [`GlobalState::player_feed`].
    pub(crate) fn player_feed(&self) -> Option<(TrackTarget, api::Insertion)> {
        self.state.player_feed.get()
    }

    pub(crate) fn set_player_feed(&self, feed: Option<(TrackTarget, api::Insertion)>) {
        if self.state.player_feed.replace(feed) != feed {
            self.state.player_feed_changed.emit(());
        }
    }

    /// Watch one host's plugin chain changing.
    #[inline]
    pub(crate) fn on_plugins(
        &self,
        callback: Callback<Change<ChainHost>>,
    ) -> Listener<Change<ChainHost>> {
        self.state.plugins_changed.listen(callback)
    }

    /// Watch the graph outside livemix: links, the ports they reach, and which
    /// of them are live.
    #[inline]
    pub(crate) fn on_graph(&self, callback: Callback<()>) -> Listener<()> {
        self.state.graph_changed.listen(callback)
    }

    /// Watch the sessions there are, who is in them, and which one this client
    /// is looking through.
    #[inline]
    pub(crate) fn on_sessions(&self, callback: Callback<()>) -> Listener<()> {
        self.state.sessions_changed.listen(callback)
    }

    /// Watch application-level settings. The key is carried so a reader waiting
    /// on one of them can ignore the rest.
    #[inline]
    pub(crate) fn on_config(
        &self,
        callback: Callback<Change<ConfigKey>>,
    ) -> Listener<Change<ConfigKey>> {
        self.state.config_changed.listen(callback)
    }

    /// Watch what the graph clock reports.
    #[inline]
    pub(crate) fn on_clock(&self, callback: Callback<()>) -> Listener<()> {
        self.state.clock_changed.listen(callback)
    }

    /// Watch what livemix is waiting to learn.
    #[inline]
    pub(crate) fn on_midi_learn(&self, callback: Callback<()>) -> Listener<()> {
        self.state.midi_learn_changed.listen(callback)
    }

    /// Watch which control's mapped range is open for editing.
    #[inline]
    pub(crate) fn on_midi_range_edit(&self, callback: Callback<()>) -> Listener<()> {
        self.state.midi_range_edit_changed.listen(callback)
    }

    /// Watch where the links to other livemix instances stand.
    #[inline]
    pub(crate) fn on_peers(&self, callback: Callback<()>) -> Listener<()> {
        self.state.peers_changed.listen(callback)
    }

    /// Watch what the joined machines are sharing.
    #[inline]
    pub(crate) fn on_shared_devices(&self, callback: Callback<()>) -> Listener<()> {
        self.state.shared_devices_changed.listen(callback)
    }

    /// Where every configured link stands.
    #[inline]
    pub(crate) fn peers(&self) -> &RefCell<Vec<api::PeerLink>> {
        &self.state.peers
    }

    /// What livemix is waiting to learn.
    #[inline]
    pub(crate) fn midi_learn(&self) -> &RefCell<Option<api::ControlAddress>> {
        &self.state.midi_learn
    }

    /// Which mapping's range is open for editing.
    #[inline]
    pub(crate) fn midi_range_edit(&self) -> &RefCell<Option<api::MidiBindingId>> {
        &self.state.midi_range_edit
    }

    /// Open one mapping's range for editing, or close it.
    #[inline]
    pub(crate) fn set_midi_range_edit(&self, binding: Option<api::MidiBindingId>) {
        if *self.state.midi_range_edit.borrow() == binding {
            return;
        }

        *self.state.midi_range_edit.borrow_mut() = binding;
        self.state.midi_range_edit_changed.emit(());
    }

    /// Wait for the next thing a controller sends and map it onto
    /// `control`, or stop waiting.
    #[inline]
    pub(crate) fn set_midi_learn(&self, control: Option<api::ControlAddress>) {
        self.set_midi_learn_into(control, None);
    }

    /// **Arm learning, and say which mapping is to hold what arrives.**
    pub(crate) fn set_midi_learn_into(
        &self,
        control: Option<api::ControlAddress>,
        binding: Option<api::MidiBindingId>,
    ) {
        *self.state.midi_learn.borrow_mut() = control;
        self.midi_learn_changed();

        self.send(
            Message::UpdatingMix,
            api::SetMidiLearnRequest { control, binding },
        );
    }

    /// Watch whether livemix starts with the desktop session.
    #[inline]
    pub(crate) fn on_autostart(&self, callback: Callback<()>) -> Listener<()> {
        self.state.autostart_changed.listen(callback)
    }

    /// Watch whether saving configuration to disk is currently failing.
    #[inline]
    pub(crate) fn on_persist(&self, callback: Callback<()>) -> Listener<()> {
        self.state.persist_changed.listen(callback)
    }

    /// Watch where the server is listening, and what it could listen on.
    #[inline]
    pub(crate) fn on_server(&self, callback: Callback<()>) -> Listener<()> {
        self.state.server_changed.listen(callback)
    }

    /// **Whether the server has finished stating everything this browser is
    /// looking at**, which is what tells an empty table apart from one that
    /// has not been filled in yet. Anything woken by [`Global::on_ports`] and
    /// its neighbours is told only once this is true; something that polls on
    /// a clock instead has to ask.
    #[inline]
    pub(crate) fn stated(&self) -> bool {
        let stated = self.state.stated.get();
        stated.desk && stated.session
    }

    /// Say where the desk's own replay stands.
    #[inline]
    pub(crate) fn set_desk_stated(&self, desk: bool) {
        let stated = self.state.stated.get();
        self.state.stated.set(Stated { desk, ..stated });
    }

    /// Say where the joined session's replay stands.
    #[inline]
    pub(crate) fn set_session_stated(&self, session: bool) {
        let stated = self.state.stated.get();
        self.state.stated.set(Stated { session, ..stated });
    }

    /// Watch for the connection being remade. What the server knows about
    /// this client went with the old one.
    #[inline]
    pub(crate) fn on_connection(&self, callback: Callback<()>) -> Listener<()> {
        self.state.connection_changed.listen(callback)
    }

    /// Watch the DSP's cycle timings and glitch counters.
    #[inline]
    pub(crate) fn on_timings(&self, callback: Callback<()>) -> Listener<()> {
        self.state.timings_changed.listen(callback)
    }

    /// Report that one port moved.
    #[inline]
    pub(crate) fn port_changed(&self, change: Change<PortId>) {
        self.state.ports_changed.emit(change);
    }

    /// Report that the ports were reordered.
    #[inline]
    pub(crate) fn order_changed(&self) {
        self.state.order_changed.emit(());
    }

    /// Report that one bus moved.
    #[inline]
    pub(crate) fn bus_changed(&self, change: Change<BusId>) {
        self.state.buses_changed.emit(change);
    }

    /// Report that one DCA moved.
    #[inline]
    pub(crate) fn dca_changed(&self, change: Change<DcaId>) {
        self.state.dcas_changed.emit(change);
    }

    /// Report that a lane, or one of its takes, moved.
    #[inline]
    pub(crate) fn track_changed(&self, change: Change<TrackId>) {
        self.state.tracks_changed.emit(change);
    }

    /// Report that the transport moved.
    #[inline]
    pub(crate) fn transport_changed(&self) {
        self.state.transport_changed.emit(());
    }

    /// Report that `recording_problems` changed -- call after writing to
    /// [`Self::recording_problems`], so whoever draws a take's mark or the take
    /// player's own box redraws.
    #[inline]
    pub(crate) fn projects_changed(&self) {
        self.state.projects_changed.emit(());
    }

    pub(crate) fn recording_problems_changed(&self) {
        self.state.recording_problems_changed.emit(());
    }

    /// Report that one host's chain moved.
    #[inline]
    pub(crate) fn plugins_changed(&self, change: Change<ChainHost>) {
        self.state.plugins_changed.emit(change);
    }

    /// Report that the graph outside livemix moved.
    #[inline]
    pub(crate) fn graph_changed(&self) {
        self.state.graph_changed.emit(());
    }

    /// Report that the sessions moved.
    #[inline]
    pub(crate) fn sessions_changed(&self) {
        self.state.sessions_changed.emit(());
    }

    /// Report that one application-level setting moved.
    #[inline]
    pub(crate) fn config_changed(&self, change: Change<ConfigKey>) {
        self.state.config_changed.emit(change);
    }

    /// Report that the graph clock moved.
    #[inline]
    pub(crate) fn clock_changed(&self) {
        self.state.clock_changed.emit(());
    }

    /// Report that what is being learned moved.
    #[inline]
    pub(crate) fn midi_learn_changed(&self) {
        self.state.midi_learn_changed.emit(());
    }

    /// Report that a link to another livemix moved.
    #[inline]
    pub(crate) fn peers_changed(&self) {
        self.state.peers_changed.emit(());
    }

    /// Report that what the joined machines are sharing moved.
    #[inline]
    pub(crate) fn shared_devices_changed(&self) {
        self.state.shared_devices_changed.emit(());
    }

    /// What every joined machine is currently sharing.
    #[inline]
    pub(crate) fn shared_devices(&self) -> &RefCell<Vec<api::SharedDevice>> {
        &self.state.shared_devices
    }

    /// Report that autostart moved.
    #[inline]
    pub(crate) fn autostart_changed(&self) {
        self.state.autostart_changed.emit(());
    }

    /// Report that whether saving configuration to disk is failing moved.
    #[inline]
    pub(crate) fn persist_changed(&self) {
        self.state.persist_changed.emit(());
    }

    /// Report that where the server listens, or could listen, moved.
    #[inline]
    pub(crate) fn server_changed(&self) {
        self.state.server_changed.emit(());
    }

    /// Report that the timings moved.
    #[inline]
    pub(crate) fn timings_changed(&self) {
        self.state.timings_changed.emit(());
    }

    /// Do something over the channel, now or as soon as there is one.
    fn when_open<F>(&self, send: F)
    where
        F: FnOnce(&Rc<GlobalState>) + 'static,
    {
        if self.state.channel.borrow().id() == ws::ChannelId::NONE {
            self.state.pending.borrow_mut().push_back(Box::new(send));
            return;
        }

        send(&self.state);
    }

    /// Send one request over this browser's channel.
    fn send<T>(&self, message: Message, body: T)
    where
        T: musli_web::api::Request + 'static,
    {
        self.when_open(move |state| GlobalState::dispatch(state, message, body));
    }

    fn restore_retired_result(&self, file: String, done: Callback<api::RetiredTakeResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RestoreRetiredTakeRequest { file: file.clone() })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        match result.and_then(|packet| packet.decode::<api::RetiredTakeResponse>())
                        {
                            Ok(response) => {
                                state.restored_reply(&file, &response);
                                done.emit(response);
                            }
                            Err(error) => state
                                .errors
                                .emit(Error::new(Message::RestoringRetiredTake, error)),
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Reassign which of a source's channels feed which of a bus's.
    #[inline]
    pub(crate) fn set_bus_input_channels(
        &self,
        bus_id: BusId,
        from_port: PortId,
        channels: ChannelMap,
    ) {
        let from = self
            .ports()
            .borrow()
            .get(&from_port)
            .map_or(1, |port| port.kind.channels().max(1));

        let changed = match self.buses().borrow_mut().get_mut(&bus_id) {
            Some(bus) => {
                let to = bus.kind.channels().max(1);
                let input = bus.inputs.entry(from_port).or_default();

                let enabled = !channels.resolve(from, to).is_empty(from, to);

                set(&mut input.channels, Some(channels)) | set(&mut input.enabled, Some(enabled))
            }
            None => false,
        };

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingRouting,
            api::SetBusInputChannelsRequest {
                bus_id,
                from_port,
                channels,
            },
        );
    }

    /// Reassign which of a bus's channels are delivered to which of a port's.
    #[inline]
    pub(crate) fn set_bus_output_channels(
        &self,
        bus_id: BusId,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        let changed = match self.buses().borrow_mut().get_mut(&bus_id) {
            Some(bus) => {
                bus.outputs
                    .insert(to_port, BusOutput { channels })
                    .map(|previous| previous.channels)
                    != Some(channels)
            }
            None => false,
        };

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingRouting,
            api::SetBusOutputChannelsRequest {
                bus_id,
                to_port,
                channels,
            },
        );
    }

    /// Reassign which of an input port's channels are delivered straight to
    /// which of an output port's, with no bus in between.
    #[inline]
    pub(crate) fn set_port_output_channels(
        &self,
        from_port: PortId,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        let changed = match self.ports().borrow_mut().get_mut(&from_port) {
            Some(port) => {
                let existed = port.outputs.contains_key(&to_port);
                let output = port.outputs.entry(to_port).or_default();
                let moved = output.channels != channels;
                output.channels = channels;
                !existed || moved
            }
            None => false,
        };

        if changed {
            self.port_changed(Change::One(from_port));
        }

        self.send(
            Message::UpdatingRouting,
            api::SetPortOutputChannelsRequest {
                from_port,
                to_port,
                channels,
            },
        );
    }

    /// Move where a direct out reads its source strip.
    #[inline]
    pub(crate) fn set_port_output_insertion(
        &self,
        from_port: PortId,
        to_port: PortId,
        insertion: Insertion,
    ) {
        let changed = match self.ports().borrow_mut().get_mut(&from_port) {
            Some(port) => {
                let output = port.outputs.entry(to_port).or_insert(PortOutput {
                    channels: ChannelMap::NONE,
                    insertion,
                });

                let moved = output.insertion != insertion;
                output.insertion = insertion;
                moved
            }
            None => false,
        };

        if changed {
            self.port_changed(Change::One(from_port));
        }

        self.send(
            Message::UpdatingRouting,
            api::SetPortOutputInsertionRequest {
                from_port,
                to_port,
                insertion,
            },
        );
    }

    /// Link one channel of one of livemix's ports to whatever a rule names out
    /// in the graph: a port rule.
    pub(crate) fn add_graph_link(&self, port: PortId, channel: u32, rule: Rule) {
        self.add_graph_link_target(port, api::LinkTarget::Port { channel }, rule);
    }

    /// Link one of livemix's ports to whatever a rule names out in the graph,
    /// as a port rule or a device rule.
    pub(crate) fn add_graph_link_target(&self, port: PortId, target: api::LinkTarget, rule: Rule) {
        if let Some(id) = self.name_one() {
            let Some(direction) = self.ports().borrow().get(&port).map(|p| p.direction) else {
                return;
            };

            self.put_graph_link(
                GraphLinkId::new(id),
                GraphLink {
                    port,
                    target,
                    direction,
                    rule,
                    enabled: true,
                    failed: false,
                    links_itself: false,
                    seen: 0,
                },
            );

            self.graph_changed();
            return;
        }

        self.when_open(move |state| {
            GlobalState::dispatch(
                state,
                Message::UpdatingGraphLinks,
                api::AddGraphLinkRequest {
                    port,
                    target,
                    rule: rule.clone(),
                },
            );
        });
    }

    /// Change how a device rule spreads its devices over its strip.
    pub(crate) fn set_graph_link_layout(&self, id: GraphLinkId, layout: api::Layout) {
        if let Some(gl) = self.graph_links().borrow_mut().get_mut(&id)
            && let api::LinkTarget::Node { layout: current } = &mut gl.target
        {
            *current = layout;
        }

        self.graph_changed();

        self.send(
            Message::UpdatingGraphLinks,
            api::SetGraphLinkLayoutRequest { id, layout },
        );
    }

    /// Turn what a device rule wires for one device into port rules, toggling
    /// the `(strip channel, device port)` wires named. The desk does this in
    /// one request, since requests are not answered in the order they are
    /// sent; a model naming its own does it here.
    pub(crate) fn remap_graph_link(
        &self,
        id: GraphLinkId,
        node: GlobalId,
        toggle: Vec<(u32, GlobalId)>,
    ) {
        if self.state.naming.get().is_some() {
            self.remap_graph_link_here(id, node, &toggle);
            return;
        }

        self.send(
            Message::UpdatingGraphLinks,
            api::RemapGraphLinkRequest { id, node, toggle },
        );
    }

    /// [`Global::remap_graph_link`], on a model with no desk behind it.
    fn remap_graph_link_here(&self, id: GraphLinkId, node: GlobalId, toggle: &[(u32, GlobalId)]) {
        let (port, direction, exact, mut wired, names) = {
            let links = self.graph_links().borrow();
            let nodes = self.graph_nodes().borrow();
            let graph_ports = self.graph_ports().borrow();

            let Some(gl) = links.get(&id) else {
                return;
            };

            let Some(graph_node) = nodes.get(&node) else {
                return;
            };

            let Some(width) = self
                .ports()
                .borrow()
                .get(&gl.port)
                .map(|p| p.kind.channels())
            else {
                return;
            };

            let node_ports = api::crossing::node_ports(&graph_ports, node);
            let crossing = links
                .iter()
                .map(|(&id, gl)| gl.crossing(id))
                .collect::<Vec<_>>();

            let wired =
                api::crossing::device_wires(&crossing, gl.port, width, graph_node, &node_ports)
                    .into_iter()
                    .filter(|wire| wire.link == id)
                    .map(|wire| (wire.channel, wire.ext))
                    .collect::<Vec<_>>();

            let names = api::crossing::device_channels(&node_ports, gl.direction)
                .into_iter()
                .filter_map(|p| Some((p.id, p.name()?.to_owned())))
                .collect::<Vec<_>>();

            let exact = api::crossing::node_exact(graph_node);

            (
                gl.port,
                gl.direction,
                exact.filter(|exact| *exact == gl.rule),
                wired,
                names,
            )
        };

        for &(channel, ext) in toggle {
            if let Some(at) = wired.iter().position(|w| *w == (channel, ext)) {
                wired.remove(at);
            } else if names.iter().any(|(id, _)| *id == ext) {
                wired.push((channel, ext));
            }
        }

        if wired.is_empty() && exact.is_none() {
            return;
        }

        let node_rule = self
            .graph_nodes()
            .borrow()
            .get(&node)
            .and_then(api::crossing::node_exact);

        for (channel, ext) in wired {
            let (Some((_, name)), Some(node_rule)) =
                (names.iter().find(|(id, _)| *id == ext), node_rule.clone())
            else {
                continue;
            };

            let Some(at) = self.name_one() else {
                return;
            };

            self.put_graph_link(
                GraphLinkId::new(at),
                GraphLink {
                    port,
                    target: api::LinkTarget::Port { channel },
                    direction,
                    rule: Rule::all([node_rule, Rule::equals("port.name", name.as_str())]),
                    enabled: true,
                    failed: false,
                    links_itself: false,
                    seen: 0,
                },
            );
        }

        if exact.is_some() {
            self.graph_links().borrow_mut().remove(&id);
        }

        self.graph_changed();
    }

    /// Store what is known of one link, keeping when it was first heard of
    /// and drawing the next count for one never heard of before.
    pub(crate) fn put_graph_link(&self, id: GraphLinkId, mut link: GraphLink) {
        let mut links = self.graph_links().borrow_mut();

        link.seen = match links.get(&id) {
            Some(known) => known.seen,
            None => {
                let next = self.state.graph_links_seen.get();
                self.state.graph_links_seen.set(next + 1);
                next
            }
        };

        links.insert(id, link);
    }

    /// Change what an existing link is looking for.
    pub(crate) fn set_graph_link_rule(&self, id: GraphLinkId, rule: Rule) {
        if let Some(gl) = self.graph_links().borrow_mut().get_mut(&id) {
            gl.rule = rule.clone();
        }

        self.graph_changed();

        self.send(
            Message::UpdatingGraphLinks,
            api::SetGraphLinkRuleRequest { id, rule },
        );
    }

    /// Turn a link on or off without unwriting the rule.
    pub(crate) fn set_graph_link_enabled(&self, id: GraphLinkId, enabled: bool) {
        if let Some(gl) = self.graph_links().borrow_mut().get_mut(&id) {
            gl.enabled = enabled;
        }

        self.graph_changed();

        self.send(
            Message::UpdatingGraphLinks,
            api::SetGraphLinkEnabledRequest { id, enabled },
        );
    }

    /// Wire this rule's links again, whatever livemix believes it already did.
    #[inline]
    pub(crate) fn reapply_graph_link(&self, id: GraphLinkId) {
        self.send(
            Message::UpdatingGraphLinks,
            api::ReapplyGraphLinkRequest { id },
        );
    }

    /// Drop a link to a port out in the graph.
    #[inline]
    pub(crate) fn remove_graph_link(&self, id: GraphLinkId) {
        if self.graph_links().borrow_mut().remove(&id).is_some() {
            self.graph_changed();
        }

        self.send(
            Message::UpdatingGraphLinks,
            api::RemoveGraphLinkRequest { id },
        );
    }

    /// Put an effect into one of the visible gaps in a host's chain.
    pub(crate) fn add_plugin(
        &self,
        host: ChainHost,
        kind: PluginKind,
        insertion: Insertion,
        position: u32,
    ) {
        if self
            .plugins()
            .borrow_mut()
            .open_gap(host, insertion.to_chain(), position)
        {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::AddPluginRequest {
                host,
                kind,
                insertion,
                position,
            },
        );
    }

    /// Take an effect out of a host's chain.
    #[inline]
    pub(crate) fn remove_plugin(&self, host: ChainHost, plugin_id: PluginId) {
        if self.plugins().borrow_mut().remove(host, plugin_id) {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::RemovePluginRequest { host, plugin_id },
        );
    }

    /// Put an effect in an exact gap: across the fader, across strips, or
    /// copied into either.
    pub(crate) fn place_plugin(
        &self,
        from: ChainHost,
        plugin_id: PluginId,
        to: ChainHost,
        insertion: Insertion,
        position: u32,
        transfer: api::Transfer,
    ) {
        let chain = insertion.to_chain();

        let changed = match transfer {
            api::Transfer::Move if from == to => self
                .plugins()
                .borrow_mut()
                .place(from, plugin_id, chain, position),
            api::Transfer::Move => self
                .plugins()
                .borrow_mut()
                .transfer(from, to, plugin_id, chain, position),
            api::Transfer::Copy => self.plugins().borrow_mut().open_gap(to, chain, position),
        };

        if changed {
            self.plugins_changed(Change::One(from));

            if to != from {
                self.plugins_changed(Change::One(to));
            }
        }

        self.send(
            Message::UpdatingPlugins,
            api::PlacePluginRequest {
                from,
                plugin_id,
                to,
                insertion,
                position,
                transfer,
            },
        );
    }

    /// Move to a stored chain index, clamped to the requested side of the fader.
    pub(crate) fn set_plugin_position(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        insertion: Insertion,
        order: i64,
    ) {
        let insertion = insertion.to_chain();
        let plugins = self.plugins().borrow();
        let chain = plugins.chain(host);
        let Some(source) = chain.iter().position(|p| p.id == plugin_id) else {
            return;
        };
        let wanted = usize::try_from(order.max(0)).unwrap_or(usize::MAX);
        // PlacePlugin addresses a gap before removal, while ord is the final index.
        let gap = wanted.saturating_add(usize::from(
            chain[source].insertion.to_chain() == insertion && source < wanted,
        ));
        let position = chain
            .iter()
            .take(gap)
            .filter(|p| p.insertion.to_chain() == insertion)
            .count();
        drop(plugins);
        self.place_plugin(
            host,
            plugin_id,
            host,
            insertion,
            position as u32,
            api::Transfer::Move,
        );
    }

    /// Engage or bypass one effect.
    #[inline]
    pub(crate) fn set_plugin_enabled(&self, host: ChainHost, plugin_id: PluginId, enabled: bool) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| set(&mut plugin.enabled, Some(enabled)));

        if changed {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginEnabledRequest {
                host,
                plugin_id,
                enabled,
            },
        );
    }

    /// **Read one of a plugin's inputs off another strip, or off the chain
    /// again.** Keying an input takes it off the chain in the same move; see
    /// the server's own `set_plugin_key`.
    pub(crate) fn set_plugin_key(&self, host: ChainHost, plugin_id: PluginId, key: PluginKey) {
        let key = match host {
            ChainHost::Port { id } if id == key.port => {
                PluginKey::new(key.input, api::PortId::EMPTY, key.insertion, key.channels)
            }
            _ => key,
        };

        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| {
                let standing = plugin.keys.iter().position(|k| k.input == key.input);

                let ports =
                    plugin
                        .ports
                        .join(Direction::Input, usize::from(key.input), !key.is_keyed());

                let moved = set(&mut plugin.ports, Some(ports));

                let keys = match (standing, key.is_keyed()) {
                    (Some(index), true) if plugin.keys[index] == key => false,
                    (Some(index), true) => {
                        plugin.keys[index] = key;
                        true
                    }
                    (Some(index), false) => {
                        plugin.keys.remove(index);
                        true
                    }
                    (None, true) => {
                        plugin.keys.push(key);
                        true
                    }
                    (None, false) => false,
                };

                keys || moved
            });

        if changed {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginKeyRequest {
                host,
                plugin_id,
                key,
            },
        );
    }

    /// Join one of a plugin's own ports to the chain it stands in, or take it
    /// off.
    pub(crate) fn set_plugin_chain_port(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        joined: bool,
    ) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| {
                let ports = plugin.ports.join(side, usize::from(index), joined);
                set(&mut plugin.ports, Some(ports))
            });

        if !changed {
            return;
        }

        self.plugins_changed(Change::One(host));

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginChainPortRequest {
                host,
                plugin_id,
                side,
                index,
                joined,
            },
        );
    }

    /// Wire the chain to one of a plugin's own ports, channel by channel.
    pub(crate) fn set_plugin_chain_channels(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        channels: ChannelMap,
    ) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| {
                let ports = plugin
                    .ports
                    .with_channels(side, usize::from(index), channels);
                set(&mut plugin.ports, Some(ports))
            });

        if !changed {
            return;
        }

        self.plugins_changed(Change::One(host));

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginChainChannelsRequest {
                host,
                plugin_id,
                side,
                index,
                channels,
            },
        );
    }

    /// **The chain's crossing with one of a plugin's own ports**, which says
    /// both whether the chain runs through that port and which channels it
    /// crosses on -- one press on the matrix, so one move here.
    pub(crate) fn set_plugin_chain_crossing(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        side: Direction,
        index: u8,
        joined: bool,
        channels: ChannelMap,
    ) {
        self.set_plugin_chain_port(host, plugin_id, side, index, joined);
        self.set_plugin_chain_channels(host, plugin_id, side, index, channels);
    }

    /// Run a plugin at a width of its own, or at the strip's again.
    pub(crate) fn set_plugin_width(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        width: api::PluginWidth,
    ) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| set(&mut plugin.width, Some(width)));

        if !changed {
            return;
        }

        self.plugins_changed(Change::One(host));

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginWidthRequest {
                host,
                plugin_id,
                width,
            },
        );
    }

    /// Call a plugin something, or take the name off again.
    pub(crate) fn set_plugin_name(&self, host: ChainHost, plugin_id: PluginId, name: &str) {
        let name = name.trim();

        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| set(&mut plugin.name, Some(name.to_owned())));

        if !changed {
            return;
        }

        self.plugins_changed(Change::One(host));

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginNameRequest {
                host,
                plugin_id,
                name: name.to_owned(),
            },
        );
    }

    /// Deliver one of a plugin's outputs where `to` points -- an output port, or
    /// a bus -- or stop delivering it.
    pub(crate) fn set_plugin_tap(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        output: u8,
        to: api::TapTarget,
        channels: ChannelMap,
    ) {
        if matches!((host, to), (ChainHost::Port { id }, api::TapTarget::Port { id: on }) if id == on)
        {
            return;
        }

        let changed = {
            let mut plugins = self.plugins().borrow_mut();

            match plugins.get_mut(host, plugin_id) {
                Some(plugin) if dsp::descriptor(plugin.kind).has_output(output as usize) => {
                    let standing = plugin
                        .taps
                        .iter()
                        .position(|tap| tap.output == output && tap.to == to);

                    match (standing, channels.is_silent()) {
                        (Some(index), true) => {
                            plugin.taps.remove(index);
                            true
                        }
                        (Some(index), false) => match plugin.taps.get_mut(index) {
                            Some(tap) => set(&mut tap.channels, Some(channels)),
                            None => false,
                        },
                        (None, true) => false,
                        (None, false) => {
                            plugin.taps.push(PluginTap::new(output, to, channels));
                            true
                        }
                    }
                }
                _ => false,
            }
        };

        if changed {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginTapRequest {
                host,
                plugin_id,
                output,
                to,
                channels,
            },
        );
    }

    /// Move a fader, or mute or solo what it carries.
    #[inline]
    pub(crate) fn update_state(&self, target: ControlTarget, gain: f32, mute: bool, solo: bool) {
        let fader = Fader { gain, mute, solo };

        match target {
            ControlTarget::Port { id } => {
                let changed = self
                    .ports()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|port| set(&mut port.fader, Some(fader)));

                if changed {
                    self.port_changed(Change::One(id));
                }
            }
            ControlTarget::Bus { id } => {
                let changed = self
                    .buses()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|bus| set(&mut bus.fader, Some(fader)));

                if changed {
                    self.bus_changed(Change::One(id));
                }
            }
            ControlTarget::BusInput { bus, port } => {
                let changed = self
                    .buses()
                    .borrow_mut()
                    .get_mut(&bus)
                    .and_then(|bus| bus.inputs.get_mut(&port))
                    .is_some_and(|input| set(&mut input.fader, Some(fader)));

                if changed {
                    self.bus_changed(Change::One(bus));
                }
            }
            ControlTarget::Dca { id } => {
                let changed = self
                    .dcas()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|dca| set(&mut dca.fader, Some(fader)));

                if changed {
                    self.dca_changed(Change::One(id));
                }
            }
        }

        if solo && self.solo_config().exclusive {
            self.clear_other_solos(target);
        }

        self.send(
            Message::UpdatingMix,
            api::UpdateStateRequest {
                target,
                gain,
                mute,
                solo,
            },
        );
    }

    /// How soloing listens, as the model currently holds it.
    #[inline]
    pub(crate) fn solo_config(&self) -> api::SoloConfig {
        self.configs()
            .borrow()
            .get(&api::SoloConfig::KEY)
            .and_then(api::SoloConfig::decode)
            .unwrap_or_default()
    }

    /// Whether anything at all is soloed.
    pub(crate) fn soloed(&self) -> bool {
        self.ports().borrow().values().any(|p| p.fader.solo)
            || self
                .buses()
                .borrow()
                .values()
                .any(|b| b.fader.solo || b.inputs.values().any(|i| i.fader.solo))
            || self.dcas().borrow().values().any(|d| d.fader.solo)
    }

    /// Take everything out of solo.
    pub(crate) fn clear_solos(&self) {
        let mut targets = Vec::new();

        for port in self.ports().borrow().values() {
            if port.fader.solo {
                targets.push((ControlTarget::Port { id: port.id }, port.fader));
            }
        }

        for bus in self.buses().borrow().values() {
            if bus.fader.solo {
                targets.push((ControlTarget::Bus { id: bus.id }, bus.fader));
            }

            for (&port, input) in bus.inputs.iter() {
                if input.fader.solo {
                    let target = ControlTarget::BusInput { bus: bus.id, port };
                    targets.push((target, input.fader));
                }
            }
        }

        for dca in self.dcas().borrow().values() {
            if dca.fader.solo {
                targets.push((ControlTarget::Dca { id: dca.id }, dca.fader));
            }
        }

        for (target, fader) in targets {
            self.update_state(target, fader.gain, fader.mute, false);
        }
    }

    /// Clear the solo switch on every strip but `keep`.
    fn clear_other_solos(&self, keep: ControlTarget) {
        let mut ports = Vec::new();
        let mut buses = Vec::new();
        let mut dcas = Vec::new();

        for port in self.ports().borrow_mut().values_mut() {
            if port.fader.solo && (ControlTarget::Port { id: port.id }) != keep {
                port.fader.solo = false;
                ports.push(port.id);
            }
        }

        for bus in self.buses().borrow_mut().values_mut() {
            let bus_id = bus.id;
            let mut touched = false;

            if bus.fader.solo && (ControlTarget::Bus { id: bus_id }) != keep {
                bus.fader.solo = false;
                touched = true;
            }

            for (&port, input) in bus.inputs.iter_mut() {
                let this = ControlTarget::BusInput { bus: bus_id, port };

                if input.fader.solo && this != keep {
                    input.fader.solo = false;
                    touched = true;
                }
            }

            if touched {
                buses.push(bus_id);
            }
        }

        for dca in self.dcas().borrow_mut().values_mut() {
            if dca.fader.solo && (ControlTarget::Dca { id: dca.id }) != keep {
                dca.fader.solo = false;
                dcas.push(dca.id);
            }
        }

        for id in ports {
            self.port_changed(Change::One(id));
        }

        for id in buses {
            self.bus_changed(Change::One(id));
        }

        for id in dcas {
            self.dca_changed(Change::One(id));
        }
    }

    /// Set an input port's trim.
    #[inline]
    pub(crate) fn set_port_trim(&self, port_id: PortId, trim: f32) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.trim, Some(trim)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortTrimRequest { port_id, trim },
        );
    }

    /// Set the gain an output port applies on its way out to the device.
    #[inline]
    pub(crate) fn set_port_output_gain(&self, port_id: PortId, output_gain: f32) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.output_gain, Some(output_gain)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortOutputGainRequest {
                port_id,
                output_gain,
            },
        );
    }

    /// Set how long an output port holds its signal back on its way to the
    /// device.
    #[inline]
    pub(crate) fn set_port_output_delay(&self, port_id: PortId, output_delay: u32) {
        let output_delay = api::clamp_output_delay(output_delay);

        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.output_delay, Some(output_delay)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortOutputDelayRequest {
                port_id,
                output_delay,
            },
        );
    }

    /// Override whether an output port hands its device's latency back, or
    /// with `None` leave it to the desk's latency compensation.
    #[inline]
    pub(crate) fn set_port_report_latency(&self, port_id: PortId, report_latency: Option<bool>) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.report_latency, Some(report_latency)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortReportLatencyRequest {
                port_id,
                report_latency,
            },
        );
    }

    /// Invert or restore one of an input port's channels.
    #[inline]
    pub(crate) fn set_port_polarity(&self, port_id: PortId, channel: usize, inverted: bool) {
        let mut polarity = None;

        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|p| {
                let next = p.polarity.with(channel, inverted);
                polarity = Some(next);
                set(&mut p.polarity, Some(next))
            });

        let Some(polarity) = polarity else {
            return;
        };

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortPolarityRequest { port_id, polarity },
        );
    }

    /// Restore every one of an input port's channels, as the settings
    /// window's reset does.
    #[inline]
    pub(crate) fn clear_port_polarity(&self, port_id: PortId) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|p| set(&mut p.polarity, Some(Polarity::FLAT)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortPolarityRequest {
                port_id,
                polarity: Polarity::FLAT,
            },
        );
    }

    /// Set a port's balance.
    #[inline]
    pub(crate) fn set_port_balance(&self, port_id: PortId, balance: f32) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.balance, Some(balance)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortBalanceRequest { port_id, balance },
        );
    }

    /// Set a bus's balance.
    #[inline]
    pub(crate) fn set_bus_balance(&self, bus_id: BusId, balance: f32) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .is_some_and(|bus| set(&mut bus.balance, Some(balance)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetBusBalanceRequest { bus_id, balance },
        );
    }

    /// Set the balance of one source feeding a bus.
    #[inline]
    pub(crate) fn set_bus_input_balance(&self, bus_id: BusId, from_port: PortId, balance: f32) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .and_then(|bus| bus.inputs.get_mut(&from_port))
            .is_some_and(|input| set(&mut input.balance, Some(balance)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetBusInputBalanceRequest {
                bus_id,
                from_port,
                balance,
            },
        );
    }

    /// Turn a port's analyzer on or off.
    #[inline]
    pub(crate) fn set_port_analyze(&self, port_id: PortId, analyze: bool) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.analyze, Some(analyze)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortAnalyzeRequest { port_id, analyze },
        );
    }

    /// Turn a bus's analyzer on or off.
    #[inline]
    pub(crate) fn set_bus_analyze(&self, bus_id: BusId, analyze: bool) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .is_some_and(|bus| set(&mut bus.analyze, Some(analyze)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetBusAnalyzeRequest { bus_id, analyze },
        );
    }

    /// Turn the analyzer of one source feeding a bus on or off.
    #[inline]
    pub(crate) fn set_bus_input_analyze(&self, bus_id: BusId, from_port: PortId, analyze: bool) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .and_then(|bus| bus.inputs.get_mut(&from_port))
            .is_some_and(|input| set(&mut input.analyze, Some(analyze)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetBusInputAnalyzeRequest {
                bus_id,
                from_port,
                analyze,
            },
        );
    }

    /// Add a port. The server names it: it is what knows which names are taken.
    #[inline]
    pub(crate) fn add_port(&self, direction: Direction, kind: Kind, signal: Signal) {
        self.send(
            Message::UpdatingMix,
            api::AddPortRequest {
                direction,
                kind: if signal.is_midi() { Kind::None } else { kind },
                midi_enabled: signal.is_midi(),
            },
        );
    }

    /// Tell every MIDI destination to stop.
    #[inline]
    pub(crate) fn midi_panic(&self) {
        self.send(Message::UpdatingMix, api::MidiPanicRequest);
    }

    /// Whether any port on this desk carries MIDI.
    #[inline]
    pub(crate) fn has_midi(&self) -> bool {
        self.ports().borrow().values().any(|p| p.midi_enabled)
    }

    /// Add a bus, likewise named by the server. **A bus takes the same pair a
    /// port takes** - an audio layout and a MIDI flag - so the one-of-two the
    /// picker offers is turned into that pair here, exactly as `add_port` does.
    #[inline]
    pub(crate) fn add_bus(&self, kind: Kind, signal: Signal) {
        self.send(
            Message::UpdatingMix,
            api::AddBusRequest {
                kind: if signal.is_midi() { Kind::None } else { kind },
                midi_enabled: signal.is_midi(),
            },
        );
    }

    /// Add a DCA, likewise named by the server. A DCA carries no signal of its
    /// own, so there is no audio layout to choose here. The arrangement its
    /// strip is drawn with is separate configuration, set after it exists.
    #[inline]
    pub(crate) fn add_dca(&self) {
        self.send(Message::UpdatingMix, api::AddDcaRequest);
    }

    /// Remove a DCA. Every strip under it goes back to its own fader.
    #[inline]
    pub(crate) fn remove_dca(&self, dca_id: DcaId) {
        if self.dcas().borrow_mut().remove(&dca_id).is_some() {
            self.dca_changed(Change::One(dca_id));
        }

        self.send(Message::UpdatingMix, api::RemoveDcaRequest { dca_id });
    }

    /// Move a DCA by a signed number of places.
    #[inline]
    pub(crate) fn reorder_dca(&self, dca_id: DcaId, delta: i32) {
        let changed = self.dcas().borrow_mut().reorder(dca_id, delta, |_| true);

        if changed {
            self.order_changed();
        }

        self.send(
            Message::UpdatingMix,
            api::ReorderDcaRequest { dca_id, delta },
        );
    }

    /// Arm a strip for recording, or disarm it.
    pub(crate) fn set_strip_record(&self, target: TrackTarget, record: bool) {
        let armed = self
            .tracks()
            .borrow()
            .values()
            .filter(|t| t.target == Some(target))
            .map(|t| t.id)
            .collect::<Vec<_>>();

        for track_id in armed {
            let changed = self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .is_some_and(|t| set(&mut t.armed, Some(record)));

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        match target {
            TrackTarget::Port { id } => {
                let changed = self
                    .ports()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|p| set(&mut p.record, Some(record)));

                if changed {
                    self.port_changed(Change::One(id));
                }
            }
            TrackTarget::Bus { id } => {
                let changed = self
                    .buses()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|b| set(&mut b.record, Some(record)));

                if changed {
                    self.bus_changed(Change::One(id));
                }
            }
        }

        self.send(
            Message::UpdatingMix,
            api::SetStripRecordRequest { target, record },
        );
    }

    /// Add a recording track, bound to one strip or to nothing.
    #[inline]
    pub(crate) fn add_track(&self, target: Option<TrackTarget>, insertion: Insertion) {
        self.send(
            Message::UpdatingMix,
            api::AddTrackRequest { target, insertion },
        );
    }

    /// Store one of a track's configuration values. A never-written playback
    /// point is sent without being shown: the server answers with the point it
    /// resolves to, and until then the picker keeps the value it already has
    /// rather than the sentinel, which would draw as a tap nobody chose.
    pub(crate) fn set_track_config(&self, track_id: TrackId, key: ConfigKey, value: api::Value) {
        let changed = !unresolved_playback(&key, &value)
            && self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .is_some_and(|t| t.set_config(key, &value));

        if changed {
            self.track_changed(Change::One(track_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackConfigRequest {
                track_id,
                key,
                value,
            },
        );
    }

    /// Point a track at a different strip, at a different point on one, or at
    /// nothing.
    pub(crate) fn set_track_tap(
        &self,
        track_id: TrackId,
        target: Option<TrackTarget>,
        insertion: Insertion,
        channels: ChannelMap,
    ) {
        let was = self.tracks().borrow().get(&track_id).and_then(|t| t.target);

        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .is_some_and(|t| {
                let shown = shown_insertion(insertion, t.insertion);

                let moved = t.target != target || t.insertion != shown || t.channels != channels;

                t.target = target;
                t.insertion = shown;
                t.channels = channels;
                moved
            });

        if changed && was != target {
            if let Some(was) = was {
                self.sync_strip_record(was);
            }

            if let Some(target) = target {
                self.sync_strip_record(target);
            }
        }

        if changed {
            self.track_changed(Change::One(track_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackTapRequest {
                track_id,
                target,
                insertion,
                channels,
            },
        );
    }

    /// Point a track's playback somewhere other than the strip it taps.
    pub(crate) fn set_track_feed(&self, track_id: TrackId, feed: Option<api::TrackFeed>) {
        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .is_some_and(|t| {
                let showing = t
                    .feeds()
                    .map(|(_, insertion)| insertion)
                    .unwrap_or(t.playback_insertion);

                let shown = feed.map(|feed| api::TrackFeed {
                    insertion: shown_insertion(feed.insertion, showing),
                    ..feed
                });

                set(&mut t.feed, Some(shown))
            });

        if changed {
            self.track_changed(Change::One(track_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackFeedRequest { track_id, feed },
        );
    }

    /// Say what a track does with a take that does not fit where it feeds.
    pub(crate) fn set_track_fold(&self, track_id: TrackId, fold: api::Fold) {
        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .is_some_and(|t| set(&mut t.fold, Some(fold)));

        if changed {
            self.track_changed(Change::One(track_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackFoldRequest { track_id, fold },
        );
    }

    /// Say which kinds a track's tap takes: samples, messages, or both.
    pub(crate) fn set_track_capture(&self, track_id: TrackId, capture: api::TrackCapture) {
        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .is_some_and(|t| set(&mut t.capture, Some(capture)));

        if changed {
            self.track_changed(Change::One(track_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackCaptureRequest { track_id, capture },
        );
    }

    /// Arm a track, or disarm it.
    pub(crate) fn set_track_arm(&self, track_id: TrackId, armed: bool) {
        let target = self.tracks().borrow().get(&track_id).and_then(|t| t.target);

        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .is_some_and(|t| set(&mut t.armed, Some(armed)));

        if changed {
            self.track_changed(Change::One(track_id));

            if let Some(target) = target {
                self.sync_strip_record(target);
            }
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackArmRequest { track_id, armed },
        );
    }

    /// Recompute a strip's record button from the lanes tapping it.
    pub(crate) fn sync_strip_record(&self, target: TrackTarget) {
        let armed = self
            .tracks()
            .borrow()
            .values()
            .any(|t| t.target == Some(target) && t.armed);

        match target {
            TrackTarget::Port { id } => {
                let changed = self
                    .ports()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|p| set(&mut p.record, Some(armed)));

                if changed {
                    self.port_changed(Change::One(id));
                }
            }
            TrackTarget::Bus { id } => {
                let changed = self
                    .buses()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|b| set(&mut b.record, Some(armed)));

                if changed {
                    self.bus_changed(Change::One(id));
                }
            }
        }
    }

    /// Move a track's playback fader, mute it, or solo it.
    pub(crate) fn set_track_state(&self, track_id: TrackId, gain: f32, muted: bool, soloed: bool) {
        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .is_some_and(|t| {
                let mut changed = set(&mut t.gain, Some(gain));
                changed |= set(&mut t.muted, Some(muted));
                changed |= set(&mut t.soloed, Some(soloed));
                changed
            });

        if changed {
            self.track_changed(Change::One(track_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetTrackStateRequest {
                track_id,
                gain,
                muted,
                soloed,
            },
        );
    }

    /// Silence one take, or let it play again.
    pub(crate) fn set_snippet_mute(&self, snippet_id: SnippetId, muted: bool) {
        // Capture may have started before its update reaches this browser.
        // Wait for the server to accept the edit before changing local state.
        self.send(
            Message::UpdatingMix,
            api::SetSnippetMuteRequest { snippet_id, muted },
        );
    }

    /// Call a take something, or take the name off again, which falls back to
    /// naming it after the recording it plays.
    pub(crate) fn set_snippet_name(&self, snippet_id: SnippetId, name: &str) {
        let name = name.trim();

        self.send(
            Message::UpdatingMix,
            api::SetSnippetNameRequest {
                snippet_id,
                name: name.to_owned(),
            },
        );
    }

    /// Remove a track, and every take on it.
    pub(crate) fn remove_track(&self, track_id: TrackId) {
        // The server can refuse a lane whose writer has not finished yet.
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RemoveTrackRequest { track_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::TrackActionResponse>());
                        if classify_track_response(
                            response,
                            |response| response.applied,
                            Message::RemovingTrack,
                        )
                        .is_err()
                        {
                            state.errors.emit(Error::bare(Message::RemovingTrack));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Move a track to its stored index within the lanes.
    pub(crate) fn set_track_order(&self, track_id: TrackId, order: i64) {
        let from = self
            .tracks()
            .borrow()
            .values()
            .position(|track| track.id == track_id);
        let Some(from) = from else {
            return;
        };
        self.reorder_track(track_id, order_delta(from, order));
    }

    /// Move a track within the lanes.
    pub(crate) fn reorder_track(&self, track_id: TrackId, delta: i32) {
        let changed = self
            .tracks()
            .borrow_mut()
            .reorder(track_id, delta, |_| true);

        if changed {
            self.track_changed(Change::All);
        }

        self.send(
            Message::UpdatingMix,
            api::ReorderTrackRequest { track_id, delta },
        );
    }

    /// Slide a take along its lane.
    pub(crate) fn move_snippets(
        &self,
        snippets: Vec<api::MoveSnippetRequest>,
        restack: Option<api::ReorderSnippetRequest>,
    ) {
        if let Some(restack) = &restack {
            self.reorder_snippet_local(restack.snippet_id, restack.delta);
        }
        for snippet in &snippets {
            self.move_snippet_local(snippet.snippet_id, snippet.at, snippet.track_id);
        }
        self.send(
            Message::UpdatingMix,
            api::MoveSnippetsRequest { snippets, restack },
        );
    }

    fn move_snippet_local(&self, snippet_id: SnippetId, at: u64, to: Option<TrackId>) {
        if let Some(track_id) = self.track_of(snippet_id) {
            let mut tracks = self.tracks().borrow_mut();

            let to = to.filter(|to| tracks.get(to).is_some()).unwrap_or(track_id);

            let moved = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .is_some_and(|s| !s.recording && (set(&mut s.at, Some(at)) || to != track_id));

            if moved && to != track_id {
                if let Some(snippet) = tracks
                    .get_mut(&track_id)
                    .and_then(|t| t.snippets.remove(&snippet_id))
                    && let Some(track) = tracks.get_mut(&to)
                {
                    track.snippets.insert(snippet_id, snippet);
                }
            }

            drop(tracks);

            if moved {
                self.track_changed(Change::One(track_id));

                if to != track_id {
                    self.track_changed(Change::One(to));
                }
            }
        }
    }

    /// Pull one edge of a take in or out.
    /// **Where a take sits, and what of its recording it plays.**
    ///
    /// **A take may be longer than its material where the material is notes.**
    /// Audio is clamped to what was recorded because there are no samples out
    /// there to play; a MIDI take is a container, and the empty stretch either
    /// side of the notes is meaningful - so `lead` and an over-long `len` are
    /// taken as asked. The desk answers the same question the same way.
    pub(crate) fn resize_snippet(&self, snippet_id: SnippetId, take: Stretch, send: bool) {
        let Some(recording) = self.recording_of(snippet_id) else {
            return;
        };

        let Stretch {
            at,
            lead,
            offset,
            len,
        } = match recording.signal.is_midi() {
            true => take,
            false => Stretch {
                lead: 0,
                offset: take.offset.min(recording.frames),
                len: take.len.min(
                    recording
                        .frames
                        .saturating_sub(take.offset.min(recording.frames)),
                ),
                ..take
            },
        };

        if len == 0 {
            return;
        }

        if let Some(track_id) = self.track_of(snippet_id) {
            let changed = self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .is_some_and(|s| {
                    let same =
                        s.at == at && s.lead() == lead && s.offset() == offset && s.played() == len;

                    if s.recording || same {
                        return false;
                    }

                    s.at = at;
                    api::parts::set_placement(&mut s.parts, lead, offset, len);
                    true
                });

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        if send {
            self.send(
                Message::UpdatingMix,
                api::ResizeSnippetRequest {
                    snippet_id,
                    at,
                    lead,
                    offset,
                    len,
                },
            );
        }
    }

    /// Copy a take, leaving the audio alone.
    pub(crate) fn undo(&self, redo: bool) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::UndoRequest { redo })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        let result = result.and_then(|packet| packet.decode::<api::UndoResponse>());
                        match result {
                            Ok(response) => {
                                if let Some(message) =
                                    undo_message(redo, response.applied, response.partial)
                                {
                                    state.errors.emit(Error::bare(message))
                                }
                            }
                            Err(error) => {
                                state.errors.emit(Error::new(Message::UpdatingMix, error))
                            }
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    pub(crate) fn copy_snippets(&self, snippets: Vec<api::CopySnippetRequest>) {
        self.send(Message::UpdatingMix, api::CopySnippetsRequest { snippets });
    }

    /// Move a take up or down its lane's stack.
    pub(crate) fn reorder_snippet(&self, snippet_id: SnippetId, delta: i32) {
        self.reorder_snippet_local(snippet_id, delta);
        self.send(
            Message::UpdatingMix,
            api::ReorderSnippetRequest { snippet_id, delta },
        );
    }

    fn reorder_snippet_local(&self, snippet_id: SnippetId, delta: i32) {
        if let Some(track_id) = self.track_of(snippet_id) {
            let mut tracks = self.tracks().borrow_mut();

            if let Some(track) = tracks.get_mut(&track_id) {
                let mut order: Vec<SnippetId> = track.snippets.values().map(|s| s.id).collect();

                order.sort_by_key(|id| {
                    track
                        .snippets
                        .get(id)
                        .map(|s| (s.ord, s.at, s.id))
                        .unwrap_or_default()
                });

                if let Some(from) = order.iter().position(|id| *id == snippet_id) {
                    let to = reordered(from, order.len(), delta);

                    if to != from {
                        let moved = order.remove(from);
                        order.insert(to, moved);

                        for (ord, id) in order.into_iter().enumerate() {
                            if let Some(snippet) = track.snippets.get_mut(&id) {
                                snippet.ord = ord as u32;
                            }
                        }

                        drop(tracks);
                        self.track_changed(Change::One(track_id));
                    }
                }
            }
        }
    }

    /// Cut a take in two.
    pub(crate) fn cut_snippet(&self, snippet_id: SnippetId, at: u64) {
        if let Some(track_id) = self.track_of(snippet_id) {
            let changed = self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .is_some_and(|s| {
                    if s.recording || !s.covers(at) || at == s.at {
                        return false;
                    }

                    api::parts::split(&mut s.parts, at - s.at);
                    true
                });

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::CutSnippetRequest { snippet_id, at })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::TrackActionResponse>());
                        if classify_track_response(
                            response,
                            |response| response.applied,
                            Message::CuttingTake,
                        )
                        .is_err()
                        {
                            state.errors.emit(Error::bare(Message::CuttingTake));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// **Join a run of overlapping takes into one, crossfading where they
    /// share.**
    pub(crate) fn join_snippets(&self, snippets: &[SnippetId], shape: api::FadeShape) {
        let mut ordered = snippets.to_vec();
        ordered.sort_by_key(|id| (self.snippet_span(*id).map(|(at, _)| at), *id));

        let Some((&first, rest)) = ordered.split_first() else {
            return;
        };

        if let Some(track_id) = self.track_of(first) {
            let joined = {
                let mut tracks = self.tracks().borrow_mut();

                tracks.get_mut(&track_id).map(|track| {
                    let mut joined = false;

                    for &next in rest {
                        let Some(taken) = track.snippets.get(&next).cloned() else {
                            continue;
                        };

                        let Some(kept) = track.snippets.get_mut(&first) else {
                            continue;
                        };

                        let Some(start) = taken.at.checked_sub(kept.at) else {
                            continue;
                        };

                        if start > kept.len() {
                            continue;
                        }

                        for (at, mut part) in taken.parts.into_iter().enumerate() {
                            part.start = part.start.saturating_add(start);
                            part.fade_in = 0;

                            if at == 0 {
                                part.shape = shape;
                            }

                            kept.parts.push(part);
                        }

                        kept.parts.sort_by_key(|part| part.start);
                        track.snippets.remove(&next);
                        joined = true;
                    }

                    joined
                })
            };

            if joined == Some(true) {
                self.track_changed(Change::One(track_id));
            }
        }

        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::JoinSnippetsRequest {
                    snippets: ordered,
                    shape,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::TrackBatchResponse>());
                        if classify_track_response(
                            response,
                            |response| response.refused == 0,
                            Message::JoiningTakes,
                        )
                        .is_err()
                        {
                            state.errors.emit(Error::bare(Message::JoiningTakes));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    pub(crate) fn part_snippet(&self, snippet_id: SnippetId) {
        self.send(Message::UpdatingMix, api::PartSnippetRequest { snippet_id });
    }

    /// **How one of a part's two curves travels**: the crossing into it, or its
    /// own end fades. They were one setting; see `api::SnippetPart::fade_shape`.
    pub(crate) fn shape_snippet(
        &self,
        snippet_id: SnippetId,
        part: usize,
        shape: api::FadeShape,
        fade: bool,
    ) {
        self.edit_part(snippet_id, part, |held| {
            let held = match fade {
                true => &mut held.fade_shape,
                false => &mut held.shape,
            };

            if *held == shape {
                return false;
            }

            *held = shape;
            true
        });

        self.send(
            Message::UpdatingMix,
            api::ShapeSnippetRequest {
                snippet_id,
                part: part as u32,
                shape,
                fade,
            },
        );
    }

    /// How long the fade at one end of a part is. Only for a fade with nothing
    /// to cross into; a crossfade's length is the overlap.
    ///
    /// **`send` is false while a drag is still moving**, matching
    /// [`Self::resize_snippet`]: the model updates on every step for live
    /// feedback, but the request -- and so the one undo step it becomes -- only
    /// goes out once, on release.
    pub(crate) fn fade_snippet(
        &self,
        snippet_id: SnippetId,
        part: usize,
        tail: bool,
        frames: u64,
        send: bool,
    ) {
        self.edit_part(snippet_id, part, |held| {
            let frames = frames.min(held.len);

            let was = match tail {
                true => &mut held.fade_out,
                false => &mut held.fade_in,
            };

            if *was == frames {
                return false;
            }

            *was = frames;
            true
        });

        if send {
            self.send(
                Message::UpdatingMix,
                api::FadeSnippetRequest {
                    snippet_id,
                    part: part as u32,
                    tail,
                    frames,
                },
            );
        }
    }

    /// Where one part sits inside its take, which is what lengthens a
    /// crossfade. See [`Self::fade_snippet`] for what `send` means.
    pub(crate) fn slide_part(&self, snippet_id: SnippetId, part: usize, start: u64, send: bool) {
        if part == 0 {
            return;
        }

        let bounds = self.tracks().borrow().values().find_map(|track| {
            let snippet = track.snippets.get(&snippet_id)?;

            Some((
                snippet.parts.get(part.saturating_sub(1)).map(|p| p.start),
                snippet.parts.get(part + 1).map(|p| p.start),
            ))
        });

        let (after, before) = bounds.unwrap_or((None, None));

        let start = start
            .max(after.map(|at| at.saturating_add(1)).unwrap_or(0))
            .min(before.unwrap_or(u64::MAX));

        self.edit_part(snippet_id, part, |held| {
            if held.start == start {
                return false;
            }

            held.start = start;
            true
        });

        if send {
            self.send(
                Message::UpdatingMix,
                api::SlidePartRequest {
                    snippet_id,
                    part: part as u32,
                    start,
                },
            );
        }
    }

    /// One part of one take, edited in place and announced where the edit
    /// changed something. The three above differ only in what they write.
    fn edit_part(&self, snippet_id: SnippetId, part: usize, edit: impl FnOnce(&mut Part) -> bool) {
        let Some(track_id) = self.track_of(snippet_id) else {
            return;
        };

        let changed = self
            .tracks()
            .borrow_mut()
            .get_mut(&track_id)
            .and_then(|t| t.snippets.get_mut(&snippet_id))
            .and_then(|s| s.parts.get_mut(part))
            .is_some_and(edit);

        if changed {
            self.track_changed(Change::One(track_id));
        }
    }

    /// Remove a take.
    pub(crate) fn remove_snippets(&self, snippets: Vec<SnippetId>) {
        for &snippet_id in &snippets {
            self.remove_snippet_local(snippet_id);
        }
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RemoveSnippetsRequest { snippets })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::TrackBatchResponse>());
                        if classify_track_response(
                            response,
                            |response| response.refused == 0,
                            Message::EditingTakes,
                        )
                        .is_err()
                        {
                            state.errors.emit(Error::bare(Message::EditingTakes));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    fn remove_snippet_local(&self, snippet_id: SnippetId) {
        if let Some(track_id) = self.track_of(snippet_id) {
            let changed = self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .is_some_and(|t| {
                    if t.snippets.get(&snippet_id).is_some_and(|s| s.recording) {
                        return false;
                    }
                    t.snippets.remove(&snippet_id).is_some()
                });

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }
    }

    /// Ask for a take's waveform.
    /// **The caller owns the request.** A handle comes back rather than being
    /// filed in this browser's own map of them, and dropping it cancels: a lane
    /// keeping one per take is what makes a second ask about a take *replace*
    /// the first instead of racing it, and what makes a take that goes away take
    /// its question with it.
    pub(crate) fn snippet_peaks(
        &self,
        snippet_id: SnippetId,
        part: usize,
        recording_id: api::RecordingId,
        offset: u64,
        len: u64,
        from: u32,
        to: u32,
        bucket: u32,
        on_peaks: Callback<Option<PeaksTail>>,
    ) -> Option<ws::Request> {
        if self.state.channel.borrow().id() == ws::ChannelId::NONE {
            return None;
        }

        let state = &self.state;
        let weak = Rc::downgrade(state);

        let request = state
            .channel
            .borrow()
            .request()
            .body(api::SnippetPeaksRequest {
                snippet_id,
                part: part as u32,
                recording_id,
                offset,
                len,
                from,
                to,
                bucket,
            })
            .on_raw_packet(Callback::from(
                move |result: Result<ws::RawPacket, ws::Error>| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };

                    match result.and_then(|packet| packet.decode::<api::SnippetPeaksResponse>()) {
                        Ok(response) => on_peaks.emit(Some(PeaksTail {
                            first: response.first as usize,
                            bucket: response.bucket,
                            channels: response.channels,
                            origin: response.origin,
                            min: response.min,
                            max: response.max,
                            answered: response.answered,
                        })),
                        Err(error) => {
                            state.errors.emit(Error::new(Message::UpdatingMix, error));
                            on_peaks.emit(None);
                        }
                    }
                },
            ))
            .send();

        request.is_pending().then_some(request)
    }

    /// Ask for a MIDI take's notes. The handle is the caller's for the same
    /// reason [`Global::snippet_peaks`]'s is.
    pub(crate) fn snippet_notes(
        &self,
        snippet_id: SnippetId,
        part: usize,
        recording_id: api::RecordingId,
        offset: u64,
        len: u64,
        on_notes: Callback<Option<Vec<api::Note>>>,
    ) -> Option<ws::Request> {
        if self.state.channel.borrow().id() == ws::ChannelId::NONE {
            return None;
        }

        let state = &self.state;
        let weak = Rc::downgrade(state);

        let request = state
            .channel
            .borrow()
            .request()
            .body(api::SnippetNotesRequest {
                snippet_id,
                part: part as u32,
                recording_id,
                offset,
                len,
                from: offset,
                to: offset.saturating_add(len),
            })
            .on_raw_packet(Callback::from(
                move |result: Result<ws::RawPacket, ws::Error>| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };

                    match result.and_then(|packet| packet.decode::<api::SnippetNotesResponse>()) {
                        Ok(response) => {
                            on_notes.emit(response.answered.then_some(response.notes));
                        }
                        Err(error) => {
                            state.errors.emit(Error::new(Message::UpdatingMix, error));
                            on_notes.emit(None);
                        }
                    }
                },
            ))
            .send();

        request.is_pending().then_some(request)
    }

    /// **Change what a MIDI take plays**: a gesture's worth of notes out and
    /// in, and whether the desk took it.
    ///
    /// The answer is the point. A refusal changes nothing on disk and so moves
    /// no revision, which means nothing asks for the take's notes again - so an
    /// editor told only that the request arrived would leave the gesture's
    /// notes picked and its own idea of the take standing.
    pub(crate) fn edit_notes(
        &self,
        snippet_id: SnippetId,
        part: usize,
        remove: Vec<api::Note>,
        add: Vec<api::Note>,
        on_taken: Callback<bool>,
    ) {
        self.edit_notes_batch(
            vec![api::EditNotesRequest {
                snippet_id,
                part: part as u32,
                remove,
                add,
            }],
            Callback::from(move |taken: Vec<bool>| {
                on_taken.emit(taken.first().copied().unwrap_or(false));
            }),
        );
    }

    pub(crate) fn edit_notes_batch(
        &self,
        edits: Vec<api::EditNotesRequest>,
        on_taken: Callback<Vec<bool>>,
    ) {
        let count = edits.len();
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::EditNotesBatchRequest { edits })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::EditNotesBatchResponse>())
                        {
                            Ok(response) => on_taken.emit(response.taken),
                            Err(error) => {
                                state.errors.emit(Error::new(Message::UpdatingMix, error));
                                on_taken.emit(vec![false; count]);
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// **Draw a MIDI take with nothing in it onto a lane**, which is what the
    /// paint tool sends. The answer says whether the desk made it, so a stretch
    /// that was dragged out and refused does not go unsaid.
    pub(crate) fn draw_take(
        &self,
        track_id: TrackId,
        at: u64,
        len: u64,
        notes: Vec<api::Note>,
        on_taken: Callback<bool>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::DrawTakeRequest {
                    track_id,
                    at,
                    len,
                    notes,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::DrawTakeResponse>()) {
                            Ok(response) => on_taken.emit(response.taken),
                            Err(error) => {
                                state.errors.emit(Error::new(Message::Painting, error));
                                on_taken.emit(false);
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Place an existing library recording on a track at a transport frame.
    /// The server retains the recording id, so this creates a take without
    /// importing or duplicating the file.
    pub(crate) fn place_library_take(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        on_taken: Callback<bool>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::PlaceLibraryTakeRequest {
                    recording_id,
                    track_id,
                    at,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        match result
                            .and_then(|packet| packet.decode::<api::PlaceLibraryTakeResponse>())
                        {
                            Ok(response) => on_taken.emit(response.taken),
                            Err(error) => {
                                state.errors.emit(Error::new(Message::Painting, error));
                                on_taken.emit(false);
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask what one keyed table's row actually holds.
    pub(crate) fn raw_config(
        &self,
        target: api::RawTarget,
        on_entries: Callback<Option<Vec<api::RawEntry>>>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RawConfigRequest { target })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::RawConfigResponse>()) {
                            Ok(response) => {
                                on_entries.emit(response.present.then_some(response.entries))
                            }
                            Err(error) => {
                                state.errors.emit(Error::new(Message::UpdatingMix, error))
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Play, stop, record or seek.
    pub(crate) fn tracks_config(&self) -> api::TracksConfig {
        self.configs()
            .borrow()
            .get(&api::TracksConfig::KEY)
            .and_then(api::TracksConfig::decode)
            .unwrap_or_default()
    }

    /// What this server was asked to be: where it listens, whether it is a
    /// satellite, and how much it writes down.
    pub(crate) fn server_config(&self) -> api::ServerConfig {
        self.configs()
            .borrow()
            .get(&api::ServerConfig::KEY)
            .and_then(api::ServerConfig::decode)
            .unwrap_or_default()
    }

    pub(crate) fn set_transport(&self, command: api::TransportCommand) {
        {
            let mut transport = self.transport().borrow_mut();

            let served = transport.transport.generation;
            let t = &mut transport.transport;

            match command {
                api::TransportCommand::Play => {
                    if !t.playing {
                        t.mark = t.position;
                    }

                    t.playing = true;
                    t.recording = t.armed;
                }
                api::TransportCommand::Stop => {
                    let rolling = t.playing;
                    t.playing = false;
                    t.recording = false;

                    if rolling && self.tracks_config().return_on_stop {
                        t.position = t.mark;
                        t.generation = t.generation.wrapping_add(1);
                        transport.seeked(served);
                    }
                }
                api::TransportCommand::Record => {
                    t.armed = !t.armed;

                    if t.playing {
                        t.recording = t.armed;
                    }
                }
                api::TransportCommand::Seek { position } => {
                    t.recording = false;
                    t.position = position;
                    t.generation = t.generation.wrapping_add(1);

                    t.mark = position;

                    transport.seeked(served);
                }
            }
        }

        self.transport_changed();
        self.send(Message::UpdatingMix, api::SetTransportRequest { command });
    }

    /// Store one of a DCA's configuration values.
    #[inline]
    pub(crate) fn set_dca_config(&self, dca_id: DcaId, key: ConfigKey, value: api::Value) {
        let changed = self
            .dcas()
            .borrow_mut()
            .get_mut(&dca_id)
            .is_some_and(|d| d.set_config(key, &value));

        if changed {
            self.dca_changed(Change::One(dca_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetDcaConfigRequest { dca_id, key, value },
        );
    }

    /// Put a strip under a DCA, or take it back out.
    #[inline]
    pub(crate) fn assign_dca(&self, dca_id: DcaId, target: DcaTarget, assigned: bool) {
        let changed = self.dcas().borrow_mut().get_mut(&dca_id).is_some_and(|d| {
            if assigned {
                d.targets.insert(target)
            } else {
                d.targets.remove(&target)
            }
        });

        if changed {
            self.dca_changed(Change::One(dca_id));
        }

        self.send(
            Message::UpdatingMix,
            api::AssignDcaRequest {
                dca_id,
                target,
                assigned,
            },
        );
    }

    /// Designate an output port as a dedicated solo listening destination.
    #[inline]
    pub(crate) fn set_port_monitor(&self, port_id: PortId, monitor: bool) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.monitor, Some(monitor)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingMix,
            api::SetPortMonitorRequest { port_id, monitor },
        );
    }

    /// Move a port by a signed number of places within its own group.
    #[inline]
    pub(crate) fn reorder_port(&self, direction: Direction, port_id: PortId, delta: i32) {
        let owned = crate::components::controllers::owned_ports(self);

        let changed = self.ports().borrow_mut().reorder(port_id, delta, |port| {
            port.direction == direction && !owned.contains(&port.id)
        });

        if changed {
            self.order_changed();
        }

        self.send(
            Message::UpdatingMix,
            api::ReorderPortRequest {
                direction,
                port_id,
                delta,
            },
        );
    }

    /// **Put a port where a stored `ord` says**, which is a place in its own
    /// group rather than the distance [`Self::reorder_port`] takes. Everything
    /// the move steps over is renumbered, exactly as a drag would.
    pub(crate) fn set_port_order(&self, port_id: PortId, order: i64) {
        let owned = crate::components::controllers::owned_ports(self);
        let ports = self.ports().borrow();

        let Some(direction) = ports.get(&port_id).map(|port| port.direction) else {
            return;
        };

        let from = ports
            .values()
            .filter(|port| port.direction == direction && !owned.contains(&port.id))
            .position(|port| port.id == port_id);

        drop(ports);

        let Some(from) = from else {
            return;
        };

        self.reorder_port(direction, port_id, order_delta(from, order));
    }

    /// The same for a bus, which is ordered against every other bus.
    pub(crate) fn set_bus_order(&self, bus_id: BusId, order: i64) {
        let from = self
            .buses()
            .borrow()
            .values()
            .position(|bus| bus.id == bus_id);

        let Some(from) = from else {
            return;
        };

        self.reorder_bus(bus_id, order_delta(from, order));
    }

    /// The same for a DCA, which is ordered against every other DCA.
    pub(crate) fn set_dca_order(&self, dca_id: DcaId, order: i64) {
        let from = self
            .dcas()
            .borrow()
            .values()
            .position(|dca| dca.id == dca_id);

        let Some(from) = from else {
            return;
        };

        self.reorder_dca(dca_id, order_delta(from, order));
    }

    /// Move a bus by a signed number of places.
    #[inline]
    pub(crate) fn reorder_bus(&self, bus_id: BusId, delta: i32) {
        let changed = self.buses().borrow_mut().reorder(bus_id, delta, |_| true);

        if changed {
            self.order_changed();
        }

        self.send(
            Message::UpdatingMix,
            api::ReorderBusRequest { bus_id, delta },
        );
    }

    /// Where a port's meter taps its signal.
    #[inline]
    pub(crate) fn set_port_meter(&self, port_id: PortId, meter: Insertion) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.meter, Some(meter)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingPort,
            api::SetPortMeterRequest { port_id, meter },
        );
    }

    /// Where a bus's meter taps its signal.
    #[inline]
    pub(crate) fn set_bus_meter(&self, bus_id: BusId, meter: Insertion) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .is_some_and(|bus| set(&mut bus.meter, Some(meter)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingBus,
            api::SetBusMeterRequest { bus_id, meter },
        );
    }

    /// Where the meter of one source feeding a bus taps its signal.
    #[inline]
    pub(crate) fn set_bus_input_meter(&self, bus_id: BusId, from_port: PortId, meter: Insertion) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .and_then(|bus| bus.inputs.get_mut(&from_port))
            .is_some_and(|input| set(&mut input.meter, Some(meter)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingBus,
            api::SetBusInputMeterRequest {
                bus_id,
                from_port,
                meter,
            },
        );
    }

    /// Where one source feeding a bus is taken from.
    #[inline]
    pub(crate) fn set_bus_input_insertion(
        &self,
        bus_id: BusId,
        from_port: PortId,
        insertion: Insertion,
    ) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .and_then(|bus| bus.inputs.get_mut(&from_port))
            .is_some_and(|input| set(&mut input.insertion, Some(insertion)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingBus,
            api::SetBusInputInsertionRequest {
                bus_id,
                from_port,
                insertion,
            },
        );
    }

    /// Store one of a port's configuration values.
    #[inline]
    pub(crate) fn set_port_config(&self, port_id: PortId, key: ConfigKey, value: api::Value) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| port.set_config(key, &value));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingPort,
            api::SetPortConfigRequest {
                port_id,
                key,
                value,
            },
        );
    }

    /// Store one of a bus's configuration values.
    #[inline]
    pub(crate) fn set_bus_config(&self, bus_id: BusId, key: ConfigKey, value: api::Value) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .is_some_and(|bus| bus.set_config(key, &value));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingBus,
            api::SetBusConfigRequest { bus_id, key, value },
        );
    }

    /// Set a port's channel layout.
    #[inline]
    pub(crate) fn set_port_kind(&self, port_id: PortId, kind: Kind) {
        let changed = self
            .ports()
            .borrow_mut()
            .get_mut(&port_id)
            .is_some_and(|port| set(&mut port.kind, Some(kind)));

        if changed {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingPort,
            api::SetPortKindRequest { port_id, kind },
        );
    }

    /// Set a bus's channel layout.
    #[inline]
    pub(crate) fn set_bus_kind(&self, bus_id: BusId, kind: Kind) {
        let changed = self
            .buses()
            .borrow_mut()
            .get_mut(&bus_id)
            .is_some_and(|bus| set(&mut bus.kind, Some(kind)));

        if changed {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(
            Message::UpdatingBus,
            api::SetBusKindRequest { bus_id, kind },
        );
    }

    /// Remove a port.
    #[inline]
    pub(crate) fn remove_port(&self, direction: Direction, port_id: PortId) {
        if self.ports().borrow_mut().remove(&port_id).is_some() {
            self.port_changed(Change::One(port_id));
        }

        self.send(
            Message::UpdatingPort,
            api::RemovePortRequest { direction, port_id },
        );
    }

    /// Remove a bus, and with it everything routed through it.
    #[inline]
    pub(crate) fn remove_bus(&self, bus_id: BusId) {
        if self.buses().borrow_mut().remove(&bus_id).is_some() {
            self.bus_changed(Change::One(bus_id));
        }

        self.send(Message::UpdatingBus, api::RemoveBusRequest { bus_id });
    }

    /// **The number to travel with the next write to one setting**, counting it
    /// as sent. See [`State::config_seq`].
    fn next_config_seq(&self, scope: api::ConfigScope, key: ConfigKey) -> u64 {
        let mut seqs = self.state.config_seq.borrow_mut();
        let seq = seqs.entry((scope, key)).or_default();
        *seq += 1;
        *seq
    }

    /// Store one application-level setting, for the machine or for the session
    /// this client has joined.
    pub(crate) fn set_config(&self, key: ConfigKey, value: api::Value, scope: api::ConfigScope) {
        let stored = match scope {
            api::ConfigScope::Global => self.configs(),
            api::ConfigScope::Session => self.session_configs(),
        };

        stored.borrow_mut().insert(key, value.clone());

        self.config_changed(Change::One(key));

        self.send(
            Message::UpdatingConfig,
            api::SetConfigRequest {
                key,
                value,
                scope,
                seq: self.next_config_seq(scope, key),
            },
        );
    }

    /// Forget one application-level setting.
    pub(crate) fn remove_config(&self, key: ConfigKey, scope: api::ConfigScope) {
        let stored = match scope {
            api::ConfigScope::Global => self.configs(),
            api::ConfigScope::Session => self.session_configs(),
        };

        if stored.borrow_mut().remove(&key).is_some() {
            self.config_changed(Change::One(key));
        }

        self.send(
            Message::UpdatingConfig,
            api::RemoveConfigRequest {
                key,
                scope,
                seq: self.next_config_seq(scope, key),
            },
        );
    }

    /// Delete one row of a raw view that is not an application-level setting:
    /// the desk forgets it or puts it back to its default, and says so to every
    /// browser. See [`api::RawTarget::removal`].
    pub(crate) fn remove_raw(&self, target: api::RawTarget, key: ConfigKey) {
        self.send(
            Message::UpdatingConfig,
            api::RemoveRawRequest { target, key },
        );
    }

    /// Write the graph's forced quantum and rate now, or release either with
    /// `None`.
    #[inline]
    pub(crate) fn force_clock(&self, quantum: Option<u32>, rate: Option<u32>) {
        self.send(
            Message::ForcingQuantum,
            api::ForceQuantumRequest { quantum, rate },
        );
    }

    /// State what one rendered analyzer needs of the backend.
    #[inline]
    pub(crate) fn set_analyzer_setting(
        &self,
        view_id: u32,
        target: Option<SampleTarget>,
        insertion: Insertion,
        key: &'static str,
        value: api::Value,
    ) {
        let insertion = target.map_or(insertion, |target| target.tap(insertion));

        self.send(
            Message::UpdatingConfig,
            api::SetAnalyzerSettingRequest {
                view_id,
                target,
                insertion,
                key,
                value,
            },
        );
    }

    /// Say that a rendered analyzer has gone.
    #[inline]
    pub(crate) fn remove_analyzer_view(&self, view_id: u32) {
        self.send(
            Message::UpdatingConfig,
            api::RemoveAnalyzerViewRequest { view_id },
        );
    }

    /// Say that one rendered view is reading what a plugin's outputs are
    /// producing, so the backend renders them while it is, and whether it
    /// draws the plugin's live plot too.
    #[inline]
    pub(crate) fn set_plugin_out_view(
        &self,
        view_id: u32,
        host: ChainHost,
        plugin_id: PluginId,
        levels: bool,
    ) {
        self.send(
            Message::UpdatingConfig,
            api::SetPluginOutViewRequest {
                view_id,
                host,
                plugin_id,
                levels,
            },
        );
    }

    /// Say that such a view has gone.
    #[inline]
    pub(crate) fn remove_plugin_out_view(&self, view_id: u32) {
        self.send(
            Message::UpdatingConfig,
            api::RemovePluginOutViewRequest { view_id },
        );
    }

    /// Remove a session. Whoever was in it is moved to the default one.
    #[inline]
    pub(crate) fn remove_session(&self, session_id: SessionId) {
        if self.sessions().borrow_mut().remove(&session_id).is_some() {
            self.session_presence().borrow_mut().remove(&session_id);
            self.sessions_changed();
        }

        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RemoveSessionRequest { session_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::RemoveSessionResponse>());
                        let classified = match response {
                            Ok(response) => {
                                let message =
                                    if response.refusal == Some(api::SessionRefusal::Protected) {
                                        Message::RemovingDefaultSession
                                    } else {
                                        Message::RemovingSession
                                    };
                                classify_session_response(
                                    Ok::<_, ws::Error>(response),
                                    |response| response.refusal,
                                    message,
                                )
                            }
                            Err(_) => Err(Message::RemovingSession),
                        };
                        if let Err(message) = classified {
                            state.errors.emit(Error::bare(message));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Store one of a session's configuration values: its name, or a colour.
    #[inline]
    pub(crate) fn set_session_config(
        &self,
        session_id: SessionId,
        key: ConfigKey,
        value: api::Value,
    ) {
        let changed = self
            .sessions()
            .borrow_mut()
            .get_mut(&session_id)
            .is_some_and(|session| session.set_config(key, &value));

        if changed {
            self.sessions_changed();
        }

        self.when_open(move |state| {
            let request_key = state.next_request.get();
            state.next_request.set(request_key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SetSessionConfigRequest {
                    session_id,
                    key,
                    value,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&request_key);
                        let response = result
                            .and_then(|packet| packet.decode::<api::SetSessionConfigResponse>());
                        if let Err(message) = classify_session_response(
                            response,
                            |response| response.refusal,
                            Message::UpdatingSessionSettings,
                        ) {
                            state.errors.emit(Error::bare(message));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(request_key, request);
            }
        });
    }

    /// Ask to look through a session.
    #[inline]
    pub(crate) fn join_session(&self, session_id: SessionId) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::JoinSessionRequest { session_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::JoinSessionResponse>());
                        if let Err(message) = classify_session_response(
                            response,
                            |response| response.refusal,
                            Message::JoiningSession,
                        ) {
                            state.errors.emit(Error::bare(message));
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Make a session, and hand back which one it turned out to be.
    pub(crate) fn add_session(&self, on_added: Callback<SessionId>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::AddSessionRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        let added = result
                            .and_then(|packet| packet.decode::<api::AddSessionResponse>())
                            .map(|response| response.session_id);

                        match added {
                            Ok(session_id) => on_added.emit(session_id),
                            Err(error) => state
                                .errors
                                .emit(Error::new(Message::UpdatingSession, error)),
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Put one made thing — a mixer, a control surface — into another session,
    /// and hand back whether it got there.
    pub(crate) fn send_to_session(
        &self,
        session_id: SessionId,
        item: api::SessionItem,
        value: api::Value,
        on_landed: Callback<bool>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SendToSessionRequest {
                    session_id,
                    item,
                    value,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        let response =
                            result.and_then(|packet| packet.decode::<api::SendToSessionResponse>());
                        match classify_session_response(
                            response,
                            |response| response.refusal,
                            Message::SendingToSession,
                        ) {
                            Ok(response) => on_landed.emit(response.landed.is_some()),
                            Err(message) => {
                                on_landed.emit(false);
                                state.errors.emit(Error::bare(message));
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask to start with the desktop session, or to stop.
    #[inline]
    pub(crate) fn set_autostart(&self, enabled: bool) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SetAutostartRequest { enabled })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        match result.and_then(|packet| packet.decode::<api::SetAutostartResponse>())
                        {
                            Ok(response) => {
                                if let Some(refusal) = response.refusal {
                                    state.errors.emit(Error::bare(autostart_message(refusal)));
                                }
                            }
                            Err(error) => state
                                .errors
                                .emit(Error::new(Message::SettingAutostart, error)),
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask for the virtual instrument to be offered, or to be taken away. The
    /// desk answers by publishing or retiring a device, so what comes back is a
    /// setting and a graph node rather than a reply to this.
    #[inline]
    pub(crate) fn set_virtual_instrument(&self, enabled: bool) {
        self.send(
            Message::UpdatingConfig,
            api::SetVirtualInstrumentRequest { enabled },
        );
    }

    /// Whether the virtual instrument is switched on.
    pub(crate) fn virtual_instrument(&self) -> bool {
        self.configs()
            .borrow()
            .get(&api::ConfigField::Virtual.key())
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    }

    /// Whether the device is actually on the graph. **Not the same question as
    /// the switch**: the desk publishes the node, and a page that played into a
    /// device nobody has published yet would be a keyboard whose presses go
    /// nowhere.
    pub(crate) fn virtual_instrument_device(&self) -> bool {
        self.graph_nodes()
            .borrow()
            .contains_key(&api::VIRTUAL_INSTRUMENT_NODE)
    }

    /// One strike on the virtual instrument, as the keyboard said it. A
    /// velocity of zero is the release of the note it names, and `channel` is
    /// the MIDI channel it is generated on, counted from zero.
    #[inline]
    pub(crate) fn virtual_note(&self, channel: u8, note: u8, velocity: u8) {
        self.send(
            Message::PlayingNote,
            api::VirtualNoteRequest {
                channel,
                note,
                velocity,
            },
        );
    }

    /// One pitch pressed in the piano roll, heard where the lane it belongs to
    /// plays back. A velocity of zero is the release of the note it names.
    ///
    /// Where it is heard is not said here: the lane is named and the desk
    /// answers for its feed, so a release cannot be sent somewhere the strike
    /// never reached. See [`api::AuditionNoteRequest`].
    #[inline]
    pub(crate) fn audition_note(&self, track_id: api::TrackId, note: u8, velocity: u8) {
        self.send(
            Message::PlayingNote,
            api::AuditionNoteRequest {
                track_id,
                note,
                velocity,
            },
        );
    }

    /// Ask the server to stop and start again from the executable on disk.
    #[inline]
    pub(crate) fn restart(&self) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RestartRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        match restart_outcome(
                            result.and_then(|packet| packet.decode::<api::RestartResponse>()),
                        ) {
                            Ok(None) => {}
                            Ok(Some(message)) => state.errors.emit(Error::bare(message)),
                            Err(error) => state.errors.emit(Error::new(Message::Restarting, error)),
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the server to show its log directory on its own machine.
    #[inline]
    pub(crate) fn open_logs(&self) {
        self.send(Message::UpdatingConfig, api::OpenLogsRequest);
    }

    /// Resolve the recording's folder on the server and report launch completion.
    pub(crate) fn reveal_take_with_callback(
        &self,
        recording_id: api::RecordingId,
        on_done: Callback<()>,
    ) {
        self.reveal_request(api::RevealTakeRequest { recording_id }, on_done);
    }

    pub(crate) fn reveal_retired_with_callback(&self, on_done: Callback<()>) {
        self.reveal_request(api::RevealRetiredTakesRequest, on_done);
    }

    fn reveal_request<T>(&self, body: T, on_done: Callback<()>)
    where
        T: musli_web::api::Request + 'static,
    {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(body)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        let response =
                            result.and_then(|packet| packet.decode::<api::RevealResponse>());
                        match classify_reveal_response(response) {
                            RevealClassification::Success => {}
                            RevealClassification::Refused(message) => {
                                state.errors.emit(Error::new(message, "reveal refused"));
                            }
                            RevealClassification::Transport(error) => state
                                .errors
                                .emit(Error::new(Message::RevealLaunchFailed, error)),
                        }
                        on_done.emit(());
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the server to recompute one take's waveform from its audio,
    /// discarding whatever summary it already had. The reply can be a long
    /// time coming -- a rebuild reads the whole file before answering -- so
    /// this is a request/reply the caller waits on rather than a fire-and-
    /// forget `send`.
    pub(crate) fn rebuild_peaks(
        &self,
        recording_id: api::RecordingId,
        on_done: Callback<api::RebuildPeaksResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RebuildPeaksRequest { recording_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::RebuildPeaksResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                // Still tell the caller, with the same "nothing
                                // changed" answer a refusal carries. Tracks
                                // only clears its in-flight guard
                                // (`rebuilding_peaks`) from that callback, so
                                // without this a transport-level failure here
                                // -- not a refusal the server ever answered --
                                // would leave the take's menu item reading
                                // "already rebuilding" until the page reloads.
                                state
                                    .errors
                                    .emit(Error::new(Message::RebuildingPeaks, error));
                                on_done.emit(api::RebuildPeaksResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the server to check one recording's file for problems that would
    /// shorten its waveform, or corrupt playback outside livemix.
    pub(crate) fn check_recording(
        &self,
        recording_id: api::RecordingId,
        on_done: Callback<api::CheckRecordingResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::CheckRecordingRequest { recording_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::CheckRecordingResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::CheckingRecording, error));
                                on_done.emit(api::CheckRecordingResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the server to rewrite one recording's file from the audio really
    /// in it, and rebuild its waveform. Destructive on the server's side: the
    /// caller is the one that has to have asked for that knowingly, this is
    /// only the request/reply.
    ///
    /// `accept_loss` is `None` for an ordinary, data-preserving repair, or
    /// the [`api::FileIssue::UnsupportedForRewrite`] token a caller is
    /// explicitly accepting the loss of -- named back exactly as a check
    /// last previewed it, since the server revalidates it against the file
    /// right before replacing it and refuses a stale one.
    pub(crate) fn repair_recording(
        &self,
        recording_id: api::RecordingId,
        accept_loss: Option<u64>,
        on_done: Callback<api::RepairRecordingResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RepairRecordingRequest {
                    recording_id,
                    accept_loss,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::RepairRecordingResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::RepairingRecording, error));
                                on_done.emit(api::RepairRecordingResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the server to remove one recording from the library. The caller is
    /// the one that has to have warned about takes still using it, from
    /// [`api::LibraryRecording::uses`] -- this is only the request/reply.
    pub(crate) fn remove_recording(
        &self,
        recording_id: api::RecordingId,
        on_done: Callback<api::RemoveRecordingResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RemoveRecordingRequest { recording_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::RemoveRecordingResponse>())
                        {
                            Ok(response) => {
                                state.removed_reply(recording_id, &response);
                                on_done.emit(response);
                            }
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::RemovingRecording, error));
                                on_done.emit(api::RemoveRecordingResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Point a recording whose file is missing at the file at `path` on the
    /// desk's machine; see [`api::RelinkRecordingRequest`].
    pub(crate) fn relink_recording(
        &self,
        recording_id: api::RecordingId,
        path: String,
        accept_frames: Option<u64>,
        on_done: Callback<api::RelinkRecordingResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RelinkRecordingRequest {
                    recording_id,
                    path,
                    accept_frames,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::RelinkRecordingResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::RelinkingRecording, error));
                                on_done.emit(api::RelinkRecordingResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask for every project the desk holds.
    pub(crate) fn projects(&self, on_projects: Callback<Option<api::ProjectsResponse>>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ProjectsRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ProjectsResponse>()) {
                            Ok(response) => on_projects.emit(Some(response)),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::ReadingProjects, error));
                                on_projects.emit(None);
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Save what is on the timeline under `name`, replacing a project already
    /// saved under it.
    pub(crate) fn save_project(&self, name: String, on_done: Callback<api::SaveProjectResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SaveProjectRequest { name })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::SaveProjectResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::SaveProjectResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// **What is on the timeline, as a project file.** A reply with no JSON
    /// in it is the desk saying it could not write one.
    pub(crate) fn export_project(&self, on_done: Callback<api::ExportProjectResponse>) {
        self.project_file_request(api::ExportProjectRequest, on_done);
    }

    /// **Make a new project out of a project file's `json`**, called `name`
    /// where the file names nothing.
    pub(crate) fn import_project(
        &self,
        name: String,
        json: String,
        on_done: Callback<api::ImportProjectResponse>,
    ) {
        self.project_file_request(api::ImportProjectRequest { name, json }, on_done);
    }

    /// One request about a project file, answered with its default -- no
    /// file, no project -- when the reply cannot be read.
    fn project_file_request<T, R>(&self, body: T, on_done: Callback<R>)
    where
        T: musli_web::api::Request + 'static,
        R: Default + for<'de> musli_web::api::DecodeBody<'de> + 'static,
    {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(body)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<R>()) {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(R::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// **Save the timeline back over the project it came from.** The desk
    /// knows which that is; a reply carrying no project means nothing was open
    /// to write over, and the caller asks for a name instead.
    pub(crate) fn save_current_project(&self, on_done: Callback<api::SaveProjectResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SaveCurrentProjectRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::SaveProjectResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::SaveProjectResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask which project the desk is on, if any.
    pub(crate) fn current_project(&self, on_done: Callback<Option<api::LibraryProject>>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::CurrentProjectRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::CurrentProjectResponse>())
                        {
                            Ok(response) => on_done.emit(response.project),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::ReadingProjects, error));
                                on_done.emit(None);
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// **Put a saved project on the timeline, replacing what is there.** The
    /// caller is the one that has to have warned; this is only the
    /// request/reply.
    pub(crate) fn open_project(
        &self,
        project_id: api::ProjectId,
        on_done: Callback<api::ProjectResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::OpenProjectRequest { project_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ProjectResponse>()) {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::ProjectResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Call a project something else, leaving what it holds alone.
    pub(crate) fn rename_project(
        &self,
        project_id: api::ProjectId,
        name: String,
        on_done: Callback<api::ProjectResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RenameProjectRequest { project_id, name })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ProjectResponse>()) {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::ProjectResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// File a project under a folder, or under none with an empty one.
    pub(crate) fn file_project(
        &self,
        project_id: api::ProjectId,
        folder: String,
        on_done: Callback<api::ProjectResponse>,
    ) {
        self.project_request(api::FileProjectRequest { project_id, folder }, on_done);
    }

    /// **Clear the timeline for a new project**, keeping its lanes without
    /// their takes when `keep_layout` asks to. The caller is the one that
    /// has to have warned; this is only the request/reply.
    pub(crate) fn new_project(&self, keep_layout: bool, on_done: Callback<api::ProjectResponse>) {
        self.project_request(api::NewProjectRequest { keep_layout }, on_done);
    }

    /// Make a project folder with nothing filed in it.
    pub(crate) fn create_project_folder(
        &self,
        folder: String,
        on_done: Callback<api::ProjectFolderResponse>,
    ) {
        self.project_folder_request(api::CreateProjectFolderRequest { folder }, on_done);
    }

    /// Call a project folder something else, taking what is filed in it along.
    pub(crate) fn rename_project_folder(
        &self,
        folder: String,
        name: String,
        on_done: Callback<api::ProjectFolderResponse>,
    ) {
        self.project_folder_request(api::RenameProjectFolderRequest { folder, name }, on_done);
    }

    /// Forget an empty project folder.
    pub(crate) fn remove_project_folder(
        &self,
        folder: String,
        on_done: Callback<api::ProjectFolderResponse>,
    ) {
        self.project_folder_request(api::RemoveProjectFolderRequest { folder }, on_done);
    }

    /// Send one request the desk answers with a [`api::ProjectFolderResponse`].
    fn project_folder_request<T>(&self, body: T, on_done: Callback<api::ProjectFolderResponse>)
    where
        T: musli_web::api::Request + 'static,
    {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(body)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::ProjectFolderResponse>())
                        {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::ProjectFolderResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Send one request the desk answers with a [`api::ProjectResponse`],
    /// reading a reply that will not decode as a bare refusal.
    fn project_request<T>(&self, body: T, on_done: Callback<api::ProjectResponse>)
    where
        T: musli_web::api::Request + 'static,
    {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(body)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ProjectResponse>()) {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::ProjectResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Forget a project. Its takes' recordings stay in the library until
    /// somebody removes them there.
    pub(crate) fn remove_project(
        &self,
        project_id: api::ProjectId,
        on_done: Callback<api::ProjectResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RemoveProjectRequest { project_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ProjectResponse>()) {
                            Ok(response) => on_done.emit(response),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingProject, error));
                                on_done.emit(api::ProjectResponse::default());
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the desk to write the chosen sections out as a desk file.
    /// Only `mixers` of the session's mixers go in, where given.
    pub(crate) fn export_desk(
        &self,
        sections: Vec<api::DeskSection>,
        mixers: Option<Vec<api::MixId>>,
        on_exported: Callback<Option<String>>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ExportDeskRequest { sections, mixers })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ExportDeskResponse>()) {
                            Ok(response) => on_exported
                                .emit((!response.json.is_empty()).then_some(response.json)),
                            Err(error) => {
                                on_exported.emit(None);
                                state.errors.emit(Error::new(Message::ExportingDesk, error));
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the desk to bring the chosen sections of a desk file in, answering
    /// with the desk file that puts back the desk as it was before, or with why
    /// it refused the file. `into` is the mixer it was opened from, which a
    /// file of one mixer replaces.
    pub(crate) fn import_desk(
        &self,
        json: String,
        sections: Vec<api::DeskSection>,
        mode: api::DeskImportMode,
        into: Option<api::MixId>,
        on_imported: Callback<Result<String, api::DeskImportRefusal>>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ImportDeskRequest {
                    json,
                    sections,
                    mode,
                    into,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ImportDeskResponse>()) {
                            Ok(response) => on_imported.emit(match response.refused {
                                Some(why) => Err(why),
                                None => Ok(response.undo),
                            }),
                            Err(error) => {
                                on_imported.emit(Err(api::DeskImportRefusal::Malformed));
                                state.errors.emit(Error::new(Message::ImportingDesk, error));
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the desk for the folders inside `folder` on its own machine.
    pub(crate) fn list_folders(
        &self,
        folder: String,
        on_listed: Callback<api::ListFoldersResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ListFoldersRequest {
                    folder: folder.clone(),
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ListFoldersResponse>())
                        {
                            Ok(response) => on_listed.emit(response),
                            Err(error) => state
                                .errors
                                .emit(Error::new(Message::ListingFolders, error)),
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    pub(crate) fn logs(&self, after: u64, on_logs: Callback<api::LogsResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::LogsRequest { after })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::LogsResponse>()) {
                            Ok(response) => on_logs.emit(response),
                            Err(error) => {
                                state.errors.emit(Error::new(Message::ReadingLogs, error))
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Tell the server about one error the editor could not handle, so it
    /// becomes a row in the same log the Logs window reads rather than a
    /// mechanism of its own. Queued like any other request while the
    /// connection is down and sent once it is back -- see [`Self::when_open`]
    /// -- so an error about the connection itself is not lost for having
    /// happened at the worst time to report it.
    pub(crate) fn report_error(&self, error: RcError) {
        let message = error.log_line();

        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ClientErrorRequest { message })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        if let Ok(response) =
                            result.and_then(|packet| packet.decode::<api::ClientErrorResponse>())
                        {
                            error.set_seq(response.seq);
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// **Ask for every recording the desk has set aside.**
    pub(crate) fn retired_takes(&self, on_takes: Callback<api::RetiredTakesResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RetiredTakesRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::RetiredTakesResponse>())
                        {
                            Ok(response) => on_takes.emit(response),
                            Err(error) => state
                                .errors
                                .emit(Error::new(Message::ReadingRetired, error)),
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Remove one set-aside take from disk for good.
    #[inline]
    pub(crate) fn remove_retired_take(
        &self,
        file: String,
        done: Callback<api::RetiredTakeResponse>,
    ) {
        self.retired_remove_result(
            api::RemoveRetiredTakeRequest { file },
            Message::RemovingRetiredTake,
            done,
        );
    }

    /// Bring one back onto a lane of its own.
    #[inline]
    pub(crate) fn restore_retired_take(
        &self,
        file: String,
        done: Callback<api::RetiredTakeResponse>,
    ) {
        self.restore_retired_result(
            file,
            Callback::from(move |response: api::RetiredTakeResponse| {
                done.emit(response);
            }),
        );
    }

    /// Delete one recording's file from the disk for good, from the Library
    /// or from among the removed.
    #[inline]
    pub(crate) fn delete_recording(
        &self,
        recording_id: RecordingId,
        done: Callback<api::RetiredTakeResponse>,
    ) {
        self.retired_remove_result(
            api::DeleteRecordingRequest { recording_id },
            Message::RemovingRetiredTake,
            done,
        );
    }

    /// Remove every one of them.
    #[inline]
    pub(crate) fn remove_retired_takes(&self, done: Callback<api::RetiredTakeResponse>) {
        self.retired_remove_result(
            api::RemoveRetiredTakesRequest,
            Message::RemovingRetiredTakes,
            done,
        );
    }

    fn retired_remove_result<T>(
        &self,
        body: T,
        message: Message,
        done: Callback<api::RetiredTakeResponse>,
    ) where
        T: musli_web::api::Request + 'static,
    {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(body)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        match result.and_then(|packet| packet.decode::<api::RetiredTakeResponse>())
                        {
                            Ok(response) => {
                                if response.refusal.is_some() {
                                    state.errors.emit(Error::bare(message));
                                }
                                done.emit(response);
                            }
                            Err(error) => state.errors.emit(Error::new(message, error)),
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask the desk to throw away everything it has kept about MIDI traffic.
    pub(crate) fn clear_midi_monitor(&self, on_cleared: Callback<api::ClearMidiMonitorResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ClearMidiMonitorRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::ClearMidiMonitorResponse>())
                        {
                            Ok(response) => on_cleared.emit(response),
                            Err(error) => {
                                state.errors.emit(Error::new(Message::ReadingMidi, error))
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Forget where one source's controls are, and nothing else.
    pub(crate) fn clear_controller_state(&self, subject: api::MidiSubject) {
        self.send(
            Message::ReadingMidi,
            api::ClearControllerStateRequest { subject },
        );
    }

    /// Load a take's WAV onto a channel's transient player, initially stopped,
    /// summed in at `insertion` -- [`api::Insertion::Unknown`] for no explicit
    /// choice, which the desk resolves to pre-fader, ahead of everything
    /// capturing that channel.
    pub(crate) fn load_take_player(
        &self,
        target: TrackTarget,
        path: String,
        insertion: api::Insertion,
        on_state: Callback<api::TakePlayerResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::LoadTakePlayerRequest {
                    target,
                    path,
                    insertion,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::TakePlayerResponse>()) {
                            Ok(response) => on_state.emit(response),
                            Err(_error) => {
                                // A raw-packet failure never reaches the desk's
                                // own TakePlayerResponse.error, so the player
                                // would otherwise spin forever on a load this
                                // broken -- tell it directly, as a synthesized
                                // answer, rather than logging here too:
                                // `apply_player_state` is the one place a take
                                // player error is reported, and reports the
                                // same failure once rather than on every
                                // retry -- a second, unconditional log here
                                // would defeat that.
                                on_state.emit(api::TakePlayerResponse {
                                    player: None,
                                    error: Some(api::TakePlayerError::Failed),
                                });
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask what a channel's transient player is doing now.
    pub(crate) fn take_player(
        &self,
        target: TrackTarget,
        on_state: Callback<api::TakePlayerResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::TakePlayerRequest { target })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::TakePlayerResponse>()) {
                            Ok(response) => on_state.emit(response),
                            Err(_error) => {
                                // Answered the same way `load_take_player`'s
                                // own raw-packet failure is: a synthesized
                                // response, so `apply_player_state` is the one
                                // place this is reported, and reports the
                                // same failure once rather than on every poll.
                                on_state.emit(api::TakePlayerResponse {
                                    player: None,
                                    error: Some(api::TakePlayerError::Failed),
                                });
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Play, pause, restart, unload or re-feed a channel's transient player.
    /// `revision` is the load this command answers to -- see
    /// [`api::ControlTakePlayerRequest::revision`] -- and 0 accepts whatever is
    /// currently there, for a caller that has not read one back yet.
    pub(crate) fn control_take_player(
        &self,
        target: TrackTarget,
        command: api::TakePlayerCommand,
        revision: u64,
        on_state: Callback<api::TakePlayerResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ControlTakePlayerRequest {
                    target,
                    command,
                    revision,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::TakePlayerResponse>()) {
                            Ok(response) => on_state.emit(response),
                            Err(_error) => {
                                // Same reasoning as `load_take_player` and
                                // `take_player` above: a synthesized answer,
                                // not a log entry of its own, so a retry that
                                // keeps hitting this is not a fresh row every
                                // time.
                                on_state.emit(api::TakePlayerResponse {
                                    player: None,
                                    error: Some(api::TakePlayerError::Failed),
                                });
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Relocate an already-loaded player to a different destination without
    /// unloading it, so its position and playing/paused state ride along
    /// instead of restarting.
    pub(crate) fn move_take_player(
        &self,
        from: TrackTarget,
        to: TrackTarget,
        revision: u64,
        on_state: Callback<api::TakePlayerResponse>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::MoveTakePlayerRequest { from, to, revision })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::TakePlayerResponse>()) {
                            Ok(response) => on_state.emit(response),
                            Err(_error) => {
                                // Same reasoning as the sibling requests above.
                                on_state.emit(api::TakePlayerResponse {
                                    player: None,
                                    error: Some(api::TakePlayerError::Failed),
                                });
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask for everything on the desk that has an address, as the server lists
    /// it for the command line and the HTTP API too.
    pub(crate) fn list_entities(&self, on_list: Callback<api::ListEntitiesResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::ListEntitiesRequest::default())
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::ListEntitiesResponse>())
                        {
                            Ok(response) => on_list.emit(response),
                            Err(error) => state
                                .errors
                                .emit(Error::new(Message::ListingControls, error)),
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Ask for whatever the desk's devices have sent since `after`, and what
    /// each of them is doing now.
    pub(crate) fn midi_monitor(&self, after: u64, on_midi: Callback<api::MidiMonitorResponse>) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::MidiMonitorRequest { after })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::MidiMonitorResponse>())
                        {
                            Ok(response) => on_midi.emit(response),
                            Err(error) => {
                                state.errors.emit(Error::new(Message::ReadingMidi, error))
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Store one of an effect's parameters, applying it here as it goes.
    pub(crate) fn set_plugin_setting(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        key: &'static str,
        value: api::Value,
    ) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .map(|plugin| plugin.settings.insert(key.to_owned(), value.clone()))
            .is_some_and(|previous| previous.as_ref() != Some(&value));

        if changed {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginSettingRequest {
                host,
                plugin_id,
                key,
                value,
            },
        );
    }

    #[inline]
    pub(crate) fn configs(&self) -> &RefCell<BTreeMap<ConfigKey, api::Value>> {
        &self.state.configs
    }

    #[inline]
    pub(crate) fn session_configs(&self) -> &RefCell<BTreeMap<ConfigKey, api::Value>> {
        &self.state.session_configs
    }

    #[inline]
    pub(crate) fn sessions(&self) -> &RefCell<BTreeMap<SessionId, Session>> {
        &self.state.sessions
    }

    #[inline]
    pub(crate) fn session_presence(&self) -> &RefCell<BTreeMap<SessionId, u32>> {
        &self.state.session_presence
    }

    /// Every session, in the order the picker lists them.
    pub(crate) fn sessions_ordered(&self) -> Vec<Session> {
        let mut sessions = self
            .state
            .sessions
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        sessions.sort_by_key(Session::order);
        sessions
    }

    #[inline]
    pub(crate) fn ports(&self) -> &RefCell<ById<PortId, Port>> {
        &self.state.ports
    }

    #[inline]
    pub(crate) fn buses(&self) -> &RefCell<ById<BusId, Bus>> {
        &self.state.buses
    }

    #[inline]
    pub(crate) fn dcas(&self) -> &RefCell<ById<DcaId, Dca>> {
        &self.state.dcas
    }

    /// The recording tracks, in the order their lanes are drawn.
    #[inline]
    pub(crate) fn tracks(&self) -> &RefCell<ById<TrackId, Track>> {
        &self.state.tracks
    }

    #[inline]
    pub(crate) fn recordings(&self) -> &RefCell<HashMap<RecordingId, Recording>> {
        &self.state.recordings
    }

    /// Whether `recording_id` backs at least one snippet on some track --
    /// i.e. plays as a take -- rather than sitting only in the library.
    /// [`Self::report_recording_problem`]'s dedup is on message text, so a
    /// cross-client sync of a rebuild's outcome must word the identical
    /// failure the way *this* recording's own surface would: the tracks
    /// lane's wording if it is a take, the library row's otherwise. This is
    /// what tells the two apart.
    pub(crate) fn recording_is_a_take(&self, recording_id: RecordingId) -> bool {
        self.tracks().borrow().values().any(|track| {
            track.snippets.values().any(|snippet| {
                snippet
                    .parts
                    .iter()
                    .any(|part| part.recording_id == recording_id)
            })
        })
    }

    /// The last known reason each recording could not be played, rebuilt,
    /// checked, or repaired. Shared between the take player, the tracks lane
    /// and the library row, all of which write here on a failure and clear
    /// their entry on the next success, so a recording marks itself broken
    /// in only one place and a retry that hits the identical failure is a
    /// fact this map already holds rather than a fresh row for the log.
    #[inline]
    pub(crate) fn recording_problems(&self) -> &RefCell<HashMap<RecordingId, RecordingProblem>> {
        &self.state.recording_problems
    }

    /// **Record `message` as the reason a rebuild, check, repair, or play
    /// just failed for `recording_id`, and say whether it is new.** Every
    /// caller -- the tracks lane, the take player, the library row -- reports
    /// the same way through here rather than each keeping its own repeat
    /// check, so "the identical failure logs once" is one piece of code
    /// instead of one per action. Returns `true` the first time this exact
    /// message is seen for this recording, `false` on a retry that hit the
    /// same reason -- a caller logs only on `true`. Pair with
    /// [`Self::clear_recording_problem`] on that action's next success.
    ///
    /// Stands until that pairing clears it, no matter how many unrelated
    /// syncs of this recording land in between -- unlike
    /// [`Self::report_synced_recording_problem`], which a later sync is
    /// allowed to take back on its own.
    pub(crate) fn report_recording_problem(
        &self,
        recording_id: RecordingId,
        message: String,
    ) -> bool {
        self.set_recording_problem(recording_id, message, None)
    }

    /// **[`Self::report_recording_problem`] for an action the desk refused
    /// with `refusal`, which is no news when the recording last synced with
    /// that same problem.** The synced entry already says it in the Library
    /// row's words and is what offers the row its relink, so it is kept as it
    /// is and the refusal logs nothing: a take's rebuild refused because its
    /// file is gone is the same missing file the sync reported, worded as a
    /// take's by the lane. `None` is a refusal with no reason, which only
    /// ever dedups on its message.
    pub(crate) fn report_recording_refusal(
        &self,
        recording_id: RecordingId,
        refusal: Option<api::ActionRefusal>,
        message: String,
    ) -> bool {
        if refusal.is_some()
            && self
                .recording_problems()
                .borrow()
                .get(&recording_id)
                .is_some_and(|p| p.synced == refusal)
        {
            return false;
        }

        self.report_recording_problem(recording_id, message)
    }

    /// Clear whatever [`Self::report_recording_problem`] last recorded for
    /// `recording_id`, on that action's success.
    pub(crate) fn clear_recording_problem(&self, recording_id: RecordingId) {
        let cleared = self
            .recording_problems()
            .borrow_mut()
            .remove(&recording_id)
            .is_some();

        if cleared {
            self.recording_problems_changed();
        }
    }

    /// **Record `message` as what `RecordingUpdatedEvent::problem` said was
    /// wrong with `recording_id` as it last synced** -- checked cheaply and
    /// proactively, before anyone tries to play, rebuild, check, or repair
    /// it. Marked apart from [`Self::report_recording_problem`] so a later
    /// sync reporting none is only ever allowed to take back a problem
    /// reported this same way -- see [`Self::clear_synced_recording_problem`].
    pub(crate) fn report_synced_recording_problem(
        &self,
        recording_id: RecordingId,
        refusal: api::ActionRefusal,
        message: String,
    ) -> bool {
        self.set_recording_problem(recording_id, message, Some(refusal))
    }

    fn set_recording_problem(
        &self,
        recording_id: RecordingId,
        message: String,
        synced: Option<api::ActionRefusal>,
    ) -> bool {
        let mut problems = self.recording_problems().borrow_mut();
        let repeat = problems
            .get(&recording_id)
            .is_some_and(|p| p.message == message);
        problems.insert(recording_id, RecordingProblem { message, synced });
        drop(problems);
        self.recording_problems_changed();
        !repeat
    }

    /// **Clear a problem [`Self::report_synced_recording_problem`] recorded
    /// for `recording_id`, now that a fresh sync says there is none -- but
    /// only that kind.** A rebuild, check, repair, or play failure reported
    /// through [`Self::report_recording_problem`] stands until that very
    /// action is retried and succeeds; an unrelated sync of the same
    /// recording (a rename, say, or its folder changing) must not silently
    /// wipe a mark that is still true.
    pub(crate) fn clear_synced_recording_problem(&self, recording_id: RecordingId) {
        let mut problems = self.recording_problems().borrow_mut();

        if !problems
            .get(&recording_id)
            .is_some_and(|p| p.synced.is_some())
        {
            return;
        }

        problems.remove(&recording_id);
        drop(problems);
        self.recording_problems_changed();
    }

    /// What one take plays: its recording, and the stretch of it.
    pub(crate) fn recording_of(&self, snippet_id: SnippetId) -> Option<Recording> {
        let recording_id = self
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.recording_id()))?;

        self.recordings().borrow().get(&recording_id).cloned()
    }

    /// Give a recording another name, which renames its file on the desk.
    /// `on_answer` hears that it did, or why it would not.
    pub(crate) fn rename_recording(
        &self,
        recording_id: RecordingId,
        name: String,
        on_answer: Callback<Option<api::LibraryRefusal>>,
    ) {
        // A recording the client has never been pushed one -- an orphan, or
        // simply one the library found before any snippet named it -- has no
        // row here to compare against, so absence is never grounds to skip
        // the request: only an already-matching row is.
        let unchanged = self
            .recordings()
            .borrow()
            .get(&recording_id)
            .is_some_and(|r| r.name == name);

        if unchanged {
            return;
        }

        let previous = self
            .recordings()
            .borrow()
            .get(&recording_id)
            .map(|r| r.name.clone());

        if let Some(r) = self.recordings().borrow_mut().get_mut(&recording_id) {
            r.name = name.clone();
        }

        self.send_recording_config(
            recording_id,
            api::ConfigField::Name,
            name,
            previous,
            on_answer,
        );
    }

    /// File a recording under a library folder, or empty to take it out of
    /// one, which moves its file on the desk. `on_answer` hears that it did,
    /// or why it would not.
    pub(crate) fn set_recording_folder(
        &self,
        recording_id: RecordingId,
        folder: String,
        on_answer: Callback<Option<api::LibraryRefusal>>,
    ) {
        // See rename_recording: absence here means the client just never had
        // this recording pushed to it, not that the request is a no-op.
        let unchanged = self
            .recordings()
            .borrow()
            .get(&recording_id)
            .is_some_and(|r| r.folder == folder);

        if unchanged {
            return;
        }

        let previous = self
            .recordings()
            .borrow()
            .get(&recording_id)
            .map(|r| r.folder.clone());

        if let Some(r) = self.recordings().borrow_mut().get_mut(&recording_id) {
            r.folder = folder.clone();
        }

        self.send_recording_config(
            recording_id,
            api::ConfigField::Folder,
            folder,
            previous,
            on_answer,
        );
    }

    /// Make a folder in the takes folder, answering why not when it was not.
    pub(crate) fn create_library_folder(
        &self,
        folder: String,
        done: Callback<Option<api::LibraryRefusal>>,
    ) {
        self.library_folder_request(api::CreateLibraryFolderRequest { folder }, done);
    }

    /// Give a folder another name where it is.
    pub(crate) fn rename_library_folder(
        &self,
        folder: String,
        name: String,
        done: Callback<Option<api::LibraryRefusal>>,
    ) {
        self.library_folder_request(api::RenameLibraryFolderRequest { folder, name }, done);
    }

    /// Remove a folder, moving what it holds up a level.
    pub(crate) fn remove_library_folder(
        &self,
        folder: String,
        done: Callback<Option<api::LibraryRefusal>>,
    ) {
        self.library_folder_request(api::RemoveLibraryFolderRequest { folder }, done);
    }

    fn library_folder_request<T>(&self, body: T, done: Callback<Option<api::LibraryRefusal>>)
    where
        T: musli_web::api::Request + 'static,
    {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(body)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        match result
                            .and_then(|packet| packet.decode::<api::LibraryFolderResponse>())
                        {
                            Ok(response) => done.emit(response.refusal),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::UpdatingLibrary, error));
                                done.emit(Some(api::LibraryRefusal::Failed));
                            }
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Send an optimistic library edit and restore its old value when the
    /// server rejects it, while leaving a concurrent server update untouched.
    fn send_recording_config(
        &self,
        recording_id: RecordingId,
        field: api::ConfigField,
        value: String,
        previous: Option<String>,
        on_answer: Callback<Option<api::LibraryRefusal>>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let optimistic = value.clone();
            let message = match field {
                api::ConfigField::Name => Message::RenamingRecording,
                api::ConfigField::Folder => Message::MovingRecording,
                _ => Message::UpdatingLibrary,
            };
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SetRecordingConfigRequest {
                    recording_id,
                    key: field.key(),
                    value: api::Value::from(value),
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else { return };
                        state.requests.borrow_mut().remove(&key);
                        let rollback = || {
                            Self::rollback_recording_config(
                                &mut state.recordings.borrow_mut(),
                                recording_id,
                                field,
                                &optimistic,
                                previous.as_deref(),
                            )
                        };
                        match result
                            .and_then(|packet| packet.decode::<api::SetRecordingConfigResponse>())
                        {
                            Ok(response) if response.changed => on_answer.emit(None),
                            Ok(response) => {
                                rollback();
                                match response.library {
                                    Some(refusal) => on_answer.emit(Some(refusal)),
                                    None => state
                                        .errors
                                        .emit(Error::new(message, "The desk refused this change")),
                                }
                            }
                            Err(error) => {
                                rollback();
                                state.errors.emit(Error::new(message, error));
                            }
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// Undo one optimistic library edit only while its value is still the
    /// value sent by this request; a newer server update must win.
    fn rollback_recording_config(
        recordings: &mut HashMap<RecordingId, Recording>,
        recording_id: RecordingId,
        field: api::ConfigField,
        optimistic: &str,
        previous: Option<&str>,
    ) -> bool {
        let Some(recording) = recordings.get_mut(&recording_id) else {
            return false;
        };
        let current = match field {
            api::ConfigField::Name => &recording.name,
            api::ConfigField::Folder => &recording.folder,
            _ => return false,
        };
        if current != optimistic {
            return false;
        }
        let old = previous.unwrap_or_default().to_owned();
        if field == api::ConfigField::Name {
            recording.name = old;
        } else {
            recording.folder = old;
        }
        true
    }

    /// Ask for every recording the desk holds, whether or not a live take
    /// still plays it.
    pub(crate) fn library_recordings(
        &self,
        on_recordings: Callback<Option<api::LibraryRecordingsResponse>>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::LibraryRecordingsRequest)
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result
                            .and_then(|packet| packet.decode::<api::LibraryRecordingsResponse>())
                        {
                            Ok(response) => on_recordings.emit(Some(response)),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::ReadingLibrary, error));
                                on_recordings.emit(None);
                            }
                        }
                    },
                ))
                .send();

            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    pub(crate) fn recording_history(
        &self,
        recording_id: api::RecordingId,
        on_history: Callback<Option<api::RecordingHistoryResponse>>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));
            let weak = Rc::downgrade(state);
            let request = state
                .channel
                .borrow()
                .request()
                .body(api::RecordingHistoryRequest { recording_id })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        state.requests.borrow_mut().remove(&key);
                        match result
                            .and_then(|packet| packet.decode::<api::RecordingHistoryResponse>())
                        {
                            Ok(response) => on_history.emit(Some(response)),
                            Err(error) => {
                                state
                                    .errors
                                    .emit(Error::new(Message::ReadingLibrary, error));
                                on_history.emit(None);
                            }
                        }
                    },
                ))
                .send();
            if request.is_pending() {
                state.requests.borrow_mut().insert(key, request);
            }
        });
    }

    /// The playhead, and where takes are written.
    #[inline]
    pub(crate) fn transport(&self) -> &RefCell<GlobalTransport> {
        &self.state.transport
    }

    /// Which track a take is on.
    pub(crate) fn track_of(&self, snippet_id: SnippetId) -> Option<TrackId> {
        self.state
            .tracks
            .borrow()
            .values()
            .find(|t| t.snippets.contains_key(&snippet_id))
            .map(|t| t.id)
    }

    /// Where a take currently sits on the transport.
    pub(crate) fn snippet_at(&self, snippet_id: SnippetId) -> Option<u64> {
        self.state
            .tracks
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.at))
    }

    /// Where a take sits and how long it is.
    pub(crate) fn snippet_span(&self, snippet_id: SnippetId) -> Option<(u64, u64)> {
        self.state
            .tracks
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| (s.at, s.len())))
    }

    #[inline]
    pub(crate) fn timings(&self) -> &RefCell<GlobalTimings> {
        &self.state.timings
    }

    /// What each device the backend has open is doing. Rides the timings topic:
    /// it is the same reading broken down by device, and it arrives on the same
    /// tick.
    #[inline]
    pub(crate) fn device_health(&self) -> &RefCell<Vec<api::DeviceHealth>> {
        &self.state.device_health
    }

    /// The windows the server is keeping, oldest first.
    pub(crate) fn timings_history(&self) -> &RefCell<VecDeque<api::TimingSample>> {
        &self.state.timings_history
    }

    /// Which window the oldest one held is, in the server's numbering.
    pub(crate) fn timings_first(&self) -> u64 {
        self.state.timings_first.get()
    }

    /// Take the whole history the server handed over on connect.
    pub(crate) fn set_timings_history(&self, first: u64, samples: Vec<api::TimingSample>) {
        self.state.timings_first.set(first);
        *self.state.timings_history.borrow_mut() = samples.into();
        self.timings_changed();
    }

    /// Append the windows published since the last of these, dropping the oldest
    /// once the client is holding as many as the server does.
    pub(crate) fn push_timings(&self, first: u64, samples: Vec<api::TimingSample>) {
        let mut history = self.state.timings_history.borrow_mut();

        if first != self.state.timings_first.get() + history.len() as u64 {
            self.state.timings_first.set(first);
            history.clear();
        }

        history.extend(samples);

        let over = history.len().saturating_sub(TIMINGS_HISTORY);
        history.drain(..over);

        self.state
            .timings_first
            .set(self.state.timings_first.get() + over as u64);
    }

    #[inline]
    pub(crate) fn clock(&self) -> &RefCell<GlobalClock> {
        &self.state.clock
    }

    /// Every port's latency, as the desk last reported it. Changes are told
    /// through [`Global::on_clock`], since what they read as depends on it.
    #[inline]
    pub(crate) fn latency(&self) -> &RefCell<api::LatencyEvent> {
        &self.state.latency
    }

    /// One port's latency, as the desk last reported it.
    pub(crate) fn port_latency(&self, port_id: PortId) -> Option<api::PortLatency> {
        self.state
            .latency
            .borrow()
            .ports
            .iter()
            .find(|latency| latency.port_id == port_id)
            .cloned()
    }

    /// The latency settings: which devices are enabled and which are selected
    /// for compensation.
    pub(crate) fn latency_config(&self) -> api::LatencyConfig {
        self.state
            .configs
            .borrow()
            .get(&api::LatencyConfig::KEY)
            .and_then(api::LatencyConfig::decode)
            .unwrap_or_default()
    }

    /// Change the latency settings. Every view of a latency device changes
    /// it through here, so they all read and write the one state.
    pub(crate) fn update_latency_config(&self, update: impl FnOnce(&mut api::LatencyConfig)) {
        let mut config = self.latency_config();
        update(&mut config);

        if let Some(value) = config.encode() {
            self.set_config(api::LatencyConfig::KEY, value, api::LatencyConfig::SCOPE);
        }
    }

    /// The controls pinned to the system tray. Changes are told through
    /// [`Global::on_config`].
    pub(crate) fn systray_config(&self) -> api::SystrayConfig {
        self.state
            .configs
            .borrow()
            .get(&api::SystrayConfig::KEY)
            .and_then(api::SystrayConfig::decode)
            .unwrap_or_default()
    }

    /// Change which controls are pinned to the system tray, writing only where
    /// the change did something.
    pub(crate) fn update_systray_config(
        &self,
        update: impl FnOnce(&mut api::SystrayConfig) -> bool,
    ) {
        let mut config = self.systray_config();

        if !update(&mut config) {
            return;
        }

        if let Some(value) = config.encode() {
            self.set_config(api::SystrayConfig::KEY, value, api::SystrayConfig::SCOPE);
        }
    }

    /// Every device the desk's outputs are linked to, with its state. Changes
    /// are told through [`Global::on_clock`] and [`Global::on_config`].
    pub(crate) fn latency_devices(&self) -> Vec<api::LatencySwitch> {
        self.latency_config()
            .devices(&self.state.latency.borrow().ports)
    }

    #[inline]
    pub(crate) fn autostart(&self) -> &RefCell<GlobalAutostart> {
        &self.state.autostart
    }

    /// Whether saving configuration to disk is currently failing, and
    /// roughly why, as it last said.
    #[inline]
    pub(crate) fn persist_problem(&self) -> &RefCell<Option<api::PersistProblem>> {
        &self.state.persist_problem
    }

    #[inline]
    pub(crate) fn server(&self) -> &RefCell<GlobalServer> {
        &self.state.server
    }

    #[inline]
    pub(crate) fn graph_links(&self) -> &RefCell<BTreeMap<GraphLinkId, GraphLink>> {
        &self.state.graph_links
    }

    #[inline]
    pub(crate) fn graph_nodes(&self) -> &RefCell<BTreeMap<GlobalId, api::GraphNode>> {
        &self.state.graph_nodes
    }

    #[inline]
    pub(crate) fn graph_ports(&self) -> &RefCell<BTreeMap<GlobalId, api::GraphPort>> {
        &self.state.graph_ports
    }

    /// The links onto livemix's ports that livemix did not make, by the cell
    /// each of them stands in.
    #[inline]
    pub(crate) fn foreign_links(&self) -> &RefCell<HashMap<(PortId, u32, GlobalId), GlobalId>> {
        &self.state.foreign_links
    }

    #[inline]
    pub(crate) fn plugins(&self) -> &RefCell<Plugins> {
        &self.state.plugins
    }
}

/// The model never changes identity, so handing it down as context never
/// re-renders anything. What a component reacts to is a [`Listener`] on the part
/// of it that component actually reads: the whole point of there being no
/// version to compare.
impl PartialEq<Global> for Global {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.state, &other.state)
    }
}

#[cfg(test)]
mod tests {
    use api::{
        BusId, Channel, ConfigField, ControllerId, DcaId, Direction, Insertion, Kind, Polarity,
        PortId, RecordingId, Signal, Style,
    };
    use std::{cell::RefCell, rc::Rc};
    use yew::Callback;

    use super::{
        BTreeSet, Bus, Dca, Entry, Fader, Global, HashMap, Peaks, Port, Recording,
        StripLayoutConfig, autostart_message, classify_reveal_response, classify_session_response,
        classify_track_response, restart_message, restart_outcome, shown_insertion,
        unresolved_playback,
    };
    use crate::error::ErrorSink;
    use crate::error::Message;

    /// **A reset sends the sentinel but never shows it.** The picker that
    /// sends it also displays what it sent, and the sentinel draws as a tap
    /// short of the chain -- so the value already on screen is kept until the
    /// server says what the sentinel resolved to. A reset of a point already
    /// at its default changes nothing and is answered with no event, so a
    /// mirror that took the sentinel would be left showing it.
    #[test]
    fn a_reset_insertion_is_sent_but_never_shown() {
        assert_eq!(
            shown_insertion(Insertion::Unknown, Insertion::PreFader),
            Insertion::PreFader,
            "the sentinel leaves the picker on what it already shows"
        );
        assert_eq!(
            shown_insertion(Insertion::PostFader, Insertion::PreFader),
            Insertion::PostFader,
            "while a chosen point is shown at once, as it always was"
        );

        let sentinel = api::Value::i64(Insertion::Unknown.to_stored());
        let chosen = api::Value::i64(Insertion::PreFader.to_stored());

        assert!(unresolved_playback(
            &ConfigField::PlaybackInsertion.key(),
            &sentinel
        ));
        assert!(!unresolved_playback(
            &ConfigField::PlaybackInsertion.key(),
            &chosen
        ));
        assert!(
            !unresolved_playback(&ConfigField::Height.key(), &sentinel),
            "and the sentinel is only a tap: nothing else stored as zero is held back"
        );
    }

    #[test]
    fn reveal_response_classification_maps_every_cause() {
        let ok = api::RevealResponse {
            revealed: true,
            refusal: None,
        };
        assert!(matches!(
            classify_reveal_response::<()>(Ok(ok)),
            super::RevealClassification::Success
        ));
        for (refusal, expected) in [
            (
                api::RevealRefusal::MissingRecording,
                Message::RevealMissingRecording,
            ),
            (
                api::RevealRefusal::MissingDirectory,
                Message::RevealMissingDirectory,
            ),
            (
                api::RevealRefusal::LaunchFailed,
                Message::RevealLaunchFailed,
            ),
        ] {
            let classified = classify_reveal_response::<()>(Ok(api::RevealResponse {
                revealed: false,
                refusal: Some(refusal),
            }));
            assert!(
                matches!(classified, super::RevealClassification::Refused(message) if message == expected)
            );
        }
        assert!(matches!(
            classify_reveal_response::<()>(Err(())),
            super::RevealClassification::Transport(())
        ));
    }

    #[test]
    fn track_response_classification_covers_transport_refusal_partial_and_success() {
        let message = Message::JoiningTakes;
        let success = classify_track_response(
            Ok::<_, ()>(api::TrackActionResponse {
                applied: true,
                refusal: None,
            }),
            |response| response.applied,
            message,
        );
        assert!(success.is_ok());
        let refusal = classify_track_response(
            Ok::<_, ()>(api::TrackActionResponse {
                applied: false,
                refusal: Some(api::TrackActionRefusal::Recording),
            }),
            |response| response.applied,
            message,
        );
        assert!(matches!(refusal, Err(Message::JoiningTakes)));
        let partial = classify_track_response(
            Ok::<_, ()>(api::TrackBatchResponse {
                applied: 1,
                refused: 1,
                refusals: vec![api::TrackActionRefusal::DifferentTrack],
            }),
            |response| response.applied > 0 && response.refused == 0,
            message,
        );
        assert!(matches!(partial, Err(Message::JoiningTakes)));
        let transport =
            classify_track_response::<api::TrackActionResponse, _>(Err(()), |_| true, message);
        assert!(matches!(transport, Err(Message::JoiningTakes)));
    }

    #[test]
    fn autostart_refusals_map_to_actionable_messages() {
        let cases = [
            (
                api::AutostartRefusal::Unsupported,
                Message::AutostartUnsupported,
            ),
            (
                api::AutostartRefusal::ResolvingExecutable,
                Message::AutostartResolvingExecutable,
            ),
            (
                api::AutostartRefusal::CreatingDirectory,
                Message::AutostartCreatingDirectory,
            ),
            (
                api::AutostartRefusal::WritingEntry,
                Message::AutostartWritingEntry,
            ),
            (
                api::AutostartRefusal::RemovingEntry,
                Message::AutostartRemovingEntry,
            ),
            (api::AutostartRefusal::Failed, Message::AutostartFailed),
        ];
        for (refusal, message) in cases {
            assert_eq!(autostart_message(refusal), message);
        }
        assert_eq!(restart_message(None), None);
        assert_eq!(
            restart_message(Some(api::RestartRefusal::LaunchFailed)),
            Some(Message::Restarting)
        );
        assert_eq!(
            restart_outcome::<()>(Ok(api::RestartResponse { refusal: None })),
            Ok(None)
        );
        assert_eq!(
            restart_outcome::<()>(Ok(api::RestartResponse {
                refusal: Some(api::RestartRefusal::LaunchFailed)
            })),
            Ok(Some(Message::Restarting))
        );
        assert_eq!(restart_outcome::<&str>(Err("transport")), Err("transport"));
    }

    #[test]
    fn session_response_classification_distinguishes_success_refusal_and_decode_failure() {
        let success =
            classify_session_response(Ok::<u8, ()>(7u8), |_| None, Message::JoiningSession);
        assert_eq!(success, Ok(7));

        let refusal = classify_session_response(
            Ok::<u8, ()>(7u8),
            |_| Some(api::SessionRefusal::Missing),
            Message::JoiningSession,
        );
        assert_eq!(refusal, Err(Message::JoiningSession));

        let decode_failure: Result<u8, ()> = Err(());
        assert_eq!(
            classify_session_response(decode_failure, |_| None, Message::JoiningSession),
            Err(Message::JoiningSession)
        );
    }

    /// **A summary only ever grows where the audio it holds leaves off.**
    #[test]
    fn a_summary_grows_only_where_its_own_audio_ends() {
        let mut peaks = Peaks::default();

        assert!(!peaks.absorb(0, 64, 1, 640, &[-0.5, -0.5], &[0.5, 0.5]));
        assert_eq!(peaks.len(), 2);
        assert_eq!(peaks.origin, 640);

        assert!(peaks.absorb(2, 64, 1, 640 + 128, &[-0.5], &[0.5]));
        assert_eq!(peaks.len(), 3);
        assert_eq!(peaks.origin, 640, "still placed where it started");

        assert!(!peaks.absorb(3, 64, 1, 9_999, &[-0.25], &[0.25]));
        assert_eq!(peaks.len(), 1);
        assert_eq!(peaks.origin, 9_999);
    }

    #[test]
    fn a_decimated_live_tail_keeps_data_through_an_empty_continuation() {
        let mut peaks = Peaks::default();
        peaks.absorb(0, 64, 2, 0, &[-0.1; 16], &[0.1; 16]);

        // The handler's fine from=5, to=7 request after 64 -> 128 decimation.
        let response = api::SnippetPeaksResponse {
            first: 2,
            origin: 256,
            bucket: 128,
            channels: 2,
            min: vec![-0.5, -0.6, -0.7, -0.8],
            max: vec![0.5, 0.6, 0.7, 0.8],
            answered: true,
        };
        assert!(!peaks.absorb(
            response.first as usize,
            response.bucket,
            response.channels,
            response.origin,
            &response.min,
            &response.max,
        ));
        assert!(!peaks.is_empty());
        assert_eq!(
            (peaks.first, peaks.origin, peaks.bucket, peaks.len()),
            (2, 256, 128, 2)
        );
        assert_eq!(peaks.min, response.min);
        assert_eq!(peaks.max, response.max);

        let held = peaks.clone();
        assert!(peaks.absorb(4, 128, 2, 512, &[], &[]));
        assert_eq!(
            peaks, held,
            "no completed next bucket must leave the cache intact"
        );
    }

    fn global() -> Global {
        Global::new(ErrorSink::new(yew::Callback::noop()))
    }

    /// **A link keeps the place it was first heard of in, whatever its id.**
    /// Ids are random, so a rule added after another can carry the smaller
    /// one; drawn by id it would jump above the rule typed a moment before.
    #[test]
    fn a_link_keeps_the_order_it_was_first_heard_of_in() {
        use api::{GraphLinkId, Rule};

        let global = global();

        let link = |rule: Rule| super::GraphLink {
            port: PortId::new(1),
            target: api::LinkTarget::Port { channel: 0 },
            direction: api::Direction::Input,
            rule,
            enabled: true,
            failed: false,
            links_itself: false,
            seen: 0,
        };

        global.put_graph_link(GraphLinkId::new(9), link(Rule::never()));
        global.put_graph_link(GraphLinkId::new(2), link(Rule::never()));
        global.put_graph_link(GraphLinkId::new(9), link(Rule::always()));

        let links = global.graph_links().borrow();
        let seen = |id| links.get(&GraphLinkId::new(id)).map(|gl| gl.seen);

        assert_eq!(seen(9), Some(0), "the first link heard of, updated since");
        assert_eq!(seen(2), Some(1), "the link heard of second");
    }

    #[test]
    fn successful_remove_and_restore_replies_publish_flags_without_borrowing_during_notifications()
    {
        let global = global();
        let id = RecordingId::new(1);
        global.recordings().borrow_mut().insert(
            id,
            Recording {
                id,
                file: "take.wav".into(),
                rate: 48_000,
                signal: Signal::Audio,
                channels: 1,
                format: api::SampleFormat::Float32,
                frames: 1,
                revision: 0,
                started: 0,
                name: "new".into(),
                folder: String::new(),
                removed: false,
            },
        );
        let seen = Rc::new(RefCell::new(Vec::new()));
        let listener = {
            let seen = seen.clone();
            let global = global.clone();
            global.clone().on_tracks(Callback::from(move |_| {
                seen.borrow_mut()
                    .push(global.recordings().borrow()[&id].removed);
            }))
        };
        for refusal in [
            api::ActionRefusal::Busy,
            api::ActionRefusal::Missing,
            api::ActionRefusal::Failed,
        ] {
            global.state.removed_reply(
                id,
                &api::RemoveRecordingResponse {
                    removed: false,
                    refusal: Some(refusal),
                },
            );
        }
        global
            .state
            .removed_reply(id, &api::RemoveRecordingResponse::default());
        assert!(!global.recordings().borrow()[&id].removed);
        assert!(seen.borrow().is_empty());
        let removed = api::RemoveRecordingResponse {
            removed: true,
            refusal: None,
        };
        global.state.removed_reply(id, &removed);
        global.state.removed_reply(id, &removed);
        assert!(global.recordings().borrow()[&id].removed);
        for refusal in [
            api::ActionRefusal::Busy,
            api::ActionRefusal::Missing,
            api::ActionRefusal::Failed,
        ] {
            global.state.restored_reply(
                "take.wav",
                &api::RetiredTakeResponse {
                    refusal: Some(refusal),
                },
            );
        }
        global
            .state
            .restored_reply("other.wav", &api::RetiredTakeResponse { refusal: None });
        assert!(global.recordings().borrow()[&id].removed);
        global
            .state
            .restored_reply("take.wav", &api::RetiredTakeResponse { refusal: None });
        assert!(!global.recordings().borrow()[&id].removed);
        assert_eq!(*seen.borrow(), [true, false]);
        drop(listener);
    }

    #[test]
    fn recording_config_rollback_ignores_a_stale_server_answer() {
        let id = RecordingId::new(1);
        let mut recordings = HashMap::new();
        recordings.insert(
            id,
            Recording {
                id,
                file: "take.wav".into(),
                rate: 48_000,
                signal: Signal::Audio,
                channels: 1,
                format: api::SampleFormat::Float32,
                frames: 1,
                revision: 0,
                started: 0,
                name: "new".into(),
                folder: String::new(),
                removed: false,
            },
        );

        assert!(!Global::rollback_recording_config(
            &mut recordings,
            id,
            ConfigField::Name,
            "old",
            Some("before"),
        ));
        assert_eq!(recordings[&id].name, "new");
        assert!(Global::rollback_recording_config(
            &mut recordings,
            id,
            ConfigField::Name,
            "new",
            Some("before"),
        ));
        assert_eq!(recordings[&id].name, "before");
    }

    /// **The model says whether it has been filled in, and says no again the
    /// moment it is emptied.**
    ///
    /// Both halves have to be in before an empty table means the desk has
    /// nothing rather than that it has not spoken; a browser that has joined a
    /// session but not heard the desk out knows as little as one that has just
    /// connected. The two ways the answer goes back are what this is for: a
    /// dropped connection, after which every table is cleared and replayed,
    /// and a session change, which replays the session's half - both of which
    /// leave a reader looking at an empty model that is about to fill.
    #[test]
    fn the_model_says_when_it_has_been_filled_in_and_when_it_is_emptied_again() {
        let global = global();

        assert!(!global.stated(), "a fresh model has been told nothing");

        global.set_desk_stated(true);
        assert!(!global.stated(), "the session's half is still out");

        global.set_session_stated(true);
        assert!(global.stated());

        global.set_session_stated(false);
        assert!(!global.stated(), "a session change replays the session");

        global.set_session_stated(true);
        assert!(global.stated());

        global.set_desk_stated(false);
        global.set_session_stated(false);
        assert!(!global.stated(), "a dropped connection replays both");

        global.set_desk_stated(true);
        global.set_session_stated(true);
        assert!(global.stated());
    }

    fn port(global: &Global, id: PortId, solo: bool) {
        let mut ports = global.ports().borrow_mut();

        let port = match ports.entry(id) {
            Entry::Occupied(occupied) => occupied.into_mut(),
            Entry::Vacant(vacant) => vacant.insert(Port {
                direction: Direction::Input,
                id,
                order: 0,
                name: String::new(),
                channel: Channel::default(),
                kind: Kind::Mono,
                midi_enabled: false,
                carries: api::Carries::of(Signal::Audio),
                style: Style::default(),
                controllers: Vec::new(),
                analyze: false,
                meter: Insertion::PostFaderEffects,
                trim: 1.0,
                output_gain: 1.0,
                output_delay: 0,
                report_latency: None,
                auto_output_delay: false,
                polarity: Polarity::default(),
                balance: 0.0,
                monitor: false,
                connected: true,
                disconnectable: false,
                record: false,
                desktop: false,
                device: false,
                app_hold: api::AppHold::Suggest,
                width: api::STRIP_UNITS,
                layout: None,
                fader: Fader::default(),
                outputs: HashMap::new(),
            }),
        };

        port.fader = Fader {
            gain: 1.0,
            mute: false,
            solo,
        };
    }

    #[test]
    fn a_dormant_midi_rule_keeps_its_label_at_every_audio_width() {
        let global = global();
        let id = PortId::new(1);
        port(&global, id, false);
        let mut ports = global.ports().borrow_mut();
        let port = ports.get_mut(&id).unwrap();
        port.name = "Keys".into();

        for kind in [Kind::Stereo, Kind::Mono, Kind::None, Kind::Unknown] {
            port.kind = kind;
            let suffix = kind.channels();
            port.midi_enabled = false;
            assert_eq!(port.endpoint_count(), suffix);
            assert_eq!(port.absent_channel_label(suffix), "Keys MIDI");
            assert_eq!(port.absent_channel_label(suffix + 1), "Keys R");
            port.midi_enabled = true;
            assert_eq!(port.channel_label(suffix), "Keys MIDI");
            assert_eq!(port.absent_channel_label(suffix), "Keys MIDI");
        }

        port.kind = Kind::Stereo;
        assert_eq!(port.channel_label(0), "Keys L");
        assert_eq!(port.channel_label(1), "Keys R");
        port.kind = Kind::Mono;
        assert_eq!(port.channel_label(0), "Keys");
    }

    /// **The lamp is lit by a switch anywhere.**
    #[test]
    fn anything_soloed_lights_the_lamp() {
        let global = global();
        assert!(!global.soloed(), "nothing yet");

        port(&global, PortId::new(1), false);
        assert!(!global.soloed(), "a strip that is not soloed is not one");

        port(&global, PortId::new(2), true);
        assert!(global.soloed(), "a port");

        port(&global, PortId::new(2), false);
        assert!(!global.soloed(), "and out again");

        {
            let id = DcaId::new(1);
            let mut dcas = global.dcas().borrow_mut();

            let dca = match dcas.entry(id) {
                Entry::Occupied(occupied) => occupied.into_mut(),
                Entry::Vacant(vacant) => vacant.insert(Dca {
                    id,
                    order: 0,
                    name: String::new(),
                    style: Default::default(),
                    targets: Default::default(),
                    fader: Fader::default(),
                    desktop: false,
                    width: api::STRIP_UNITS,
                    layout: None,
                }),
            };

            dca.fader.solo = true;
        }

        assert!(global.soloed(), "a DCA, which is a fader like any other");
    }

    /// Clearing takes everything out, and leaves the rest of each fader where it
    /// was — solo is one switch on a fader, not a mode the fader is in.
    #[test]
    fn clearing_takes_everything_out_of_solo() {
        let global = global();

        port(&global, PortId::new(1), true);
        port(&global, PortId::new(2), true);
        port(&global, PortId::new(3), false);

        {
            let mut ports = global.ports().borrow_mut();

            if let Entry::Occupied(occupied) = ports.entry(PortId::new(1)) {
                let fader = &mut occupied.into_mut().fader;
                fader.gain = 0.25;
                fader.mute = true;
            }
        }

        global.clear_solos();

        assert!(!global.soloed(), "nothing left in solo");

        let ports = global.ports().borrow();
        let first = ports.get(&PortId::new(1)).unwrap();

        assert_eq!(first.fader.gain, 0.25, "the fader did not move");
        assert!(first.fader.mute, "and neither did its mute");
    }

    /// **The settings window's reset answers every channel, not a count of
    /// them.**
    #[test]
    fn clearing_polarity_restores_every_channel() {
        let global = global();

        for kind in [Kind::Mono, Kind::Stereo] {
            let id = PortId::new((kind.channels() as u32 + 10).into());
            port(&global, id, false);

            {
                let mut ports = global.ports().borrow_mut();
                let port = ports.get_mut(&id).unwrap();
                port.kind = kind;
                port.polarity = Polarity::from_bits(u32::MAX);
            }

            global.clear_port_polarity(id);

            let ports = global.ports().borrow();
            let port = ports.get(&id).unwrap();

            assert!(
                port.polarity.is_flat(),
                "{kind:?}: a reset leaves no channel inverted"
            );

            for channel in 0..kind.channels() {
                assert!(
                    !port.polarity.inverted(channel),
                    "{kind:?}: channel {channel} answers to the reset"
                );
            }
        }
    }

    /// **A reset with nothing inverted is one request, and no change said.**
    #[test]
    fn clearing_an_already_flat_port_is_not_a_change() {
        let global = global();
        let id = PortId::new(1);
        port(&global, id, false);

        global.clear_port_polarity(id);

        let ports = global.ports().borrow();
        let port = ports.get(&id).unwrap();

        assert!(port.polarity.is_flat());
    }

    /// A port on one side of the desk, standing at a place in that side's run.
    fn placed_port(global: &Global, id: PortId, direction: Direction, order: u32) {
        port(global, id, false);

        let mut ports = global.ports().borrow_mut();

        if let Some(port) = ports.get_mut(&id) {
            port.direction = direction;
            port.order = order;
        }

        ports.sort();
    }

    /// A bus standing at a place in the one run every bus is ordered within.
    fn placed_bus(global: &Global, id: BusId, order: u32) {
        let mut buses = global.buses().borrow_mut();

        if let Entry::Vacant(vacant) = buses.entry(id) {
            vacant.insert(Bus {
                id,
                order,
                name: String::new(),
                style: Style::default(),
                kind: Kind::Stereo,
                midi_enabled: false,
                carries: api::Carries::of(Signal::Audio),
                analyze: false,
                meter: Insertion::PostFaderEffects,
                balance: 0.0,
                fader: Fader::default(),
                record: false,
                desktop: false,
                width: api::STRIP_UNITS,
                layout: None,
                inputs: HashMap::new(),
                outputs: HashMap::new(),
            });
        }

        buses.sort();
    }

    /// A DCA standing at a place in the one run every DCA is ordered within.
    fn placed_dca(global: &Global, id: DcaId, order: u32) {
        let mut dcas = global.dcas().borrow_mut();

        if let Entry::Vacant(vacant) = dcas.entry(id) {
            vacant.insert(Dca {
                id,
                order,
                name: String::new(),
                style: Style::default(),
                targets: BTreeSet::new(),
                fader: Fader::default(),
                desktop: false,
                width: api::STRIP_UNITS,
                layout: None,
            });
        }

        dcas.sort();
    }

    /// Where one port stands now.
    fn port_order(global: &Global, id: PortId) -> u32 {
        global.ports().borrow().get(&id).unwrap().order
    }

    /// The same for a bus.
    fn bus_order(global: &Global, id: BusId) -> u32 {
        global.buses().borrow().get(&id).unwrap().order
    }

    /// The same for a DCA.
    fn dca_order(global: &Global, id: DcaId) -> u32 {
        global.dcas().borrow().get(&id).unwrap().order
    }

    /// **A stored `ord` names a place, and everything stepped over is
    /// renumbered.** The desk only moves a strip by a distance, so a raw row
    /// giving an order has to be read as one and sent as the other — and the
    /// run it counts within is one side of the graph, so the other side does
    /// not move.
    #[test]
    fn a_stored_ord_puts_a_port_where_it_names() {
        let global = global();

        for (order, id) in [1u64, 2, 3].into_iter().enumerate() {
            placed_port(&global, PortId::new(id), Direction::Input, order as u32);
        }

        placed_port(&global, PortId::new(4), Direction::Output, 0);

        global.set_port_order(PortId::new(1), 2);

        assert_eq!(port_order(&global, PortId::new(1)), 2);
        assert_eq!(port_order(&global, PortId::new(2)), 0);
        assert_eq!(port_order(&global, PortId::new(3)), 1);
        assert_eq!(
            port_order(&global, PortId::new(4)),
            0,
            "the other side of the graph is a run of its own"
        );

        global.set_port_order(PortId::new(1), 99);
        assert_eq!(port_order(&global, PortId::new(1)), 2, "as far as it goes");

        global.set_port_order(PortId::new(1), -4);
        assert_eq!(port_order(&global, PortId::new(1)), 0, "and back again");
    }

    /// **A controller's port is not a place the order counts.** The mixer
    /// leaves those out of the run it draws, so a strip's own stored order is
    /// not where it stands in that run — and a row read as though it were
    /// lands the strip somewhere other than where it says.
    #[test]
    fn a_stored_ord_counts_past_a_controllers_port() {
        let global = global();

        for (order, id) in [1u64, 2, 3].into_iter().enumerate() {
            placed_port(&global, PortId::new(id), Direction::Input, order as u32);
        }

        {
            let mut ports = global.ports().borrow_mut();
            let owned = ports.get_mut(&PortId::new(1)).unwrap();
            owned.controllers = vec![ControllerId::new(1)];
        }

        global.set_port_order(PortId::new(2), 1);

        assert_eq!(port_order(&global, PortId::new(2)), 1);
        assert_eq!(port_order(&global, PortId::new(3)), 0);
        assert_eq!(
            port_order(&global, PortId::new(1)),
            0,
            "a port the run leaves out is left where it stands"
        );
    }

    /// A bus is ordered against every other bus, and reads its stored `ord`
    /// the same way a port does.
    #[test]
    fn a_stored_ord_puts_a_bus_where_it_names() {
        let global = global();

        for (order, id) in [1u64, 2, 3].into_iter().enumerate() {
            placed_bus(&global, BusId::new(id), order as u32);
        }

        global.set_bus_order(BusId::new(3), 0);

        assert_eq!(bus_order(&global, BusId::new(3)), 0);
        assert_eq!(bus_order(&global, BusId::new(1)), 1);
        assert_eq!(bus_order(&global, BusId::new(2)), 2);
    }

    /// **Every keyed row a raw window offers on a port lands in this model
    /// too.** The window writes through the same mutator the config dialog
    /// does, so a field the desk stores and this side ignores is a strip that
    /// disagrees with its own stored row until the page is thrown away.
    #[test]
    fn a_ports_keyed_rows_land_where_the_strip_reads_them() {
        let global = global();
        let id = PortId::new(1);
        port(&global, id, false);

        let mut ports = global.ports().borrow_mut();
        let port = ports.get_mut(&id).unwrap();

        let width = api::Value::i64(4);
        assert!(port.set_config(ConfigField::Width.key(), &width));
        assert_eq!(port.width, 4);

        let controller = ControllerId::new(0x1f);
        let named = api::value_of(&vec![controller.to_string()]).unwrap();

        assert!(port.set_config(ConfigField::Controller.key(), &named));
        assert_eq!(port.controllers, vec![controller]);

        assert!(
            !port.set_config(ConfigField::Controller.key(), &named),
            "the same row again says nothing new"
        );

        let unreadable = api::Value::i64(0);
        assert!(port.set_config(ConfigField::Controller.key(), &unreadable));
        assert!(
            port.controllers.is_empty(),
            "a row this build cannot read leaves no controllers rather than half of them"
        );
    }

    /// The same for a bus, which keeps its width and its layout the way a port
    /// does and has no controller to keep.
    #[test]
    fn a_buses_keyed_rows_land_where_the_strip_reads_them() {
        let global = global();
        let id = BusId::new(1);
        placed_bus(&global, id, 0);

        let mut buses = global.buses().borrow_mut();
        let bus = buses.get_mut(&id).unwrap();

        assert!(bus.set_config(ConfigField::Width.key(), &api::Value::i64(4)));
        assert_eq!(bus.width, 4);
    }

    /// A DCA is ordered against every other DCA, and reads its stored `ord`
    /// the same way a bus does. A row naming somewhere the run does not reach
    /// moves it as far that way as there is room for.
    #[test]
    fn a_stored_ord_puts_a_dca_where_it_names() {
        let global = global();

        for (order, id) in [1u64, 2, 3].into_iter().enumerate() {
            placed_dca(&global, DcaId::new(id), order as u32);
        }

        global.set_dca_order(DcaId::new(3), 0);

        assert_eq!(dca_order(&global, DcaId::new(3)), 0);
        assert_eq!(dca_order(&global, DcaId::new(1)), 1);
        assert_eq!(dca_order(&global, DcaId::new(2)), 2);

        global.set_dca_order(DcaId::new(3), 99);
        assert_eq!(dca_order(&global, DcaId::new(3)), 2, "as far as it goes");

        global.set_dca_order(DcaId::new(3), -4);
        assert_eq!(dca_order(&global, DcaId::new(3)), 0, "and back again");
    }

    /// The same for a DCA, which carries no signal but is still drawn as a
    /// strip, so the width and the arrangement are its to keep.
    #[test]
    fn a_dcas_keyed_rows_land_where_the_strip_reads_them() {
        let global = global();
        let id = DcaId::new(1);
        placed_dca(&global, id, 0);

        let mut dcas = global.dcas().borrow_mut();
        let dca = dcas.get_mut(&id).unwrap();

        assert!(dca.set_config(ConfigField::Width.key(), &api::Value::i64(4)));
        assert_eq!(dca.width, 4);

        let arrangement = StripLayoutConfig::default();
        let stored = arrangement.encode().unwrap();

        assert!(dca.set_config(ConfigField::StripLayout.key(), &stored));
        assert_eq!(dca.layout.as_ref(), Some(&arrangement));
    }

    /// **A rebuild, check, repair, or play failure survives an unrelated
    /// sync of the same recording** -- a rename, say, or its folder
    /// changing. `app.rs` calls `clear_synced_recording_problem` on every
    /// `RecordingUpdatedEvent` reporting no problem, whether or not anything
    /// about the recording actually changed, and that must never wipe a
    /// mark [`Global::report_recording_problem`] itself set -- only its own
    /// kind, from [`Global::report_synced_recording_problem`].
    #[test]
    fn a_rebuild_failure_mark_survives_an_unrelated_sync() {
        let global = global();
        let recording_id = api::RecordingId::new(1);

        global.report_recording_problem(
            recording_id,
            "Could not rebuild this take's waveform.".to_string(),
        );
        assert!(
            global
                .recording_problems()
                .borrow()
                .contains_key(&recording_id)
        );

        // The sync a rename produces says nothing about a problem -- the
        // file is right there, the failure was about something else -- so
        // this must leave the mark standing.
        global.clear_synced_recording_problem(recording_id);
        assert!(
            global
                .recording_problems()
                .borrow()
                .contains_key(&recording_id),
            "an unrelated sync wiped a real rebuild failure"
        );

        // Only the action's own retry succeeding clears it.
        global.clear_recording_problem(recording_id);
        assert!(
            !global
                .recording_problems()
                .borrow()
                .contains_key(&recording_id)
        );
    }

    /// **A rebuild refused because the file is gone is no news when the
    /// recording last synced with its file gone** -- the lane words that
    /// refusal as a take's, the synced mark is in the Library row's words,
    /// and the two must still read as one fact: nothing new to log, and the
    /// synced mark (which offers the row its relink) left as it was. A
    /// different refusal is news and replaces it.
    #[test]
    fn a_refusal_the_recording_synced_with_logs_nothing() {
        let global = global();
        let recording_id = api::RecordingId::new(1);

        global.report_synced_recording_problem(
            recording_id,
            api::ActionRefusal::Missing,
            "This recording's audio file is no longer in the takes folder.".to_string(),
        );

        assert!(!global.report_recording_refusal(
            recording_id,
            Some(api::ActionRefusal::Missing),
            "This take's recording is gone.".to_string(),
        ));
        assert_eq!(
            global.recording_problems().borrow()[&recording_id].synced,
            Some(api::ActionRefusal::Missing)
        );

        assert!(global.report_recording_refusal(
            recording_id,
            Some(api::ActionRefusal::Unreadable),
            "Could not read this take's recording.".to_string(),
        ));
        assert_eq!(
            global.recording_problems().borrow()[&recording_id].synced,
            None
        );
    }

    /// **A synced "file missing" mark is exactly what the next clean sync
    /// is allowed to clear** -- the counterpart to
    /// [`a_rebuild_failure_mark_survives_an_unrelated_sync`], proving
    /// `clear_synced_recording_problem` still does its one job.
    #[test]
    fn a_synced_missing_file_mark_clears_on_the_next_clean_sync() {
        let global = global();
        let recording_id = api::RecordingId::new(1);

        global.report_synced_recording_problem(
            recording_id,
            api::ActionRefusal::Missing,
            "This take's audio file is no longer in the takes folder.".to_string(),
        );
        assert!(
            global
                .recording_problems()
                .borrow()
                .contains_key(&recording_id)
        );

        global.clear_synced_recording_problem(recording_id);
        assert!(
            !global
                .recording_problems()
                .borrow()
                .contains_key(&recording_id)
        );
    }
}
