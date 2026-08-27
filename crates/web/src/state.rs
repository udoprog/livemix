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
// Brings in `ws`, and nothing else. Note that `ws::Channel` and the `api::Channel`
// above are unrelated: one is this browser's connection, the other is a channel
// of audio. Both are always written with their prefix here for that reason.
use musli_web::web03::prelude::*;

/// What moved in one part of the model.
///
/// A notification names what changed where naming it is cheap, and says plainly
/// when it cannot: a reconnect drops the whole model and restates it, and there
/// is no one identifier that means that. Spelled out rather than smuggled
/// through as a reserved identifier, so a reader that acts on the name cannot
/// mistake "everything" for a port that does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change<T> {
    /// One of them, named.
    One(T),
    /// All of them, because everything was dropped or restated at once.
    All,
}

/// The listeners watching one part of the model.
///
/// One implementation for every part of it: what differs between them is only
/// what a notification carries: a port identifier, a host, or nothing at all
/// where knowing that it moved is the whole of it. A component is told what
/// changed and reads the change back out of the model, rather than being handed
/// a copy, so nothing here has to know what anybody wanted it for.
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
        // Taken out from under the borrow first: a component is free to drop a
        // listener, or take another, in response to being told.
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
///
/// Held by whoever is watching, exactly as a `ContextHandle` is, so that a
/// component going away stops being told about a model that outlives it.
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
///
/// A value that did not decode leaves the field alone: the surface keeps
/// whatever it had rather than reverting to a default it was never told about.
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
///
/// Everyone sees every session; what a session is *showing* is only ever the
/// one this client has joined, and that arrives as ordinary configuration.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Session {
    pub(crate) id: SessionId,
    pub(crate) name: String,
    /// The colours it is drawn with, the same pair a mixer strip carries.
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
    ///
    /// The default session leads, always, so the one that is always there is
    /// always in the same place. The rest read as a list of names.
    pub(crate) fn order(&self) -> (bool, String, SessionId) {
        (!self.id.is_default(), self.name.to_lowercase(), self.id)
    }
}

#[derive(Debug)]
pub(crate) struct Bus {
    pub(crate) id: BusId,
    pub(crate) order: u32,
    pub(crate) name: String,
    /// The colours the bus is drawn with.
    pub(crate) style: Style,
    /// The channel layout of the bus: how wide its mix is, and the default
    /// routing the links on either side of it take. A link with an explicit
    /// channel map overrides it.
    pub(crate) kind: Kind,
    /// What the bus carries. Fixed when it was made; see [`api::Signal`] and
    /// [`Port::signal`], which carries the same note about why it is here.
    pub(crate) signal: Signal,
    /// Whether spectrum analysis is enabled for the bus itself. Each source
    /// feeding the bus carries its own.
    pub(crate) analyze: bool,
    /// Where the bus's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// How the finished mix sits between the bus's channels. Only a stereo bus
    /// applies it.
    pub(crate) balance: f32,
    /// The bus fader, carrying the same state as any other fader.
    pub(crate) fader: Fader,
    /// Whether the bus is exempt from an in-place solo, and in the cue whenever
    /// anything is soloed.
    ///
    /// Beside the fader rather than in it, on purpose. [`Global::update_state`]
    /// replaces the whole [`Fader`] as a knob moves, so a setting carried in
    /// there would be wiped by the next drag, the same trap as
    /// [`api::UpdateStateRequest`] not carrying it either.
    pub(crate) solo_safe: bool,
    /// Whether this strip is armed for recording. Beside the fader rather than
    /// in it, for the reason `solo_safe` is.
    pub(crate) record: bool,
    /// Whether the desktop offers this strip as a volume control. A keyed
    /// setting rather than a column, so it arrives through [`Bus::set_config`].
    pub(crate) desktop: bool,
    /// Whether this strip draws a MIDI meter beside its audio one. See
    /// [`api::MidiMeter`].
    pub(crate) midi: MidiMeter,
    /// The sources feeding the bus, keyed by input port.
    pub(crate) inputs: HashMap<PortId, BusInput>,
    /// The destinations the mix is delivered to, keyed by output port.
    pub(crate) outputs: HashMap<PortId, BusOutput>,
}

impl Bus {
    /// Apply one configuration value, reporting whether it changed anything.
    ///
    /// A key this build has no field for leaves the bus alone: the surface
    /// simply has nothing to draw with it.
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
    ///
    /// A mono bus keeps its name, because there is nothing to group it under: it
    /// has one channel, so a head naming the bus above it would be the same word
    /// twice on two lines. That is the same condition the group itself is drawn
    /// on, which is why both are asked of the layout rather than of a flag.
    ///
    /// Unlike [`Port::channel_label`], which still names its port on every
    /// channel: a port's channels are read as rows of a matrix among other
    /// ports' rows, where a bus's are read as the two halves of the one bus the
    /// matrix is about.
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
///
/// Everything a DCA has is a fader and a name: no channel layout, no meter, no
/// analyzer and no plugin chain, which is what makes it the one strip the
/// surface draws with nothing above the fader.
#[derive(Debug)]
pub(crate) struct Dca {
    pub(crate) id: DcaId,
    pub(crate) order: u32,
    pub(crate) name: String,
    /// The colours the DCA is drawn with.
    pub(crate) style: Style,
    /// The strips under it.
    pub(crate) targets: BTreeSet<DcaTarget>,
    /// The DCA fader, carrying the same state as any other fader.
    pub(crate) fader: Fader,
    /// Whether the DCA is solo safe, which exempts every strip under it. See
    /// [`Bus::solo_safe`] for why it is not in the fader.
    pub(crate) solo_safe: bool,
    /// Whether the desktop offers this strip as a volume control. See
    /// [`Bus::desktop`].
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
    /// The colours the lane is drawn with.
    pub(crate) style: Style,
    /// The strip it taps, and plays back into.
    /// The strip it taps, or `None` for a lane with no tap at all — one whose
    /// strip has gone, or that has been disconnected by hand. It keeps its
    /// takes and records and plays nothing until it is pointed somewhere.
    pub(crate) target: Option<TrackTarget>,
    /// Where on that strip.
    pub(crate) insertion: Insertion,
    /// Which of the strip's channels reach which of the track's.
    pub(crate) channels: ChannelMap,
    /// Where it plays back, or `None` for its own tap; see [`Track::feeds`].
    pub(crate) feed: Option<api::TrackFeed>,
    /// What it does with a take that does not fit where it feeds.
    pub(crate) fold: api::Fold,
    /// Whether this track is armed. Captures only while the strip it taps is
    /// armed as well; see [`Port::record`].
    pub(crate) armed: bool,
    /// The playback fader, and the lane's own two switches.
    ///
    /// **Not the tapped strip's.** Silencing a channel takes what is live on it
    /// away with the takes; silencing a lane is about which of the takes are
    /// being listened to. And soloing a lane is muting the other lanes and
    /// nothing more — the desk's own solo carries dim, cue and solo safe with
    /// it, and never hears about this one. See [`api::SetTrackStateRequest`].
    pub(crate) gain: f32,
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
    /// How tall the lane is drawn, in pixels. Zero takes the window's own.
    pub(crate) height: u32,
    /// The takes on it, keyed by identifier. Which comes *first on the timeline*
    /// is `at`, and is a different question; nothing here is sorted by it,
    /// because a lane is drawn by position rather than walked in order.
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
            // How tall the lane is drawn. Zero is "never set", which draws the
            // height the window ships with — a stored zero and an absent row
            // have to mean the same thing, or a lane dragged to nothing comes
            // back as nothing.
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
    ///
    /// The same question `shared::Track::feeds` answers on the server, and it
    /// has to be answered the same way: a browser reading the tap where the
    /// server reads the feed draws a lane pointed somewhere it is not heard.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }
}

/// One take, or one piece of one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Snippet {
    pub(crate) id: SnippetId,
    /// The recording it plays a stretch of.
    ///
    /// A reference rather than a copy of the file's name and shape: several
    /// takes may name one — a cut leaves two, a copy makes a third — and what
    /// that recording is arrives as its own thing; see [`Recording`].
    pub(crate) recording_id: RecordingId,
    /// Where it begins on the transport, in frames.
    pub(crate) at: u64,
    /// Where in the recording it starts. Non-zero on the second half of a cut,
    /// and on a take whose left edge has been pulled in.
    pub(crate) offset: u64,
    /// How much of the recording it plays.
    pub(crate) len: u64,
    /// Where it sits in its lane's stack. Highest is on top, and on top is what
    /// plays where takes overlap.
    pub(crate) ord: u32,
    /// Whether the take is still being written, in which case `len` is what has
    /// reached the disk so far and there is more coming.
    pub(crate) recording: bool,
    /// Whether this take is silenced. A muted take is not read from the disk at
    /// all; see [`api::SetSnippetMuteRequest`].
    pub(crate) muted: bool,
}

/// Where a take lands in its lane's run when it is pushed `delta` places.
///
/// Its own function because two places have to agree about it exactly: the edit
/// ([`Global::reorder_snippet`]) and the surface's preview of the edit, which is
/// drawn while a drag is still deciding what to send. A preview that clamped
/// differently from the edit is a take that jumps the moment it is let go.
pub(crate) fn reordered(from: usize, len: usize, delta: i32) -> usize {
    (from as i64 + i64::from(delta)).clamp(0, len as i64 - 1) as usize
}

/// A stretch of a take's waveform, as it came off the wire.
///
/// Separate from [`Peaks`] because it is a *piece*: what makes it usable is
/// where it begins, and a lane appends it to what it already has. See
/// [`Peaks::absorb`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PeaksTail {
    pub(crate) first: usize,
    pub(crate) bucket: u32,
    pub(crate) channels: u8,
    /// Which frame of the recording the first bucket begins at; see
    /// `api::SnippetPeaksResponse::origin`.
    pub(crate) origin: u64,
    pub(crate) min: Vec<f32>,
    pub(crate) max: Vec<f32>,
}

/// A take's waveform, as the lane draws it.
///
/// The summary the server accumulated as it wrote the file, or what it worked
/// out by reading one back. Held per take rather than in the model beside the
/// take itself, because it is *asked for*: see [`Global::snippet_peaks`].
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Peaks {
    /// How many frames each pair covers.
    pub(crate) bucket: u32,
    /// How many channels are interleaved in the two runs below.
    pub(crate) channels: u8,
    /// Which frame *of the recording* the first bucket begins at.
    ///
    /// **What makes the drawing placeable at all.** A summary is only ever
    /// about a stretch of a recording, and the take that asked for it may have
    /// been resized since — so where it goes is this against the take's own
    /// `offset`, and never against what was asked for. That is one subtraction
    /// that cannot go stale.
    pub(crate) origin: u64,
    /// Which bucket of the take the run below starts at.
    ///
    /// **A lane holds the window of a take it can see, not the whole of one.**
    /// At five seconds across, a take of an hour is a sliver, and a summary fine
    /// enough to draw that sliver is a hundred megabytes of the rest of it. So
    /// what is held is a window, and this is where it begins — the same number
    /// the next request continues from, which is what makes a take being
    /// recorded an append rather than a re-fetch.
    ///
    /// Not the same quantity as `origin`, which is a frame of the *recording*
    /// and is what the drawing is placed by: this is in buckets and is only ever
    /// about whether one answer continues another.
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
    ///
    /// Answers whether it was taken. A reply that begins somewhere else than
    /// this leaves off is **dropped**, not concatenated: a take can be re-cut
    /// while a request is in flight, and a tail glued on at the wrong place
    /// would be a waveform that quietly stops matching the audio. The next ask
    /// starts from where this one still is, so nothing is lost by refusing.
    ///
    /// A reply that starts at zero replaces rather than appends, which is how a
    /// lane asking about a take for the first time — and one whose take was
    /// re-cut — arrives at a correct drawing.
    ///
    /// **A reply at a different resolution is dropped too.** A summary is kept
    /// at several, and which one a lane wants moves with its zoom — so an answer
    /// at one bucket appended to a run at another would be a waveform whose
    /// second half was drawn at a scale its first half was not. The zoom that
    /// changed the resolution asks again from the beginning, which replaces the
    /// lot; see `missing` in `components/tracks.rs`.
    pub(crate) fn absorb(
        &mut self,
        first: usize,
        bucket: u32,
        channels: u8,
        origin: u64,
        min: &[f32],
        max: &[f32],
    ) -> bool {
        // Whether this carries straight on from what is held. Everything else —
        // a different resolution, a different width, a window that begins
        // somewhere else — *replaces*, because those are the answers to a
        // different question and gluing one onto the other is a waveform whose
        // halves are drawn to two different scales.
        //
        // **In the recording as well as in the take.** The bucket index says
        // where a reply sits in the *take*, and a take that has been cut or
        // resized under a request in flight is one whose buckets have been
        // renumbered: an answer about somewhere else entirely can land on the
        // index this leaves off at and be glued on, and the drawing then holds
        // two stretches of the file as though they were one. `origin` is the
        // frame of the recording the reply begins at, so this is that same
        // question asked where the audio actually is. Both, because either one
        // alone can be satisfied by accident.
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
    ///
    /// The summary is stored per channel and always has been; [`Peaks::column`]
    /// folds them together, which is right for a reading of "how loud is it
    /// here" and wrong for a *drawing* — a stereo take drawn that way is one
    /// envelope that is the louder of two, so a take with something only on the
    /// left looks the same as one with it on both. What the lane draws is one
    /// band per channel, which is what makes a stereo take look stereo.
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
///
/// Apart from the takes that play it, which is what makes a cut and a copy free:
/// both add takes and neither touches the audio. It is also the only thing that
/// says how *long* the recording is, which is what a take being resized is
/// bounded by.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Recording {
    pub(crate) id: RecordingId,
    /// The name on the server, never a path. Drawn nowhere; it is here so that a
    /// take can be told apart from another over the same audio.
    pub(crate) file: String,
    /// What the file holds. A rate that is not the graph's is drawn but not
    /// played, and the lane says so.
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    /// What its samples are; see [`api::SampleFormat`]. Float for everything
    /// livemix recorded, and whatever an imported file turned out to be.
    pub(crate) format: api::SampleFormat,
    /// How long it is, in frames. **What bounds a resize.**
    pub(crate) frames: u64,
}

impl Snippet {
    /// Where this take ends on the transport, in frames.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.at.saturating_add(self.len)
    }

    /// Whether this take covers `position`.
    ///
    /// Half-open, so the two halves of a cut cover between them exactly what the
    /// one did, with no frame in both and none in neither.
    #[inline]
    pub(crate) fn covers(&self, position: u64) -> bool {
        position >= self.at && position < self.end()
    }
}

#[derive(Debug)]
pub(crate) struct Port {
    /// The direction of the port.
    pub(crate) direction: Direction,
    /// The server-side port id.
    pub(crate) id: PortId,
    /// The port order.
    pub(crate) order: u32,
    /// The name of the port.
    pub(crate) name: String,
    /// The channel of the port.
    pub(crate) channel: Channel,
    /// The channel layout of the port.
    pub(crate) kind: Kind,
    /// What the port carries. Fixed when the port was made — see [`api::Signal`]
    /// — so it is read when the strip is built and never written again.
    ///
    /// Read by the routing matrix, which will not cross a MIDI end with an audio
    /// one; see `Crossing::of`.
    pub(crate) signal: Signal,
    /// The colours the port is drawn with.
    pub(crate) style: Style,
    /// Whether spectrum analysis is enabled for this port.
    pub(crate) analyze: bool,
    /// Where the port's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// The input trim, as a linear gain. Only an input port applies it.
    pub(crate) trim: f32,
    /// Which of the port's channels are inverted. Only an input port applies
    /// it; it sits at the head of the strip beside the trim.
    pub(crate) polarity: Polarity,
    /// How the port's signal sits between its channels. Only a stereo port
    /// applies it.
    pub(crate) balance: f32,
    /// Whether this port is somewhere the solo cue is heard. Only an output port
    /// can be one.
    pub(crate) monitor: bool,
    /// Whether the port is exempt from an in-place solo, and in the cue whenever
    /// anything is soloed. See [`Bus::solo_safe`] for why it is not in the
    /// fader.
    pub(crate) solo_safe: bool,
    /// Whether this strip is armed for recording. Half of what decides whether a
    /// take is captured; each track on it carries the other half.
    pub(crate) record: bool,
    /// The knob associated with the port.
    pub(crate) fader: Fader,
    /// Whether the desktop offers this strip as a volume control. See
    /// [`Bus::desktop`].
    pub(crate) desktop: bool,
    /// Whether this port stands in the graph as a node of its own, which is what
    /// lets the desktop offer it as a device. See [`api::ConfigField::Device`].
    pub(crate) device: bool,
    /// Whether this strip draws a MIDI meter beside its audio one. See
    /// [`api::MidiMeter`].
    pub(crate) midi: MidiMeter,
    /// The output ports this one is delivered to directly, with no bus in
    /// between, keyed by destination. Only an input port has any.
    ///
    /// Held on the source, exactly as the server holds it: a direct out is one
    /// more thing this strip feeds, and the destination has nothing of its own
    /// for it to hang off.
    pub(crate) outputs: HashMap<PortId, PortOutput>,
}

/// One direct out, as this browser holds it.
///
/// A bus's destination with a tap on it: the assignment says which channels
/// travel and the tap says where on the source strip they are taken. See
/// [`api::DIRECT_OUT_INSERTION`], which is what one reads until it is moved, and
/// [`Insertion::direct_out`], which is the one place that resolution lives — the
/// point drawn here has to be the point the audio thread reads.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct PortOutput {
    pub(crate) channels: ChannelMap,
    pub(crate) insertion: Insertion,
}

impl Port {
    /// The assignments a direct out shows in the routing matrix: what it
    /// actually delivers, or nothing at all where there is no route.
    ///
    /// The counterpart of [`Bus::output_delivery`], resolved against the two
    /// port widths in play rather than against a bus's.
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
    ///
    /// A stereo port is patched and routed a side at a time, so each side names
    /// itself; a mono port is just its name.
    pub(crate) fn channel_label(&self, channel: usize) -> String {
        if !self.kind.is_stereo() {
            return self.name.clone();
        }

        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The label for a channel this port does not have.
    ///
    /// A rule names a port *and a channel*, and rules are deliberately kept when
    /// a port is narrowed — that is what makes changing a topology and changing
    /// it back non-destructive. So there are rules to draw for channels that are
    /// not there, and [`Port::channel_label`] cannot name them: it answers from
    /// the port's *current* width, which for a narrowed port is the bare name
    /// with no side on it at all.
    pub(crate) fn absent_channel_label(&self, channel: usize) -> String {
        let side = if channel == 0 { "L" } else { "R" };
        format!("{} {side}", self.name)
    }

    /// The label one channel wears where the port is already named beside it:
    /// the side alone, since the name is standing over the pair.
    ///
    /// The same answer [`Bus::channel_side`] gives, and for the same reason: a
    /// mono port has nothing to group, so it keeps its name.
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
    /// The link's own fader, ahead of the bus fader.
    pub(crate) fader: Fader,
    /// Whether the send is exempt from an in-place solo, and in the cue whenever
    /// anything is soloed. See [`Bus::solo_safe`] for why it is not in the
    /// fader.
    pub(crate) solo_safe: bool,
    /// How the source sits between the bus channels it is delivered into, from
    /// -1 (fully left) through 0 (centred) to +1 (fully right).
    pub(crate) balance: f32,
    /// Whether spectrum analysis is enabled for this link alone.
    pub(crate) analyze: bool,
    /// Where the link's meter (and analyzer) taps its signal.
    pub(crate) meter: Insertion,
    /// Where this route reads the source signal, relative to the source fader.
    pub(crate) insertion: Insertion,
    /// Which source channels feed which channels of the bus.
    pub(crate) channels: ChannelMap,
}

/// One destination the bus mix is delivered to.
///
/// The mix has already passed the bus fader and its chains by the time it
/// gets here, so a destination is nothing but a channel assignment.
#[derive(Debug, Default)]
pub(crate) struct BusOutput {
    pub(crate) channels: ChannelMap,
}

/// One instantiated plugin in a chain.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plugin {
    pub(crate) id: PluginId,
    pub(crate) kind: PluginKind,
    /// Which of the host's two chains it sits in.
    pub(crate) insertion: Insertion,
    /// Its position within the host's chain.
    pub(crate) order: u32,
    /// Whether it processes, as opposed to being bypassed in place.
    pub(crate) enabled: bool,
    /// Every setting the server has for it, keyed by parameter key.
    pub(crate) settings: BTreeMap<String, api::Value>,
    /// Where its detector reads instead of its own input, or
    /// [`Sidechain::NONE`] for the ordinary case.
    pub(crate) sidechain: Sidechain,
    /// Which of its outputs carries on down the chain. `0`, the main output, is
    /// the ordinary case.
    pub(crate) output: u8,
    /// Whether the chain carries on with what it produced at all. True is what
    /// a plugin in a chain means; false is an effect whose result leaves only
    /// where it is tapped. See [`api::SetPluginInChainRequest`].
    pub(crate) in_chain: bool,
    /// Every output of it that is delivered to a port. Usually empty.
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
    ///
    /// A parameter with nothing stored for it falls back to its default, so a
    /// plugin from before the parameter existed still draws correctly.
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
    ///
    /// For the surfaces that are about plugins across the whole mixer rather
    /// than about one host's, which is what a matrix of links is.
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
    ///
    /// Reports whether anything actually changed, so a re-state that repeats
    /// what is already held costs nothing beyond the comparison.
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
    ///
    /// Reports whether the plugin was there to remove, so that a removal applied
    /// here as it is sent can tell whether it is announcing anything.
    pub(crate) fn remove(&mut self, host: ChainHost, id: PluginId) -> bool {
        let Some(chain) = self.chains.get_mut(&host) else {
            return false;
        };

        let before = chain.len();
        chain.retain(|p| p.id != id);

        if chain.len() == before {
            return false;
        }

        // Closing the gap the same way the server does, so that a chain edited
        // here and a chain re-stated from there are numbered alike.
        api::renumber_chain(chain);

        if chain.is_empty() {
            self.chains.remove(&host);
        }

        true
    }

    /// Move a plugin to one of the visible gaps around its host's fader.
    ///
    /// By `api::place_plugin`, the same arithmetic the server does it with.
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
    ///
    /// By `api::detach_plugin` and `api::attach_plugin`, the same pair the
    /// server does it with. Reports whether the plugin was there to carry.
    ///
    /// Two chains are taken out of the map and put back rather than borrowed at
    /// once, which `BTreeMap` will not do, and which is just as well, since a
    /// drop onto the chain a plugin is already in is a *reorder*, and goes
    /// through `place` instead. That is not an optimization: `place_plugin`
    /// takes an index back when something travels toward the tail of its own
    /// side, and detaching first would have already closed that gap.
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
    ///
    /// By `api::open_chain_gap`, the same numbering the server will state.
    /// Reports whether there was a chain to renumber at all: an add to a host
    /// with nothing in it moves nothing, and announcing it would redraw a rail
    /// that is still empty.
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
    ///
    /// A parameter edit is applied here as it is sent, so an edit computed from
    /// what the last one left behind reads what was actually written rather than
    /// what the server last got round to confirming. The server's echo replaces
    /// the whole plugin either way, so it remains what decides.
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
///
/// The link's direction is that of its livemix `port`, so it is not stored here.
/// Only the fields the matrix keys on are kept; the rest of the server model
/// (object path, enabled flag) is not needed by the patchbay view.
#[derive(Debug, Clone)]
pub(crate) struct GraphLink {
    pub(crate) port: PortId,
    /// Which channel of that port the link attaches to; `0` for a mono port.
    pub(crate) channel: u32,
    /// What the far end is: a rule over the properties of a graph port and the
    /// node that owns it, matched here exactly as the server matches it.
    pub(crate) rule: Rule,
    /// Whether the link is active. A disabled link is still shown (it is a
    /// rule somebody wrote), so this has to be part of the model rather than a
    /// reason to leave it out of one.
    pub(crate) enabled: bool,
}

/// One target's latest magnitudes, holding every analyzed channel end to end.
#[derive(Debug)]
struct TargetSpectrum {
    /// How many equal-length blocks `magnitudes` is divided into.
    channels: usize,
    /// Every channel's magnitudes, concatenated.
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
    /// Keyed by target *and* tap point: a target can be analysed at more than
    /// one at once (where its meter reads, and where a plugin sits), and those
    /// are different spectra of the same signal.
    spectra: HashMap<(SampleTarget, usize), TargetSpectrum>,
    /// What each dynamics plugin is doing right now, for its transfer curve.
    /// Arrives alongside the meters because it changes at the same rate.
    plugins: HashMap<PluginId, PluginLevels>,
    /// The velocity MIDI last drove each target at, and when it was told.
    ///
    /// **Not replaced like the levels are.** A level is published every frame
    /// whether it moved or not, so the newest frame is the whole truth; MIDI is
    /// published only when something arrived, so a frame carrying nothing for a
    /// target means *nothing arrived*, not *silence*. What is kept is the last
    /// thing that did arrive and the frame it came on, which is what lets a bar
    /// fall away rather than vanish.
    midi: HashMap<SampleTarget, (f32, u64)>,
    /// Which frame this is, counted here because the wire does not number them.
    /// Only ever compared with itself, so it needs no agreement with anything.
    frame: u64,
    /// The graph's sample rate in Hz as of the latest spectra frame, used to
    /// define the spectrum's Nyquist limit. Zero until the first frame arrives.
    sample_rate: u32,
    /// Native logarithmic frequency ranges shared by every spectrum channel.
    spectrum_bands: Vec<api::SpectrumBand>,
}

impl Samples {
    fn new() -> Self {
        Self {
            data: HashMap::new(),
            spectra: HashMap::new(),
            midi: HashMap::new(),
            frame: 0,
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

    /// Take in what MIDI moved this frame.
    ///
    /// The frame counter moves whether or not anything arrived, because it is
    /// what [`Self::midi`] measures *how long ago* against: a counter that only
    /// advanced when something arrived would leave the last thing that did
    /// looking as though it had just happened, for ever.
    #[inline]
    pub(crate) fn replace_midi(&mut self, midi: &[(SampleTarget, f32)]) {
        self.frame = self.frame.wrapping_add(1);

        for (target, level) in midi {
            self.midi.insert(*target, (*level, self.frame));
        }
    }

    /// What MIDI last drove a target at, and how many frames ago.
    ///
    /// `None` where nothing has, which is what a target with no mapping on it
    /// answers for ever.
    #[inline]
    pub(crate) fn midi(&self, id: SampleTarget) -> Option<(f32, u64)> {
        let (level, at) = self.midi.get(&id).copied()?;
        Some((level, self.frame.saturating_sub(at)))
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
        // Every wire frame is a complete snapshot. Clearing also prevents a
        // target's previous-resolution magnitudes from surviving the brief
        // transition while the audio thread rebuilds its filter bank.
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
    ///
    /// Only [`ById::reorder`] calls this, and that is the point: the order is
    /// what the collection is kept sorted by, so a caller setting it through a
    /// plain `&mut` would leave the collection saying one thing and reading as
    /// another.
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

        // Looked up again rather than kept by index: sorting is what decides
        // where it went, and the end of the vector is only where it was put
        // down.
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
    ///
    /// Every surface draws its strips straight off this, so what it yields is
    /// the whole of what the order means: nothing downstream sorts again.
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
    ///
    /// Every path that can move a member ends here, because [`Self::values`]
    /// being in order is the whole of what the order means to a surface, and
    /// nothing downstream re-establishes it.
    #[inline]
    pub(crate) fn sort(&mut self) {
        self.data.sort_by_key(|p| (p.order(), *p.id()));
        self.reindex();
    }

    /// Restate where each member sits in [`Self::data`].
    ///
    /// Separate from [`Self::sort`] because a removal shifts every member after
    /// it without disturbing the order, and an index left saying otherwise is a
    /// lookup that quietly answers with its neighbour.
    #[inline]
    fn reindex(&mut self) {
        self.mapping.clear();

        for (index, p) in self.data.iter().enumerate() {
            self.mapping.insert(*p.id(), index);
        }
    }

    /// Move one member `delta` places within the run it belongs to, renumbering
    /// the whole run, and report whether anything moved.
    ///
    /// A run is not always the whole collection: a port orders against its own
    /// side and nothing else, which is what `in_run` picks out.
    ///
    /// This is the same rearrangement the server performs, so a move applied
    /// here as it is sent lands exactly where the server is about to put it. A
    /// reorder is not a value being set but a whole run being renumbered, and
    /// two ends renumbering it differently is a strip that jumps when the word
    /// comes back.
    pub(crate) fn reorder(&mut self, id: I, delta: i32, in_run: impl Fn(&T) -> bool) -> bool {
        let Ok(delta) = isize::try_from(delta) else {
            return false;
        };

        // Read off `data`, which is already in order, so the run arrives in the
        // order it is being looked at rather than in one worked out again here.
        let mut run = self
            .data
            .iter()
            .filter(|&item| in_run(item))
            .map(|item| *item.id())
            .collect::<Vec<_>>();

        let Some(from) = run.iter().position(|other| *other == id) else {
            return false;
        };

        // Past either end is the end: a drag carried further than the run is
        // long is still a drag onto the last place in it.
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
    /// How many times each target's peak marker has been dropped.
    ///
    /// **A counter compared by both sides**, like the transport's seek
    /// generation and a lane's arrangement: a marker is *ballistics*, held in
    /// whichever component is drawing it, and one target is drawn by several at
    /// once — the strip's meter, its readout, a surface cell. A reset that only
    /// reached the thing pressed would drop the number and leave the line
    /// floating above it, which is one reading disagreeing with itself.
    ///
    /// So nothing is pushed anywhere: this moves, and every meter notices on
    /// its next frame, which it is already drawing.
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
    ///
    /// The press is on one readout and the answer is the target's, because a
    /// held peak *is* the target's: the number and the line in the meter beside
    /// it are the same reading drawn twice.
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
    /// The sum of each measured cycle squared; see [`GlobalTimings::deviation`].
    pub(crate) sum_squares: u64,
    pub(crate) count: u64,
    pub(crate) min: u64,
    pub(crate) max: u64,
    pub(crate) health: GlobalHealth,
}

/// What the graph clock is doing, mirrored from the server.
///
/// Held as the wire event rather than unpacked into a model of its own: every
/// field is a reading with nothing derived from it, and the one thing the UI
/// does compute, the latency a quantum amounts to, needs two of them together.
pub(crate) type GlobalClock = api::GraphClockEvent;

/// Whether livemix starts with the desktop session, mirrored from the server.
///
/// Held as the wire event for the same reason the clock is: both readings come
/// from outside livemix and neither has anything derived from it. The server
/// re-reads it rather than remembering it, so this follows a change made in the
/// desktop's own startup settings as readily as one made here.
pub(crate) type GlobalAutostart = api::AutostartEvent;

/// The playhead, and where takes are written.
///
/// Two clocks in one value, deliberately. `directory` and the flags in
/// `transport` arrive on their own state event, which is rare; the *position*
/// arrives with the meters, sixty times a second, and is written straight into
/// the same struct so that a button and the ruler beside it are never drawn
/// from two different instants.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct GlobalTransport {
    pub(crate) transport: TransportState,
    /// The generation the server was last seen at when this browser seeked, if
    /// it has not been seen to move since.
    ///
    /// **The playhead is the one thing here with no attribution to fall back
    /// on.** Every other report is stamped with the channel that caused it and
    /// dropped by whoever asked; the position rides the sixty-a-second meter
    /// frame, which is a broadcast with no origin, so a seek was reverted by the
    /// very next frame and again by each one after it until the server caught
    /// up — a playhead that snapped back and forth for the two or three frames
    /// it took, worst while dragging, when a seek is sent continuously.
    ///
    /// So a frame is followed once it is answering the seek: while this is set,
    /// the position and the seek generation are this browser's, and everything
    /// else about the transport still comes from the frame.
    ///
    /// It holds the *server's* generation rather than the one asked for, so any
    /// change unsticks it — a seek from another browser included. Waiting for a
    /// particular number would be waiting forever the moment two browsers seek,
    /// which is a playhead frozen for the life of the page.
    seeking: Option<u32>,
    /// Where the server is writing recordings, as it resolved it. Empty on a
    /// machine with nowhere to write, which is what the settings page reports
    /// rather than offering a path that does not exist.
    pub(crate) directory: String,
}

impl GlobalTransport {
    /// Take a transport off the meter frame.
    ///
    /// See [`GlobalTransport::seeking`] for why the position is not simply
    /// assigned along with the rest of it.
    pub(crate) fn absorb(&mut self, transport: TransportState) {
        let settled = match self.seeking {
            Some(was) => transport.generation != was,
            None => true,
        };

        if settled {
            self.seeking = None;
            self.transport = transport;
        }

        // Otherwise the frame is dropped whole rather than merged. It was built
        // before the command this browser sent had been applied, so it is stale
        // in *every* respect and not only about the position: stopping with
        // "return on stop" is a flag and a seek together, and a frame merged for
        // its flags alone put the transport back to rolling for the two or three
        // frames it took the server to answer.
        //
        // Nothing can be stuck here for long. Any seek, from any browser, moves
        // the generation and settles it; and `TransportUpdated` restates the
        // transport once a second regardless.
    }

    /// Note that this browser has just asked the playhead to move.
    ///
    /// Called with the generation the server was last reporting, which is what
    /// is watched for a change; a second seek before the first is answered
    /// keeps the original, since that is still the value a change would be a
    /// change from.
    fn seeked(&mut self, served: u32) {
        self.seeking.get_or_insert(served);
    }
}

/// Where the server is listening and where else it could, mirrored from it.
///
/// Held as the wire event like the two above, and for a reason of its own: every
/// part of it is something only the server can answer. Which addresses this
/// machine has is not a question a browser can ask, and *which* of them livemix
/// is actually on is not something the page can read off its own location: a
/// dev build reaches it through a proxy on another port entirely.
pub(crate) type GlobalServer = api::ServerEvent;

/// DSP health counters, mirrored from the backend as the glitches counted over
/// the last [`api::HEALTH_WINDOW`] windows: the last minute.
///
/// Worked out by the server rather than by each browser, so that the system tray
/// reports the same number: it is the only thing watching when none of them are,
/// and two readings of one counter that disagree are worse than one.
///
/// Held as the wire event for the same reason the clock is: it is a reading
/// arrived at elsewhere, with nothing derived from it here that
/// [`api::HealthEvent`] does not already answer.
pub(crate) type GlobalHealth = api::HealthEvent;

impl GlobalTimings {
    /// The accumulators on their own, which is the form everything reading this
    /// window wants it in.
    ///
    /// There is no `average` or `deviation` here: the DSP panel reads a
    /// [`api::TimingSample`] whether it is showing one column of the chart, a
    /// merge of the lot, or (through this) the live second, so the arithmetic
    /// lives there once and this only has to hand over what it was measured
    /// from.
    ///
    /// The health counters are deliberately left out: here they are a running
    /// total since the last clear, and a `TimingSample` carries what happened
    /// under one window. This does not join the history: the server says what
    /// does, and it is the only side that can work the delta out.
    pub(crate) fn sample(&self) -> api::TimingSample {
        api::TimingSample {
            sum: self.sum,
            sum_squares: self.sum_squares,
            count: self.count,
            min: self.min,
            max: self.max,
            health: api::HealthEvent::default(),
            // And the devices for the same reason: what each of them has done
            // *under one window* is the server's difference to take, and the
            // live reading is a set of running totals.
            devices: Vec::new(),
        }
    }
}

/// Deliberately not `Debug`: it now holds the socket and the requests in flight
/// over it, neither of which has a useful rendering or wants one.
struct GlobalState {
    configs: RefCell<BTreeMap<ConfigKey, api::Value>>,
    /// The settings of the session this client has joined, kept apart from the
    /// machine's own so that leaving a session can drop all of them at once
    /// without having to know which is which.
    session_configs: RefCell<BTreeMap<ConfigKey, api::Value>>,
    sessions: RefCell<BTreeMap<SessionId, Session>>,
    /// How many clients each session is holding. A session nobody is in is
    /// absent rather than zero.
    session_presence: RefCell<BTreeMap<SessionId, u32>>,
    ports: RefCell<ById<PortId, Port>>,
    buses: RefCell<ById<BusId, Bus>>,
    dcas: RefCell<ById<DcaId, Dca>>,
    /// The recording tracks, in the order their lanes are drawn.
    tracks: RefCell<ById<TrackId, Track>>,
    /// The recordings the takes play stretches of.
    ///
    /// Beside the tracks rather than inside them, because a recording belongs to
    /// no lane in particular: after a cut two takes name one, and a copy may put
    /// those two on different lanes.
    recordings: RefCell<HashMap<RecordingId, Recording>>,
    /// What the playhead is doing, and where takes are written.
    ///
    /// The flags and the directory arrive on their own event; the *position*
    /// arrives sixty times a second with the meters and is written straight in.
    transport: RefCell<GlobalTransport>,
    timings: RefCell<GlobalTimings>,
    /// What each device the backend has open has had to put up with, and put the
    /// desk through, since it was opened.
    ///
    /// Beside the timings because it is read beside them and arrives on the same
    /// tick, and on the same topic for the same reason. Empty on a backend with
    /// one clock for the whole of itself, which has nothing per device to say.
    device_health: RefCell<Vec<api::DeviceHealth>>,
    /// Every window the server is keeping, oldest first: the last hour, handed
    /// over whole when this client connected and appended to once a second
    /// since. Held here rather than in the DSP window, because the window is
    /// closed most of the time and a history that only accumulated while
    /// somebody was watching would be empty exactly when it was opened to be
    /// looked at.
    timings_history: RefCell<VecDeque<api::TimingSample>>,
    /// The server's sequence number for `timings_history.front()`.
    ///
    /// What lets the chart be zoomed into a stretch of the past and stay there.
    /// A view held as an index from the front of the ring would slide one window
    /// to the left every second as the oldest is dropped, carrying whatever was
    /// zoomed into off the edge within a minute of arriving at it.
    timings_first: Cell<u64>,
    clock: RefCell<GlobalClock>,
    /// The control livemix is waiting to learn a MIDI mapping onto, or `None`
    /// for nothing.
    ///
    /// Held rather than asked for, and *the server's answer* rather than this
    /// browser's own: arming is a mode the server is in, so a second browser
    /// draws the same control as waiting. See `livemix::shared::midi`.
    midi_learn: RefCell<Option<api::ControlAddress>>,
    /// Where every configured link to another livemix stands.
    ///
    /// The server's answer and not this browser's guess: a link is a fact about
    /// the machine, and two browsers watching one desk see the same thing. Every
    /// peer is in it, including one nothing has tried yet, so a reader never has
    /// to decide what an absence means.
    peers: RefCell<Vec<api::PeerLink>>,
    /// What every joined machine is currently sharing.
    ///
    /// **Live rather than stored**, unlike the subscriptions beside it in the
    /// config: this is what the far ends said while their links were up. A
    /// subscribed device that is not in here is one whose machine is not
    /// currently reachable, which is drawn greyed exactly as an unplugged local
    /// device is.
    shared_devices: RefCell<Vec<api::SharedDevice>>,
    autostart: RefCell<GlobalAutostart>,
    server: RefCell<GlobalServer>,
    graph_links: RefCell<BTreeMap<GraphLinkId, GraphLink>>,
    // What livemix can see of the PipeWire graph, held as it arrived: these
    // are the server's own observations, so there is nothing for this model to
    // decide and nothing to restate. Ordered by id, which is the order the
    // daemon built the graph in.
    graph_nodes: RefCell<BTreeMap<GlobalId, api::GraphNode>>,
    graph_ports: RefCell<BTreeMap<GlobalId, api::GraphPort>>,
    // Links onto livemix's ports that livemix did not make, keyed the way a
    // patchbay cell is keyed so a cell is one lookup rather than a walk.
    foreign_links: RefCell<HashMap<(PortId, u32, GlobalId), GlobalId>>,
    plugins: RefCell<Plugins>,
    /// The next identifier this model will draw for itself, on one that names
    /// its own.
    ///
    /// **Creating is the one edit a client does not apply** — the server names
    /// the thing and reports it back unattributed
    /// (`SharedState::notify_created`), which is right for a browser and leaves
    /// a model with *no* server behind it unable to create anything at all: the
    /// request queues on a channel that never opens and the press does nothing.
    /// The manual's demos are exactly that model
    /// (`crate::components::demo`), so a detached one draws its own.
    ///
    /// `None` on every model with a connection, which is all of them but those.
    naming: Cell<Option<u64>>,
    /// The socket every request is made over, and with it the channel naming
    /// this browser to the server for as long as it stays connected. That name
    /// comes back on everything the server reports, which is what lets this
    /// client recognise its own work.
    ///
    /// Kept here rather than beside the model because no request builder ever
    /// leaves the model: a mutation is built and sent inside one call, so the
    /// borrow never outlives it.
    channel: RefCell<ws::Channel>,
    /// Requests asked for before there was a channel to send them over, in the
    /// order they were asked for.
    ///
    /// A channel is allocated by the server, so there is a round trip between
    /// the socket coming up and this client having a name, and the server
    /// starts announcing state the moment it accepts the connection, which puts
    /// the first request this client makes inside that gap. They wait here
    /// rather than going out over the bare socket, because a request sent
    /// without a channel comes back unattributed and would be applied here a
    /// second time. Waiting costs a round trip; the alternative costs the one
    /// guarantee the channel exists for.
    pending: RefCell<VecDeque<Pending>>,
    /// What can be watched, one part of the model at a time.
    ///
    /// Split this finely because the alternative was one counter for all of it,
    /// and a timings tick once a second then re-rendered every mixer strip on
    /// screen. What a notification carries is whatever makes the reader's job
    /// easy (the port that moved, the host whose chain changed), and nothing
    /// where there is nothing useful to say.
    ports_changed: Rc<Topic<Change<PortId>>>,
    order_changed: Rc<Topic<()>>,
    buses_changed: Rc<Topic<Change<BusId>>>,
    /// A DCA moved, appeared, went, or picked up a strip. Membership rides the
    /// same topic as the fader: a strip changing hands is a change to the DCA,
    /// and the only thing that draws either is the DCA's own strip.
    dcas_changed: Rc<Topic<Change<DcaId>>>,
    /// A track moved, appeared, went, or one of its takes did. The takes ride
    /// the same topic as the lane for the reason a DCA's assignments ride its
    /// own: the only thing that draws either is the lane.
    tracks_changed: Rc<Topic<Change<TrackId>>>,
    /// The transport started, stopped or was seeked.
    ///
    /// Not where the playhead *is*: that arrives with the meters and is drawn
    /// from `GlobalSamples`, which is already re-rendered at frame rate. A topic
    /// firing sixty times a second would be every listener redrawing for a
    /// number they are reading anyway.
    transport_changed: Rc<Topic<()>>,
    plugins_changed: Rc<Topic<Change<ChainHost>>>,
    graph_changed: Rc<Topic<()>>,
    sessions_changed: Rc<Topic<()>>,
    /// One application-level setting, named so a reader can ignore the rest.
    config_changed: Rc<Topic<Change<ConfigKey>>>,
    clock_changed: Rc<Topic<()>>,
    midi_learn_changed: Rc<Topic<()>>,
    peers_changed: Rc<Topic<()>>,
    shared_devices_changed: Rc<Topic<()>>,
    autostart_changed: Rc<Topic<()>>,
    server_changed: Rc<Topic<()>>,
    timings_changed: Rc<Topic<()>>,
    /// A new connection, and with it a new channel. Anything holding a
    /// registration with the server has to ask for it again.
    connection_changed: Rc<Topic<()>>,
    /// Requests still waiting on a reply, held because dropping the handle
    /// cancels it. Each removes itself as it answers.
    requests: RefCell<HashMap<u64, ws::Request>>,
    next_request: Cell<u64>,
    /// Where a failed request is reported. Held here so that a component asking
    /// the model to change something does not also have to carry the plumbing
    /// for being told it did not work.
    errors: ErrorSink,
}

impl GlobalState {
    /// Put one request on the wire, over the channel that must already be open.
    ///
    /// Takes the state by `Rc` rather than `&self` because a deferred request is
    /// a closure outliving the call that made it, and this is what it runs.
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

        // Dropping the handle cancels the reply, so it is held until one comes.
        // A send over a socket that is not up answers before there is anything
        // to hold, which is why this asks rather than assuming.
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
///
/// Every mutation is a method here rather than a request a component builds for
/// itself, which is what makes it possible to tell a change this client made
/// from one that arrived: the model performed the local half itself, and the
/// server reports the remote half stamped with the channel below. A component
/// that could reach the socket directly would be a change the model never saw.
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
    ///
    /// For the manual's demos, and see [`GlobalState::naming`] for why they
    /// need it: every other edit already works on a model with no channel,
    /// because a mutator applies locally and sends second. A creation is the
    /// exception — the server names the thing — and this is that one gap
    /// closed rather than a second kind of model.
    #[inline]
    pub(crate) fn detached(errors: ErrorSink) -> Self {
        let state = GlobalState::new(errors);
        state.naming.set(Some(1));

        Self {
            state: Rc::new(state),
        }
    }

    /// Draw the next identifier, on a model that names its own.
    ///
    /// `None` on one with a server behind it, which is what puts every caller
    /// back on the ordinary path without having to ask what kind of model it
    /// is holding.
    fn name_one(&self) -> Option<u64> {
        let next = self.state.naming.get()?;
        self.state.naming.set(Some(next + 1));
        Some(next)
    }

    /// Point the model at a freshly opened channel.
    ///
    /// A channel is opened per connection, so this happens again on every
    /// reconnect and never carries the same identifier twice. The epoch moves
    /// with it, since that is the only thing anything holding a registration
    /// with the server can watch to know it has to ask again.
    pub(crate) fn set_channel(&mut self, channel: ws::Channel) {
        let open = channel.id() != ws::ChannelId::NONE;
        *self.state.channel.borrow_mut() = channel;

        // Taken out from under the borrow before any of it runs, because sending
        // is what these do and a send is free to ask for another.
        let waiting = self
            .state
            .pending
            .borrow_mut()
            .drain(..)
            .collect::<Vec<_>>();

        if open {
            // In the order they were asked for, and before anything sent after
            // this, so deferring changes when a request goes out and nothing
            // about the order they arrive in.
            for send in waiting {
                send(&self.state);
            }

            // Said after the queue has gone out, so anything re-registering in
            // response is behind whatever was already asked for.
            self.state.connection_changed.emit(());
        }

        // Otherwise the channel has gone rather than arrived, and `waiting` is
        // dropped here: the connection those requests belonged to is over, and
        // everything the server holds is restated on the way back.
    }

    /// The channel naming this browser, or [`ws::ChannelId::NONE`] before one
    /// has been opened.
    ///
    /// Read to recognise the server reporting a change this client asked for.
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

    /// Wait for the next thing a control surface sends and map it onto
    /// `control`, or stop waiting.
    ///
    /// The three jobs every mutator here has: applied, announced, and then sent.
    /// It was written as the third alone, on the reasoning that arming is a mode
    /// the *server* is in and a browser guessing at it would only be corrected a
    /// moment later — which is true of every setting in this file and is not how
    /// any of them work. **A change this client made is never reported back to
    /// it**: the server stamps every report with the channel that caused it and
    /// a client drops its own, so a write that only sent left the surface that
    /// made it as the one place the change never reached. See
    /// [`crate::App::reload_configs`], which says the same thing about settings.
    #[inline]
    pub(crate) fn set_midi_learn(&self, control: Option<api::ControlAddress>) {
        *self.state.midi_learn.borrow_mut() = control;
        self.midi_learn_changed();

        self.send(Message::UpdatingMix, api::SetMidiLearnRequest { control });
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
    ///
    /// Everything that reaches the server goes through here, so nothing this
    /// client asks for can be sent unattributed, and nothing can be lost for
    /// having been asked too early.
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
    ///
    /// Private on purpose. Everything a component can ask for is a named method
    /// below, so that changing the model and telling the server about it cannot
    /// come apart, and so that the model always knows a change is in flight.
    ///
    /// `message` is what a failure is reported as. Carried per mutation rather
    /// than reported as one flat "request failed", because what somebody was
    /// doing when it broke is most of what makes the report worth showing.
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
        // Applied here as it goes; see `set_port_analyze`. A crosspoint in the
        // matrix is a control whose whole appearance is the value it is setting,
        // so one that does not reach this copy is a cell that will not toggle.
        //
        // The route is *created* if it is not there yet, exactly as the server
        // does it: ticking a cell on a pairing that has never been routed is
        // the ordinary way to make a route, and a lookup that gave up when it
        // found nothing was a new link appearing everywhere except here.
        //
        // The source's width is read before the buses are borrowed, because it
        // comes from the ports.
        let from = self
            .ports()
            .borrow()
            .get(&from_port)
            .map_or(1, |port| port.kind.channels());

        let changed = match self.buses().borrow_mut().get_mut(&bus_id) {
            Some(bus) => {
                let to = bus.kind.channels();
                let input = bus.inputs.entry(from_port).or_default();

                // Whether the route carries anything is the map's to say, not a
                // flag of its own; an unset map routes everything, so it has to
                // be resolved before it can be asked. The server decides it the
                // same way, from the same two widths.
                let enabled = !channels.resolve(from, to).is_empty(from, to);

                // Both, always: `|` rather than `||`, or a map that changed
                // while the flag did not would go unannounced.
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
        // See `set_bus_input_channels`, including the creation. A destination
        // carries no fader and no enabled flag: the map is the whole of what it
        // is, so an empty one delivers nothing and there is nothing else to set.
        //
        // **Whether the row was there is part of the change.** `ChannelMap`'s
        // default *is* `AUTO`, so making a route at the natural fold writes the
        // value a defaulted entry already holds — and comparing only the values
        // answers "nothing moved" while having just created the row. Nothing
        // then emits the topic, and the button that made the route does not
        // light: the first of the three bugs in "Changing something from the
        // browser", exactly.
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
    ///
    /// The three jobs in order, exactly as every other mutator here: apply,
    /// emit, send. A direct out is held on its source, so the topic is the
    /// source's — the matrix reads the route off that row.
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
                // **Whether the row was there is part of the change**, and it is
                // asked before the entry is made: a route wired at the natural
                // fold writes the value a defaulted row already holds, so the
                // values alone answer "nothing moved" while having just created
                // it — and the button that made the route does not light.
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
    ///
    /// The three jobs in order, like every mutator here. It **makes** the row if
    /// there is none, exactly as the assignment beside it does and as the server
    /// does: a tap chosen on a route that is not wired yet is what it will read
    /// the moment it is.
    #[inline]
    pub(crate) fn set_port_output_insertion(
        &self,
        from_port: PortId,
        to_port: PortId,
        insertion: Insertion,
    ) {
        let changed = match self.ports().borrow_mut().get_mut(&from_port) {
            Some(port) => {
                // Assigning nothing, so that choosing a point does not wire the
                // route; see the server's own mutator for why that is what an
                // empty map means here.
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
    ///
    /// Nothing is applied locally: the server names the link, so there is
    /// nothing to put in the model until it says what it called it. That report
    /// is one of the few it sends back to whoever asked, for exactly that
    /// reason.
    pub(crate) fn add_graph_link(&self, port: PortId, channel: u32, rule: Rule) {
        // A detached model names it here, because nothing else will. Enabled,
        // which is what the server makes a new one: a rule somebody has just
        // asked for is not one they have also switched off.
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
    ///
    /// Applied here as it is sent, like every other edit to something that
    /// already exists: the re-broadcast is attributed and dropped by whoever
    /// asked, so this copy is the only record of the rule until somebody else's
    /// browser hears about it.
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
    ///
    /// A rule that took a while to get right is worth keeping while it is not
    /// wanted, which is the whole reason a link has this switch rather than
    /// only a bin.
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
    ///
    /// **Nothing is applied here**, unlike every other mutator on this type,
    /// because nothing about the model changes: the rule is what it was and the
    /// links it made are the server's to report. What comes back is the runtime
    /// links the reconciler publishes, which is what the patchbay draws.
    ///
    /// Deleting the rule and writing it out again is what this took, and that is
    /// the reason it exists: a link the daemon refused is one livemix cannot
    /// tell from a link on its way, and nothing else gives up the belief that it
    /// was made.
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
        // round: the server names the link, so it is reported back rather than
        // applied here; see `add_graph_link`.
        if self.graph_links().borrow_mut().remove(&id).is_some() {
            self.graph_changed();
        }

        self.send(
            Message::UpdatingGraphLinks,
            api::RemoveGraphLinkRequest { id },
        );
    }

    /// Put an effect into one of the visible gaps in a host's chain.
    ///
    /// The one chain edit whose *subject* cannot be applied here as it goes:
    /// the server names the plugin, so there is nothing to put in the model
    /// until it says what it called it. That report is the one it does send
    /// back to whoever asked (`ClientEvent::PluginAdded`), precisely because of
    /// this.
    ///
    /// The arrangement around it is still applied, though, and has to be: the
    /// chain is restated to everyone *except* whoever asked, so this copy is
    /// the only one that will ever open the gap the new plugin is about to
    /// arrive in. Left closed, the new plugin lands holding a number one of its
    /// neighbours also holds, and the two sort by identifier: the effect
    /// appearing on the wrong side of its neighbour on the one screen that
    /// asked for it.
    pub(crate) fn add_plugin(
        &self,
        host: ChainHost,
        kind: PluginKind,
        insertion: Insertion,
        position: u32,
    ) {
        // Normalized to one of the two chains for the reason `place_plugin`
        // does it: a gap opened against `PreFaderEffects` and a plugin restated
        // against `PreFader` are the same side counted twice.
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
        // Gone here as it goes; see `remove_port`. The chain is re-stated to
        // everyone else, but never to us, so this copy is the only one that will
        // ever drop it.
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
    ///
    /// Every drop goes through here, because a drop is one gesture. What
    /// differs is only what can be applied locally, and that follows the rule
    /// the whole frontend follows: a move is a rearrangement of things this
    /// copy already holds, so it happens here as it is sent; a copy is a plugin
    /// the *server* names, so all this copy can do is open the gap it will land
    /// in. See `add_plugin`, which is the same split.
    pub(crate) fn place_plugin(
        &self,
        from: ChainHost,
        plugin_id: PluginId,
        to: ChainHost,
        insertion: Insertion,
        position: u32,
        transfer: api::Transfer,
    ) {
        // Normalized to one of the two chains, as the server does before
        // placing: aiming at `PreFaderEffects` and being re-stated against
        // `PreFader` would be the same plugin in two places.
        let chain = insertion.to_chain();

        let changed = match transfer {
            // A drop back into the chain it came from is a reorder, and has to
            // be: `place` takes an index back when something travels toward the
            // tail of its own side, which a detach-then-attach has already
            // spent.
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
            // Both ends of a move, so the strip it left redraws without it. The
            // two are the same host for a reorder, and `Change::One` twice for
            // one host is one redraw either way.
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
        // A link to the strip the plugin runs on is not a link. The server says
        // the same; saying it here too keeps the control from showing a source
        // that is about to come back as none.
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
    ///
    /// Applied here as it goes; see `set_port_analyze`. An output the plugin
    /// does not declare is refused by the server, so it is refused here too:
    /// applying it locally would show a chain reading something that is about to
    /// come back reading the main output again.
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
    ///
    /// Applied here as it goes; see `set_port_analyze`. **Not a bypass**: the
    /// plugin runs either way, its detector reads and its taps deliver. Off is
    /// an effect in a send — it works on the signal and hands the result
    /// somewhere else, and the strip carries on with what it was carrying.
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
    ///
    /// Applied here as it goes; see `set_port_analyze`. The link exists once it
    /// has been named and the map is what decides whether anything reaches the
    /// destination, exactly as on the output side of a bus, so a row is added
    /// rather than removed when a tap is broken.
    pub(crate) fn set_plugin_tap(
        &self,
        host: ChainHost,
        plugin_id: PluginId,
        output: u8,
        to_port: PortId,
        channels: ChannelMap,
    ) {
        // A tap into the port the plugin runs on is a feedback path, and the
        // server refuses one. Saying the same here keeps the grid from showing a
        // tick that is about to disappear.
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
    ///
    /// Applied here as it goes; see `set_port_analyze`. Knob-rate, so the
    /// server coalesces a burst into one re-broadcast attributed to us and
    /// dropped, which makes this copy the *only* record of where the fader
    /// was left.
    ///
    /// It has to be, because this request carries all three values at once and
    /// the surface reads the other two out of this copy when it sends any one
    /// of them. A drag that never landed here left the model holding the gain
    /// from before it, and the next press of mute or solo sent that stale gain
    /// back alongside the flag it meant to change, so the server was told, in
    /// so many words, to put the fader back where it had been. The fader
    /// jumping to its pre-drag position on an unrelated press is what that
    /// looks like from the outside.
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

        // An exclusive solo clears every other one, and the server does that
        // too, but its answer comes back on the coalesced re-broadcast, which
        // is attributed to whoever asked and dropped by them. So the strip that
        // was pressed would light up here and the ones it cancelled would stay
        // lit, on this screen only, until something else made the server speak
        // unattributed. Applying it locally is the whole of the fix, and it is
        // the same rule every other mutator on `Global` follows.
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
    ///
    /// Decoded on demand rather than kept beside the model: this is read once
    /// per solo press, and a copy would be one more thing to keep in step with
    /// the payload every observer already has.
    #[inline]
    pub(crate) fn solo_config(&self) -> api::SoloConfig {
        self.configs()
            .borrow()
            .get(&api::SoloConfig::KEY)
            .and_then(api::SoloConfig::decode)
            .unwrap_or_default()
    }

    /// Whether anything at all is soloed.
    ///
    /// The *switch*, on any strip that has one — both sides of the graph, every
    /// bus, every send and every DCA. A strip that reads as soloed only because
    /// a DCA riding it is has no switch of its own, and the DCA's own is what
    /// stands for it here; see [`Global::clear_other_solos`].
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
    ///
    /// Through [`Global::update_state`] per strip rather than by writing the
    /// model and sending one request, because there is no request that says
    /// "none of it": solo is a switch on a fader, and clearing it is that fader
    /// being moved. Going through the ordinary mutator is also what gets the
    /// three jobs done for each of them — applied here, announced on its topic,
    /// and sent — which a walk of its own would have to repeat.
    pub(crate) fn clear_solos(&self) {
        // Collected before anything is written: `update_state` borrows each of
        // these maps in turn, and a walk still holding one would find it
        // borrowed on the first press.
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
    ///
    /// The *switch*, not the folded result: a strip that reads as soloed only
    /// because a DCA riding it is has nothing of its own to clear, and clearing
    /// that DCA on its behalf would take every other strip under it out too.
    /// The DCA's own switch stands for that, and is cleared in the same walk.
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
        // synchronously, and one of them reading the model it was just told
        // about would find it still borrowed.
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
        // Applied here as it goes; see `set_port_analyze`. Knob-rate, so this
        // copy is what the control reads back while it is being dragged: the
        // server coalesces a burst into one re-broadcast, and that one is
        // attributed to us and dropped like any other.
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
    ///
    /// The whole set is sent, so the local copy is read to build it, which is
    /// the same reason `update_state` carries three values and the same trap:
    /// a set built from a copy that never received the last press puts that
    /// press back. Applied here as it goes; see `set_port_trim`.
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

        // Nothing to send for a port this client has never heard of: the set
        // would be built from a default rather than from what the port is.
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
        // Applied here as it goes; see `set_port_config`. This one is also what
        // decides whether the analyzer window is on screen at all, so a change
        // that never reached this copy is a button that does nothing.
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
    ///
    /// The signal is asked for here and nowhere else, because a port's is fixed
    /// for its life; see [`api::Signal`].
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
    ///
    /// Nothing comes back and nothing is expected to: it changes no state, so
    /// there is no event to wait for and nothing on the surface to redraw. See
    /// [`api::MidiPanicRequest`].
    #[inline]
    pub(crate) fn midi_panic(&self) {
        self.send(Message::UpdatingMix, api::MidiPanicRequest);
    }

    /// Whether any port on this desk carries MIDI.
    ///
    /// What decides whether the panic button is drawn at all: a button that can
    /// do nothing is furniture, and an audio-only desk has no use for one. The
    /// same argument the transport bar's own bars readout is absent under.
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
    ///
    /// Half of what decides whether a take is captured; each track on the strip
    /// carries the other half. Arming a strip that has no track makes one on the
    /// server, named after the strip — which is a creation, so there is nothing
    /// to apply locally for it and the announcement comes back unattributed.
    pub(crate) fn set_strip_record(&self, target: TrackTarget, record: bool) {
        // **The button is a proxy, so pressing it arms the lanes here too.**
        //
        // Applying the flag alone is only half of what the press means, and the
        // other half never arrives: the server reports each lane it armed
        // attributed to whoever asked, so the browser that pressed drops it and
        // the tracks window goes on showing the lanes disarmed until a reload.
        // See `SharedState::set_strip_record`, which is the rule this mirrors.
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

        // The flag itself is set outright rather than derived from the lanes
        // above, because arming a strip that has none makes one — and that lane
        // is the server's to name, so until it arrives there is nothing here to
        // derive from. Deriving would put the button out again for a round trip
        // on the one press that most needs to look like it worked.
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
    ///
    /// `None` makes a lane with no tap: somewhere to put takes that is pointed
    /// at something later, which is the same state a lane is left in when its
    /// strip goes away.
    ///
    /// Send only: the server names it *and* titles it after the strip, so there
    /// is nothing this copy can put in its model until it is told. That report
    /// comes back unattributed, which is the one case a client hears about its
    /// own request.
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
    ///
    /// `None` disconnects it. The lane keeps its takes — which is the whole
    /// reason a lane can be detached rather than removed — and records and
    /// plays nothing until it is pointed somewhere again.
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

        // Both ends, as the server does: moving the last armed lane off a
        // channel has to put that channel's button out, and the channel it
        // joins has to light up.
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
    ///
    /// Apply, emit, send, in that order, like every mutator here: the server's
    /// own report is attributed and dropped by this browser, so this is the only
    /// announcement the press gets on the surface that made it.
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

            // The button on the mixer is this lane's arm seen from the other
            // side, and it is *derived* — so it is derived here as well. The
            // server's own answer comes back attributed and is dropped by this
            // browser, which is why the button did not move on the screen that
            // armed the lane.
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
    ///
    /// The mirror of `SharedState::sync_strip_record`, and it has to exist for
    /// the reason every local apply here does: what the server works out is
    /// reported attributed and dropped by whoever asked, so this is the only
    /// announcement the press gets on the surface that made it.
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
    ///
    /// All three together, for the reason [`Global::update_state`] carries gain,
    /// mute and solo together: they are coalesced at knob rate, and the local
    /// copy is the *only* record of where the control was left, because the
    /// re-broadcast that follows is attributed and dropped by whoever asked.
    ///
    /// **These are the lane's own switches**, not the tapped strip's; see
    /// [`api::SetTrackStateRequest`].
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
    ///
    /// Applied here as it goes, like every other edit to a take: the report of
    /// it is attributed and dropped by whoever asked, so the local copy is the
    /// only record this surface will get.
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
        // Applied here as it goes, like every other removal: a lane left on
        // screen after the press that removed it is the button that does
        // nothing, and this one is worse than most because it is the press that
        // deletes recordings.
        let target = self.tracks().borrow().get(&track_id).and_then(|t| t.target);

        if self.tracks().borrow_mut().remove(&track_id).is_some() {
            self.track_changed(Change::One(track_id));

            // Removing the last armed lane on a channel puts that channel's
            // button out, here as on the server: left lit it promises a take
            // will be made where there is nothing left to make one.
            if let Some(target) = target {
                self.sync_strip_record(target);
            }
        }

        self.send(Message::UpdatingMix, api::RemoveTrackRequest { track_id });
    }

    /// Move a track within the lanes.
    pub(crate) fn reorder_track(&self, track_id: TrackId, delta: i32) {
        // Through `reorder` rather than by writing an order: `ById` keeps itself
        // sorted and `values()` is what the window draws straight off, so a new
        // number written without a re-sort is a drag that redraws nothing.
        //
        // One run, like buses and DCAs: every lane is drawn in the same column.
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

            // Where it actually ends up, so that a lane that has gone leaves the
            // take where it is rather than losing it — the same fallback the
            // server applies, and the two have to agree or the take arrives back
            // somewhere this copy never drew it.
            let to = to.filter(|to| tracks.get(to).is_some()).unwrap_or(track_id);

            let moved = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .is_some_and(|s| !s.recording && (set(&mut s.at, Some(at)) || to != track_id));

            if moved && to != track_id {
                // Taken out and put back rather than edited in place: a lane
                // owns its takes, so crossing is exactly this.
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
                // **Both lanes**, because both have to redraw: the one it left
                // is a lane with a take missing from it, which nothing else is
                // going to tell it.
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
    ///
    /// Bounded here as well as on the server, and it has to be: this is the copy
    /// the surface draws from until the report comes back, so a client that
    /// allowed a drag past the end of the recording would show a take longer
    /// than the audio and then watch it snap back.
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
                    if s.recording || (s.at == at && s.offset == offset && s.len == len) {
                        return false;
                    }

                    s.at = at;
                    s.offset = offset;
                    s.len = len;
                    true
                });

            if changed {
                self.track_changed(Change::One(track_id));
            }
        }

        // **Sent only when asked to**, unlike every other mutator here.
        //
        // A resize is a *drag*: pulling an edge across a bar is dozens of
        // pointer events, and sending each one puts dozens of requests on the
        // wire for one gesture — and, worse, dozens of steps in the edit
        // history, so undoing a resize would take as many presses as the hand
        // made moves. The surface follows the pointer from the local model
        // above; the wire hears once, when the edge is let go.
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
    ///
    /// **Sent and not applied**, unlike every other edit here — the copy is a
    /// row the *server* names, so there is nothing this copy of the model can
    /// put down until it is told what the new take is called. It is the same
    /// exception every creation makes, and it is safe for the same reason:
    /// nothing here can be a newer opinion about something that does not exist
    /// yet. See `SharedState::notify_created`.
    /// Step back through the history of take edits, or forward.
    ///
    /// **Nothing is applied here**, unlike every other mutator on this type. A
    /// client cannot work out what a step will do — the history is the server's
    /// precisely so that a removed take's audio is held on the disk for as long
    /// as it could still come back — so there is nothing to apply, and what the
    /// step turns out to be arrives unattributed, like a creation.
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
    ///
    /// Applied here as well as sent, the way every mutator here is: the
    /// re-broadcast is attributed and dropped by whoever asked, so this is the
    /// only announcement the press gets on the surface that made it.
    ///
    /// See [`reordered`] for the one line the surface has to agree with while a
    /// drag is still deciding what to send.
    ///
    /// The whole lane is renumbered, which is what the server does too — the two
    /// arithmetics have to agree or the take jumps back a round trip later.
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
    ///
    /// Send only for the *second half*, which the server names, and applied
    /// locally for the first, whose length this copy already knows how to
    /// shorten. That split is the same one an added plugin makes: what can be
    /// arranged locally is, and what has to be named is waited for.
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

                    s.len = at - s.at;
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
    ///
    /// The one thing about a take that is *asked for* rather than broadcast: a
    /// minute of stereo summarises to a couple of hundred kilobytes, and a take
    /// being recorded is restated four times a second. Pushing it would be the
    /// wire carrying the same waveform over and over to say that it had grown.
    ///
    /// Answers an empty waveform for a take with no readable file rather than an
    /// error, so a lane draws a flat block instead of refusing to draw at all.
    pub(crate) fn snippet_peaks(
        &self,
        snippet_id: SnippetId,
        from: u32,
        to: u32,
        bucket: u32,
        on_peaks: Callback<PeaksTail>,
    ) {
        self.when_open(move |state| {
            let key = state.next_request.get();
            state.next_request.set(key.wrapping_add(1));

            let weak = Rc::downgrade(state);

            let request = state
                .channel
                .borrow()
                .request()
                .body(api::SnippetPeaksRequest {
                    snippet_id,
                    from,
                    to,
                    bucket,
                })
                .on_raw_packet(Callback::from(
                    move |result: Result<ws::RawPacket, ws::Error>| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };

                        state.requests.borrow_mut().remove(&key);

                        match result.and_then(|packet| packet.decode::<api::SnippetPeaksResponse>())
                        {
                            Ok(response) => on_peaks.emit(PeaksTail {
                                first: response.first as usize,
                                bucket: response.bucket,
                                channels: response.channels,
                                origin: response.origin,
                                min: response.min,
                                max: response.max,
                            }),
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

    /// Ask what one keyed table's row actually holds.
    ///
    /// Asked for rather than broadcast, exactly as a take's waveform is: every
    /// one of these rows is already on the wire as the typed events that carry
    /// the model, and the stored form of them is wanted only while somebody is
    /// looking at it.
    ///
    /// A row that is not there answers `false` with nothing in it, which is not
    /// the same as a row whose every setting is still its default; see
    /// [`api::RawConfigResponse`].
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
    ///
    /// Applied locally so the button lights on the press rather than on the
    /// round trip, which on a transport is the difference between a control that
    /// feels connected and one that does not. What the server sends back is the
    /// same answer, attributed and dropped.
    /// The tracks settings, as stored.
    ///
    /// Read out of the model on each ask rather than decoded once and kept,
    /// which is the rule every setting here follows: a local write and somebody
    /// else's arrive by the same door and there is no second copy to go stale.
    pub(crate) fn tracks_config(&self) -> api::TracksConfig {
        self.configs()
            .borrow()
            .get(&api::TracksConfig::KEY)
            .and_then(api::TracksConfig::decode)
            .unwrap_or_default()
    }

    /// What this server was asked to be: where it listens, whether it is a
    /// satellite, and how much it writes down.
    ///
    /// Decoded on each ask, like the two above and for the same reason. The
    /// settings page reads the same row through its props, because it is handed
    /// every setting it draws; this is for the readers that are not that page —
    /// the log window, which owns one field of it and has no props at all.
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

            // The same rules the server applies, and they have to be: this is
            // the copy the surface draws from until the report comes back, so a
            // second opinion here would be a button that changed its mind a
            // round trip later. See `SharedState::set_transport`.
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

                    // The server decides this from the stored setting; applied
                    // here too so the playhead does not jump a round trip after
                    // the button was pressed. Read from the model rather than
                    // held, like every other setting on this surface.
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
                    // A seek ends a take, exactly as it does on the server: the
                    // frames either side of it are not contiguous and one file
                    // cannot hold both.
                    t.recording = false;
                    t.position = position;
                    t.generation = t.generation.wrapping_add(1);

                    // **Moving the playhead is choosing where the pass begins**,
                    // so it is what stopping comes back to. Left where it was,
                    // "return on stop" took you back to the start of the pass
                    // *before* the one you had just aimed — the playhead moved,
                    // and the one setting that is about where the playhead goes
                    // did not notice.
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
    ///
    /// States the membership rather than toggling it, so pressing the same thing
    /// on two surfaces at once settles on one answer instead of cancelling out.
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
    ///
    /// One mutator for every kind of strip, because [`ControlTarget`] names
    /// exactly the four things that carry a solo switch. Applied here as it
    /// goes; see `set_port_analyze`.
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
        // Applied here as it goes; see `set_port_analyze`. A strip only orders
        // against its own side, which is what the server sorts too.
        let changed = self
            .ports()
            .borrow_mut()
            .reorder(port_id, delta, |port| port.direction == direction);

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
        // Applied here as it goes; see `set_port_analyze`. This one also decides
        // where the analyzer reads from, the meter and the spectrum sharing one
        // tap, so a change that never reached this copy would move neither.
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
        // Applied here as it goes; see `set_port_analyze`. What the layout took
        // with it (the routes that no longer have a channel to land on) is the
        // server's to work out, and arrives as its own events.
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
        // Gone here as it goes; see `set_port_config`. What it took with it
        // (its routes, its chain) is the server's to work out, and arrives as
        // its own events.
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

    /// Store one application-level setting, for the machine or for the session
    /// this client has joined.
    ///
    /// Applied here as it goes, because the server does not report a change back
    /// to whoever made it: this copy is the only one that will ever hold it
    /// until something else writes the same key or the connection is remade.
    pub(crate) fn set_config(&self, key: ConfigKey, value: api::Value, scope: api::ConfigScope) {
        let stored = match scope {
            api::ConfigScope::Global => self.configs(),
            api::ConfigScope::Session => self.session_configs(),
        };

        stored.borrow_mut().insert(key, value.clone());

        // Announced as well as stored, for the same reason it is stored at all:
        // nothing is coming back to announce it. Whoever keeps one of these
        // settings decoded is watching this topic, so leaving it out is the
        // surface that made the change being the one place it does not reach.
        self.config_changed(Change::One(key));

        self.send(
            Message::UpdatingConfig,
            api::SetConfigRequest { key, value, scope },
        );
    }

    /// Forget one application-level setting.
    ///
    /// The three jobs a mutator has, like every other: applied here, announced
    /// on the same topic a write is, and then sent. A removal that only *sent*
    /// would leave the browser that asked for it holding the one copy of a
    /// setting that no longer exists anywhere.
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
            api::RemoveConfigRequest { key, scope },
        );
    }

    /// Write the graph's forced quantum and rate now, or release either with
    /// `None`.
    ///
    /// Not a setting: this moves the graph for every application sharing it, and
    /// nothing about it is stored.
    ///
    /// **Both together, because Apply is one press.** Each write re-drives every
    /// driver in the graph, so sending them apart would be two re-drives with a
    /// moment in between where half of what was asked for is in force.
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
        // Resolved through `SampleTarget::tap` on the way out, so a view asking
        // about a plugin registers at the one point a plugin has whatever it
        // happened to pass. The sampler keys the frame the same way, which is
        // what stops the two from ever naming different points for the same
        // spectrum.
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
        // Applied here as it goes, exactly as `remove_port` is: the server's
        // report is attributed to whoever asked and dropped by them, so without
        // this the picker the button was pressed in goes on offering a session
        // that is gone, on that one screen and nowhere else.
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
        // See `remove_session`, and `set_port_config` for the same three steps
        // on a strip. A name reaching every other browser and not the one that
        // typed it is the third of the three bugs in "Changing something from
        // the browser": it works everywhere except here.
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
    ///
    /// Nothing moves here. The server decides which session this client is
    /// actually in, which is what makes a remembered session that no longer
    /// exists land on the default one rather than on nothing at all.
    #[inline]
    pub(crate) fn join_session(&self, session_id: SessionId) {
        self.send(
            Message::UpdatingSession,
            api::JoinSessionRequest { session_id },
        );
    }

    /// Make a session, and hand back which one it turned out to be.
    ///
    /// The only mutation with an answer worth waiting for: the server picks a
    /// name that is not already taken, and the identifier is not something the
    /// caller could work out from the events that follow.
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
    ///
    /// **The one write this client makes that is not about the session it is
    /// looking through**, and the only one it cannot apply to its own model:
    /// what a session holds reaches only the clients in it, so there is nothing
    /// here to change and nothing coming back to say it did. Which is why the
    /// answer is waited for at all — see [`api::SendToSessionRequest`]: a
    /// *move* is this and then the ordinary unmaking, in that order, so a
    /// session that went away between the press and the write does not take the
    /// arrangement with it.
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
    ///
    /// What is true afterwards is what the platform reports back on the poll,
    /// not what was asked for here.
    #[inline]
    pub(crate) fn set_autostart(&self, enabled: bool) {
        self.send(
            Message::UpdatingConfig,
            api::SetAutostartRequest { enabled },
        );
    }

    /// Ask the server to stop and start again from the executable on disk.
    ///
    /// The one edit with no local half to it, and the only one that cannot be
    /// reported back: the socket carrying the report is one of the things that
    /// goes. What the caller does about that (waiting for the new address to
    /// answer and going there) is the caller's, because only it knows where
    /// livemix is expected to come back.
    #[inline]
    pub(crate) fn restart(&self) {
        self.send(Message::UpdatingConfig, api::RestartRequest);
    }

    /// Ask the server to show its log directory on its own machine.
    ///
    /// Nothing local happens, and nothing comes back but the acknowledgement: a
    /// folder is opened where livemix is running, which is where the files are.
    /// A page open from another machine reads the path out of
    /// [`GlobalServer::logs`] instead.
    #[inline]
    pub(crate) fn open_logs(&self) {
        self.send(Message::UpdatingConfig, api::OpenLogsRequest);
    }

    /// Ask for whatever the server has logged since `after`.
    ///
    /// Asked for rather than broadcast, and polled by the one window showing it;
    /// see [`api::LogsRequest`] for why a log that pushed itself could feed
    /// itself. Nothing here is kept in the model: the tail belongs to the window
    /// reading it, so closing the window is the whole of forgetting it.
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

    /// Ask the desk to throw away everything it has kept about MIDI traffic.
    ///
    /// The log lives on the desk (`livemix`'s `shared::monitor`), so a window
    /// cannot clear itself: it would fill straight back up on the next poll,
    /// and every other window would be untouched. The answer carries where the
    /// numbering now stands; see [`api::ClearMidiMonitorResponse`] for why that
    /// is worth a response rather than an `Empty`.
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

    /// Ask for whatever the desk's devices have sent since `after`, and what
    /// each of them is doing now.
    ///
    /// The log's own shape, one request for both halves; see
    /// [`api::MidiMonitorRequest`]. Nothing here is kept in the model either:
    /// what a monitor holds belongs to the window reading it.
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
    ///
    /// The local write is the point. A gesture is often several edits computed
    /// from what the one before it left behind (removing a band is a whole
    /// band's worth of writes and then the new count), and reading the server's
    /// copy between them would give the state before any of it. An unchanged
    /// setting is never broadcast, so a second removal computed from a stale
    /// copy would re-send a count the server already holds and hear nothing
    /// back, leaving a band on screen that had been asked away.
    ///
    /// What is stored is what the server stores: it normalizes through the same
    /// descriptor, so its report replaces this with an identical value.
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

        // The write above is not an announcement. Today the only thing reading a
        // parameter back is the editor that moved it, which redraws on its own
        // message, but that is a fact about who happens to be looking, not
        // about the model, and a second surface drawing the same value would be
        // the "button does nothing" bug with nothing here to have caused it.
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
    ///
    /// The two put back together, which is the one thing that has to be done in
    /// several places now that they are separate — drawing a take, resizing one,
    /// and deciding whether one can be played at all.
    pub(crate) fn recording_of(&self, snippet_id: SnippetId) -> Option<Recording> {
        let recording_id = self
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.recording_id))?;

        self.recordings().borrow().get(&recording_id).cloned()
    }

    /// The playhead, and where takes are written.
    #[inline]
    pub(crate) fn transport(&self) -> &RefCell<GlobalTransport> {
        &self.state.transport
    }

    /// Which track a take is on.
    ///
    /// A walk over the lanes, for the reason the server keeps takes inside the
    /// lane they belong to: nothing ever wants a take without wanting to know
    /// which lane it is in.
    pub(crate) fn track_of(&self, snippet_id: SnippetId) -> Option<TrackId> {
        self.state
            .tracks
            .borrow()
            .values()
            .find(|t| t.snippets.contains_key(&snippet_id))
            .map(|t| t.id)
    }

    /// Where a take currently sits on the transport.
    ///
    /// Read back rather than carried in a drag, because a drag of several takes
    /// moves each of them by one *delta* — so what each one lands on is its own
    /// place plus that, and the drag has no business holding a copy of every
    /// place it started from.
    pub(crate) fn snippet_at(&self, snippet_id: SnippetId) -> Option<u64> {
        self.state
            .tracks
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.at))
    }

    /// Where a take sits and how long it is.
    ///
    /// Both together because snapping needs both: a take may land on something
    /// by either edge, and the second edge is the first plus this.
    pub(crate) fn snippet_span(&self, snippet_id: SnippetId) -> Option<(u64, u64)> {
        self.state
            .tracks
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id).map(|s| (s.at, s.len)))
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
    ///
    /// A position in the history is named by this rather than by where it sits
    /// in the ring, so that something looking at a stretch of it goes on looking
    /// at the same stretch as the ring rolls forward.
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
    ///
    /// The cap is the client's own: the server never says how many it is
    /// keeping, so a browser left open for a day would otherwise grow a day of
    /// them while the server held an hour.
    ///
    /// `first` is trusted over what this side had counted to. It is the server's
    /// numbering that both ends agree on, and a client that missed a broadcast
    /// has a gap in its ring rather than a shorter history: carrying on from
    /// its own count would put every window after the gap one place too early
    /// and quietly shift the whole chart.
    pub(crate) fn push_timings(&self, first: u64, samples: Vec<api::TimingSample>) {
        let mut history = self.state.timings_history.borrow_mut();

        // A run that does not carry on from where the last one stopped means
        // windows this client never saw. Everything it holds is still true, but
        // it is no longer next to what has just arrived, and appending anyway
        // would draw an hour with a piece missing out of the middle of it and
        // say nothing about that.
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
    ///
    /// A reply is placed by two numbers that mean different things: `first` says
    /// where it sits in the *take*, and `origin` where it sits in the
    /// *recording*. A take cut or resized under a request in flight is one whose
    /// buckets have been renumbered, so an answer about a different stretch
    /// altogether can land on the index this leaves off at — and glued on, the
    /// drawing then holds two stretches of the file as though they ran together.
    /// Both are asked, because either one alone can be satisfied by accident.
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

        // And an answer that continues the *index* while naming audio from
        // somewhere else, which is a take re-cut while the request was out.
        // Replaced rather than appended: what came back is a summary of a
        // different stretch, and it says so.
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
    ///
    /// What it is watching for is the thing that changes the mix from a window
    /// that may not be open, so missing any one of the places a solo switch
    /// lives is the lamp being dark while the mix is not the mix.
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
