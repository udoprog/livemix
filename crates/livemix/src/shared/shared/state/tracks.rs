use super::super::*;

/// The three things about a track the audio thread has to know, together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TrackState {
    pub(crate) armed: bool,
    pub(crate) gain: f32,
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
}

impl Default for TrackState {
    /// A track that has just been created: audible at unity, and not armed.
    #[inline]
    fn default() -> Self {
        Self {
            armed: false,
            gain: 1.0,
            muted: false,
            soloed: false,
        }
    }
}

/// What a lane plays, as one number.
pub(crate) fn arrangement_of(snippets: &BTreeMap<SnippetId, Snippet>) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    for snippet in snippets.values() {
        if snippet.recording {
            continue;
        }

        snippet.id.hash(&mut hasher);
        snippet.recording_id().hash(&mut hasher);
        snippet.at.hash(&mut hasher);
        snippet.offset().hash(&mut hasher);
        snippet.len().hash(&mut hasher);
        snippet.ord.hash(&mut hasher);
        snippet.muted.hash(&mut hasher);
    }

    hasher.finish()
}

/// One step through the history of take edits.
#[derive(Debug, Clone, Encode, Decode)]
#[musli(Text, tag = "type")]
pub(crate) enum Undo {
    RestoreSnippet {
        track_id: TrackId,
        snippet: Box<Snippet>,
    },
    PlaceSnippet {
        track_id: TrackId,
        snippet_id: SnippetId,
        at: u64,
        ord: u32,
        parts: Vec<Part>,
        muted: bool,
    },
    DropSnippet {
        snippet_id: SnippetId,
    },
    RestoreTrack {
        track: Box<StoredTrack>,
    },
    DropTrack {
        track_id: TrackId,
    },
    Batch(Vec<Undo>),
}

/// A lane as a step holds it: plain data, and everything needed to build it
/// back.
#[derive(Debug, Clone, Encode, Decode)]
pub(crate) struct StoredTrack {
    pub(crate) id: TrackId,
    order: u32,
    name: String,
    color: [u8; 4],
    text_color: [u8; 4],
    pub(crate) target: Option<TrackTarget>,
    insertion: Insertion,
    channels: ChannelMap,
    feed: Option<api::TrackFeed>,
    fold: api::Fold,
    armed: bool,
    gain: f32,
    muted: bool,
    soloed: bool,
    height: u32,
    snippets: Vec<Snippet>,
}

/// A colour as four bytes, and back.
#[inline]
fn colour_bytes(color: api::Color) -> [u8; 4] {
    [color.red(), color.green(), color.blue(), color.alpha()]
}

#[inline]
fn colour_of([r, g, b, a]: [u8; 4]) -> api::Color {
    api::Color::new(r, g, b, a)
}

impl StoredTrack {
    pub(crate) fn of(track: &Track) -> Self {
        Self {
            id: track.id,
            order: track.order,
            name: track.name.clone(),
            color: colour_bytes(track.style.color),
            text_color: colour_bytes(track.style.text_color),
            target: track.target,
            insertion: track.insertion,
            channels: track.channels,
            feed: track.feed,
            fold: track.fold,
            armed: track.state.armed,
            gain: track.state.gain,
            muted: track.state.muted,
            soloed: track.state.soloed,
            height: track.height,
            snippets: track.snippets.values().cloned().collect(),
        }
    }

    pub(crate) fn into_track(self) -> Track {
        Track::from_state(
            self.id,
            self.order,
            self.name,
            Style::new(colour_of(self.color), colour_of(self.text_color)),
            self.target,
            self.insertion,
            self.channels,
            self.feed,
            self.fold,
            TrackState {
                armed: self.armed,
                gain: self.gain,
                muted: self.muted,
                soloed: self.soloed,
            },
            self.height,
            self.snippets.into_iter().map(|s| (s.id, s)).collect(),
        )
    }
}

/// Where the history has got to.
#[derive(Debug, Default, Encode, Decode)]
pub(crate) struct History {
    pub(crate) steps: Vec<Undo>,
    pub(crate) at: usize,
}

impl History {
    /// Every recording the history could still bring back.
    pub(crate) fn recordings(&self, into: &mut std::collections::HashSet<RecordingId>) {
        fn walk(step: &Undo, into: &mut std::collections::HashSet<RecordingId>) {
            match step {
                Undo::RestoreSnippet { snippet, .. } => {
                    into.insert(snippet.recording_id());
                }
                Undo::Batch(steps) => {
                    for step in steps {
                        walk(step, into);
                    }
                }
                Undo::RestoreTrack { track } => {
                    for snippet in &track.snippets {
                        into.insert(snippet.recording_id());
                    }
                }
                Undo::PlaceSnippet { .. } | Undo::DropSnippet { .. } | Undo::DropTrack { .. } => {}
            }
        }

        for step in &self.steps {
            walk(step, into);
        }
    }

    /// Whether there is a step either way.
    #[inline]
    pub(crate) fn can_undo(&self) -> bool {
        self.at > 0
    }

    #[inline]
    pub(crate) fn can_redo(&self) -> bool {
        self.at < self.steps.len()
    }
}

/// One recording track: somewhere to put a take of one strip, and somewhere to
/// hear it back from.
#[derive(Debug, Clone)]
pub struct Track {
    pub(crate) id: TrackId,
    pub(crate) order: u32,
    pub(crate) name: String,
    pub(crate) style: Style,
    pub(crate) target: Option<TrackTarget>,
    pub(crate) insertion: Insertion,
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
    pub(crate) state: TrackState,
    pub(crate) height: u32,
    pub(crate) snippets: BTreeMap<SnippetId, Snippet>,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) arrangement: Arc<AtomicU64>,
}

impl Track {
    /// A track that has just been created, taking the default state.
    #[inline]
    pub(crate) fn new(
        id: TrackId,
        order: u32,
        name: String,
        target: Option<TrackTarget>,
        insertion: Insertion,
    ) -> Self {
        Self::from_state(
            id,
            order,
            name,
            Style::default(),
            target,
            insertion,
            ChannelMap::AUTO,
            None,
            api::Fold::default(),
            TrackState::default(),
            0,
            BTreeMap::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(crate) fn from_state(
        id: TrackId,
        order: u32,
        name: String,
        style: Style,
        target: Option<TrackTarget>,
        insertion: Insertion,
        channels: ChannelMap,
        feed: Option<api::TrackFeed>,
        fold: api::Fold,
        state: TrackState,
        height: u32,
        snippets: BTreeMap<SnippetId, Snippet>,
    ) -> Self {
        Self {
            id,
            order,
            name,
            style,
            target,
            insertion,
            channels,
            feed,
            fold,
            state,
            height,
            control: AtomicTrack::shared(state),
            arrangement: Arc::new(AtomicU64::new(arrangement_of(&snippets))),
            snippets,
        }
    }

    /// Store one configuration value, reporting whether it changed anything.
    /// See [`Bus::set_config`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_string() {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Height => match value.as_i64() {
                Some(height) => {
                    let height = height.clamp(0, i64::from(u32::MAX)) as u32;

                    if height == self.height {
                        return false;
                    }

                    self.height = height;
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// This track's configuration, as it would be stored.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        if let ConfigField::Height = field {
            return (self.height > 0).then(|| Value::i64(i64::from(self.height)));
        }

        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            _ => return None,
        };

        Some(Value::from(value))
    }

    /// Where this lane's playback is summed in: its feed, or its tap.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.insertion)),
        }
    }

    /// Where this track's takes end on the transport, in frames.
    pub(crate) fn end(&self) -> u64 {
        self.snippets
            .values()
            .map(|s| s.at.saturating_add(s.len()))
            .max()
            .unwrap_or(0)
    }
}

/// **One stretch of one recording, inside a take.**
pub use api::SnippetPart as Part;

/// One take, or one piece of one.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct Snippet {
    pub(crate) id: SnippetId,
    pub(crate) at: u64,
    pub(crate) ord: u32,
    pub(crate) recording: bool,
    pub(crate) muted: bool,
    pub(crate) parts: Vec<Part>,
}

/// One recording: a file on the disk, and what it holds.
#[derive(Debug, Clone)]
pub struct Recording {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) rate: u32,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) started: u64,
}

impl Snippet {
    /// One take of one recording, which is what everything that is not a
    /// crossfade makes.
    pub(crate) fn one(
        id: SnippetId,
        recording_id: RecordingId,
        at: u64,
        offset: u64,
        len: u64,
        ord: u32,
        recording: bool,
    ) -> Self {
        Self {
            id,
            at,
            ord,
            recording,
            muted: false,
            parts: vec![api::parts::whole(recording_id, offset, len)],
        }
    }

    /// **How long the take is**, which is how far its longest part reaches.
    /// Derived rather than kept: a length stored beside the parts is a length
    /// that can disagree with them, and a crossfade moves parts about.
    #[inline]
    pub(crate) fn len(&self) -> u64 {
        api::parts::len(&self.parts)
    }

    /// The recording this take plays, where it plays only one. The first part's
    /// otherwise, which is what names a take that has been crossfaded: it is the
    /// one the take begins in.
    #[inline]
    pub(crate) fn recording_id(&self) -> RecordingId {
        api::parts::recording_id(&self.parts)
    }

    /// Where the take begins inside the recording it begins in.
    #[inline]
    pub(crate) fn offset(&self) -> u64 {
        api::parts::offset(&self.parts)
    }

    /// Where this take ends on the transport, in frames.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.at.saturating_add(self.len())
    }

    /// Whether this take covers `position` on the transport.
    #[inline]
    pub(crate) fn covers(&self, position: u64) -> bool {
        position >= self.at && position < self.end()
    }

    /// **How long the take being written has got to.** A take is one part while
    /// it is being recorded -- there is nothing to cross it with until it has
    /// stopped -- so this is that part's length and nothing else's.
    pub(crate) fn set_recorded_len(&mut self, frames: u64) {
        if let Some(part) = self.parts.first_mut() {
            part.len = frames;
        }
    }

    /// **Divide what the take plays at `at` frames from its start**, keeping the
    /// head and answering what the tail plays.
    pub(crate) fn split_parts(&mut self, at: u64) -> Vec<Part> {
        api::parts::split(&mut self.parts, at)
    }

    /// **What the take plays, moved and trimmed as one.** The head part gives up
    /// or takes back frames of its own recording and the tail part's length
    /// follows, so a crossfade in the middle keeps its overlap and the parts
    /// stay in step with each other.
    pub(crate) fn set_stretch(&mut self, offset: u64, len: u64) {
        api::parts::set_stretch(&mut self.parts, offset, len);
    }
}

/// Where a take sits in the recording it names.
pub(crate) struct Placement {
    pub(crate) file: String,
    pub(crate) format: api::SampleFormat,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) recording: bool,
}

const ARMED_BIT: u64 = 1 << 32;
const TRACK_MUTED_BIT: u64 = 1 << 33;
const TRACK_SOLOED_BIT: u64 = 1 << 34;

/// A lock-free mirror of a [`TrackState`].
#[derive(Debug)]
pub struct AtomicTrack {
    bits: AtomicU64,
}

impl AtomicTrack {
    #[inline]
    fn pack(state: TrackState) -> u64 {
        let mut bits = u64::from(state.gain.to_bits());

        if state.armed {
            bits |= ARMED_BIT;
        }

        if state.muted {
            bits |= TRACK_MUTED_BIT;
        }

        if state.soloed {
            bits |= TRACK_SOLOED_BIT;
        }

        bits
    }

    /// Create a new shared mirror seeded with `state`.
    #[inline]
    pub(crate) fn shared(state: TrackState) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(Self::pack(state)),
        })
    }

    /// Store the latest state.
    #[inline]
    pub(crate) fn store(&self, state: TrackState) {
        self.bits.store(Self::pack(state), Ordering::Relaxed);
    }

    /// Load the latest state.
    #[inline]
    pub(crate) fn load(&self) -> TrackState {
        let bits = self.bits.load(Ordering::Relaxed);

        TrackState {
            gain: f32::from_bits(bits as u32),
            armed: bits & ARMED_BIT != 0,
            muted: bits & TRACK_MUTED_BIT != 0,
            soloed: bits & TRACK_SOLOED_BIT != 0,
        }
    }
}
