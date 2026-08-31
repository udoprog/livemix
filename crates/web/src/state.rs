use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::Hash;
use std::rc::{Rc, Weak};

use yew::prelude::*;

use crate::error::{Error, ErrorSink, Message};

use api::{
    BusId, ChainHost, Channel, ChannelMap, ConfigField, ConfigKey, ControlTarget, DcaId, DcaTarget,
    Direction, GlobalId, GraphLinkId, Insertion, Kind, MeterLevels, MidiMeter, PluginId,
    PluginKind, PluginLevels, PluginTap, Polarity, PortId, RecordingId, Rule, SampleTarget,
    SessionId, Sidechain, Signal, SnippetId, Style, TrackId, TrackTarget, TransportState, ValueExt,
};
// `ws::Channel` and `api::Channel` are unrelated — a connection and a channel of
// audio — so both are always written with their prefix here.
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
        // Taken out from under the borrow first: being told is free to drop a
        // listener or take another.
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

    // Held by the hook rather than by this binding: dropping a listener is how
    // you stop watching, and the binding goes at the end of the render.
    let _listener = use_memo((), move |()| {
        subscribe(Callback::from(move |_: T| redraw.force_update()))
    });
}

/// Replace a field with a decoded value, reporting whether it changed anything.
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
            ConfigField::Name => set(&mut self.name, value.as_string()),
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
    pub(crate) signal: Signal,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) balance: f32,
    pub(crate) fader: Fader,
    pub(crate) solo_safe: bool,
    pub(crate) record: bool,
    pub(crate) desktop: bool,
    pub(crate) midi: MidiMeter,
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
            ConfigField::Name => set(&mut self.name, value.as_string()),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set(&mut self.desktop, value.as_bool()),
            ConfigField::Midi => set(&mut self.midi, value.as_i64().map(MidiMeter::from_stored)),
            _ => false,
        }
    }

    /// The label for one channel of this bus: the side alone, since wherever a
    /// bus is read a channel at a time it is named once over the run of them.
    pub(crate) fn channel_side(&self, channel: usize) -> String {
        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        if channel == 0 { "L" } else { "R" }.to_owned()
    }

    /// The assignments an input link shows in the routing matrix: what it
    /// actually delivers, or nothing at all when it is disabled.
    pub(crate) fn input_delivery(&self, from: &Port) -> ChannelMap {
        match self.inputs.get(&from.id) {
            Some(input) if input.enabled => input
                .channels
                .resolve(from.kind.channels(), self.kind.channels()),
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
                .resolve(self.kind.channels(), to.kind.channels()),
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
    pub(crate) solo_safe: bool,
    pub(crate) desktop: bool,
}

impl Dca {
    /// Apply one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &api::Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => set(&mut self.name, value.as_string()),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set(&mut self.desktop, value.as_bool()),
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
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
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
            ConfigField::Name => set(&mut self.name, value.as_string()),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            // Zero is "never set": a stored zero and an absent row have to mean the
            // same thing, or a lane dragged to nothing comes back as nothing.
            ConfigField::Height => match value.as_i64() {
                Some(height) => set(
                    &mut self.height,
                    Some(height.clamp(0, i64::from(u32::MAX)) as u32),
                ),
                None => false,
            },
            _ => false,
        }
    }

    /// Where this lane's playback is summed in: its feed, or its tap.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }
}

/// **One stretch of one recording inside a take.**
///
/// The wire's own type, used here rather than mirrored: this browser applies an
/// edit the moment a hand finishes it and the desk applies the same edit when it
/// hears about it, so a second definition would be a second thing to keep in
/// step. What a part means, and every edit that moves one, is in [`api::parts`].
pub(crate) use api::SnippetPart as Part;

/// One take, or one piece of one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Snippet {
    pub(crate) id: SnippetId,
    pub(crate) at: u64,
    pub(crate) ord: u32,
    pub(crate) recording: bool,
    pub(crate) muted: bool,
    /// What it plays, in order. Never empty; see [`api::SnippetUpdatedEvent`].
    pub(crate) parts: Vec<Part>,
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
        self.parts
            .first()
            .map(|part| part.recording_id)
            .unwrap_or_default()
    }

    /// Where the take begins inside the recording it begins in.
    #[inline]
    pub(crate) fn offset(&self) -> u64 {
        self.parts.first().map(|part| part.offset).unwrap_or(0)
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
        // Whether this carries straight on from what is held; anything else
        // replaces, or the waveform's halves are drawn to two scales. Asked in the
        // recording as well as the take: a take cut under a request in flight has
        // its buckets renumbered, so an answer about somewhere else could land on
        // the index this leaves off at. `origin` is where the reply begins in the
        // recording, and either test alone can be satisfied by accident.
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
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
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
    pub(crate) signal: Signal,
    pub(crate) style: Style,
    pub(crate) analyze: bool,
    pub(crate) meter: Insertion,
    pub(crate) trim: f32,
    pub(crate) polarity: Polarity,
    pub(crate) balance: f32,
    pub(crate) monitor: bool,
    pub(crate) solo_safe: bool,
    pub(crate) record: bool,
    pub(crate) fader: Fader,
    pub(crate) desktop: bool,
    pub(crate) device: bool,
    pub(crate) midi: MidiMeter,
    pub(crate) outputs: HashMap<PortId, PortOutput>,
}

/// One direct out, as this browser holds it.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct PortOutput {
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
}

impl Port {
    /// The assignments a direct out shows in the routing matrix: what it
    /// actually delivers, or nothing at all where there is no route.
    pub(crate) fn direct_delivery(&self, to: &Port) -> ChannelMap {
        match self.outputs.get(&to.id) {
            Some(output) => output
                .channels
                .resolve(self.kind.channels(), to.kind.channels()),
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
            ConfigField::Name => set(&mut self.name, value.as_string()),
            ConfigField::Channel => set(&mut self.channel, value.decode::<Channel>()),
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Desktop => set(&mut self.desktop, value.as_bool()),
            ConfigField::Device => set(&mut self.device, value.as_bool()),
            ConfigField::Midi => set(&mut self.midi, value.as_i64().map(MidiMeter::from_stored)),
            _ => false,
        }
    }

    /// The label for one channel of this port.
    pub(crate) fn channel_label(&self, channel: usize) -> String {
        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The label for a channel this port does not have.
    pub(crate) fn absent_channel_label(&self, channel: usize) -> String {
        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The label one channel wears where the port is already named beside it:
    /// the side alone, since the name is standing over the pair.
    pub(crate) fn channel_side(&self, channel: usize) -> String {
        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        if channel == 0 { "L" } else { "R" }.to_owned()
    }

    /// The channels of this port, as indices.
    #[inline]
    pub(crate) fn channels(&self) -> std::ops::Range<usize> {
        0..self.kind.channels()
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
    pub(crate) solo_safe: bool,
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
    pub(crate) insertion: Insertion,
    pub(crate) order: u32,
    pub(crate) enabled: bool,
    pub(crate) settings: BTreeMap<String, api::Value>,
    pub(crate) sidechain: Sidechain,
    pub(crate) output: u8,
    pub(crate) in_chain: bool,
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
    /// This plugin's parameters, in the order the server indexes them.
    #[inline]
    pub(crate) fn params(&self) -> &'static [dsp::ParamDesc] {
        dsp::descriptor(self.kind).params
    }

    /// Whether this plugin has a detector that can be keyed off another port.
    #[inline]
    pub(crate) fn takes_sidechain(&self) -> bool {
        dsp::descriptor(self.kind).takes_sidechain()
    }

    /// Every output this plugin has, in the order its descriptor declares them.
    #[inline]
    pub(crate) fn outputs(&self) -> &'static [dsp::OutputDesc] {
        dsp::descriptor(self.kind).outputs
    }

    /// The current value of one parameter, as the number a control works in.
    #[inline]
    pub(crate) fn value(&self, param: &dsp::ParamDesc) -> f32 {
        match self.settings.get(param.key) {
            Some(value) => param.decode(value),
            None => param.default,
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

    /// Whether a toggle parameter is on.
    #[inline]
    pub(crate) fn flag(&self, index: usize) -> bool {
        self.at(index) >= 0.5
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

        // Closing the gap the way the server does, so a chain edited here and one
        // restated from there are numbered alike.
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

    /// A host's chain at one insertion point.
    pub(crate) fn at(
        &self,
        host: ChainHost,
        insertion: Insertion,
    ) -> impl Iterator<Item = &Plugin> {
        self.chain(host)
            .iter()
            .filter(move |p| p.insertion.is_post_fader() == insertion.is_post_fader())
    }
}

/// A persistent link between a livemix port and an external PipeWire port.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    pub(crate) port: PortId,
    pub(crate) channel: u32,
    pub(crate) rule: Rule,
    pub(crate) enabled: bool,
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
        // Every wire frame is a complete snapshot, and clearing keeps the previous
        // resolution's magnitudes from surviving a filter-bank rebuild.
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

        // Looked up again rather than kept by index: sorting decides where it went.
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

        // Read off `data`, which is already in order.
        let mut run = self
            .data
            .iter()
            .filter(|&item| in_run(item))
            .map(|item| *item.id())
            .collect::<Vec<_>>();

        let Some(from) = run.iter().position(|other| *other == id) else {
            return false;
        };

        // Past either end is the end.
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

/// The playhead, and where takes are written.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct GlobalTransport {
    pub(crate) transport: TransportState,
    seeking: Option<u32>,
    pub(crate) directory: String,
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

        // Otherwise the frame is dropped whole: built before this browser's command
        // was applied, it is stale in every respect and not only the position —
        // "return on stop" is a flag and a seek together. Nothing stays stuck: any
        // seek moves the generation, and `TransportUpdated` restates once a second.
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
            // And the devices for the same reason: the live reading is a set of
            // running totals, and the per-window difference is the server's to take.
            devices: Vec::new(),
        }
    }
}

/// Deliberately not `Debug`: it now holds the socket and the requests in flight
/// over it, neither of which has a useful rendering or wants one.
struct GlobalState {
    configs: RefCell<BTreeMap<ConfigKey, api::Value>>,
    session_configs: RefCell<BTreeMap<ConfigKey, api::Value>>,
    /// **How many settings writes this client has sent for each key.**
    ///
    /// The desk handles a connection's requests a task each and in no order
    /// anyone promised, so two writes to one key can be applied the wrong way
    /// round and leave it holding a value this client has already moved past.
    /// The number travels with the write and the desk drops anything behind
    /// what it has already taken. Per key and per scope, so that settings
    /// nobody is racing on never wait on each other.
    config_seq: RefCell<BTreeMap<(api::ConfigScope, ConfigKey), u64>>,
    sessions: RefCell<BTreeMap<SessionId, Session>>,
    session_presence: RefCell<BTreeMap<SessionId, u32>>,
    ports: RefCell<ById<PortId, Port>>,
    buses: RefCell<ById<BusId, Bus>>,
    dcas: RefCell<ById<DcaId, Dca>>,
    tracks: RefCell<ById<TrackId, Track>>,
    recordings: RefCell<HashMap<RecordingId, Recording>>,
    transport: RefCell<GlobalTransport>,
    timings: RefCell<GlobalTimings>,
    device_health: RefCell<Vec<api::DeviceHealth>>,
    timings_history: RefCell<VecDeque<api::TimingSample>>,
    timings_first: Cell<u64>,
    clock: RefCell<GlobalClock>,
    midi_learn: RefCell<Option<api::ControlAddress>>,
    /// **Which controller the mappings window is narrowed to**, or `None` for
    /// all of them.
    ///
    /// The browser's own, like `midi_range_edit` above and unlike anything the
    /// desk holds: what a window is *showing* is not a fact about the desk, and
    /// two browsers narrowing one window to different controllers is two people
    /// reading, not a conflict.
    ///
    /// **Not stored, and that is settled rather than pending.** It lasts as long
    /// as the window does. Giving it a longer life means giving
    /// `WindowKind::Midi` a payload -- and a window's kind is its *identity*, so
    /// a filtered and an unfiltered mappings window would be two windows rather
    /// than one showing something different.
    ///
    /// What that would buy is cheap anyway: narrowing to a controller is one
    /// press from the controllers page, the traffic log and this window's own
    /// group headings, so a window reopening on whatever was read an hour ago
    /// would be more surprising than useful.
    midi_filter: RefCell<Option<api::ControllerId>>,
    /// **The one control whose mapped range is open for editing.**
    ///
    /// Purely the browser's, unlike `midi_learn` beside it: what a range *is*
    /// is stored on the mapping and the server acts on it, but whether somebody
    /// is currently aiming at one is a fact about this page. Nothing is told.
    midi_range_edit: RefCell<Option<api::ControlAddress>>,
    peers: RefCell<Vec<api::PeerLink>>,
    shared_devices: RefCell<Vec<api::SharedDevice>>,
    autostart: RefCell<GlobalAutostart>,
    server: RefCell<GlobalServer>,
    graph_links: RefCell<BTreeMap<GraphLinkId, GraphLink>>,
    // What livemix can see of the PipeWire graph, held as it arrived; there is
    // nothing here for this model to decide. Ordered by id, as the daemon built it.
    graph_nodes: RefCell<BTreeMap<GlobalId, api::GraphNode>>,
    graph_ports: RefCell<BTreeMap<GlobalId, api::GraphPort>>,
    // Links onto livemix's ports that livemix did not make, keyed the way a
    // matrix cell is so a cell is one lookup.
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
    server_changed: Rc<Topic<()>>,
    timings_changed: Rc<Topic<()>>,
    connection_changed: Rc<Topic<()>>,
    requests: RefCell<HashMap<u64, ws::Request>>,
    next_request: Cell<u64>,
    errors: ErrorSink,
}

impl GlobalState {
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

                    // Both halves are a failure of the same thing: a reply that
                    // never came, and one that came back saying no.
                    let failed = result.and_then(|packet| packet.decode::<api::Empty>());

                    if let Err(error) = failed {
                        state.errors.emit(Error::new(message, error));
                    }
                },
            ))
            .send();

        // Dropping the handle cancels the reply, so it is held until one comes. A
        // send over a socket that is not up answers before there is anything to
        // hold, hence the ask.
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
            server_changed: Topic::new(),
            timings_changed: Topic::new(),
            connection_changed: Topic::new(),
            requests: RefCell::new(HashMap::new()),
            next_request: Cell::new(0),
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
            transport: RefCell::new(GlobalTransport::default()),
            timings: RefCell::new(GlobalTimings::default()),
            device_health: RefCell::new(Vec::new()),
            timings_history: RefCell::new(VecDeque::new()),
            timings_first: Cell::new(0),
            clock: RefCell::new(GlobalClock::default()),
            midi_learn: RefCell::new(None),
            midi_filter: RefCell::new(None),
            midi_range_edit: RefCell::new(None),
            peers: RefCell::new(Vec::new()),
            shared_devices: RefCell::new(Vec::new()),
            autostart: RefCell::new(GlobalAutostart::default()),
            server: RefCell::new(GlobalServer::default()),
            graph_links: RefCell::new(BTreeMap::new()),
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

        // Taken out from under the borrow first: a send is free to ask for another.
        let waiting = self
            .state
            .pending
            .borrow_mut()
            .drain(..)
            .collect::<Vec<_>>();

        if open {
            // In the order they were asked for, so deferring changes when a request
            // goes out and nothing about the order.
            for send in waiting {
                send(&self.state);
            }

            // Said after the queue has gone out, so a re-registration lands behind
            // what was already asked for.
            self.state.connection_changed.emit(());
        }

        // Otherwise the channel has gone rather than arrived, and `waiting` is
        // dropped here: the connection those requests belonged to is over, and
        // everything the server holds is restated on the way back.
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

    /// Which controller the mappings window is narrowed to.
    #[inline]
    pub(crate) fn midi_filter(&self) -> &RefCell<Option<api::ControllerId>> {
        &self.state.midi_filter
    }

    /// Narrow the mappings window to one controller, or widen it to all.
    pub(crate) fn set_midi_filter(&self, controller: Option<api::ControllerId>) {
        *self.midi_filter().borrow_mut() = controller;
        self.midi_learn_changed();
    }

    /// Which control's mapped range is open for editing.
    #[inline]
    pub(crate) fn midi_range_edit(&self) -> &RefCell<Option<api::ControlAddress>> {
        &self.state.midi_range_edit
    }

    /// **Open one control's mapped range for editing, or close it.**
    ///
    /// One at a time, which is what makes this an address rather than a flag: a
    /// strip is a few pixels wide, so aiming at one is a deliberate act and two
    /// of them live at once would be two things a stray scroll could land on.
    #[inline]
    pub(crate) fn set_midi_range_edit(&self, control: Option<api::ControlAddress>) {
        if *self.state.midi_range_edit.borrow() == control {
            return;
        }

        *self.state.midi_range_edit.borrow_mut() = control;
        self.state.midi_range_edit_changed.emit(());
    }

    /// Wait for the next thing a control surface sends and map it onto
    /// `control`, or stop waiting.
    #[inline]
    pub(crate) fn set_midi_learn(&self, control: Option<api::ControlAddress>) {
        self.set_midi_learn_into(control, None);
    }

    /// **Arm learning, and say which mapping is to hold what arrives.**
    ///
    /// `None` makes a mapping, which is what arming from a control's own menu
    /// means. `Some` rewrites what that mapping listens for and leaves the rest
    /// of it alone; see `api::SetMidiLearnRequest::binding`.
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

    /// Watch where the server is listening, and what it could listen on.
    #[inline]
    pub(crate) fn on_server(&self, callback: Callback<()>) -> Listener<()> {
        self.state.server_changed.listen(callback)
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

    /// Reassign which of a source's channels feed which of a bus's.
    #[inline]
    pub(crate) fn set_bus_input_channels(
        &self,
        bus_id: BusId,
        from_port: PortId,
        channels: ChannelMap,
    ) {
        // Applied here as it goes; see `set_port_analyze`. A crosspoint's whole
        // appearance is the value it sets, so one that does not reach this copy
        // will not toggle. The route is created if it is not there yet, as the
        // server does it. The source's width is read before the buses are
        // borrowed, coming from the ports.
        let from = self
            .ports()
            .borrow()
            .get(&from_port)
            .map_or(1, |port| port.kind.channels());

        let changed = match self.buses().borrow_mut().get_mut(&bus_id) {
            Some(bus) => {
                let to = bus.kind.channels();
                let input = bus.inputs.entry(from_port).or_default();

                // Whether the route carries anything is the map's to say: an unset
                // map routes everything, so it is resolved before it is asked. The
                // server decides it the same way.
                let enabled = !channels.resolve(from, to).is_empty(from, to);

                // `|` rather than `||`, or a map that changed while the flag did not
                // would go unannounced.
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
        // See `set_bus_input_channels`, including the creation. A destination has
        // no fader and no enabled flag, so the map is the whole of it. Whether the
        // row was there is part of the change: `ChannelMap`'s default is `AUTO`, so
        // a route at the natural fold writes what a defaulted entry already holds
        // and the values alone would answer "nothing moved".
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
        // Whether the row was there is part of the change; see
        // [`Self::set_bus_output_channels`], which this is the busless half of.
        let changed = match self.ports().borrow_mut().get_mut(&from_port) {
            Some(port) => {
                // Whether the row was there is part of the change, asked before the
                // entry is made: a route at the natural fold writes what a defaulted
                // row already holds.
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
                // Assigning nothing, so choosing a point does not wire the route.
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

    /// Link one of livemix's ports to whatever a rule names out in the graph.
    pub(crate) fn add_graph_link(&self, port: PortId, channel: u32, rule: Rule) {
        // A detached model names it here, because nothing else will. Enabled, as
        // the server makes a new one.
        if let Some(id) = self.name_one() {
            self.graph_links().borrow_mut().insert(
                GraphLinkId::new(id),
                GraphLink {
                    port,
                    channel,
                    rule,
                    enabled: true,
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
                    channel,
                    rule: rule.clone(),
                },
            );
        });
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
        // Gone here as it goes; see `remove_port`. Adding one is the other way
        // round, since the server names the link; see `add_graph_link`.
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
        // Normalized to one of the two chains, as `place_plugin` does: otherwise
        // the same side is counted twice.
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
        // Gone here as it goes; see `remove_port`. The chain is restated to everyone
        // else but never to us, so this copy is the only one that drops it.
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
        // Normalized to one of the two chains, as the server does before placing,
        // or the same plugin lands in two places.
        let chain = insertion.to_chain();

        let changed = match transfer {
            // A drop back into the chain it came from has to be a reorder: `place`
            // takes an index back when something travels toward the tail of its own
            // side, which a detach-then-attach has already spent.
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
            // Both ends of a move, so the strip it left redraws without it.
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

    /// Engage or bypass one effect.
    #[inline]
    pub(crate) fn set_plugin_enabled(&self, host: ChainHost, plugin_id: PluginId, enabled: bool) {
        // Applied here as it goes; see `remove_plugin`.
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

    /// Key a plugin's detector off another strip, or off its own input again.
    pub(crate) fn set_plugin_sidechain(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        sidechain: Sidechain,
    ) {
        // A link to the strip the plugin runs on is not a link. Said here as well as
        // by the server, so the control never shows a source about to vanish.
        let sidechain = match host {
            ChainHost::Port { id } if id == sidechain.port => Sidechain::NONE,
            _ if !sidechain.is_keyed() => Sidechain::NONE,
            _ => sidechain,
        };

        // Applied here as it goes; see `remove_plugin`.
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| set(&mut plugin.sidechain, Some(sidechain)));

        if changed {
            self.plugins_changed(Change::One(host));
        }

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginSidechainRequest {
                host,
                plugin_id,
                sidechain,
            },
        );
    }

    /// Choose which of a plugin's outputs carries on down the chain it sits in.
    pub(crate) fn set_plugin_output(&self, host: ChainHost, plugin_id: PluginId, output: u8) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .filter(|plugin| dsp::descriptor(plugin.kind).has_output(output as usize))
            .is_some_and(|plugin| set(&mut plugin.output, Some(output)));

        if !changed {
            return;
        }

        self.plugins_changed(Change::One(host));

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginOutputRequest {
                host,
                plugin_id,
                output,
            },
        );
    }

    /// Say whether the chain carries on with what one plugin produced.
    pub(crate) fn set_plugin_in_chain(&self, host: ChainHost, plugin_id: PluginId, in_chain: bool) {
        let changed = self
            .plugins()
            .borrow_mut()
            .get_mut(host, plugin_id)
            .is_some_and(|plugin| set(&mut plugin.in_chain, Some(in_chain)));

        if !changed {
            return;
        }

        self.plugins_changed(Change::One(host));

        self.send(
            Message::UpdatingPlugins,
            api::SetPluginInChainRequest {
                host,
                plugin_id,
                in_chain,
            },
        );
    }

    /// Deliver one of a plugin's outputs to an output port, or stop delivering
    /// it.
    pub(crate) fn set_plugin_tap(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        output: u8,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        // A tap into the port the plugin runs on is a feedback path and the server
        // refuses one; said here so the grid never shows a tick about to vanish.
        if matches!(host, ChainHost::Port { id } if id == to_port) {
            return;
        }

        let changed = {
            let mut plugins = self.plugins().borrow_mut();

            match plugins.get_mut(host, plugin_id) {
                Some(plugin) if dsp::descriptor(plugin.kind).has_output(output as usize) => {
                    match plugin
                        .taps
                        .iter_mut()
                        .find(|tap| tap.output == output && tap.port == to_port)
                    {
                        Some(tap) => set(&mut tap.channels, Some(channels)),
                        None => {
                            plugin.taps.push(PluginTap::new(output, to_port, channels));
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
                to_port,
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

        // An exclusive solo clears every other one. The server's own answer comes
        // back on the coalesced re-broadcast, which is attributed to whoever asked
        // and dropped by them, so without applying it here the cancelled strips
        // would stay lit on this screen alone.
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
        // Collected before anything is written: `update_state` borrows each of these
        // maps in turn.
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

        // Emitted after the borrows are given back: a topic runs its listeners
        // synchronously, and one reading the model would find it still borrowed.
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
        // Applied here as it goes; see `set_port_analyze`. Knob-rate, so this copy
        // is what the control reads back mid-drag: the server's coalesced
        // re-broadcast is attributed to us and dropped like any other.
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

        // Nothing to send for a port this client has never heard of: the set would
        // be built from a default rather than from the port.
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

    /// Set a port's balance.
    #[inline]
    pub(crate) fn set_port_balance(&self, port_id: PortId, balance: f32) {
        // See `set_port_trim`.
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
        // See `set_port_trim`.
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
        // See `set_port_trim`.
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
        // Applied here as it goes; see `set_port_config`. This also decides whether
        // the analyzer window is on screen at all.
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
        // See `set_port_analyze`.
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
        // See `set_port_analyze`.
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
                kind,
                signal,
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
        self.ports().borrow().values().any(|p| p.signal.is_midi())
    }

    /// Add a bus, likewise named by the server.
    #[inline]
    pub(crate) fn add_bus(&self, kind: Kind, signal: Signal) {
        self.send(Message::UpdatingMix, api::AddBusRequest { kind, signal });
    }

    /// Add a DCA, likewise named by the server. A DCA carries no signal, so
    /// there is no layout to choose for it.
    #[inline]
    pub(crate) fn add_dca(&self) {
        self.send(Message::UpdatingMix, api::AddDcaRequest);
    }

    /// Remove a DCA. Every strip under it goes back to its own fader.
    #[inline]
    pub(crate) fn remove_dca(&self, dca_id: DcaId) {
        // Applied here as it goes; see `set_port_analyze`.
        if self.dcas().borrow_mut().remove(&dca_id).is_some() {
            self.dca_changed(Change::One(dca_id));
        }

        self.send(Message::UpdatingMix, api::RemoveDcaRequest { dca_id });
    }

    /// Move a DCA by a signed number of places.
    #[inline]
    pub(crate) fn reorder_dca(&self, dca_id: DcaId, delta: i32) {
        // See `reorder_bus`. DCAs are one run, like buses.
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
        // The button is a proxy, so pressing it arms the lanes here too: the server
        // reports each lane attributed to whoever asked, so the browser that
        // pressed drops it. Mirrors `SharedState::set_strip_record`.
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

        // Set outright rather than derived from the lanes above: arming a strip
        // with none makes one, and that lane is the server's to name, so deriving
        // would put the button out again for a round trip.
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

    /// Store one of a track's configuration values.
    pub(crate) fn set_track_config(&self, track_id: TrackId, key: ConfigKey, value: api::Value) {
        // Applied here as it goes; see `set_port_config`.
        let changed = self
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
                let moved =
                    t.target != target || t.insertion != insertion || t.channels != channels;

                t.target = target;
                t.insertion = insertion;
                t.channels = channels;
                moved
            });

        // Both ends, as the server does: the channel it left goes out and the one
        // it joins lights up.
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
            .is_some_and(|t| set(&mut t.feed, Some(feed)));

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

            // The mixer's button is this lane's arm seen from the other side, and it
            // is derived, so it is derived here too: the server's answer comes back
            // attributed and is dropped by this browser.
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
        if let Some(track_id) = self.track_of(snippet_id) {
            let changed = self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .is_some_and(|s| set(&mut s.muted, Some(muted)));

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        self.send(
            Message::UpdatingMix,
            api::SetSnippetMuteRequest { snippet_id, muted },
        );
    }

    /// Remove a track, and every take on it.
    pub(crate) fn remove_track(&self, track_id: TrackId) {
        // Applied here as it goes, like every other removal.
        let target = self.tracks().borrow().get(&track_id).and_then(|t| t.target);

        if self.tracks().borrow_mut().remove(&track_id).is_some() {
            self.track_changed(Change::One(track_id));

            // Removing the last armed lane on a channel puts that channel's button
            // out, here as on the server.
            if let Some(target) = target {
                self.sync_strip_record(target);
            }
        }

        self.send(Message::UpdatingMix, api::RemoveTrackRequest { track_id });
    }

    /// Move a track within the lanes.
    pub(crate) fn reorder_track(&self, track_id: TrackId, delta: i32) {
        // Through `reorder` rather than by writing an order: `ById` keeps itself
        // sorted and `values()` is what the window draws off. One run, like buses
        // and DCAs.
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
    pub(crate) fn move_snippet(&self, snippet_id: SnippetId, at: u64, to: Option<TrackId>) {
        if let Some(track_id) = self.track_of(snippet_id) {
            let mut tracks = self.tracks().borrow_mut();

            // Where it actually ends up, so a lane that has gone leaves the take
            // where it is. The same fallback the server applies, and the two have to
            // agree.
            let to = to.filter(|to| tracks.get(to).is_some()).unwrap_or(track_id);

            let moved = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .is_some_and(|s| !s.recording && (set(&mut s.at, Some(at)) || to != track_id));

            if moved && to != track_id {
                // Taken out and put back rather than edited in place: a lane owns its
                // takes.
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
                // Both lanes, since the one it left has a take missing from it.
                self.track_changed(Change::One(track_id));

                if to != track_id {
                    self.track_changed(Change::One(to));
                }
            }
        }

        self.send(
            Message::UpdatingMix,
            api::MoveSnippetRequest {
                snippet_id,
                at,
                track_id: to,
            },
        );
    }

    /// Pull one edge of a take in or out.
    pub(crate) fn resize_snippet(
        &self,
        snippet_id: SnippetId,
        at: u64,
        offset: u64,
        len: u64,
        send: bool,
    ) {
        let Some(recording) = self.recording_of(snippet_id) else {
            return;
        };

        let offset = offset.min(recording.frames);
        let len = len.min(recording.frames.saturating_sub(offset));

        // A take of nothing is one you cannot get hold of again.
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
                    if s.recording || (s.at == at && s.offset() == offset && s.len() == len) {
                        return false;
                    }

                    s.at = at;
                    api::parts::set_stretch(&mut s.parts, offset, len);
                    true
                });

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        // Sent only when asked to, unlike every other mutator here: a resize is a
        // drag, and sending each pointer event would be dozens of requests and
        // dozens of undo steps for one gesture. The surface follows the pointer
        // from the local model above; the wire hears once, on release.
        if send {
            self.send(
                Message::UpdatingMix,
                api::ResizeSnippetRequest {
                    snippet_id,
                    at,
                    offset,
                    len,
                },
            );
        }
    }

    /// Copy a take, leaving the audio alone.
    pub(crate) fn undo(&self, redo: bool) {
        self.send(Message::UpdatingMix, api::UndoRequest { redo });
    }

    pub(crate) fn copy_snippet(&self, snippet_id: SnippetId, at: u64, to: Option<TrackId>) {
        self.send(
            Message::UpdatingMix,
            api::CopySnippetRequest {
                snippet_id,
                at,
                track_id: to,
            },
        );
    }

    /// Move a take up or down its lane's stack.
    pub(crate) fn reorder_snippet(&self, snippet_id: SnippetId, delta: i32) {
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

        self.send(
            Message::UpdatingMix,
            api::ReorderSnippetRequest { snippet_id, delta },
        );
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

                    // The head of the cut, worked out by the same arithmetic the
                    // desk will use on it; what the tail plays is dropped, since
                    // the take it belongs to arrives from the desk with an
                    // identifier only it can mint.
                    api::parts::split(&mut s.parts, at - s.at);
                    true
                });

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        self.send(
            Message::UpdatingMix,
            api::CutSnippetRequest { snippet_id, at },
        );
    }

    /// **Join a run of overlapping takes into one, crossfading where they
    /// share.**
    ///
    /// Applied here as well as sent, so the run reads as one take the moment the
    /// press lands; the desk answers with the same take and the two agree, the
    /// arithmetic being `api::parts`' and not this side's own.
    ///
    /// **One request for the whole run**, which is what stops the two
    /// disagreeing. It was a request per pair, each judged on the desk against
    /// the take as it stood and in whatever order the wire delivered them -- so a
    /// join the desk refused was one this side had already applied, and the lane
    /// went on to ask for the waveform of a part the desk had none of. A flat
    /// line, always on the last take of the run.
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

                    // Folded in the same order the desk folds it, onto the same
                    // survivor: whichever starts first keeps its identity, so a
                    // run named in transport order names one take throughout.
                    for &next in rest {
                        let Some(taken) = track.snippets.get(&next).cloned() else {
                            continue;
                        };

                        let Some(kept) = track.snippets.get_mut(&first) else {
                            continue;
                        };

                        // They have to reach each other: what they share is the
                        // crossfade, and takes with a gap between them share
                        // nothing.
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

        self.send(
            Message::UpdatingMix,
            api::JoinSnippetsRequest {
                snippets: ordered,
                shape,
            },
        );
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
    pub(crate) fn fade_snippet(&self, snippet_id: SnippetId, part: usize, tail: bool, frames: u64) {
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

    /// Where one part sits inside its take, which is what lengthens a crossfade.
    pub(crate) fn slide_part(&self, snippet_id: SnippetId, part: usize, start: u64) {
        if part == 0 {
            return;
        }

        // Between its neighbours, which is the same guard the desk keeps: a part
        // slid past one of them would reorder what is played without saying so.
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

        self.send(
            Message::UpdatingMix,
            api::SlidePartRequest {
                snippet_id,
                part: part as u32,
                start,
            },
        );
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
    pub(crate) fn remove_snippet(&self, snippet_id: SnippetId) {
        if let Some(track_id) = self.track_of(snippet_id) {
            let changed = self
                .tracks()
                .borrow_mut()
                .get_mut(&track_id)
                .is_some_and(|t| t.snippets.remove(&snippet_id).is_some());

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        self.send(
            Message::UpdatingMix,
            api::RemoveSnippetRequest { snippet_id },
        );
    }

    /// Ask for a take's waveform.
    /// **The caller owns the request.** A handle comes back rather than being
    /// filed in this browser's own map of them, and dropping it cancels: a lane
    /// keeping one per take is what makes a second ask about a take *replace*
    /// the first instead of racing it, and what makes a take that goes away take
    /// its question with it.
    ///
    /// **Nothing is queued for a socket that is not open.** Every other request
    /// here defers until one is, which is right for a change somebody made and
    /// wrong for this: a queued ask is one the lane has no handle for and cannot
    /// take back, and the queue is dropped wholesale when a connection ends. A
    /// lane that had marked the take as asked would then wait for an answer that
    /// was never going to come. `None` says nothing went, and the lane asks
    /// again when the connection is announced.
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
                        })),
                        // **Answered either way.** It is the reply that lets the
                        // next ask go, so a request that failed silently left
                        // that take unable to ask again for the rest of the
                        // session -- a waveform that has stopped following its
                        // take.
                        Err(error) => {
                            state.errors.emit(Error::new(Message::UpdatingMix, error));
                            on_peaks.emit(None);
                        }
                    }
                },
            ))
            .send();

        // Answered already, or never sent: either way there is nothing to hold,
        // and a lane holding no handle is a lane that will ask again.
        request.is_pending().then_some(request)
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

            // What the server was last reporting, taken before the local edit
            // moves it; see `GlobalTransport::seeking`.
            let served = transport.transport.generation;
            let t = &mut transport.transport;

            // The same rules the server applies: this is what the surface draws from
            // until the report comes back. See `SharedState::set_transport`.
            match command {
                api::TransportCommand::Play => {
                    // Where this pass begins, so stopping can come back to it.
                    // Only on the edge into rolling; see the server's own copy.
                    if !t.playing {
                        t.mark = t.position;
                    }

                    t.playing = true;
                    t.recording = t.armed;
                }
                api::TransportCommand::Stop => {
                    // The arm is a mode and survives stopping.
                    let rolling = t.playing;
                    t.playing = false;
                    t.recording = false;

                    // Applied here too, so the playhead does not jump a round trip
                    // after the press. Read from the model rather than held.
                    if rolling && self.tracks_config().return_on_stop {
                        t.position = t.mark;
                        t.generation = t.generation.wrapping_add(1);
                        transport.seeked(served);
                    }
                }
                api::TransportCommand::Record => {
                    t.armed = !t.armed;

                    // Armed while rolling is a punch-in; disarmed while rolling
                    // is a punch-out. Neither moves the playhead.
                    if t.playing {
                        t.recording = t.armed;
                    }
                }
                api::TransportCommand::Seek { position } => {
                    // A seek ends a take, as on the server: the frames either side
                    // are not contiguous.
                    t.recording = false;
                    t.position = position;
                    t.generation = t.generation.wrapping_add(1);

                    // Moving the playhead chooses where the pass begins, so it is
                    // what stopping comes back to.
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
        // Applied here as it goes; see `set_port_config`.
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
        // Applied here as it goes; see `set_port_analyze`.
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

    /// Designate an output port as somewhere the solo cue is heard, or stop it
    /// being one.
    #[inline]
    pub(crate) fn set_port_monitor(&self, port_id: PortId, monitor: bool) {
        // Applied here as it goes; see `set_port_analyze`.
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

    /// Exempt a strip from an in-place solo, or stop exempting it.
    pub(crate) fn set_solo_safe(&self, target: ControlTarget, solo_safe: bool) {
        match target {
            ControlTarget::Port { id } => {
                let changed = self
                    .ports()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|port| set(&mut port.solo_safe, Some(solo_safe)));

                if changed {
                    self.port_changed(Change::One(id));
                }
            }
            ControlTarget::Bus { id } => {
                let changed = self
                    .buses()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|bus| set(&mut bus.solo_safe, Some(solo_safe)));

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
                    .is_some_and(|input| set(&mut input.solo_safe, Some(solo_safe)));

                if changed {
                    self.bus_changed(Change::One(bus));
                }
            }
            ControlTarget::Dca { id } => {
                let changed = self
                    .dcas()
                    .borrow_mut()
                    .get_mut(&id)
                    .is_some_and(|dca| set(&mut dca.solo_safe, Some(solo_safe)));

                if changed {
                    self.dca_changed(Change::One(id));
                }
            }
        }

        self.send(
            Message::UpdatingMix,
            api::SetSoloSafeRequest { target, solo_safe },
        );
    }

    /// Move a port by a signed number of places within its own group.
    #[inline]
    pub(crate) fn reorder_port(&self, direction: Direction, port_id: PortId, delta: i32) {
        // The run is the mixer's, so a controller's ports are not in it: the delta
        // arriving here was measured over the run that is drawn
        // (`StripKey::index`), and the server leaves them out of the same run.
        let owned = crate::components::controllers::owned_ports(self);

        // Applied here as it goes; see `set_port_analyze`. A strip only orders
        // against its own side.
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

    /// Move a bus by a signed number of places.
    #[inline]
    pub(crate) fn reorder_bus(&self, bus_id: BusId, delta: i32) {
        // See `reorder_port`. Buses are one run, having no sides to order
        // against.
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
        // Applied here as it goes; see `set_port_analyze`. This also decides where
        // the analyzer reads from, the meter and spectrum sharing one tap.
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
        // See `set_port_meter`.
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
        // See `set_port_meter`.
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
        // See `set_port_meter`.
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
        // Applied here as it goes, for the same reason a setting is: the server
        // does not report a change back to whoever made it, so this copy is the
        // only one that will ever hold it until the connection is remade.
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
        // See `set_port_config`.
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
        // Applied here as it goes; see `set_port_analyze`. What the layout took with
        // it is the server's to work out and arrives as its own events.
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
        // See `set_port_kind`.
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
        // Gone here as it goes; see `set_port_config`. Its routes and chain are the
        // server's to work out and arrive as their own events.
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
        // See `remove_port`.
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

        // Announced as well as stored, since nothing is coming back to announce it
        // and whoever keeps one decoded is watching this topic.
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
        // Resolved through `SampleTarget::tap` on the way out, and the sampler keys
        // the frame the same way, so the two never name different points.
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
    /// producing, so the backend renders them while it is.
    #[inline]
    pub(crate) fn set_plugin_out_view(&self, view_id: u32, host: ChainHost, plugin_id: PluginId) {
        self.send(
            Message::UpdatingConfig,
            api::SetPluginOutViewRequest {
                view_id,
                host,
                plugin_id,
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
        // Applied here as it goes, as `remove_port` is: the server's report is
        // attributed to whoever asked and dropped by them, so without this the
        // picker goes on offering a session that is gone.
        if self.sessions().borrow_mut().remove(&session_id).is_some() {
            self.session_presence().borrow_mut().remove(&session_id);
            self.sessions_changed();
        }

        self.send(
            Message::UpdatingSession,
            api::RemoveSessionRequest { session_id },
        );
    }

    /// Store one of a session's configuration values: its name, or a colour.
    #[inline]
    pub(crate) fn set_session_config(
        &self,
        session_id: SessionId,
        key: ConfigKey,
        value: api::Value,
    ) {
        // See `remove_session`, and `set_port_config` for the same three steps on a
        // strip.
        let changed = self
            .sessions()
            .borrow_mut()
            .get_mut(&session_id)
            .is_some_and(|session| session.set_config(key, &value));

        if changed {
            self.sessions_changed();
        }

        self.send(
            Message::UpdatingSession,
            api::SetSessionConfigRequest {
                session_id,
                key,
                value,
            },
        );
    }

    /// Ask to look through a session.
    #[inline]
    pub(crate) fn join_session(&self, session_id: SessionId) {
        self.send(
            Message::UpdatingSession,
            api::JoinSessionRequest { session_id },
        );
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

                        let landed = result
                            .and_then(|packet| packet.decode::<api::SendToSessionResponse>())
                            .map(|response| response.landed.is_some());

                        match landed {
                            Ok(landed) => on_landed.emit(landed),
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

    /// Ask to start with the desktop session, or to stop.
    #[inline]
    pub(crate) fn set_autostart(&self, enabled: bool) {
        self.send(
            Message::UpdatingConfig,
            api::SetAutostartRequest { enabled },
        );
    }

    /// Ask the server to stop and start again from the executable on disk.
    #[inline]
    pub(crate) fn restart(&self) {
        self.send(Message::UpdatingConfig, api::RestartRequest);
    }

    /// Ask the server to show its log directory on its own machine.
    #[inline]
    pub(crate) fn open_logs(&self) {
        self.send(Message::UpdatingConfig, api::OpenLogsRequest);
    }

    /// Ask for whatever the server has logged since `after`.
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

    /// **Ask for every take the reaping pass has set aside.**
    ///
    /// Asked for rather than pushed, and asked again after each removal: the
    /// list is read while somebody is working out where a recording went, so
    /// what it must not do is disagree with the directory. See
    /// `tracks::retired` on the server, which is where the argument for keeping
    /// them at all is written down.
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
    pub(crate) fn remove_retired_take(&self, file: String) {
        self.send(
            Message::UpdatingConfig,
            api::RemoveRetiredTakeRequest { file },
        );
    }

    /// Remove every one of them.
    #[inline]
    pub(crate) fn remove_retired_takes(&self) {
        self.send(Message::UpdatingConfig, api::RemoveRetiredTakesRequest);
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

        // The write above is not an announcement. Only the editor that moved a
        // parameter reads it back today, and it redraws on its own message, but
        // that is a fact about who is looking rather than about the model.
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

    /// What one take plays: its recording, and the stretch of it.
    pub(crate) fn recording_of(&self, snippet_id: SnippetId) -> Option<Recording> {
        let recording_id = self
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.recording_id()))?;

        self.recordings().borrow().get(&recording_id).cloned()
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

        // A run that does not carry on from where the last stopped means windows
        // this client never saw; appending anyway would draw an hour with a piece
        // silently missing from the middle.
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

    #[inline]
    pub(crate) fn autostart(&self) -> &RefCell<GlobalAutostart> {
        &self.state.autostart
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
        Channel, DcaId, Direction, Insertion, Kind, MidiMeter, Polarity, PortId, Signal, Style,
    };

    use super::{Dca, Entry, Fader, Global, HashMap, Peaks, Port};
    use crate::error::ErrorSink;

    /// **A summary only ever grows where the audio it holds leaves off.**
    #[test]
    fn a_summary_grows_only_where_its_own_audio_ends() {
        let mut peaks = Peaks::default();

        // The first answer always replaces, which is what puts a summary where
        // it belongs at all.
        assert!(!peaks.absorb(0, 64, 1, 640, &[-0.5, -0.5], &[0.5, 0.5]));
        assert_eq!(peaks.len(), 2);
        assert_eq!(peaks.origin, 640);

        // The tail of a take being recorded: the next two buckets, at the next
        // index and the frame where these end.
        assert!(peaks.absorb(2, 64, 1, 640 + 128, &[-0.5], &[0.5]));
        assert_eq!(peaks.len(), 3);
        assert_eq!(peaks.origin, 640, "still placed where it started");

        // And an answer continuing the index while naming audio from somewhere else,
        // which is a take re-cut while the request was out. Replaced rather than
        // appended.
        assert!(!peaks.absorb(3, 64, 1, 9_999, &[-0.25], &[0.25]));
        assert_eq!(peaks.len(), 1);
        assert_eq!(peaks.origin, 9_999);
    }

    fn global() -> Global {
        Global::new(ErrorSink::new(yew::Callback::noop()))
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
                signal: Signal::Audio,
                style: Style::default(),
                analyze: false,
                meter: Insertion::default(),
                trim: 1.0,
                polarity: Polarity::default(),
                balance: 0.0,
                monitor: false,
                solo_safe: false,
                record: false,
                desktop: false,
                device: false,
                midi: MidiMeter::Auto,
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
                    solo_safe: false,
                    desktop: false,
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
}
