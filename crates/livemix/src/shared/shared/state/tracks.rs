use super::super::*;

mod project_file;
pub(crate) use self::project_file::ProjectFile;

/// How many pitches the piano roll may have waiting for one audio pass. Far
/// past any chord a hand plays between two passes; see
/// [`SharedState::audition_note`].
const AUDITIONS: usize = 256;

/// **One thing the piano roll has asked the audio pass for, and who asked.**
///
/// `owner` is the connection the request arrived on, which is what a held pitch
/// belongs to. It is not the lane and not the desk session: two browsers open
/// on the same lane each hold their own pitches, and either one closing is a
/// reason to let go of that one's and of nothing else.
///
/// [`Self::Gone`] is what a connection cannot send for itself. A browser closed,
/// reloaded or dropped by the network while a key is down never gets to send
/// the release, and the desk-side releases answer the lane moving rather than
/// the client going - so the loss is queued as its own thing and the pass turns
/// it into the note-offs only the pass knows are still down.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Auditioned {
    /// One pitch struck on a lane, or released where `velocity` is zero.
    Note {
        owner: usize,
        track: TrackId,
        note: u8,
        velocity: u8,
    },
    /// Everything `owner` is still holding, let go of because `owner` is gone.
    Gone { owner: usize },
}

#[cfg(test)]
mod outcome_tests {
    fn desk() -> crate::Shared {
        let config = crate::config::Config::new();
        let storage = std::sync::Arc::new(crate::storage::Memory::new());
        crate::Shared::from_config(&config, storage).expect("a shared desk")
    }

    #[test]
    fn missing_track_edit_outcomes_are_typed() {
        let shared = desk();
        let state = shared.shared();
        let missing = api::SnippetId::new(99_999);
        let track = api::TrackId::new(99_999);

        assert_eq!(
            state.remove_track_outcome(track),
            Err(api::TrackActionRefusal::Missing)
        );
        assert_eq!(
            state.remove_snippet_outcome(missing),
            Err(api::TrackActionRefusal::Missing)
        );
        assert_eq!(
            state.remove_snippets_outcome(&[missing]),
            (0, vec![api::TrackActionRefusal::Missing])
        );
        assert_eq!(
            state.cut_snippet_outcome(missing, 1),
            Err(api::TrackActionRefusal::Missing)
        );
        assert_eq!(
            state.join_run_outcome(&[missing], api::FadeShape::default()),
            (0, vec![api::TrackActionRefusal::Missing])
        );
    }

    #[test]
    fn constructed_outcomes_cover_recording_cut_and_join_causes() {
        let shared = desk();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::Unknown).unwrap();
        let recording = api::RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 100,
            signal: api::Signal::Midi,
            container: crate::tracks::file::Container::Wav,
        };
        state.add_library_recording(recording, &imported, 0);
        let a = state.draw_take(recording, track, 0, 10, 48_000, 0).unwrap();
        let b = state
            .draw_take(recording, track, 10, 10, 48_000, 0)
            .unwrap();
        let c = state
            .draw_take(recording, track, 30, 10, 48_000, 0)
            .unwrap();
        assert_eq!(
            state.join_run_outcome(&[a, b], api::FadeShape::default()).0,
            1
        );
        state
            .inner
            .tracks
            .lock()
            .get_mut(&track)
            .unwrap()
            .snippets
            .get_mut(&c)
            .unwrap()
            .recording = true;
        assert_eq!(
            state.cut_snippet_outcome(c, 35),
            Err(api::TrackActionRefusal::Recording)
        );
        state
            .inner
            .tracks
            .lock()
            .get_mut(&track)
            .unwrap()
            .snippets
            .get_mut(&c)
            .unwrap()
            .recording = false;
        assert_eq!(state.cut_snippet_outcome(c, 35), Ok(()));
        assert_eq!(
            state.cut_snippet_outcome(c, 99),
            Err(api::TrackActionRefusal::Outside)
        );
        let other = state.add_track(None, api::Insertion::Unknown).unwrap();
        let d = state.draw_take(recording, other, 0, 10, 48_000, 0).unwrap();
        assert_eq!(
            state.join_run_outcome(&[a, d], api::FadeShape::default()).1,
            vec![api::TrackActionRefusal::DifferentTrack]
        );
        state
            .inner
            .tracks
            .lock()
            .get_mut(&other)
            .unwrap()
            .snippets
            .get_mut(&d)
            .unwrap()
            .recording = true;
        let same_lane_recording = state
            .draw_take(recording, track, 40, 10, 48_000, 0)
            .unwrap();
        state
            .inner
            .tracks
            .lock()
            .get_mut(&track)
            .unwrap()
            .snippets
            .get_mut(&same_lane_recording)
            .unwrap()
            .recording = true;
        assert_eq!(
            state
                .join_run_outcome(&[c, same_lane_recording], api::FadeShape::default())
                .1,
            vec![api::TrackActionRefusal::Recording]
        );
        state
            .inner
            .tracks
            .lock()
            .get_mut(&track)
            .unwrap()
            .snippets
            .get_mut(&same_lane_recording)
            .unwrap()
            .recording = false;
        let gap = state
            .draw_take(recording, track, 100, 10, 48_000, 0)
            .unwrap();
        assert_eq!(
            state
                .join_run_outcome(&[c, gap], api::FadeShape::default())
                .1,
            vec![api::TrackActionRefusal::NotAdjacent]
        );
        let adjacent = state.draw_take(recording, track, 35, 5, 48_000, 0).unwrap();
        let later_gap = state
            .draw_take(recording, track, 100, 5, 48_000, 0)
            .unwrap();
        let partial = state.join_run_outcome(&[c, adjacent, later_gap], api::FadeShape::default());
        assert_eq!(partial.0, 1);
        assert_eq!(partial.1, vec![api::TrackActionRefusal::NotAdjacent]);
        let removable = state.draw_take(recording, other, 20, 5, 48_000, 0).unwrap();
        assert_eq!(
            state.remove_snippets_outcome(&[removable, d, api::SnippetId::new(777_777)]),
            (
                1,
                vec![
                    api::TrackActionRefusal::Recording,
                    api::TrackActionRefusal::Missing
                ]
            )
        );
        assert_eq!(
            state.remove_snippet_outcome(d),
            Err(api::TrackActionRefusal::Recording)
        );
        assert_eq!(
            state.remove_track_outcome(other),
            Err(api::TrackActionRefusal::Recording)
        );
    }

    #[tokio::test]
    async fn placing_library_recording_keeps_metadata_and_is_undoable() {
        let shared = desk();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::Unknown).unwrap();
        let recording = api::RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 2,
            format: api::SampleFormat::Float32,
            frames: 960,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };
        state.add_library_recording(recording, &imported, 123);
        state.name_recording(recording, "library.wav".into());
        {
            let mut recordings = state.inner.recordings.lock();
            let row = recordings.get_mut(&recording).unwrap();
            row.folder = "archive".into();
            row.revision = 7;
        }
        state.add_recording_history(
            recording,
            api::RecordingHistoryAction::Checked,
            api::RecordingHistoryOutcome::Succeeded,
            None,
        );
        let before = state.recording(recording).unwrap();

        let snippet = state
            .place_library_recording(recording, track, 480)
            .expect("library recording should be placeable");
        let after = state.recording(recording).unwrap();
        assert_eq!(after.file, before.file);
        assert_eq!(after.name, before.name);
        assert_eq!(after.folder, before.folder);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.history, before.history);
        assert_eq!(after.frames, before.frames);
        let placed = state.tracks().lock()[&track].snippets[&snippet].clone();
        assert_eq!(placed.parts[0].recording_id, recording);
        assert_eq!(placed.at, 480);
        assert_eq!(placed.parts[0].len, imported.frames);
        assert!(state.undo_result().await.applied);
        assert!(state.tracks().lock()[&track].snippets.is_empty());
        let after_undo = state.recording(recording).unwrap();
        assert_eq!(after_undo.file, before.file);
        assert_eq!(after_undo.name, before.name);
        assert_eq!(after_undo.folder, before.folder);
        assert_eq!(after_undo.revision, before.revision);
        assert_eq!(after_undo.history, before.history);
    }

    /// **A recording counts as modified when what it holds changes**: when
    /// its take ends, and when a repair or relink goes through. Renaming,
    /// filing, checking, rebuilding and refused repairs leave it alone.
    #[test]
    fn a_recording_is_modified_by_its_content_alone() {
        use api::RecordingHistoryAction as Action;
        use api::RecordingHistoryOutcome as Outcome;

        let shared = desk();
        let state = shared.shared();
        let recording = api::RecordingId::random();
        let imported = crate::tracks::import::Imported {
            rate: 48_000,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 96_000,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };
        state.add_library_recording(recording, &imported, 1_000);
        state.name_recording(recording, "take.wav".into());

        let modified = || {
            state
                .library_recordings()
                .into_iter()
                .find(|listed| listed.recording_id == recording)
                .map(|listed| listed.modified)
        };

        assert_eq!(modified(), Some(3_000));

        state
            .recordings()
            .lock()
            .get_mut(&recording)
            .unwrap()
            .folder = "Drums".into();

        for (at, action, outcome) in [
            (10_000, Action::Renamed, Outcome::Succeeded),
            (11_000, Action::Checked, Outcome::Succeeded),
            (12_000, Action::Rebuilt, Outcome::Succeeded),
            (13_000, Action::Repaired, Outcome::Failed),
            (
                14_000,
                Action::Relinked,
                Outcome::Refused(api::ActionRefusal::Missing),
            ),
        ] {
            let said = format!("{action:?}");
            state.add_recording_history_at(recording, at, action, outcome, None);
            assert_eq!(modified(), Some(3_000), "{said} counted");
        }

        state.add_recording_history_at(
            recording,
            20_000,
            Action::Repaired,
            Outcome::Succeeded,
            None,
        );
        assert_eq!(modified(), Some(20_000));

        state.add_recording_history_at(
            recording,
            30_000,
            Action::Relinked,
            Outcome::Succeeded,
            None,
        );
        assert_eq!(modified(), Some(30_000));
    }
}

impl Auditioned {
    /// The connection this belongs to.
    #[inline]
    pub(crate) fn owner(&self) -> usize {
        match *self {
            Self::Note { owner, .. } | Self::Gone { owner } => owner,
        }
    }
}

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
///
/// `notes` is how many times any MIDI take has been edited. A note edit changes
/// nothing about where a take sits, so without it the disk side would go on
/// playing back the copy of the `.lmid` it had already read: the whole point of
/// this number is that it moves whenever what the lane plays does.
pub(crate) fn arrangement_of(snippets: &BTreeMap<SnippetId, Snippet>, notes: u64) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();

    notes.hash(&mut hasher);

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
    /// A requested note change. Its inverse comes from the file rewrite, which
    /// can also displace a note another edit put at the requested onset.
    Notes {
        recording_id: RecordingId,
        remove: Vec<api::Note>,
        add: Vec<api::Note>,
    },
    Batch(Vec<Undo>),
}

impl Undo {
    /// Every recording this step could bring back onto a lane, every part of
    /// every take it holds included.
    fn recordings(&self, into: &mut HashSet<RecordingId>) {
        match self {
            Self::RestoreSnippet { snippet, .. } => {
                into.extend(snippet.parts.iter().map(|part| part.recording_id));
            }
            Self::RestoreTrack { track } => {
                track.recordings(into);
            }
            Self::Batch(steps) => {
                for step in steps {
                    step.recordings(into);
                }
            }
            Self::PlaceSnippet { parts, .. } => {
                into.extend(parts.iter().map(|part| part.recording_id));
            }
            Self::Notes { recording_id, .. } => {
                into.insert(*recording_id);
            }
            Self::DropSnippet { .. } | Self::DropTrack { .. } => {}
        }
    }
}

/// **A rewrite of a MIDI take's file that a history step has asked for.**
///
/// File work runs on a blocking task, with no tracks guard held. The returned
/// work describes the actual changes and is what history inverts.
pub(crate) struct NoteWork {
    recording_id: RecordingId,
    remove: Vec<api::Note>,
    add: Vec<api::Note>,
}

/// A lane as a step holds it: plain data, and everything needed to build it
/// back.
#[derive(Debug, Clone, Encode, Decode)]
pub(crate) struct StoredTrack {
    id: TrackId,
    order: u32,
    name: String,
    color: [u8; 4],
    text_color: [u8; 4],
    target: Option<TrackTarget>,
    insertion: Insertion,
    playback_insertion: Insertion,
    audio_layout: api::TrackAudioLayout,
    channels: ChannelMap,
    feed: Option<api::TrackFeed>,
    fold: api::Fold,
    capture: api::TrackCapture,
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
    /// Every recording a take on this lane plays.
    fn recordings(&self, into: &mut HashSet<RecordingId>) {
        for snippet in &self.snippets {
            into.extend(snippet.parts.iter().map(|part| part.recording_id));
        }
    }

    pub(crate) fn of(track: &Track) -> Self {
        Self {
            id: track.id,
            order: track.order,
            name: track.name.clone(),
            color: colour_bytes(track.style.color),
            text_color: colour_bytes(track.style.text_color),
            target: track.target,
            insertion: track.insertion,
            playback_insertion: track.playback_insertion,
            audio_layout: track.audio_layout,
            channels: track.channels,
            feed: track.feed,
            fold: track.fold,
            capture: track.capture,
            armed: track.state.armed,
            gain: track.state.gain,
            muted: track.state.muted,
            soloed: track.state.soloed,
            height: track.height,
            snippets: track.snippets.values().cloned().collect(),
        }
    }

    /// A live lane of this, under identifiers of its own.
    ///
    /// **A saved lane is built again rather than cloned.** `Track` holds the
    /// atomics the audio pass reads a lane's state through, and cloning one
    /// shares them: two lanes would move together. Minting the identifiers here
    /// too is what lets a project be opened while anything at all is on the
    /// timeline without a saved take landing on a live one's id.
    pub(crate) fn to_live_track(&self) -> Track {
        let mut stored = self.clone();
        stored.id = TrackId::random();

        for snippet in &mut stored.snippets {
            snippet.id = SnippetId::random();
        }

        stored.into_track()
    }

    /// This lane as it was saved, identifiers and all. What persistence reads
    /// a saved lane through, so that a project written and read back is the
    /// same lane rather than a renamed copy of one.
    pub(crate) fn to_track(&self) -> Track {
        self.clone().into_track()
    }

    fn into_track(self) -> Track {
        Track::from_state(
            self.id,
            self.order,
            self.name,
            Style::new(colour_of(self.color), colour_of(self.text_color)),
            self.target,
            self.insertion,
            self.playback_insertion,
            self.audio_layout,
            self.channels,
            self.feed,
            self.fold,
            self.capture,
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

/// What [`SharedState::assign_recording_owners`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OwnersAssigned {
    /// Recordings given an owner, or left unowned on the timeline.
    pub(crate) owned: usize,
    /// Copies made for a further project playing a recording.
    pub(crate) copies: usize,
    /// Projects whose saved takes were pointed at a copy.
    pub(crate) projects: usize,
    /// Recordings nothing played, given to Unsorted.
    pub(crate) unsorted: usize,
    /// Kept folders given to a project's Library.
    pub(crate) folders: usize,
}

/// **One project: a named, saved copy of the whole tracks state.**
///
/// Its lanes are held detached, as [`StoredTrack`] rather than [`Track`],
/// which is the same shape a removed lane waits in on the edit history. A
/// saved lane is written-down data: nothing plays it, no strip syncs to it,
/// and the audio pass cannot reach it until somebody opens the project it is
/// in.
///
/// The desk itself -- channels, faders, routing, plugins -- is deliberately not
/// here, and neither are the recordings. A project names recordings in the
/// Library and does not hold them.
#[derive(Debug, Clone)]
pub struct Project {
    pub(crate) id: ProjectId,
    pub(crate) name: String,
    pub(crate) saved: u64,
    /// The folder the project is filed in, empty for none.
    pub(crate) folder: String,
    pub(crate) tracks: Vec<StoredTrack>,
}

impl Project {
    /// A project of the lanes given, already detached.
    pub(crate) fn of(
        id: ProjectId,
        name: String,
        saved: u64,
        folder: String,
        tracks: Vec<StoredTrack>,
    ) -> Self {
        Self {
            id,
            name,
            saved,
            folder,
            tracks,
        }
    }

    /// How many takes this project holds, across every lane.
    pub(crate) fn takes(&self) -> usize {
        self.tracks.iter().map(|t| t.snippets.len()).sum()
    }

    /// This project as the library lists it.
    pub(crate) fn listed(&self) -> api::LibraryProject {
        api::LibraryProject {
            project_id: self.id,
            name: self.name.clone(),
            folder: self.folder.clone(),
            saved: self.saved,
            tracks: self.tracks.len() as u32,
            takes: self.takes() as u32,
        }
    }
}

/// Where the history has got to.
#[derive(Debug, Default, Encode, Decode)]
pub(crate) struct History {
    pub(crate) steps: Vec<Undo>,
    pub(crate) at: usize,
    #[musli(skip)]
    claim: Option<HistoryClaim>,
}

const HISTORY_MAGIC: &[u8] = b"livemix-history\0";
const HISTORY_VERSION: u32 = 1;

/// Keep the in-flight operation named while newer edits truncate or evict its
/// slot. The claim is runtime-only: disk work is never resumed from the cache.
#[derive(Debug)]
struct HistoryClaim {
    index: Option<usize>,
    step: Undo,
}

/// A batch can change some files and fail on others. The two halves belong on
/// opposite sides of the history cursor; neither describes the requested batch.
struct Applied {
    back: Option<Undo>,
    retry: Option<Undo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HistoryResult {
    pub applied: bool,
    pub partial: bool,
}

impl History {
    /// Every recording a step either way, or the one in flight, still names.
    fn recordings(&self, into: &mut HashSet<RecordingId>) {
        for step in &self.steps {
            step.recordings(into);
        }

        if let Some(claim) = &self.claim {
            claim.step.recordings(into);
        }
    }

    /// Whether there is a step either way.
    #[inline]
    fn can_undo(&self) -> bool {
        self.at > 0
    }

    #[inline]
    fn can_redo(&self) -> bool {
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
    pub(crate) playback_insertion: Insertion,
    pub(crate) audio_layout: api::TrackAudioLayout,
    pub(crate) channels: ChannelMap,
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
    pub(crate) capture: api::TrackCapture,
    pub(crate) state: TrackState,
    pub(crate) height: u32,
    pub(crate) snippets: BTreeMap<SnippetId, Snippet>,
    pub(crate) control: Arc<AtomicTrack>,
    pub(crate) arrangement: Arc<AtomicU64>,
}

impl Track {
    /// A track that has just been created, taking the default state. Its
    /// record and playback taps start equal: a track whose playback point
    /// silently differed from its record point by default would play a take
    /// back through processing it was not recorded through.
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
            insertion,
            api::TrackAudioLayout::MISSING,
            ChannelMap::AUTO,
            None,
            api::Fold::default(),
            api::TrackCapture::default(),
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
        playback_insertion: Insertion,
        audio_layout: api::TrackAudioLayout,
        channels: ChannelMap,
        feed: Option<api::TrackFeed>,
        fold: api::Fold,
        capture: api::TrackCapture,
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
            playback_insertion,
            audio_layout,
            channels,
            feed,
            fold,
            capture,
            state,
            height,
            control: AtomicTrack::shared(state),
            arrangement: Arc::new(AtomicU64::new(arrangement_of(&snippets, 0))),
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
            ConfigField::Name => match value.as_str().map(String::from) {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Color | ConfigField::TextColor => self.style.set_config(field, value),
            ConfigField::Height => match value.to_i64() {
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
            ConfigField::AudioLayout => {
                let Some(layout) = value.to_i64().and_then(api::TrackAudioLayout::from_stored)
                else {
                    return false;
                };
                if self.audio_layout == layout {
                    return false;
                }
                self.audio_layout = layout;
                true
            }
            ConfigField::PlaybackInsertion => match value.to_i64() {
                Some(insertion) => {
                    let insertion = Insertion::from_stored(insertion);

                    if insertion == self.playback_insertion {
                        return false;
                    }

                    self.playback_insertion = insertion;
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    /// Forget one stored colour, as [`Port::remove_config`] does. A lane has
    /// no strip layout.
    ///
    /// [`Port::remove_config`]: super::Port::remove_config
    pub(crate) fn remove_config(&mut self, key: ConfigKey) -> bool {
        match ConfigField::from_key(&key) {
            Some(field @ (ConfigField::Color | ConfigField::TextColor)) => self.style.forget(field),
            _ => false,
        }
    }

    /// This track's configuration, as it would be stored. Answers for every
    /// field [`Track::set_config`] takes, which a test in `state` holds.
    pub(crate) fn config(&self, field: ConfigField) -> Option<Value> {
        let value = match field {
            ConfigField::Name => self.name.clone(),
            ConfigField::Color | ConfigField::TextColor => self.style.config(field)?,
            ConfigField::Height => return Some(Value::i64(i64::from(self.height))),
            ConfigField::AudioLayout => return Some(Value::i64(self.audio_layout.to_stored())),
            ConfigField::PlaybackInsertion => {
                return Some(Value::i64(self.playback_insertion.to_stored()));
            }
            _ => return None,
        };

        Some(Value::from(value))
    }

    /// Where this lane's playback is summed in: its feed, or its own playback
    /// point on the strip it taps. Independent of [`Track::insertion`], which
    /// is where this lane *records* from -- the two used to be the same field,
    /// so a track with no explicit feed could not tap one point for capture
    /// and another for monitoring.
    #[inline]
    pub(crate) fn feeds(&self) -> Option<(TrackTarget, Insertion)> {
        match self.feed {
            Some(feed) => Some((feed.target, feed.insertion)),
            None => Some((self.target?, self.playback_insertion)),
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
    /// Called something of its own, or empty to fall back to the name of the
    /// recording it plays. Independent of every other take on the same
    /// recording -- a split take's two halves are separate ids and so keep
    /// separate names from the moment they part, even though each starts out
    /// carrying the name the whole take had.
    #[musli(default)]
    pub(crate) name: String,
}

/// One recording: a file on the disk, and what it holds.
///
/// `revision` counts the edits its notes have taken and is not stored: it is
/// how a browser hears that a `.lmid` it has already read has changed under it,
/// and a desk that has just started has read nothing yet.
#[derive(Debug, Clone)]
pub struct Recording {
    pub(crate) id: RecordingId,
    pub(crate) file: String,
    pub(crate) rate: u32,
    pub(crate) signal: api::Signal,
    pub(crate) channels: u8,
    pub(crate) format: api::SampleFormat,
    pub(crate) frames: u64,
    pub(crate) started: u64,
    pub(crate) revision: u64,
    /// What the Library calls it. While a take is being opened this is the
    /// strip that started it, which the name it is given is made from; see
    /// [`Recording::library_name`].
    pub(crate) name: String,
    /// The Library folder it is filed in, empty for the top.
    pub(crate) folder: String,
    /// The project that owns it, whose Library lists it, or `None` for an
    /// unowned recording.
    pub(crate) project: Option<ProjectId>,
    /// Taken out of the library on purpose (`crate::web::remove_recording`),
    /// with its file set aside rather than deleted. Left `true` on a
    /// recording still named by a take is exactly what leaves that take
    /// broken until the recording is restored: everything else about this
    /// row -- `file` included -- is kept exactly as it was, so the take
    /// still resolves an id, just not a file that is still there to read.
    pub(crate) removed: bool,
    /// When its notes were last edited, or 0 where they never have been.
    pub(crate) notes_edited: u64,
    /// A take being recorded straight to FLAC whose writer has not
    /// finished it yet; one still set at startup was cut short by a crash.
    pub(crate) unfinished: bool,
    pub(crate) history: Vec<api::RecordingHistoryEntry>,
}

impl Recording {
    /// **What the Library calls this recording**, or its file's own name
    /// where none was given. Empty while a live take has no file yet.
    pub(crate) fn library_name(&self) -> &str {
        match (self.file.as_str(), self.name.as_str()) {
            ("", _) => "",
            (file, "") => crate::tracks::tree::stem_of(crate::tracks::tree::file_name_of(file)),
            (_, name) => name,
        }
    }

    /// The Library folder it is filed in.
    pub(crate) fn library_folder(&self) -> &str {
        &self.folder
    }

    /// Whether it was kept as a WAV because it was too loud for a FLAC: its
    /// latest conversion said so, and it is still a WAV.
    pub(crate) fn too_loud(&self) -> bool {
        !crate::tracks::file::is_flac(std::path::Path::new(&self.file))
            && self
                .history
                .iter()
                .find(|entry| entry.action == api::RecordingHistoryAction::Converted)
                .is_some_and(|entry| entry.detail == Some(api::RecordingHistoryDetail::TooLoud))
    }

    /// Whether it was recorded straight to FLAC and clipped at full scale.
    /// What was cut off is gone, so this stays for good.
    pub(crate) fn clipped(&self) -> bool {
        self.history
            .iter()
            .any(|entry| entry.detail == Some(api::RecordingHistoryDetail::Clipped))
    }

    /// **When what this recording holds last changed**: the end of its take
    /// (an import counts as recorded over its own length from when it came
    /// in), a later repair or relink that went through, or the last edit to
    /// its notes. Renames, moves, checks and waveform rebuilds leave what it
    /// holds as it was and do not count.
    pub(crate) fn modified(&self) -> u64 {
        let length = (self.rate != 0)
            .then(|| self.frames.saturating_mul(1000) / u64::from(self.rate))
            .unwrap_or_default();
        let recorded = match self.started {
            0 => 0,
            started => started.saturating_add(length),
        };

        self.history
            .iter()
            .filter(|entry| {
                matches!(
                    entry.action,
                    api::RecordingHistoryAction::Repaired | api::RecordingHistoryAction::Relinked
                ) && entry.outcome == api::RecordingHistoryOutcome::Succeeded
            })
            .map(|entry| entry.at)
            .fold(recorded.max(self.notes_edited), u64::max)
    }

    /// Apply one of the library's own configuration values. Everything else a
    /// recording carries is written by the take that names it, never by a
    /// client request -- see [`SharedState::name_recording`].
    pub(crate) fn set_config(&mut self, key: ConfigKey, value: &Value) -> bool {
        let Some(field) = ConfigField::from_key(&key) else {
            return false;
        };

        match field {
            ConfigField::Name => match value.as_str().map(String::from) {
                Some(name) if name != self.name => {
                    self.name = name;
                    true
                }
                _ => false,
            },
            ConfigField::Folder => match value.as_str().map(String::from) {
                Some(folder) if folder != self.folder => {
                    self.folder = folder;
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }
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
            name: String::new(),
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

    /// **Where this take's material sits inside it, and what of it plays.** A
    /// take of one part carries the lead; a crossfade answers to
    /// [`api::parts::set_stretch`] instead, its head part giving up or taking
    /// back frames of its own recording with the tail's length following, so
    /// the overlap in the middle is kept.
    pub(crate) fn set_placement(&mut self, lead: u64, offset: u64, len: u64) {
        api::parts::set_placement(&mut self.parts, lead, offset, len);
    }

    /// **Empty stretch before the take's material begins**, which is what lets
    /// a take of notes be longer than the notes it holds.
    #[inline]
    pub(crate) fn lead(&self) -> u64 {
        self.parts.first().map(|p| p.start).unwrap_or(0)
    }

    /// How much of the take is material, which is all of it but the lead.
    #[inline]
    pub(crate) fn played(&self) -> u64 {
        self.len().saturating_sub(self.lead())
    }
}

/// Where a take sits in the recording it names.
pub(crate) struct Placement {
    pub(crate) recording_id: RecordingId,
    pub(crate) file: String,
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

impl<'a> SharedState<'a> {
    /// Get the recording tracks.
    #[inline]
    pub(crate) fn tracks(&self) -> &Mutex<HashMap<TrackId, Track>> {
        &self.inner.tracks
    }

    /// The playhead every track shares.
    #[inline]
    pub(crate) fn transport(&self) -> &Arc<Transport> {
        &self.inner.transport
    }

    /// Where the audio thread and the disk side hand each other ring buffers.
    #[inline]
    pub(crate) fn exchange(&self) -> &Arc<crate::tracks::Exchange> {
        &self.inner.exchange
    }

    /// Where takes are written.
    #[inline]
    pub(crate) fn tracks_directory(&self) -> std::path::PathBuf {
        self.inner.tracks_directory.lock().clone()
    }

    /// Say where takes are written, once the server has worked it out.
    #[inline]
    pub(crate) fn set_tracks_directory(&self, directory: std::path::PathBuf) {
        *self.inner.tracks_directory.lock() = directory;
    }

    /// Whether the command line picked where takes are written.
    #[inline]
    pub(crate) fn tracks_pinned(&self) -> bool {
        self.inner
            .tracks_pinned
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Say that the command line picked where takes are written.
    #[inline]
    pub(crate) fn pin_tracks(&self) {
        self.inner
            .tracks_pinned
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// This desk's admission to changing the Library and the takes folder,
    /// which a waveform rebuild also holds while it reads.
    #[inline]
    pub(crate) fn library_work(&self) -> crate::tracks::library_files::Work {
        self.inner.library_work.clone()
    }

    /// Where waveform summaries are kept.
    #[inline]
    pub(crate) fn peaks_directory(&self) -> std::path::PathBuf {
        self.inner.peaks_directory.lock().clone()
    }

    /// Whether the command line picked where waveform summaries are kept.
    #[inline]
    pub(crate) fn peaks_pinned(&self) -> bool {
        self.inner.peaks_folder.lock().pinned.is_some()
    }

    /// Keep waveform summaries here whatever the setting says.
    pub(crate) fn pin_peaks(&self, directory: std::path::PathBuf) {
        self.inner.peaks_folder.lock().pinned = Some(directory);

        if self.resolve_peaks_directory(Some(self.tracks_config())) {
            self.notify(ClientEvent::TransportChanged);
        }
    }

    /// Work out where waveform summaries go from these stored settings,
    /// returning whether that moved them. Nothing is copied: they are rebuilt
    /// in the new folder as they are asked for, and the old one is left as is.
    pub(crate) fn resolve_peaks_directory(&self, stored: Option<api::TracksConfig>) -> bool {
        let directory = self.inner.peaks_folder.lock().resolve(stored.as_ref());
        let mut current = self.inner.peaks_directory.lock();

        if *current == directory {
            return false;
        }

        tracing::info!("Keeping waveforms in {}", directory.display());
        *current = directory;
        true
    }

    /// Where recordings are kept: the directory a take is named in, and what
    /// that name means.
    #[inline]
    pub(crate) fn track_files(&self) -> crate::tracks::Files {
        crate::tracks::Files {
            directory: self.inner.tracks_directory.lock().clone(),
            peaks_directory: self.inner.peaks_directory.lock().clone(),
            storage: self.inner.storage.lock().clone(),
        }
    }

    /// The database, where one is wired up. See [`crate::shared::Shared::set_db`].
    #[inline]
    pub(crate) fn db(&self) -> Option<crate::Db> {
        self.inner.db.lock().clone()
    }

    /// Disconnect every lane tapping a strip that has gone.
    pub(crate) fn drop_tracks(&self, target: TrackTarget) {
        let detached = {
            let mut tracks = self.inner.tracks.lock();

            tracks
                .values_mut()
                .filter(|t| t.target == Some(target) || t.feed.is_some_and(|f| f.target == target))
                .map(|t| {
                    if t.target == Some(target) {
                        t.target = None;
                    }

                    if t.feed.is_some_and(|f| f.target == target) {
                        t.feed = None;
                    }

                    t.id
                })
                .collect::<Vec<_>>()
        };

        for id in detached {
            self.notify(ClientEvent::TrackUpdated(id));
        }
    }

    /// Arm a strip for recording, or disarm it.
    pub(crate) fn set_strip_record(&self, target: TrackTarget, record: bool) {
        let tracks: Vec<TrackId> = self
            .inner
            .tracks
            .lock()
            .values()
            .filter(|t| t.target == Some(target))
            .map(|t| t.id)
            .collect();

        for track_id in tracks {
            self.set_track_arm(track_id, record);
        }

        if record
            && !self
                .inner
                .tracks
                .lock()
                .values()
                .any(|t| t.target == Some(target))
            && let Some(track_id) = self.add_track(Some(target), Insertion::Unknown)
        {
            self.set_track_arm(track_id, true);
        }

        self.write_strip_record(target, record);
    }

    /// Write the strip's own arm and report it.
    fn write_strip_record(&self, target: TrackTarget, record: bool) {
        let event = match target {
            TrackTarget::Port { id } => {
                let mut ports = self.inner.ports.lock();

                let Some(port) = ports.get_mut(&id) else {
                    return;
                };

                if port.record == record {
                    return;
                }

                port.record = record;
                ClientEvent::PortUpdated(id)
            }
            TrackTarget::Bus { id } => {
                let mut buses = self.inner.buses.lock();

                let Some(bus) = buses.get_mut(&id) else {
                    return;
                };

                if bus.record == record {
                    return;
                }

                bus.record = record;
                ClientEvent::BusUpdated(id)
            }
        };

        self.notify(event);
    }

    /// The lock-free arm of one strip, for a track bound to it to read.
    pub(crate) fn add_track(
        &self,
        target: Option<TrackTarget>,
        insertion: Insertion,
    ) -> Option<TrackId> {
        if let Some(target) = target {
            self.strip_name(target)?;
        }

        let track_id = TrackId::random();

        {
            let mut tracks = self.inner.tracks.lock();

            let order = tracks.len() as u32;

            let insertion = self.resolve_insertion(insertion, target);

            let mut track = Track::new(track_id, order, String::new(), target, insertion);

            if let Some(layout) = target.and_then(|target| self.strip_layout(target)) {
                track.audio_layout = layout;
            }

            tracks.insert(track_id, track);
        }

        self.notify_created(ClientEvent::TrackUpdated(track_id));

        for field in ConfigField::TRACK {
            self.notify_created(ClientEvent::TrackConfigChanged(track_id, field.key()));
        }

        Some(track_id)
    }

    /// What a strip is called, or `None` if it is not there.
    fn strip_name(&self, target: TrackTarget) -> Option<String> {
        match target {
            TrackTarget::Port { id } => Some(self.inner.ports.lock().get(&id)?.name.clone()),
            TrackTarget::Bus { id } => Some(self.inner.buses.lock().get(&id)?.name.clone()),
        }
    }

    /// The audio layout a track made on a strip starts with: the strip's own.
    fn strip_layout(&self, target: TrackTarget) -> Option<api::TrackAudioLayout> {
        let kind = match target {
            TrackTarget::Port { id } => self.inner.ports.lock().get(&id)?.kind,
            TrackTarget::Bus { id } => self.inner.buses.lock().get(&id)?.kind,
        };

        match kind {
            api::Kind::None => Some(api::TrackAudioLayout::None),
            api::Kind::Mono => Some(api::TrackAudioLayout::Mono),
            api::Kind::Stereo => Some(api::TrackAudioLayout::Stereo),
            api::Kind::Unknown => None,
        }
    }

    /// What a track is *called*: its own name, or the strip it records.
    pub(crate) fn track_name(&self, track_id: TrackId) -> Option<String> {
        let (name, target) = {
            let tracks = self.inner.tracks.lock();
            let track = tracks.get(&track_id)?;
            (track.name.clone(), track.target)
        };

        if !name.is_empty() {
            return Some(name);
        }

        self.strip_name(target?)
    }

    /// What a never-written insertion means for one strip: the point this desk
    /// would have given a track created there. Anything already chosen is kept
    /// as it is, so only the sentinel is resolved -- and it is resolved here,
    /// on the way in, so that it never reaches state or storage. A caller that
    /// wants a particular point still names it.
    fn resolve_insertion(&self, insertion: Insertion, target: Option<TrackTarget>) -> Insertion {
        match (insertion, target) {
            (Insertion::Unknown, Some(target)) => self.default_insertion(target),
            (Insertion::Unknown, None) => Insertion::PostFaderEffects,
            (insertion, _) => insertion,
        }
    }

    /// Where a new track taps, when nothing has said.
    fn default_insertion(&self, target: TrackTarget) -> Insertion {
        match target {
            TrackTarget::Bus { .. } => Insertion::PreFader,
            TrackTarget::Port { id } => match self.inner.ports.lock().get(&id) {
                Some(port) if port.direction == api::Direction::Output => {
                    Insertion::PostFaderEffects
                }
                Some(_) => Insertion::PreFader,
                None => Insertion::PostFaderEffects,
            },
        }
    }

    /// Every track bound to one strip, in identifier order.
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn tracks_on(&self, target: TrackTarget) -> Vec<TrackId> {
        let tracks = self.inner.tracks.lock();

        let mut found = tracks
            .values()
            .filter(|t| t.target == Some(target))
            .map(|t| t.id)
            .collect::<Vec<_>>();

        found.sort_unstable();
        found
    }

    /// Store one of a track's configuration values. A never-written playback
    /// point resolves to the track's own record tap, which is what a fresh
    /// track is given and what a desk stored before the two were separate is
    /// loaded with, so that a take plays back through the processing it was
    /// recorded through.
    pub(crate) fn set_track_config(&self, track_id: TrackId, key: ConfigKey, value: Value) {
        let mut resolved = false;

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            let value = match ConfigField::from_key(&key) {
                Some(ConfigField::PlaybackInsertion)
                    if value.to_i64().map(Insertion::from_stored) == Some(Insertion::Unknown) =>
                {
                    resolved = true;
                    let insertion = self.resolve_insertion(track.insertion, track.target);
                    Value::i64(insertion.to_stored())
                }
                _ => value,
            };

            if !track.set_config(key, &value) {
                return;
            }
        }

        self.answering(resolved)
            .notify(ClientEvent::TrackConfigChanged(track_id, key));
    }

    /// Take one of a track's configuration values off the desk and off disk.
    /// See [`SharedState::remove_port_config`].
    pub(crate) fn remove_track_config(&self, track_id: TrackId, key: ConfigKey) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if !track.remove_config(key) {
                return;
            }
        }

        self.notify(ClientEvent::TrackConfigRemoved(track_id, key));
    }

    /// Point a track at a different strip, or a different point on one.
    pub(crate) fn set_track_tap(
        &self,
        track_id: TrackId,
        target: Option<TrackTarget>,
        insertion: Insertion,
        channels: ChannelMap,
    ) {
        let resolved = insertion == Insertion::Unknown;
        let insertion = self.resolve_insertion(insertion, target);

        let was = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.target == target && track.insertion == insertion && track.channels == channels
            {
                return;
            }

            let was = track.target;

            track.target = target;
            track.insertion = insertion;
            track.channels = channels;
            was
        };

        self.answering(resolved)
            .notify(ClientEvent::TrackUpdated(track_id));

        if was != target {
            if let Some(was) = was {
                self.sync_strip_record(was);
            }

            if let Some(target) = target {
                self.sync_strip_record(target);
            }
        }
    }

    /// **One pitch pressed in the piano roll, or released.** A velocity of zero
    /// is the release of the note it names, as it is on the wire.
    ///
    /// **Queued rather than sent.** Where a lane plays back is the audio pass's
    /// answer and not this one's, and a press is a gesture whose order is part
    /// of what it means, so the messages are kept as they arrive and the pass
    /// takes them. It is woken for the same reason the feature exists: a pitch
    /// is meant to sound while the key is going down, not whenever the graph
    /// next has something else to do.
    ///
    /// A queue that has reached [`AUDITIONS`] is one nothing is draining, so
    /// what overruns it is dropped where it stands. Nothing is left sounding by
    /// that: a press no pass will play is a press nothing can hear.
    ///
    /// `owner` is the connection that asked, and it is carried the whole way to
    /// the cycle so that the pitch can be let go of when the connection is; see
    /// [`Auditioned`].
    pub(crate) fn audition_note(&self, owner: usize, track_id: TrackId, note: u8, velocity: u8) {
        if !self.inner.tracks.lock().contains_key(&track_id) {
            return;
        }

        {
            let mut queued = self.inner.auditions.lock();

            if queued.len() >= AUDITIONS {
                return;
            }

            queued.push(Auditioned::Note {
                owner,
                track: track_id,
                note,
                velocity,
            });
        }

        self.notify(ClientEvent::AuditionReady);
    }

    /// Take everything the piano roll has played since the last pass.
    pub(crate) fn take_auditions(&self, out: &mut Vec<Auditioned>) {
        out.append(&mut self.inner.auditions.lock());
    }

    /// Point a track's playback somewhere other than the strip it taps.
    pub(crate) fn set_track_feed(&self, track_id: TrackId, feed: Option<api::TrackFeed>) {
        let resolved = feed.is_some_and(|feed| feed.insertion == Insertion::Unknown);

        let feed = feed.map(|feed| api::TrackFeed {
            insertion: self.resolve_insertion(feed.insertion, Some(feed.target)),
            ..feed
        });

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.feed == feed {
                return;
            }

            track.feed = feed;
        }

        self.answering(resolved)
            .notify(ClientEvent::TrackUpdated(track_id));
    }

    /// Say what a track does with a take that does not fit where it feeds.
    pub(crate) fn set_track_fold(&self, track_id: TrackId, fold: api::Fold) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.fold == fold {
                return;
            }

            track.fold = fold;
        }

        self.notify(ClientEvent::TrackUpdated(track_id));
    }

    /// Say which kinds a track's tap takes. What the tap actually offers
    /// narrows it later, in `refresh_tracks`, so a choice survives being
    /// pointed at a strip that cannot honour it.
    pub(crate) fn set_track_capture(&self, track_id: TrackId, capture: api::TrackCapture) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.capture == capture {
                return;
            }

            track.capture = capture;
        }

        self.notify(ClientEvent::TrackUpdated(track_id));
    }

    /// Arm a track, or disarm it.
    pub(crate) fn set_track_arm(&self, track_id: TrackId, armed: bool) {
        let target = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            if track.state.armed == armed {
                return;
            }

            track.state.armed = armed;
            track.control.store(track.state);
            track.target
        };

        self.notify(ClientEvent::TrackUpdated(track_id));

        if let Some(target) = target {
            self.sync_strip_record(target);
        }
    }

    /// Make the strip's record button agree with the lanes tapping it.
    fn sync_strip_record(&self, target: TrackTarget) {
        let armed = self
            .inner
            .tracks
            .lock()
            .values()
            .any(|t| t.target == Some(target) && t.state.armed);

        self.write_strip_record(target, armed);
    }

    /// Move a track's playback trim, mute it, or solo it.
    pub(crate) fn set_track_state(&self, track_id: TrackId, gain: f32, muted: bool, soloed: bool) {
        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks.get_mut(&track_id) else {
                return;
            };

            let state = TrackState {
                armed: track.state.armed,
                gain,
                muted,
                soloed,
            };

            if track.state == state {
                return;
            }

            track.state = state;
            track.control.store(state);
        }

        self.mark_state_dirty();
    }

    /// Remove a track, and every take on it.
    #[cfg(test)]
    pub(crate) fn remove_track(&self, track_id: TrackId) {
        let _ = self.remove_track_outcome(track_id);
    }

    pub(crate) fn remove_track_outcome(
        &self,
        track_id: TrackId,
    ) -> Result<(), api::TrackActionRefusal> {
        let track = {
            let mut tracks = self.inner.tracks.lock();
            let Some(track) = tracks.get(&track_id) else {
                return Err(api::TrackActionRefusal::Missing);
            };
            // Keep the lane until its writers have published their final takes.
            if track.snippets.values().any(|snippet| snippet.recording) {
                return Err(api::TrackActionRefusal::Recording);
            }
            let Some(track) = tracks.remove(&track_id) else {
                return Err(api::TrackActionRefusal::Missing);
            };
            track
        };

        self.remember(Undo::RestoreTrack {
            track: Box::new(StoredTrack::of(&track)),
        });

        self.notify_created(ClientEvent::TrackRemoved(track_id));

        if let Some(target) = track.target {
            self.as_desk().sync_strip_record(target);
        }
        Ok(())
    }

    /// Reorder the given track.
    pub(crate) fn reorder_track(&self, track_id: TrackId, delta: i32) {
        let Ok(delta) = isize::try_from(delta) else {
            return;
        };

        let mut tracks = self.inner.tracks.lock();

        let mut sort = tracks.values().map(|t| (t.order, t.id)).collect::<Vec<_>>();
        sort.sort();

        let Some((current, new)) = sort
            .iter()
            .position(|(_, id)| *id == track_id)
            .map(|o| (o, o.saturating_add_signed(delta)))
        else {
            return;
        };

        let value = sort.remove(current);
        sort.insert(new.min(sort.len()), value);

        let mut changed = false;

        for (new_order, &(order, id)) in sort.iter().enumerate() {
            let new_order = new_order as u32;

            if order != new_order
                && let Some(t) = tracks.get_mut(&id)
            {
                t.order = new_order;
                changed = true;
            }
        }

        drop(tracks);

        if changed {
            self.notify(ClientEvent::TracksReordered);
        }
    }

    /// Which track a snippet is on.
    pub(crate) fn track_of(
        tracks: &HashMap<TrackId, Track>,
        snippet_id: SnippetId,
    ) -> Option<TrackId> {
        tracks
            .values()
            .find(|t| t.snippets.contains_key(&snippet_id))
            .map(|t| t.id)
    }

    /// Start a recording, and the take that plays it.
    pub(crate) fn begin_recording(
        &self,
        track_id: TrackId,
        at: u64,
        rate: u32,
        signal: api::Signal,
        channels: u8,
        started: u64,
    ) -> Option<(RecordingId, SnippetId)> {
        let recording_id = RecordingId::random();
        let snippet_id = SnippetId::random();
        let target = self.inner.tracks.lock().get(&track_id)?.target;
        let name = self.recording_source_name(target);

        {
            let mut tracks = self.inner.tracks.lock();
            let track = tracks.get_mut(&track_id)?;

            let ord = track
                .snippets
                .values()
                .map(|s| s.ord)
                .max()
                .map(|top| top.saturating_add(1))
                .unwrap_or(0);

            track.snippets.insert(
                snippet_id,
                Snippet {
                    name: name.clone(),
                    ..Snippet::one(snippet_id, recording_id, at, 0, 0, ord, true)
                },
            );
        }

        self.inner.recordings.lock().insert(
            recording_id,
            Recording {
                id: recording_id,
                file: String::new(),
                rate,
                signal,
                channels,
                format: api::SampleFormat::Float32,
                frames: 0,
                started,
                revision: 0,
                name,
                folder: String::new(),
                project: self.open_project_id(),
                removed: false,
                notes_edited: 0,
                unfinished: false,
                history: Vec::new(),
            },
        );

        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
        Some((recording_id, snippet_id))
    }

    /// The name a new recording and its first take keep from the strip that
    /// started them: the strip alone, without its tap. Later source changes
    /// are choices for later takes.
    fn recording_source_name(&self, target: Option<TrackTarget>) -> String {
        target
            .and_then(|target| self.strip_name(target))
            .unwrap_or_default()
    }

    /// Take a file livemix did not record into a lane, as a finished take.
    pub(crate) fn import_recording(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        imported: &crate::tracks::import::Imported,
        started: u64,
    ) -> Option<SnippetId> {
        self.place_recording(recording_id, track_id, at, imported, started)
    }

    /// Place a finished library recording on a lane, retaining the recording
    /// id so multiple takes can share the same file without importing it.
    pub(crate) fn place_library_recording(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
    ) -> Option<SnippetId> {
        let recording = self.recording(recording_id)?;
        if recording.removed || recording.file.is_empty() || recording.frames == 0 {
            return None;
        }

        let imported = crate::tracks::import::Imported {
            rate: recording.rate,
            channels: recording.channels,
            format: recording.format,
            frames: recording.frames,
            signal: recording.signal,
            container: crate::tracks::file::Container::of(std::path::Path::new(&recording.file)),
        };
        self.place_existing_recording(recording_id, track_id, at, &imported)
    }

    /// Take a file livemix did not record into the library alone: stored,
    /// listed, playable, organized -- but laid on no lane.
    pub(crate) fn add_library_recording(
        &self,
        recording_id: RecordingId,
        imported: &crate::tracks::import::Imported,
        started: u64,
    ) {
        let file = imported.file(recording_id);
        let name = crate::tracks::file::stem(started, recording_id);

        self.inner.recordings.lock().insert(
            recording_id,
            Recording {
                id: recording_id,
                file,
                rate: imported.rate,
                signal: imported.signal,
                channels: imported.channels,
                format: imported.format,
                frames: imported.frames,
                started,
                revision: 0,
                name,
                folder: String::new(),
                project: self.open_project_id(),
                removed: false,
                notes_edited: 0,
                unfinished: false,
                history: Vec::new(),
            },
        );

        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
    }

    /// **File or name a recording in the Library**, which is its row and
    /// nothing else. Answers whether the row was there to change.
    pub(crate) fn file_recording(
        &self,
        recording_id: RecordingId,
        folder: &str,
        name: &str,
    ) -> bool {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return false;
            };

            recording.folder = folder.to_owned();
            recording.name = name.to_owned();
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
        true
    }

    /// **Say where a recording's file now is**, relative to the takes folder,
    /// and what the Library calls it and files it under, all at once.
    pub(crate) fn relocate_recording(
        &self,
        recording_id: RecordingId,
        file: String,
        folder: String,
        name: String,
    ) -> bool {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return false;
            };

            recording.file = file;
            recording.folder = folder;
            recording.name = name;
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
        true
    }

    /// The Library folders kept on their own, by owner, which is what is
    /// stored.
    pub(crate) fn kept_library_folders(&self) -> Vec<(Option<ProjectId>, String)> {
        self.inner.library_folders.lock().iter().cloned().collect()
    }

    /// **Every Library folder of `owner`**, once each and in order: those
    /// kept, and every folder one of its recordings in the Library is filed
    /// under, with the folders above them.
    pub(crate) fn listed_library_folders(&self, owner: Option<ProjectId>) -> Vec<String> {
        let mut folders = self
            .inner
            .library_folders
            .lock()
            .iter()
            .filter(|(project, _)| *project == owner)
            .map(|(_, folder)| folder.clone())
            .collect::<BTreeSet<_>>();

        for recording in self.inner.recordings.lock().values() {
            if recording.project == owner && !recording.removed && !recording.file.is_empty() {
                folders.extend(library_folder_and_above(&recording.folder));
            }
        }

        folders.into_iter().collect()
    }

    /// **Keep `folder` of `owner` and every folder above it**, answering
    /// whether any of them is new.
    pub(crate) fn keep_library_folder(&self, owner: Option<ProjectId>, folder: &str) -> bool {
        let made = {
            let mut folders = self.inner.library_folders.lock();
            let mut made = false;

            for folder in library_folder_and_above(folder) {
                made |= folders.insert((owner, folder));
            }

            made
        };

        if made {
            self.notify(ClientEvent::LibraryFoldersChanged);
        }

        made
    }

    /// **Move the Library folder `from` of `owner` to `to`**, with every folder
    /// kept inside it and every recording of `owner` filed anywhere under it,
    /// removed ones included.
    pub(crate) fn move_library_folder(&self, owner: Option<ProjectId>, from: &str, to: &str) {
        let inside = format!("{from}/");

        let moved = |folder: &str| {
            if folder == from {
                Some(to.to_owned())
            } else {
                folder
                    .strip_prefix(&inside)
                    .map(|rest| format!("{to}/{rest}"))
            }
        };

        {
            let mut folders = self.inner.library_folders.lock();

            let moving = folders
                .iter()
                .filter(|(project, _)| *project == owner)
                .filter_map(|(_, kept)| Some((kept.clone(), moved(kept)?)))
                .collect::<Vec<_>>();

            for (from, _) in moving.iter() {
                folders.remove(&(owner, from.clone()));
            }

            for (_, to) in moving {
                folders.insert((owner, to));
            }

            folders.extend(library_folder_and_above(to).map(|folder| (owner, folder)));
        }

        let refiled = {
            let mut recordings = self.inner.recordings.lock();
            let mut refiled = Vec::new();

            for recording in recordings.values_mut().filter(|r| r.project == owner) {
                if let Some(to) = moved(&recording.folder) {
                    recording.folder = to;
                    refiled.push(recording.id);
                }
            }

            refiled
        };

        for recording_id in refiled {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }

        self.notify(ClientEvent::LibraryFoldersChanged);
    }

    /// **Stop keeping the Library folder `folder` of `owner`**, answering
    /// whether it was kept.
    pub(crate) fn forget_library_folder(&self, owner: Option<ProjectId>, folder: &str) -> bool {
        if !self
            .inner
            .library_folders
            .lock()
            .remove(&(owner, folder.to_owned()))
        {
            return false;
        }

        self.notify(ClientEvent::LibraryFoldersChanged);
        true
    }

    /// **A MIDI take with nothing in it, on a lane**, which is what the paint
    /// tool draws out and the piano roll then fills.
    ///
    /// It is a step of the history where an import is not: an import is a file
    /// somebody chose, and this is a gesture over the lanes like every other
    /// edit to a take, so one press of undo has to take it back off again.
    pub(crate) fn draw_take(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        len: u64,
        rate: u32,
        started: u64,
    ) -> Option<SnippetId> {
        let drawn = crate::tracks::import::Imported {
            rate,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: len,
            signal: api::Signal::Midi,
            container: crate::tracks::file::Container::Wav,
        };

        let snippet_id = self.place_recording(recording_id, track_id, at, &drawn, started)?;

        self.remember(Undo::DropSnippet { snippet_id });
        Some(snippet_id)
    }

    /// The take and the recording row the two above share.
    fn place_recording(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        imported: &crate::tracks::import::Imported,
        started: u64,
    ) -> Option<SnippetId> {
        let snippet_id = self.insert_snippet(recording_id, track_id, at, imported.frames)?;

        let file = imported.file(recording_id);
        let name = crate::tracks::file::stem(started, recording_id);

        self.inner.recordings.lock().insert(
            recording_id,
            Recording {
                id: recording_id,
                file,
                rate: imported.rate,
                signal: imported.signal,
                channels: imported.channels,
                format: imported.format,
                frames: imported.frames,
                started,
                revision: 0,
                name,
                folder: String::new(),
                project: self.open_project_id(),
                removed: false,
                notes_edited: 0,
                unfinished: false,
                history: Vec::new(),
            },
        );

        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
        Some(snippet_id)
    }

    /// Place a snippet referring to an existing recording without changing
    /// that recording's metadata.
    fn place_existing_recording(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        imported: &crate::tracks::import::Imported,
    ) -> Option<SnippetId> {
        let snippet_id = self.insert_snippet(recording_id, track_id, at, imported.frames)?;
        self.remember(Undo::DropSnippet { snippet_id });
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
        Some(snippet_id)
    }

    fn insert_snippet(
        &self,
        recording_id: RecordingId,
        track_id: TrackId,
        at: u64,
        frames: u64,
    ) -> Option<SnippetId> {
        let snippet_id = SnippetId::random();
        let mut tracks = self.inner.tracks.lock();
        let track = tracks.get_mut(&track_id)?;
        let ord = track
            .snippets
            .values()
            .map(|s| s.ord)
            .max()
            .map(|top| top.saturating_add(1))
            .unwrap_or(0);
        track.snippets.insert(
            snippet_id,
            Snippet::one(snippet_id, recording_id, at, 0, frames, ord, false),
        );
        Some(snippet_id)
    }

    /// **Say where a take being recorded is written and what the Library
    /// calls it**, once its file is opened.
    pub(crate) fn file_take(&self, recording_id: RecordingId, file: String, name: String) {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return;
            };

            recording.file = file;
            recording.name = name;
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
    }

    /// **Point a recording at `to` in place of `from`**, only while it still
    /// names `from` and has not been removed, and with it every other
    /// recording sharing `from`, answering which it pointed. Empty where it
    /// did not.
    pub(crate) fn switch_recording_file(
        &self,
        recording_id: RecordingId,
        from: &str,
        to: &str,
    ) -> Vec<RecordingId> {
        let switched = {
            let mut recordings = self.inner.recordings.lock();

            match recordings.get(&recording_id) {
                Some(recording) if !recording.removed && recording.file == from => {}
                _ => return Vec::new(),
            }

            let mut switched = Vec::new();

            for recording in recordings.values_mut().filter(|r| r.file == from) {
                recording.file = to.to_owned();
                switched.push(recording.id);
            }

            switched
        };

        for &id in &switched {
            self.notify(ClientEvent::RecordingUpdated(id));
        }

        switched
    }

    /// The file work running on recordings, shared with the web server's
    /// waveform cache.
    pub(crate) fn recording_operations(&self) -> Arc<crate::tracks::operations::Operations> {
        self.inner.recording_operations.clone()
    }

    /// A finished take to be compressed once the track worker hands it on.
    pub(crate) fn owe_compression(&self, recording_id: RecordingId) {
        self.inner.compressions.lock().push(recording_id);
    }

    /// Every take owed a compression, and none any more.
    pub(crate) fn take_owed_compressions(&self) -> Vec<RecordingId> {
        std::mem::take(&mut *self.inner.compressions.lock())
    }

    /// Say where a recording's file is, relative to the takes folder.
    pub(crate) fn name_recording(&self, recording_id: RecordingId, file: String) {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return;
            };

            recording.file = file;
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
    }

    /// Resync `recording_id` to every client because its file went or came
    /// back, which nothing about the recording itself records -- see
    /// [`crate::tracks::presence`].
    pub(crate) fn recheck_recording(&self, recording_id: RecordingId) {
        self.notify_observers(ClientEvent::RecordingUpdated(recording_id));
    }

    /// Say whether a recording is a FLAC take still being written, which a
    /// start after a crash puts right; see [`crate::tracks::unfinished`].
    pub(crate) fn set_recording_unfinished(&self, recording_id: RecordingId, unfinished: bool) {
        let changed = {
            let mut recordings = self.inner.recordings.lock();

            match recordings.get_mut(&recording_id) {
                Some(recording) if recording.unfinished != unfinished => {
                    recording.unfinished = unfinished;
                    true
                }
                _ => false,
            }
        };

        if changed {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }
    }

    /// Say a recording's file now holds this many frames -- after a repair
    /// rewrites its header from the audio really there, since the corrected
    /// count can differ from whatever was recorded, or imported, before.
    /// Unlike [`Self::extend_take`] this names no snippet and enters no undo
    /// step: a repair fixes what the file already was, it does not perform a
    /// new capture.
    pub(crate) fn set_recording_frames(&self, recording_id: RecordingId, frames: u64) {
        let changed = {
            let mut recordings = self.inner.recordings.lock();

            match recordings.get_mut(&recording_id) {
                Some(recording) if recording.frames != frames => {
                    recording.frames = frames;
                    true
                }
                _ => false,
            }
        };

        if changed {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }
    }

    /// **How many finished takes a recording of `frames` frames would cut
    /// short, and how many it would leave with nothing to play**, without
    /// changing anything -- what a relink warns with before it runs.
    pub(crate) fn relink_effect(&self, recording_id: RecordingId, frames: u64) -> (u32, u32) {
        let tracks = self.inner.tracks.lock();
        let mut shortened = 0u32;
        let mut stranded = 0u32;

        for snippet in tracks.values().flat_map(|track| track.snippets.values()) {
            if snippet.recording {
                continue;
            }

            let mut parts = snippet.parts.clone();

            match api::parts::clip(&mut parts, recording_id, frames) {
                api::parts::Clip::Untouched => {}
                api::parts::Clip::Shortened => shortened = shortened.saturating_add(1),
                api::parts::Clip::Stranded => stranded = stranded.saturating_add(1),
            }
        }

        (shortened, stranded)
    }

    /// **Say a recording now reads from a different file of this shape**, and
    /// cut every take that runs past its new end to it. A take that starts
    /// past the end is left where it is; a lane marks it broken from the
    /// recording's frame count. No undo step: like a repair, this fixes what
    /// the recording is, and the file copied in cannot be taken back.
    pub(crate) fn relink_recording(
        &self,
        recording_id: RecordingId,
        imported: &crate::tracks::import::Imported,
    ) {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return;
            };

            recording.rate = imported.rate;
            recording.channels = imported.channels;
            recording.format = imported.format;
            recording.frames = imported.frames;
        }

        let mut touched = Vec::new();

        {
            let mut tracks = self.inner.tracks.lock();

            for snippet in tracks
                .values_mut()
                .flat_map(|track| track.snippets.values_mut())
            {
                if snippet.recording {
                    continue;
                }

                if api::parts::clip(&mut snippet.parts, recording_id, imported.frames)
                    != api::parts::Clip::Untouched
                {
                    touched.push(snippet.id);
                }
            }
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));

        for snippet_id in touched {
            self.notify(ClientEvent::SnippetUpdated(snippet_id));
        }
    }

    /// Say how much has been written, and whether it is still being written.
    pub(crate) fn extend_take(
        &self,
        recording_id: RecordingId,
        snippet_id: SnippetId,
        frames: u64,
        writing: bool,
    ) {
        self.update_recorded_take(recording_id, snippet_id, frames, writing, false);
    }

    /// Finish a capture as one undo step, after its writer has finalized.
    pub(crate) fn finish_recording(
        &self,
        recording_id: RecordingId,
        snippet_id: SnippetId,
        frames: u64,
    ) {
        self.update_recorded_take(recording_id, snippet_id, frames, false, true);
    }

    fn update_recorded_take(
        &self,
        recording_id: RecordingId,
        snippet_id: SnippetId,
        frames: u64,
        writing: bool,
        record_undo: bool,
    ) {
        let grew = {
            let mut recordings = self.inner.recordings.lock();

            match recordings.get_mut(&recording_id) {
                Some(recording) if recording.frames != frames => {
                    recording.frames = frames;
                    true
                }
                _ => false,
            }
        };

        if grew {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }

        let finished = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.len() == frames && snippet.recording == writing {
                return;
            }

            let finished = snippet.recording && !writing;
            snippet.set_recorded_len(frames);
            snippet.recording = writing;
            finished
        };

        if record_undo && finished {
            // Undo captures the finalized take for redo when it removes it.
            self.remember(Undo::DropSnippet { snippet_id });
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Pull one edge of a take in or out.
    pub(crate) fn resize_snippet(
        &self,
        snippet_id: SnippetId,
        at: u64,
        lead: u64,
        offset: u64,
        len: u64,
    ) {
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.recording {
                return;
            }

            let recording_id = snippet.recording_id();

            let (want_at, want_lead, want_offset, want_len) = (at, lead, offset, len);

            drop(tracks);

            let Some((frames, signal)) = self
                .inner
                .recordings
                .lock()
                .get(&recording_id)
                .map(|r| (r.frames, r.signal))
            else {
                return;
            };

            // **A take of audio cannot be longer than what was recorded**;
            // there are no samples out there to play, so an edge asking for
            // them is held to the material. A take of notes is a container,
            // and the empty stretch either side of them is meaningful - it is
            // where more notes go - so its edges do what the drag said.
            let (lead, offset, len) = match signal.is_midi() {
                true => (want_lead, want_offset, want_len),
                false => {
                    let offset = want_offset.min(frames);
                    (0, offset, want_len.min(frames.saturating_sub(offset)))
                }
            };

            if len == 0 {
                return;
            }

            let mut tracks = self.inner.tracks.lock();

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            let same = snippet.at == want_at
                && snippet.lead() == lead
                && snippet.offset() == offset
                && snippet.played() == len;

            if same {
                return;
            }

            snippet.at = want_at;
            snippet.set_placement(lead, offset, len);
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Copy a take, leaving the audio alone.
    pub(crate) fn copy_snippet(
        &self,
        snippet_id: SnippetId,
        at: u64,
        to: Option<TrackId>,
    ) -> Option<SnippetId> {
        let (copy_id, step) = self.copy_snippet_step(snippet_id, at, to)?;
        self.remember(step);
        self.notify_created(ClientEvent::SnippetUpdated(copy_id));
        Some(copy_id)
    }

    pub(crate) fn copy_snippets(&self, snippets: &[api::CopySnippetRequest]) {
        let (copies, steps): (Vec<_>, Vec<_>) = snippets
            .iter()
            .filter_map(|s| self.copy_snippet_step(s.snippet_id, s.at, s.track_id))
            .unzip();
        self.remember_batch(steps);
        for copy_id in copies {
            self.notify_created(ClientEvent::SnippetUpdated(copy_id));
        }
    }

    fn copy_snippet_step(
        &self,
        snippet_id: SnippetId,
        at: u64,
        to: Option<TrackId>,
    ) -> Option<(SnippetId, Undo)> {
        let copy_id = SnippetId::random();

        {
            let mut tracks = self.inner.tracks.lock();
            let track_id = Self::track_of(&tracks, snippet_id)?;

            let to = to.filter(|to| tracks.contains_key(to)).unwrap_or(track_id);

            let snippet = tracks.get(&track_id)?.snippets.get(&snippet_id)?;

            if snippet.recording {
                return None;
            }

            let copy = Snippet {
                id: copy_id,
                at,
                ord: snippet.ord.saturating_add(1),
                recording: false,
                muted: snippet.muted,
                parts: snippet.parts.clone(),
                name: snippet.name.clone(),
            };

            tracks.get_mut(&to)?.snippets.insert(copy_id, copy);
        }

        Some((
            copy_id,
            Undo::DropSnippet {
                snippet_id: copy_id,
            },
        ))
    }

    fn remember_batch(&self, steps: Vec<Undo>) {
        if !steps.is_empty() {
            self.remember(Undo::Batch(steps));
        }
    }

    pub(crate) fn history_blob(&self) -> Result<Vec<u8>> {
        let mut bytes = HISTORY_MAGIC.to_vec();
        bytes.extend_from_slice(&HISTORY_VERSION.to_le_bytes());
        bytes.extend_from_slice(&musli::storage::to_vec(&*self.inner.undo.lock())?);
        Ok(bytes)
    }

    pub(crate) fn restore_history_blob(&self, bytes: &[u8]) -> Result<()> {
        let Some((version, payload)) = bytes
            .strip_prefix(HISTORY_MAGIC)
            .and_then(|bytes| bytes.split_first_chunk::<4>())
        else {
            anyhow::bail!("Unsupported edit history envelope");
        };
        let version = u32::from_le_bytes(*version);
        anyhow::ensure!(
            version == HISTORY_VERSION,
            "Unsupported edit history version {version}"
        );
        let history = musli::storage::from_slice(payload)?;
        self.restore_history(history);
        Ok(())
    }

    /// Put a stored history back.
    pub(crate) fn restore_history(&self, history: History) {
        *self.inner.undo.lock() = history;
    }

    /// Say the history moved, so it is written down.
    #[inline]
    fn mark_history_dirty(&self) {
        self.notify(ClientEvent::HistoryChanged);
    }

    /// Remember one step, and give up whatever was ahead.
    ///
    /// A step that goes, for depth or because something new was done after an
    /// undo, takes nothing with it: a recording it named stays in the Library
    /// until somebody removes it there.
    pub(crate) fn remember(&self, step: Undo) {
        {
            let mut undo = self.inner.undo.lock();

            let at = undo.at;
            if let Some(claim) = &mut undo.claim {
                claim.index = claim.index.filter(|index| *index < at);
            }
            undo.steps.truncate(at);
            undo.steps.push(step);

            if undo.steps.len() > UNDO_DEPTH {
                undo.steps.remove(0);

                if let Some(claim) = &mut undo.claim {
                    claim.index = claim.index.and_then(|index| index.checked_sub(1));
                }
            }

            undo.at = undo.steps.len();
        }

        self.mark_history_dirty();
    }

    /// What a take is now, as the step that would put it back.
    fn placed(&self, snippet_id: SnippetId) -> Option<Undo> {
        let tracks = self.inner.tracks.lock();
        let track_id = Self::track_of(&tracks, snippet_id)?;
        let snippet = tracks.get(&track_id)?.snippets.get(&snippet_id)?;

        Some(Undo::PlaceSnippet {
            track_id,
            snippet_id,
            at: snippet.at,
            ord: snippet.ord,
            parts: snippet.parts.clone(),
            muted: snippet.muted,
        })
    }

    /// Take one step back, returning whether any part made progress. A partial
    /// result keeps successful inverses and leaves failed parts retryable.
    ///
    /// **This is `async` because a step can carry a note edit**, which is a
    /// `.lmid` read and written on a blocking task. Everything else a step does
    /// is a change to state under a lock; no synchronous guard is held across
    /// the file work.
    ///
    /// `stepping` serializes presses through file work and inverse publication.
    /// New synchronous edits can still remember a step meanwhile, so the
    /// cursor stays put and a transient claim follows its slot through their
    /// truncations. Completion moves only the claimed operation, never a newer
    /// edit that has taken its index. The async lock precedes `note_work` and
    /// neither is reachable from the audio thread.
    #[cfg(test)]
    pub(crate) async fn undo(&self) -> bool {
        self.undo_result().await.applied
    }

    /// Take one step forward, returning whether any part made progress. See
    /// [`SharedState::undo`] for why one press runs at a time.
    #[cfg(test)]
    pub(crate) async fn redo(&self) -> bool {
        self.redo_result().await.applied
    }

    pub(crate) async fn undo_result(&self) -> HistoryResult {
        self.step_history(false).await
    }

    pub(crate) async fn redo_result(&self) -> HistoryResult {
        self.step_history(true).await
    }

    async fn step_history(&self, redo: bool) -> HistoryResult {
        let _held = self.inner.stepping.lock().await;

        let step = {
            let mut undo = self.inner.undo.lock();
            let index = if redo {
                if !undo.can_redo() {
                    return HistoryResult {
                        applied: false,
                        partial: false,
                    };
                }
                undo.at
            } else {
                if !undo.can_undo() {
                    return HistoryResult {
                        applied: false,
                        partial: false,
                    };
                }
                undo.at - 1
            };
            let Some(step) = undo.steps.get(index).cloned() else {
                return HistoryResult {
                    applied: false,
                    partial: false,
                };
            };
            undo.claim = Some(HistoryClaim {
                index: Some(index),
                step: step.clone(),
            });
            step
        };

        let Applied { back, retry } = self.apply_undo(step, &mut HashSet::new()).await;
        let applied = back.is_some();
        let failed = retry.is_some();
        let mut attempted = None;
        let (retryable, changed) = (|| {
            let mut undo = self.inner.undo.lock();
            // Replacing/clearing history cancels its claim too. The file result
            // still answers the press, but cannot resurrect the cleared list.
            let Some(claim) = undo.claim.take() else {
                return (false, false);
            };
            if failed {
                attempted = Some(claim.step);
            }
            let Some(back) = back else {
                return (failed && claim.index.is_some(), false);
            };
            let retryable = failed && claim.index.is_some();
            if let Some(index) = claim.index {
                if let Some(retry) = retry {
                    undo.steps[index] = retry;
                } else {
                    undo.steps.remove(index);
                    if index < undo.at {
                        undo.at -= 1;
                    }
                }
            }
            let at = undo.at;
            undo.steps.insert(at, back);
            if redo {
                undo.at += 1;
            }
            if undo.steps.len() > UNDO_DEPTH {
                // A split at the oldest end must not evict either the inverse
                // just published or the remainder it promises can be retried.
                let dropped = if at == 0 || (retryable && claim.index == Some(0)) {
                    undo.steps.len() - 1
                } else {
                    0
                };
                if dropped < undo.at {
                    undo.at -= 1;
                }
                undo.steps.remove(dropped);
            }
            (retryable, true)
        })();
        if failed {
            let action = if redo { "redo" } else { "undo" };
            match (applied, retryable) {
                (true, true) => tracing::warn!(
                    action,
                    step = ?attempted,
                    "Only part of the history step was applied. Successful changes were kept; \
                     only the unapplied parts remain available for the same action to retry."
                ),
                (false, true) => tracing::warn!(
                    action,
                    step = ?attempted,
                    "The history step could not be applied. Nothing changed; the step remains \
                     available for the same action to retry."
                ),
                _ => tracing::warn!(
                    action,
                    applied,
                    step = ?attempted,
                    "History work failed, but its retry was discarded by a newer edit or \
                     replacement of the history. Any successful changes were kept."
                ),
            }
        }
        if changed {
            self.mark_history_dirty();
        }
        HistoryResult {
            applied,
            partial: failed && applied,
        }
    }

    /// Each inverse is built only after its change lands. Failed sub-steps keep
    /// their original order, while inverses run in reverse completion order.
    /// A failed file blocks later changes to that same recording for this
    /// press: they could displace a note its pending removal still names.
    async fn apply_undo(&self, step: Undo, blocked: &mut HashSet<RecordingId>) -> Applied {
        if let Undo::Batch(steps) = step {
            let mut back = Vec::with_capacity(steps.len());
            let mut retry = Vec::new();
            for step in steps.into_iter().rev() {
                let applied = Box::pin(self.apply_undo(step, blocked)).await;
                back.extend(applied.back);
                retry.extend(applied.retry);
            }
            retry.reverse();
            return Applied {
                back: (!back.is_empty()).then_some(Undo::Batch(back)),
                retry: (!retry.is_empty()).then_some(Undo::Batch(retry)),
            };
        }
        let recording = match &step {
            Undo::Notes { recording_id, .. } => Some(*recording_id),
            _ => None,
        };
        if recording.is_some_and(|id| blocked.contains(&id)) {
            return Applied {
                back: None,
                retry: Some(step),
            };
        }
        let back = self.apply_single_undo(step.clone()).await;
        if back.is_none()
            && let Some(id) = recording
        {
            blocked.insert(id);
        }
        Applied {
            retry: back.is_none().then_some(step),
            back,
        }
    }

    async fn apply_single_undo(&self, step: Undo) -> Option<Undo> {
        match step {
            // The only caller, apply_undo, returns from its Batch arm before this call.
            Undo::Batch(_) => unreachable!("batches are split by apply_undo"),
            Undo::Notes {
                recording_id,
                remove,
                add,
            } => {
                let done = self
                    .run_note_work(NoteWork {
                        recording_id,
                        remove,
                        add,
                    })
                    .await?;

                Some(Undo::Notes {
                    recording_id,
                    remove: done.add,
                    add: done.remove,
                })
            }
            Undo::RestoreSnippet { track_id, snippet } => {
                let snippet_id = snippet.id;

                {
                    let mut tracks = self.inner.tracks.lock();

                    let track = tracks.get_mut(&track_id)?;
                    track.snippets.insert(snippet_id, *snippet);
                }

                self.restate_lane(track_id);
                self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
                Some(Undo::DropSnippet { snippet_id })
            }
            Undo::PlaceSnippet {
                track_id,
                snippet_id,
                at,
                ord,
                parts,
                muted,
            } => {
                let back = self.placed(snippet_id)?;

                let from = {
                    let mut tracks = self.inner.tracks.lock();
                    let from = Self::track_of(&tracks, snippet_id)?;

                    let mut snippet = tracks.get_mut(&from)?.snippets.remove(&snippet_id)?;

                    snippet.at = at;
                    snippet.ord = ord;
                    snippet.parts = parts;
                    snippet.muted = muted;

                    let onto = if tracks.contains_key(&track_id) {
                        track_id
                    } else {
                        from
                    };

                    if let Some(track) = tracks.get_mut(&onto) {
                        track.snippets.insert(snippet_id, snippet);
                    }

                    from
                };

                self.restate_lane(from);
                self.restate_lane(track_id);
                self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
                Some(back)
            }
            Undo::DropSnippet { snippet_id } => {
                let (track_id, snippet) = {
                    let mut tracks = self.inner.tracks.lock();
                    let track_id = Self::track_of(&tracks, snippet_id)?;
                    let snippet = tracks.get_mut(&track_id)?.snippets.remove(&snippet_id)?;
                    (track_id, snippet)
                };

                self.restate_lane(track_id);
                self.notify_created(ClientEvent::SnippetRemoved(track_id, snippet_id));

                Some(Undo::RestoreSnippet {
                    track_id,
                    snippet: Box::new(snippet),
                })
            }
            Undo::RestoreTrack { track } => {
                let track_id = track.id;
                let target = track.target;

                self.inner
                    .tracks
                    .lock()
                    .insert(track_id, track.into_track());
                self.restate_lane(track_id);
                self.notify_created(ClientEvent::TrackUpdated(track_id));

                for field in ConfigField::TRACK {
                    self.notify_created(ClientEvent::TrackConfigChanged(track_id, field.key()));
                }

                let snippets = self
                    .inner
                    .tracks
                    .lock()
                    .get(&track_id)
                    .map(|t| t.snippets.keys().copied().collect::<Vec<_>>())
                    .unwrap_or_default();

                for snippet_id in snippets {
                    self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
                }

                if let Some(target) = target {
                    self.sync_strip_record(target);
                }

                Some(Undo::DropTrack { track_id })
            }
            Undo::DropTrack { track_id } => {
                let track = self.inner.tracks.lock().remove(&track_id)?;
                let target = track.target;

                self.notify_created(ClientEvent::TrackRemoved(track_id));

                if let Some(target) = target {
                    self.sync_strip_record(target);
                }

                Some(Undo::RestoreTrack {
                    track: Box::new(StoredTrack::of(&track)),
                })
            }
        }
    }

    /// Slide a take along its lane, and across to another.
    pub(crate) fn move_snippet(&self, snippet_id: SnippetId, at: u64, to: Option<TrackId>) {
        if let Some(step) = self.move_snippet_step(snippet_id, at, to) {
            self.remember(step);
            self.notify(ClientEvent::SnippetUpdated(snippet_id));
        }
    }

    pub(crate) fn move_snippets(
        &self,
        snippets: &[api::MoveSnippetRequest],
        restack: Option<&api::ReorderSnippetRequest>,
    ) {
        let mut steps = Vec::new();
        let mut changed = Vec::new();
        if let Some((step, restacked)) =
            restack.and_then(|r| self.reorder_snippet_step(r.snippet_id, r.delta))
        {
            steps.push(step);
            changed.extend(restacked);
        }
        for snippet in snippets {
            if let Some(step) =
                self.move_snippet_step(snippet.snippet_id, snippet.at, snippet.track_id)
            {
                steps.push(step);
                changed.push(snippet.snippet_id);
            }
        }
        self.remember_batch(steps);
        for snippet_id in changed {
            self.notify(ClientEvent::SnippetUpdated(snippet_id));
        }
    }

    fn move_snippet_step(
        &self,
        snippet_id: SnippetId,
        at: u64,
        to: Option<TrackId>,
    ) -> Option<Undo> {
        let mut crossed = None;

        let step = {
            let mut tracks = self.inner.tracks.lock();

            let track_id = Self::track_of(&tracks, snippet_id)?;

            let to = to.filter(|to| tracks.contains_key(to)).unwrap_or(track_id);

            let snippet = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))?;

            if snippet.recording || (snippet.at == at && to == track_id) {
                return None;
            }

            let step = Undo::PlaceSnippet {
                track_id,
                snippet_id,
                at: snippet.at,
                ord: snippet.ord,
                parts: snippet.parts.clone(),
                muted: snippet.muted,
            };
            snippet.at = at;

            if to != track_id {
                let Some(snippet) = tracks
                    .get_mut(&track_id)
                    .and_then(|t| t.snippets.remove(&snippet_id))
                else {
                    return None;
                };

                let Some(track) = tracks.get_mut(&to) else {
                    return None;
                };

                track.snippets.insert(snippet_id, snippet);
                crossed = Some(track_id);
            }
            step
        };

        if let Some(from) = crossed {
            self.restate_lane(from);
        }

        Some(step)
    }

    /// Silence one take, or let it play again.
    pub(crate) fn set_snippet_mute(&self, snippet_id: SnippetId, muted: bool) {
        let step = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.recording || snippet.muted == muted {
                return;
            }

            // Check capture and snapshot placement under the same lock: a writer
            // finishing between them must not leave unfinished lengths in undo.
            let step = Undo::PlaceSnippet {
                track_id,
                snippet_id,
                at: snippet.at,
                ord: snippet.ord,
                parts: snippet.parts.clone(),
                muted: snippet.muted,
            };
            snippet.muted = muted;
            step
        };

        self.remember(step);
        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Call a take something, or take the name off again, which falls back to
    /// naming it after the recording it plays. Unlike [`Self::set_snippet_mute`]
    /// this is not a history step: a name is cosmetic, not an arrangement edit,
    /// so undoing or redoing something else never moves it -- the same as a
    /// plugin's own name.
    pub(crate) fn set_snippet_name(&self, snippet_id: SnippetId, name: &str) {
        let name = name.trim();

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            if snippet.name == name {
                return;
            }

            snippet.name.clear();
            snippet.name.push_str(name);
        }

        self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// **Join two takes into one, crossfading where they overlap.**
    #[cfg(test)]
    pub(crate) fn join_run(&self, snippets: &[SnippetId], shape: api::FadeShape) -> (u32, u32) {
        let mut ordered = snippets.to_vec();

        ordered.sort_by_key(|id| {
            let tracks = self.inner.tracks.lock();

            let at = tracks
                .values()
                .find_map(|t| t.snippets.get(id))
                .map(|s| s.at);

            (at, *id)
        });

        let Some((&first, rest)) = ordered.split_first() else {
            return (0, 0);
        };

        let mut applied = 0;
        let mut refused = 0;
        for &next in rest {
            if self.join_snippet_result(next, first, shape).is_ok() {
                applied += 1;
            } else {
                refused += 1;
            }
        }
        (applied, refused)
    }

    pub(crate) fn join_run_outcome(
        &self,
        snippets: &[SnippetId],
        shape: api::FadeShape,
    ) -> (u32, Vec<api::TrackActionRefusal>) {
        let mut ordered = snippets.to_vec();
        ordered.sort_by_key(|id| {
            let tracks = self.inner.tracks.lock();
            let at = tracks
                .values()
                .find_map(|t| t.snippets.get(id))
                .map(|s| s.at);
            (at, *id)
        });
        let Some((&first, rest)) = ordered.split_first() else {
            return (0, vec![]);
        };
        if rest.is_empty()
            && !self
                .inner
                .tracks
                .lock()
                .values()
                .any(|track| track.snippets.contains_key(&first))
        {
            return (0, vec![api::TrackActionRefusal::Missing]);
        }
        let mut applied = 0;
        let mut refusals = vec![];
        for &next in rest {
            match self.join_snippet_result(next, first, shape) {
                Ok(_) => applied += 1,
                Err(refusal) => refusals.push(refusal),
            }
        }
        (applied, refusals)
    }

    #[cfg(test)]
    pub(crate) fn join_snippets(
        &self,
        snippet_id: SnippetId,
        onto: SnippetId,
        shape: api::FadeShape,
    ) -> Option<SnippetId> {
        self.join_snippet_result(snippet_id, onto, shape).ok()
    }

    fn join_snippet_result(
        &self,
        snippet_id: SnippetId,
        onto: SnippetId,
        shape: api::FadeShape,
    ) -> Result<SnippetId, api::TrackActionRefusal> {
        if snippet_id == onto {
            return Err(api::TrackActionRefusal::NotAdjacent);
        }

        let (kept, dropped, track_id, steps) = {
            let mut tracks = self.inner.tracks.lock();

            let track_id =
                Self::track_of(&tracks, snippet_id).ok_or(api::TrackActionRefusal::Missing)?;

            if Self::track_of(&tracks, onto).ok_or(api::TrackActionRefusal::Missing)? != track_id {
                return Err(api::TrackActionRefusal::DifferentTrack);
            }

            let track = tracks
                .get_mut(&track_id)
                .ok_or(api::TrackActionRefusal::Missing)?;

            let a = track
                .snippets
                .get(&snippet_id)
                .ok_or(api::TrackActionRefusal::Missing)?;
            let b = track
                .snippets
                .get(&onto)
                .ok_or(api::TrackActionRefusal::Missing)?;

            if a.recording || b.recording {
                return Err(api::TrackActionRefusal::Recording);
            }

            let (first, second) = match (a.at, a.id) <= (b.at, b.id) {
                true => (snippet_id, onto),
                false => (onto, snippet_id),
            };

            let taken = track
                .snippets
                .remove(&second)
                .ok_or(api::TrackActionRefusal::Missing)?;
            let kept = track
                .snippets
                .get_mut(&first)
                .ok_or(api::TrackActionRefusal::Missing)?;

            let Some(start) = taken.at.checked_sub(kept.at) else {
                track.snippets.insert(second, taken);
                return Err(api::TrackActionRefusal::NotAdjacent);
            };

            if start > kept.len() {
                track.snippets.insert(second, taken);
                return Err(api::TrackActionRefusal::NotAdjacent);
            }

            // The later take is removed, so its inverse must recreate it.
            // Capture both inputs under the same lock as the join.
            let steps = vec![
                Undo::PlaceSnippet {
                    track_id,
                    snippet_id: first,
                    at: kept.at,
                    ord: kept.ord,
                    parts: kept.parts.clone(),
                    muted: kept.muted,
                },
                Undo::RestoreSnippet {
                    track_id,
                    snippet: Box::new(taken.clone()),
                },
            ];

            for (at, mut part) in taken.parts.into_iter().enumerate() {
                part.start = part.start.saturating_add(start);
                part.fade_in = 0;

                if at == 0 {
                    part.shape = shape;
                }

                kept.parts.push(part);
            }

            kept.parts.sort_by_key(|part| part.start);
            (first, second, track_id, steps)
        };

        self.remember(Undo::Batch(steps));
        self.restate_lane(track_id);

        self.notify_created(ClientEvent::SnippetRemoved(track_id, dropped));
        self.notify_created(ClientEvent::SnippetUpdated(kept));
        Ok(kept)
    }

    /// **Take a crossfaded take apart**, leaving one take where each part
    /// played. The take keeps its identity for its first part; the rest are
    /// minted, as a cut mints the half it makes.
    pub(crate) fn part_snippet(&self, snippet_id: SnippetId) -> Option<Vec<SnippetId>> {
        let step = self.placed(snippet_id)?;

        let (made, track_id) = {
            let mut tracks = self.inner.tracks.lock();
            let track_id = Self::track_of(&tracks, snippet_id)?;
            let track = tracks.get_mut(&track_id)?;
            let snippet = track.snippets.get_mut(&snippet_id)?;

            if snippet.parts.len() < 2 {
                return None;
            }

            let at = snippet.at;
            let ord = snippet.ord;
            let muted = snippet.muted;
            let name = snippet.name.clone();

            let rest = snippet.parts.split_off(1);

            if let Some(part) = snippet.parts.first_mut() {
                part.fade_out = 0;
            }

            let mut made = vec![snippet_id];

            for mut part in rest {
                let id = SnippetId::random();
                let start = part.start;

                part.start = 0;
                part.fade_in = 0;
                part.fade_out = 0;

                track.snippets.insert(
                    id,
                    Snippet {
                        id,
                        at: at.saturating_add(start),
                        ord,
                        recording: false,
                        muted,
                        parts: vec![part],
                        name: name.clone(),
                    },
                );

                made.push(id);
            }

            (made, track_id)
        };

        let mut steps = vec![step];

        steps.extend(
            made.iter()
                .skip(1)
                .map(|id| Undo::DropSnippet { snippet_id: *id }),
        );

        self.remember(Undo::Batch(steps));
        self.restate_lane(track_id);

        for id in &made {
            self.notify_created(ClientEvent::SnippetUpdated(*id));
        }

        Some(made)
    }

    /// How a fade travels, on one seam of one take.
    pub(crate) fn shape_snippet(
        &self,
        snippet_id: SnippetId,
        part: usize,
        shape: api::FadeShape,
        fade: bool,
    ) {
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(part) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .and_then(|s| s.parts.get_mut(part))
            else {
                return;
            };

            let held = match fade {
                true => &mut part.fade_shape,
                false => &mut part.shape,
            };

            if *held == shape {
                return;
            }

            *held = shape;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// **How long the fade at one end of a take is.** Only for a fade with
    /// nothing to cross into; a crossfade takes its length from the overlap, and
    /// is changed by sliding the parts.
    pub(crate) fn fade_snippet(&self, snippet_id: SnippetId, part: usize, tail: bool, frames: u64) {
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(part) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
                .and_then(|s| s.parts.get_mut(part))
            else {
                return;
            };

            let frames = frames.min(part.len);

            let was = match tail {
                true => &mut part.fade_out,
                false => &mut part.fade_in,
            };

            if *was == frames {
                return;
            }

            *was = frames;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// **Where one part sits inside its take**, which is what dragging a
    /// crossfade's control points moves: sliding the later part against the
    /// earlier is how the overlap, and so the crossfade, is lengthened.
    pub(crate) fn slide_part(&self, snippet_id: SnippetId, part: usize, start: u64) {
        if part == 0 {
            return;
        }

        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();

            let Some(track_id) = Self::track_of(&tracks, snippet_id) else {
                return;
            };

            let Some(snippet) = tracks
                .get_mut(&track_id)
                .and_then(|t| t.snippets.get_mut(&snippet_id))
            else {
                return;
            };

            let after = snippet.parts.get(part.saturating_sub(1)).map(|p| p.start);
            let before = snippet.parts.get(part + 1).map(|p| p.start);

            let Some(held) = snippet.parts.get_mut(part) else {
                return;
            };

            let start = start
                .max(after.map(|at| at.saturating_add(1)).unwrap_or(0))
                .min(before.unwrap_or(u64::MAX));

            if held.start == start {
                return;
            }

            held.start = start;
        }

        if let Some(step) = step {
            self.remember(step);
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
    }

    /// Cut a take in two at a point on the transport.
    #[cfg(test)]
    pub(crate) fn cut_snippet(&self, snippet_id: SnippetId, at: u64) -> Option<SnippetId> {
        self.cut_snippet_result(snippet_id, at).ok()
    }

    fn cut_snippet_result(
        &self,
        snippet_id: SnippetId,
        at: u64,
    ) -> Result<SnippetId, api::TrackActionRefusal> {
        let tail_id = SnippetId::random();
        let step = self.placed(snippet_id);

        {
            let mut tracks = self.inner.tracks.lock();
            let track_id =
                Self::track_of(&tracks, snippet_id).ok_or(api::TrackActionRefusal::Missing)?;
            let track = tracks
                .get_mut(&track_id)
                .ok_or(api::TrackActionRefusal::Missing)?;
            let snippet = track
                .snippets
                .get_mut(&snippet_id)
                .ok_or(api::TrackActionRefusal::Missing)?;

            if snippet.recording {
                return Err(api::TrackActionRefusal::Recording);
            }

            if !snippet.covers(at) || at == snippet.at {
                return Err(api::TrackActionRefusal::Outside);
            }

            let head = at - snippet.at;

            let tail = Snippet {
                id: tail_id,
                at,
                ord: snippet.ord,
                recording: false,
                muted: snippet.muted,
                parts: snippet.split_parts(head),
                name: snippet.name.clone(),
            };

            track.snippets.insert(tail_id, tail);
        }

        if let Some(step) = step {
            self.remember(Undo::Batch(vec![
                step,
                Undo::DropSnippet {
                    snippet_id: tail_id,
                },
            ]));
        }

        self.notify(ClientEvent::SnippetUpdated(snippet_id));
        self.notify_created(ClientEvent::SnippetUpdated(tail_id));
        Ok(tail_id)
    }

    pub(crate) fn cut_snippet_outcome(
        &self,
        snippet_id: SnippetId,
        at: u64,
    ) -> Result<(), api::TrackActionRefusal> {
        self.cut_snippet_result(snippet_id, at).map(|_| ())
    }

    /// Remove a take.
    #[cfg(test)]
    pub(crate) fn remove_snippet(&self, snippet_id: SnippetId) -> bool {
        self.remove_snippet_outcome(snippet_id).is_ok()
    }

    pub(crate) fn remove_snippet_outcome(
        &self,
        snippet_id: SnippetId,
    ) -> Result<(), api::TrackActionRefusal> {
        match self.remove_snippet_step_result(snippet_id) {
            Ok((track_id, step)) => {
                self.remember(step);
                self.notify(ClientEvent::SnippetRemoved(track_id, snippet_id));
                Ok(())
            }
            Err(refusal) => Err(refusal),
        }
    }

    #[cfg(test)]
    pub(crate) fn remove_snippets(&self, snippets: &[SnippetId]) -> (u32, u32) {
        let (removed, steps): (Vec<_>, Vec<_>) = snippets
            .iter()
            .filter_map(|id| {
                self.remove_snippet_step(*id)
                    .map(|(track_id, step)| ((track_id, *id), step))
            })
            .unzip();
        let applied = steps.len() as u32;
        let refused = snippets.len() as u32 - applied;
        self.remember_batch(steps);
        for (track_id, snippet_id) in removed {
            self.notify(ClientEvent::SnippetRemoved(track_id, snippet_id));
        }
        (applied, refused)
    }

    pub(crate) fn remove_snippets_outcome(
        &self,
        snippets: &[SnippetId],
    ) -> (u32, Vec<api::TrackActionRefusal>) {
        let mut removed = vec![];
        let mut steps = vec![];
        let mut refusals = vec![];
        for &snippet_id in snippets {
            match self.remove_snippet_step_result(snippet_id) {
                Ok((track_id, step)) => {
                    removed.push((track_id, snippet_id));
                    steps.push(step);
                }
                Err(refusal) => refusals.push(refusal),
            }
        }
        let applied = steps.len() as u32;
        self.remember_batch(steps);
        for (track_id, snippet_id) in removed {
            self.notify(ClientEvent::SnippetRemoved(track_id, snippet_id));
        }
        (applied, refusals)
    }

    #[cfg(test)]
    fn remove_snippet_step(&self, snippet_id: SnippetId) -> Option<(TrackId, Undo)> {
        self.remove_snippet_step_result(snippet_id).ok()
    }

    fn remove_snippet_step_result(
        &self,
        snippet_id: SnippetId,
    ) -> Result<(TrackId, Undo), api::TrackActionRefusal> {
        let (track_id, removed) = {
            let mut tracks = self.inner.tracks.lock();

            let track_id =
                Self::track_of(&tracks, snippet_id).ok_or(api::TrackActionRefusal::Missing)?;
            let track = tracks
                .get_mut(&track_id)
                .ok_or(api::TrackActionRefusal::Missing)?;

            match track.snippets.get(&snippet_id) {
                Some(snippet) if snippet.recording => {
                    return Err(api::TrackActionRefusal::Recording);
                }
                Some(_) => {}
                None => return Err(api::TrackActionRefusal::Missing),
            }

            let removed = track
                .snippets
                .remove(&snippet_id)
                .ok_or(api::TrackActionRefusal::Missing)?;

            (track_id, removed)
        };

        Ok((
            track_id,
            Undo::RestoreSnippet {
                track_id,
                snippet: Box::new(removed),
            },
        ))
    }

    /// Append what a take being written has added to its waveform.
    pub(crate) fn extend_peaks(
        &self,
        snippet_id: SnippetId,
        bucket: u32,
        channels: u8,
        min: &[f32],
        max: &[f32],
    ) {
        if min.is_empty() {
            return;
        }

        let mut live = self.inner.live_peaks.lock();

        let peaks = live
            .entry(snippet_id)
            .or_insert_with(|| crate::tracks::file::Peaks::new(bucket, channels));

        if peaks.bucket != bucket || peaks.channels != channels {
            *peaks = crate::tracks::file::Peaks::new(bucket, channels);
        }

        if let Some(level) = peaks.levels.first_mut() {
            level.min.extend_from_slice(min);
            level.max.extend_from_slice(max);
        }
    }

    /// A stretch of the waveform of a take that is still being written, at
    /// whatever resolution is available. Resolve the requested bucket indices
    /// to frames before selecting buckets from a possibly decimated summary.
    pub(crate) fn live_peaks(
        &self,
        snippet_id: SnippetId,
        want: u32,
        from: usize,
        to: usize,
    ) -> Option<(u32, u8, usize, Vec<f32>, Vec<f32>)> {
        let live = self.inner.live_peaks.lock();
        let peaks = live.get(&snippet_id)?;

        let level = crate::tracks::file::level_for(peaks.bucket, want);
        let bucket = peaks.bucket_at(level);
        let stride = u64::from(bucket.max(1));
        let want = u64::from(want.max(1));
        let start = ((from as u64).saturating_mul(want) / stride) as usize;
        let end = (to as u64).saturating_mul(want).div_ceil(stride) as usize;
        let (min, max) = peaks.fold_from(level, start, end);

        Some((bucket, peaks.channels, start, min, max))
    }

    /// Forget a take's live waveform, which the file beside it now holds.
    #[inline]
    pub(crate) fn forget_live_peaks(&self, snippet_id: SnippetId) {
        self.inner.live_peaks.lock().remove(&snippet_id);
    }

    /// The still-writing snippet that names this recording, if the recording
    /// is being written right now. The Library's Player opens a recording by
    /// identity alone, with no snippet id in hand -- this is how that lookup
    /// finds the live snippet behind an active recording, so a request for it
    /// can read [`Self::live_peaks`] the same way a take's own player does,
    /// rather than falling to [`Self::recording_placement`] and the disk.
    pub(crate) fn active_recording_snippet(&self, recording_id: RecordingId) -> Option<SnippetId> {
        self.inner
            .tracks
            .lock()
            .values()
            .flat_map(|track| track.snippets.values())
            .find(|snippet| {
                snippet.recording
                    && snippet
                        .parts
                        .iter()
                        .any(|part| part.recording_id == recording_id)
            })
            .map(|snippet| snippet.id)
    }

    /// Where a take sits in the recording it names, and whether it is still
    /// being written.
    /// **Where one recording's audio is, without asking any take about it.**
    pub(crate) fn recording_placement(
        &self,
        recording_id: RecordingId,
        offset: u64,
        len: u64,
    ) -> Option<Placement> {
        let recordings = self.inner.recordings.lock();
        let recording = recordings.get(&recording_id)?;

        Some(Placement {
            recording_id,
            file: recording.file.clone(),
            offset,
            len,
            recording: false,
        })
    }

    pub(crate) fn snippet_placement(
        &self,
        snippet_id: SnippetId,
        part: usize,
    ) -> Option<Placement> {
        let (recording_id, offset, len, writing) = {
            let tracks = self.inner.tracks.lock();
            let snippet = tracks.values().find_map(|t| t.snippets.get(&snippet_id))?;

            let held = snippet.parts.get(part)?;

            (held.recording_id, held.offset, held.len, snippet.recording)
        };

        let file = {
            let recordings = self.inner.recordings.lock();
            let recording = recordings.get(&recording_id)?;
            recording.file.clone()
        };

        Some(Placement {
            recording_id,
            file,
            offset,
            len,
            recording: writing,
        })
    }

    /// **Change what a MIDI take plays.** One call is one gesture of the piano
    /// roll and one step of the history, however many notes it moved.
    ///
    /// A take that is still being written is refused: the disk side is
    /// appending to that file every pass and a rewrite under it would be
    /// overwritten by the next flush.
    pub(crate) async fn edit_notes(
        &self,
        snippet_id: SnippetId,
        part: usize,
        remove: &[api::Note],
        add: &[api::Note],
    ) -> bool {
        self.edit_notes_inner(
            snippet_id,
            part,
            remove,
            add,
            #[cfg(test)]
            None,
        )
        .await
    }

    async fn edit_notes_inner(
        &self,
        snippet_id: SnippetId,
        part: usize,
        remove: &[api::Note],
        add: &[api::Note],
        #[cfg(test)] pause: Option<(&tokio::sync::Notify, &tokio::sync::Notify)>,
    ) -> bool {
        // File publication and remembering its inverse are one transaction.
        // A second editor or history press must not fit between them.
        let _held = self.inner.stepping.lock().await;
        let Some(step) = self.edit_notes_step(snippet_id, part, remove, add).await else {
            return false;
        };

        #[cfg(test)]
        if let Some((entered, resume)) = pause {
            entered.notify_one();
            resume.notified().await;
        }

        self.remember(step);
        true
    }

    pub(crate) async fn edit_notes_batch(&self, edits: &[api::EditNotesRequest]) -> Vec<bool> {
        let _held = self.inner.stepping.lock().await;
        let mut steps = Vec::new();
        let mut taken = Vec::with_capacity(edits.len());
        for edit in edits {
            let step = self
                .edit_notes_step(edit.snippet_id, edit.part as usize, &edit.remove, &edit.add)
                .await;
            taken.push(step.is_some());
            steps.extend(step);
        }
        self.remember_batch(steps);
        taken
    }

    /// The caller holds `stepping` until every inverse in the gesture is remembered.
    async fn edit_notes_step(
        &self,
        snippet_id: SnippetId,
        part: usize,
        remove: &[api::Note],
        add: &[api::Note],
    ) -> Option<Undo> {
        let (recording_id, offset, len) = {
            let tracks = self.inner.tracks.lock();
            let snippet = tracks.values().find_map(|t| t.snippets.get(&snippet_id));

            match snippet {
                Some(snippet) if snippet.recording => return None,
                Some(snippet) => match snippet.parts.get(part) {
                    Some(held) => (held.recording_id, held.offset, held.len),
                    None => return None,
                },
                None => return None,
            }
        };

        if remove
            .iter()
            .chain(add)
            .any(|note| !note.starts_in(offset, len))
            || add.iter().any(|note| {
                note.len == 0
                    || note.channel > 15
                    || note.note > 127
                    || !(1..=127).contains(&note.velocity)
            })
        {
            return None;
        }

        let work = NoteWork {
            recording_id,
            remove: remove.to_vec(),
            add: add.to_vec(),
        };

        let done = self.run_note_work(work).await?;
        Some(Undo::Notes {
            recording_id,
            remove: done.add,
            add: done.remove,
        })
    }

    /// **Rewrite one MIDI take's file**, and say what it actually took out.
    ///
    /// A stale removal refuses the whole gesture. Two views of a shared
    /// recording must not turn the same physical note into two replacements.
    /// Additions sharing an onset are merged, including an existing note there;
    /// history carries that displaced note so undo restores it exactly.
    ///
    /// Everything a browser is told about this happens after the write, so a
    /// question asked on the back of the news cannot be answered from the file
    /// as it was before.
    ///
    /// **One rewrite at a time, over `note_work`.** A rewrite is a read of the
    /// whole take, an edit in memory and a write of the whole take back, and
    /// nothing on the way holds the file. Two gestures in flight together -
    /// drag a note, then nudge it before the first reply lands - are two
    /// requests and so two tasks, and unserialized they both read the take as
    /// it was before either of them and the later write drops the earlier
    /// edit. `edit_notes` has already answered yes to both and put a history
    /// step in for each, so the step for the lost edit describes a change the
    /// file does not carry, and stepping back on it removes notes that were
    /// never added.
    ///
    /// The lock is one for all takes rather than one per recording: an edit is
    /// a human gesture and the work is a few thousand messages, so there is
    /// nothing to win from a map of locks that has to be grown and reaped. It
    /// is an async lock because it is held across the blocking task, and it is
    /// taken by nothing the audio thread reaches.
    ///
    /// A take whose file another recording also names is first given a file
    /// of its own (see [`Self::own_file`]), so the edit reaches no other.
    pub(crate) async fn run_note_work(&self, work: NoteWork) -> Option<NoteWork> {
        let file = self
            .inner
            .recordings
            .lock()
            .get(&work.recording_id)
            .map(|recording| recording.file.clone())?;

        if !file.ends_with(crate::tracks::midi::MIDI) {
            return None;
        }

        let files = self.track_files();

        if files.is_unset() {
            return None;
        }

        let _held = self.inner.note_work.lock().await;

        let file = match self.own_file(work.recording_id).await {
            Ok(file) => file,
            Err(error) => {
                tracing::warn!(?error, file, "Could not give a MIDI take a file of its own");
                return None;
            }
        };

        let path = files.directory().join(&file);
        let storage = files.storage.clone();

        let NoteWork {
            recording_id,
            remove,
            add,
        } = work;

        let written = {
            let add = add.clone();

            blocking::spawn("edit-notes", move || {
                let take = crate::tracks::midi::open(&*storage, &path)?;
                let end = take.end();
                let held = take.notes(end);
                if remove.iter().any(|note| !held.contains(note)) {
                    return anyhow::Ok(None);
                }
                let mut removed: std::collections::BTreeMap<_, _> =
                    remove.iter().map(|note| (note.key(), *note)).collect();
                let mut added = std::collections::BTreeMap::new();
                for note in add {
                    added
                        .entry(note.key())
                        .and_modify(|held: &mut api::Note| held.len = held.len.max(note.len))
                        .or_insert(note);
                }
                for note in &held {
                    if added.contains_key(&note.key()) {
                        removed.insert(note.key(), *note);
                    }
                }
                let removed: Vec<_> = removed.into_values().collect();
                let added: Vec<_> = added.into_values().collect();
                let (bytes, removed) = take.edited(end, &removed, &added);
                // Truncating the live file makes even a failed write an edit.
                // Publish a complete sibling instead; random names also keep
                // a staging file left by an interrupted run out of harm's way.
                let mut name = path.file_name().ok_or_else(|| anyhow::anyhow!("missing take filename"))?.to_os_string();
                name.push(format!(".{}.editing", RecordingId::random()));
                let staged = path.with_file_name(name);
                if let Err(error) = storage.write(&staged, &bytes)
                    .and_then(|()| storage.rename(&staged, &path))
                {
                    if let Err(cleanup) = storage.remove(&staged)
                        && cleanup.kind() != std::io::ErrorKind::NotFound
                    {
                        tracing::warn!(?cleanup, path = %staged.display(), "Could not remove a failed note-edit staging file");
                    }
                    return Err(error.into());
                }
                anyhow::Ok(Some((removed, added)))
            })
            .await
        };

        let (removed, added) = match written {
            Ok(Ok(Some(done))) => done,
            Ok(Ok(None)) => return None,
            Ok(Err(error)) => {
                tracing::warn!(?error, file, "Could not edit a MIDI take");
                return None;
            }
            Err(error) => {
                tracing::warn!(?error, file, "Could not edit a MIDI take");
                return None;
            }
        };

        self.inner
            .note_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        if let Some(recording) = self.inner.recordings.lock().get_mut(&recording_id) {
            recording.revision = recording.revision.saturating_add(1);
            recording.notes_edited = crate::tracks::file::now_millis();
        }

        self.restate_lanes();
        self.notify_created(ClientEvent::RecordingUpdated(recording_id));

        Some(NoteWork {
            recording_id,
            remove: removed,
            add: added,
        })
    }

    /// Everything an export needs about one take: what to call it, and which
    /// stretch of which recording it is.
    pub(crate) fn snippet_export(
        &self,
        snippet_id: SnippetId,
    ) -> Option<(
        String,
        String,
        u64,
        u64,
        u32,
        u8,
        api::SampleFormat,
        api::Signal,
    )> {
        let (track_id, index, recording_id, offset, len) = {
            let tracks = self.inner.tracks.lock();

            let (track, snippet) = tracks
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| (t, s)))?;

            if snippet.recording {
                return None;
            }

            let mut ordered = track.snippets.values().collect::<Vec<_>>();
            ordered.sort_by_key(|s| (s.at, s.id));

            let index = ordered
                .iter()
                .position(|s| s.id == snippet_id)
                .unwrap_or_default();

            (
                track.id,
                index,
                snippet.recording_id(),
                snippet.offset(),
                snippet.len(),
            )
        };

        let name = self.track_name(track_id)?;

        let (file, rate, channels, format, signal) = {
            let recordings = self.inner.recordings.lock();
            let recording = recordings.get(&recording_id)?;

            (
                recording.file.clone(),
                recording.rate,
                recording.channels,
                recording.format,
                recording.signal,
            )
        };

        Some((
            format!("{name} {}", index + 1),
            file,
            offset,
            len,
            rate,
            channels,
            format,
            signal,
        ))
    }

    /// Move a take up or down its lane's stack.
    pub(crate) fn reorder_snippet(&self, snippet_id: SnippetId, delta: i32) {
        if let Some((step, restacked)) = self.reorder_snippet_step(snippet_id, delta) {
            self.remember(step);
            for snippet_id in restacked {
                self.notify(ClientEvent::SnippetUpdated(snippet_id));
            }
        }
    }

    fn reorder_snippet_step(
        &self,
        snippet_id: SnippetId,
        delta: i32,
    ) -> Option<(Undo, Vec<SnippetId>)> {
        let (steps, restacked) = {
            let mut tracks = self.inner.tracks.lock();

            let Some(track) = tracks
                .values_mut()
                .find(|t| t.snippets.contains_key(&snippet_id))
            else {
                return None;
            };

            let mut order: Vec<SnippetId> = track.snippets.values().map(|s| s.id).collect();
            order.sort_by_key(|id| {
                track
                    .snippets
                    .get(id)
                    .map(|s| (s.ord, s.at, s.id))
                    .unwrap_or_default()
            });

            let Some(from) = order.iter().position(|id| *id == snippet_id) else {
                return None;
            };

            let to = (from as i64 + i64::from(delta)).clamp(0, order.len() as i64 - 1) as usize;

            if to == from {
                return None;
            }

            let moved = order.remove(from);
            order.insert(to, moved);

            // Snapshot all affected placements under this lock before changing
            // any ord; otherwise undo can restore duplicate playback priorities.
            let steps = order
                .iter()
                .enumerate()
                .filter_map(|(ord, id)| {
                    let snippet = track.snippets.get(id)?;
                    (snippet.ord != ord as u32).then(|| Undo::PlaceSnippet {
                        track_id: track.id,
                        snippet_id: *id,
                        at: snippet.at,
                        ord: snippet.ord,
                        parts: snippet.parts.clone(),
                        muted: snippet.muted,
                    })
                })
                .collect::<Vec<_>>();
            let mut restacked = Vec::with_capacity(order.len());

            for (ord, id) in order.into_iter().enumerate() {
                if let Some(snippet) = track.snippets.get_mut(&id) {
                    let ord = ord as u32;

                    if snippet.ord != ord {
                        snippet.ord = ord;
                        restacked.push(id);
                    }
                }
            }

            (steps, restacked)
        };

        (!steps.is_empty()).then_some((Undo::Batch(steps), restacked))
    }

    /// Every project the desk holds.
    pub(crate) fn projects(&self) -> &Mutex<BTreeMap<ProjectId, Project>> {
        &self.inner.projects
    }

    /// Every project as the library lists it, newest save first.
    pub(crate) fn listed_projects(&self) -> Vec<api::LibraryProject> {
        let projects = self.inner.projects.lock();
        let mut listed = projects.values().map(Project::listed).collect::<Vec<_>>();
        listed.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| a.name.cmp(&b.name)));
        listed
    }

    /// Which project the desk has open, which owns what is recorded or
    /// imported now.
    pub(crate) fn open_project_id(&self) -> Option<ProjectId> {
        *self.inner.current_project.lock()
    }

    /// **Which project the timeline came from**, as the library lists it.
    ///
    /// `None` on a desk that has not opened or saved anything yet, and again
    /// once the project it was on is removed -- including a removal that
    /// happened while the desk was down, since what a restart remembers is an
    /// identifier and this is where it is looked up.
    pub(crate) fn current_project(&self) -> Option<api::LibraryProject> {
        let current = (*self.inner.current_project.lock())?;
        self.inner
            .projects
            .lock()
            .get(&current)
            .map(Project::listed)
    }

    /// Say the desk is now on `project_id`, and tell the browsers when that
    /// actually changed the answer.
    ///
    /// Reported as the desk rather than as whoever asked. A browser drops any
    /// event stamped with its own channel, and the browser that opened a
    /// project is exactly the one that has to hear this: pressing Open in the
    /// Library says nothing to the editor standing beside it, so an attributed
    /// event would leave the one window that moved naming the project it was
    /// on before.
    ///
    /// **Written down as well as held**, so that a restart goes on naming the
    /// project the timeline came from instead of coming up on nothing. The
    /// setting carries the identifier alone and opens no project: what is on
    /// the timeline at startup is whatever was left there, and only the name
    /// is remembered. A setting that will not encode is taken out rather than
    /// left behind, so the one thing a restart cannot do is name the project
    /// before last.
    fn set_current_project(&self, project_id: Option<ProjectId>) {
        {
            let mut current = self.inner.current_project.lock();

            if *current == project_id {
                return;
            }

            *current = project_id;
        }

        let desk = self.as_desk();

        let stored = project_id.and_then(|project| api::CurrentProjectConfig { project }.encode());

        match stored {
            Some(value) => desk.set_config(api::CurrentProjectConfig::KEY, value),
            None => desk.remove_config(api::CurrentProjectConfig::KEY),
        }

        desk.notify(ClientEvent::CurrentProjectChanged);
    }

    /// The live lanes detached, in the order they stand, which is the whole of
    /// what a project holds.
    fn stored_tracks(&self) -> Vec<StoredTrack> {
        let tracks = self.inner.tracks.lock();
        let mut ordered = tracks.values().collect::<Vec<_>>();
        ordered.sort_by_key(|t| (t.order, t.id));
        ordered.into_iter().map(StoredTrack::of).collect()
    }

    /// **Write the timeline back over the project it came from**, under
    /// whatever that project is called now.
    ///
    /// By identifier rather than by name: the project may have been renamed
    /// since it was opened, and saving by name would leave the renamed project
    /// untouched and mint a second one under the old name. Nothing open means
    /// nothing to write over, and the browser asks for a name instead.
    pub(crate) fn save_current_project(&self, saved: u64) -> Option<ProjectId> {
        let project_id = (*self.inner.current_project.lock())?;
        let tracks = self.stored_tracks();

        let written = {
            let mut projects = self.inner.projects.lock();

            match projects.get_mut(&project_id) {
                Some(project) => {
                    project.saved = saved;
                    project.tracks = tracks.clone();
                    true
                }
                None => false,
            }
        };

        if !written {
            self.set_current_project(None);
            return None;
        }

        self.adopt_recordings(project_id, &tracks);
        self.notify_created(ClientEvent::ProjectUpdated(project_id));
        Some(project_id)
    }

    /// **Save what is on the timeline right now under `name`.**
    ///
    /// Saving under a name that is already taken replaces that project, which
    /// is what pressing save twice means, and keeps the folder it was filed
    /// in; a new name mints a new one, filed in none. A blank name is the one
    /// thing this refuses, since the library would have nothing to call the
    /// result. Either way the project saved into becomes the one the desk is
    /// on, the way saving under a new name does everywhere.
    pub(crate) fn save_project(&self, name: &str, saved: u64) -> Option<ProjectId> {
        let name = name.trim();

        if name.is_empty() {
            return None;
        }

        let tracks = self.stored_tracks();

        let project_id = {
            let mut projects = self.inner.projects.lock();

            let (project_id, folder) = projects
                .values()
                .find(|p| p.name == name)
                .map(|p| (p.id, p.folder.clone()))
                .unwrap_or_else(|| (ProjectId::random(), String::new()));

            projects.insert(
                project_id,
                Project::of(project_id, name.to_owned(), saved, folder, tracks.clone()),
            );

            project_id
        };

        self.adopt_recordings(project_id, &tracks);
        self.set_current_project(Some(project_id));
        self.notify_created(ClientEvent::ProjectUpdated(project_id));
        Some(project_id)
    }

    /// **What is on the timeline, as a project file**, under the name of the
    /// project it came from -- empty when it came from none.
    pub(crate) fn export_project(&self) -> ProjectFile {
        let name = self.current_project().map(|p| p.name).unwrap_or_default();
        let tracks = self.stored_tracks();
        let recordings = self.inner.recordings.lock();
        ProjectFile::of(&name, &tracks, &recordings)
    }

    /// **Make a new project out of `file`**, leaving the timeline and every
    /// other project alone. It is called what the file says, or `fallback`
    /// where the file names nothing (and the browser draws a project with no
    /// name at all as unnamed), with a number after it when a project of
    /// that name is already here: saving by name writes over the project it
    /// finds, so a second of the same name would be one careless save from
    /// being lost. The new project owns what its takes play, as
    /// `own_project_recordings` says.
    pub(crate) fn import_project(
        &self,
        file: &ProjectFile,
        fallback: &str,
        saved: u64,
    ) -> ProjectId {
        let tracks = file.stored_tracks();

        let project_id = {
            let mut projects = self.inner.projects.lock();

            let base = match file.name.trim() {
                "" => fallback.trim(),
                name => name,
            };

            let taken = |name: &str| projects.values().any(|p| p.name == name);

            let mut name = base.to_owned();
            let mut n = 2u32;

            while taken(&name) {
                name = format!("{base} ({n})");
                n += 1;
            }

            let project_id = ProjectId::random();
            projects.insert(
                project_id,
                Project::of(project_id, name, saved, String::new(), tracks),
            );
            project_id
        };

        self.own_project_recordings(project_id);
        self.notify_created(ClientEvent::ProjectUpdated(project_id));
        project_id
    }

    /// **Put a saved project on the timeline, replacing what is there.**
    ///
    /// Everything on the timeline goes, unsaved or not: the browser is what
    /// warns about that, before this is ever called. A lane still writing a
    /// take refuses the whole open rather than half of it -- pulling the
    /// timeline out from under a running recording would leave a file nothing
    /// names.
    ///
    /// The edit history is dropped with the old timeline. A step naming lanes
    /// and takes that are no longer there is not an undo anybody could take.
    /// The recordings the old timeline played stay in the Library.
    pub(crate) fn open_project(&self, project_id: ProjectId) -> Result<(), api::ProjectRefusal> {
        let Some(project) = self.inner.projects.lock().get(&project_id).cloned() else {
            return Err(api::ProjectRefusal::Missing);
        };

        self.replace_timeline(&project.tracks)?;
        self.set_current_project(Some(project_id));
        Ok(())
    }

    /// **Clear the timeline for a new project**, which is opening a project
    /// that holds nothing: the same refusal while a lane is writing a take,
    /// and the same edit history dropped with the old timeline. With
    /// `keep_layout` the project holds the lanes as they are, each with its
    /// name, order, routing and settings, but no takes.
    ///
    /// The saved projects are left alone, and so are the recordings. The desk
    /// is on no project afterwards, so the first save asks for a name rather
    /// than writing over the project that was open before.
    pub(crate) fn new_project(&self, keep_layout: bool) -> Result<(), api::ProjectRefusal> {
        let mut lanes = if keep_layout {
            self.stored_tracks()
        } else {
            Vec::new()
        };

        for lane in &mut lanes {
            lane.snippets.clear();
        }

        self.replace_timeline(&lanes)?;
        self.set_current_project(None);
        Ok(())
    }

    /// Put `stored` on the timeline in place of every lane there, and tell
    /// the browsers. Refused whole while any lane is writing a take.
    fn replace_timeline(&self, stored: &[StoredTrack]) -> Result<(), api::ProjectRefusal> {
        let (gone, arrived, targets) = {
            let mut tracks = self.inner.tracks.lock();

            if tracks
                .values()
                .any(|t| t.snippets.values().any(|s| s.recording))
            {
                return Err(api::ProjectRefusal::Recording);
            }

            let mut targets = Vec::new();
            let mut gone = Vec::new();

            for (&id, track) in tracks.iter() {
                gone.push((id, track.snippets.keys().copied().collect::<Vec<_>>()));
                targets.extend(track.target);
            }

            tracks.clear();

            let mut arrived = Vec::new();

            for (order, stored) in stored.iter().enumerate() {
                let mut track = stored.to_live_track();
                track.order = order as u32;
                targets.extend(track.target);
                arrived.push((track.id, track.snippets.keys().copied().collect::<Vec<_>>()));
                tracks.insert(track.id, track);
            }

            (gone, arrived, targets)
        };

        {
            let mut undo = self.inner.undo.lock();
            *undo = History::default();
        }

        self.mark_history_dirty();

        for (track_id, snippets) in gone {
            for snippet_id in snippets {
                self.notify_created(ClientEvent::SnippetRemoved(track_id, snippet_id));
            }

            self.notify_created(ClientEvent::TrackRemoved(track_id));
        }

        for (track_id, snippets) in arrived {
            self.notify_created(ClientEvent::TrackUpdated(track_id));

            for field in ConfigField::TRACK {
                self.notify_created(ClientEvent::TrackConfigChanged(track_id, field.key()));
            }

            for snippet_id in snippets {
                self.notify_created(ClientEvent::SnippetUpdated(snippet_id));
            }
        }

        self.notify_created(ClientEvent::TracksReordered);

        for target in targets {
            self.as_desk().sync_strip_record(target);
        }

        Ok(())
    }

    /// **File a project under `folder`**, or under none when it is empty,
    /// leaving what it holds alone.
    pub(crate) fn file_project(
        &self,
        project_id: ProjectId,
        folder: &str,
    ) -> Result<(), api::ProjectRefusal> {
        let folder = folder.trim();

        {
            let mut projects = self.inner.projects.lock();

            let Some(project) = projects.get_mut(&project_id) else {
                return Err(api::ProjectRefusal::Missing);
            };

            if project.folder == folder {
                return Ok(());
            }

            project.folder = folder.to_owned();
        }

        // Filing into a folder is one of the two ways a folder comes to
        // exist, so that dragging a project onto a name is not two requests.
        // The folder it left stays: nothing said to forget it.
        let made =
            !folder.is_empty() && self.inner.project_folders.lock().insert(folder.to_owned());

        self.notify(ClientEvent::ProjectUpdated(project_id));

        if made {
            self.notify(ClientEvent::ProjectFoldersChanged);
        }

        Ok(())
    }

    /// **Every folder projects are filed under**, once each and in order.
    ///
    /// The folders the desk keeps, plus any a project names that is somehow
    /// not among them -- a project is never drawn outside the list, so the
    /// list answers for every project there is.
    pub(crate) fn listed_project_folders(&self) -> Vec<String> {
        let mut folders = self.inner.project_folders.lock().clone();

        for project in self.inner.projects.lock().values() {
            if !project.folder.is_empty() {
                folders.insert(project.folder.clone());
            }
        }

        folders.into_iter().collect()
    }

    /// Whether nothing is filed in `folder` and no folder is kept inside it.
    fn project_folder_is_empty(&self, folder: &str) -> bool {
        let inside = format!("{folder}/");

        let filed = self
            .inner
            .projects
            .lock()
            .values()
            .any(|p| p.folder == folder || p.folder.starts_with(&inside));

        !filed
            && !self
                .inner
                .project_folders
                .lock()
                .iter()
                .any(|kept| kept.starts_with(&inside))
    }

    /// **Make a project folder with nothing filed in it**, which the desk
    /// keeps until it is removed.
    pub(crate) fn create_project_folder(
        &self,
        folder: &str,
    ) -> Result<(), api::ProjectFolderRefusal> {
        let folder = folder.trim();

        if folder.is_empty() {
            return Err(api::ProjectFolderRefusal::Empty);
        }

        if !self.inner.project_folders.lock().insert(folder.to_owned()) {
            return Err(api::ProjectFolderRefusal::Exists);
        }

        self.notify(ClientEvent::ProjectFoldersChanged);
        Ok(())
    }

    /// **Call a project folder something else**, taking every project filed
    /// in it along.
    pub(crate) fn rename_project_folder(
        &self,
        folder: &str,
        name: &str,
    ) -> Result<(), api::ProjectFolderRefusal> {
        let folder = folder.trim();
        let name = name.trim();

        if name.is_empty() {
            return Err(api::ProjectFolderRefusal::Empty);
        }

        let inside = format!("{folder}/");

        // A folder kept inside the one being renamed moves with it, the same
        // way removing is refused while one is in there: `/` is what nesting
        // is made of here, so the two have to read it the same way.
        let renamed = |kept: &str| {
            if kept == folder {
                Some(name.to_owned())
            } else {
                kept.strip_prefix(&inside)
                    .map(|rest| format!("{name}/{rest}"))
            }
        };

        {
            let mut folders = self.inner.project_folders.lock();

            if !folders.contains(folder) {
                return Err(api::ProjectFolderRefusal::Missing);
            }

            if folder == name {
                return Ok(());
            }

            let moving = folders
                .iter()
                .filter_map(|kept| Some((kept.clone(), renamed(kept)?)))
                .collect::<Vec<_>>();

            if moving.iter().any(|(_, to)| folders.contains(to)) {
                return Err(api::ProjectFolderRefusal::Exists);
            }

            for (from, to) in moving {
                folders.remove(&from);
                folders.insert(to);
            }
        }

        let refiled = {
            let mut projects = self.inner.projects.lock();
            let mut refiled = Vec::new();

            for project in projects.values_mut() {
                if let Some(to) = renamed(&project.folder) {
                    project.folder = to;
                    refiled.push(project.id);
                }
            }

            refiled
        };

        for project_id in refiled {
            self.notify(ClientEvent::ProjectUpdated(project_id));
        }

        self.notify(ClientEvent::ProjectFoldersChanged);
        Ok(())
    }

    /// **Forget a project folder**, which is only ever an empty one: the
    /// projects filed in a folder are not moved or deleted on its behalf.
    pub(crate) fn remove_project_folder(
        &self,
        folder: &str,
    ) -> Result<(), api::ProjectFolderRefusal> {
        let folder = folder.trim();

        if !self.inner.project_folders.lock().contains(folder) {
            return Err(api::ProjectFolderRefusal::Missing);
        }

        if !self.project_folder_is_empty(folder) {
            return Err(api::ProjectFolderRefusal::NotEmpty);
        }

        if !self.inner.project_folders.lock().remove(folder) {
            return Err(api::ProjectFolderRefusal::Missing);
        }

        self.notify(ClientEvent::ProjectFoldersChanged);
        Ok(())
    }

    /// Call a project something else, leaving what it holds alone.
    pub(crate) fn rename_project(
        &self,
        project_id: ProjectId,
        name: &str,
    ) -> Result<(), api::ProjectRefusal> {
        let name = name.trim();

        if name.is_empty() {
            return Err(api::ProjectRefusal::Name);
        }

        {
            let mut projects = self.inner.projects.lock();

            let Some(project) = projects.get_mut(&project_id) else {
                return Err(api::ProjectRefusal::Missing);
            };

            if project.name == name {
                return Ok(());
            }

            project.name = name.to_owned();
        }

        self.notify(ClientEvent::ProjectUpdated(project_id));
        Ok(())
    }

    /// **Forget a project.** The recordings it owned stay, unowned, and so do
    /// its Library folders.
    ///
    /// Removing the project the desk is on leaves the timeline alone and says
    /// the desk is on nothing: what is in front of somebody is still theirs to
    /// save, it just has nowhere to go back to.
    pub(crate) fn remove_project(&self, project_id: ProjectId) -> Result<(), api::ProjectRefusal> {
        if self.inner.projects.lock().remove(&project_id).is_none() {
            return Err(api::ProjectRefusal::Missing);
        }

        let was_current = *self.inner.current_project.lock() == Some(project_id);

        if was_current {
            self.set_current_project(None);
        }

        let released = self.set_recording_owners(Some(project_id), None, |_| true);

        let refolded = {
            let mut folders = self.inner.library_folders.lock();
            let owned = folders
                .iter()
                .filter(|(owner, _)| *owner == Some(project_id))
                .cloned()
                .collect::<Vec<_>>();

            for (_, folder) in &owned {
                folders.insert((None, folder.clone()));
            }

            for kept in &owned {
                folders.remove(kept);
            }

            !owned.is_empty()
        };

        self.notify(ClientEvent::ProjectRemoved(project_id));

        if released || refolded {
            self.notify(ClientEvent::LibraryFoldersChanged);
        }

        Ok(())
    }

    /// Give every recording of `from` that `pick` takes to `to`, answering
    /// whether any moved.
    fn set_recording_owners(
        &self,
        from: Option<ProjectId>,
        to: Option<ProjectId>,
        pick: impl Fn(&Recording) -> bool,
    ) -> bool {
        let moved = {
            let mut recordings = self.inner.recordings.lock();
            let mut moved = Vec::new();

            for recording in recordings.values_mut() {
                if recording.project == from && pick(recording) {
                    recording.project = to;
                    moved.push(recording.id);
                }
            }

            moved
        };

        for &recording_id in &moved {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }

        !moved.is_empty()
    }

    /// **Give `project_id` the unowned recordings `tracks` play**, which is
    /// what saving a timeline recorded on no project files them under.
    /// Recordings another project owns stay with it.
    fn adopt_recordings(&self, project_id: ProjectId, tracks: &[StoredTrack]) {
        let mut named = HashSet::new();

        for track in tracks {
            track.recordings(&mut named);
        }

        if self.set_recording_owners(None, Some(project_id), |r| named.contains(&r.id)) {
            self.notify(ClientEvent::LibraryFoldersChanged);
        }
    }

    /// **A copy of `recording_id` owned by `to`**, naming the same file, with
    /// its name and folder but none of its history. Answers the copy's id.
    pub(crate) fn copy_recording(
        &self,
        recording_id: RecordingId,
        to: Option<ProjectId>,
    ) -> Option<RecordingId> {
        let copy = RecordingId::random();

        {
            let mut recordings = self.inner.recordings.lock();
            let source = recordings.get(&recording_id)?;

            let copied = Recording {
                id: copy,
                project: to,
                revision: 0,
                removed: false,
                unfinished: false,
                history: Vec::new(),
                ..source.clone()
            };

            recordings.insert(copy, copied);
        }

        self.notify_created(ClientEvent::RecordingUpdated(copy));
        Some(copy)
    }

    /// **Make `project_id` the owner of every recording its saved takes
    /// play**: an unowned one is given to it, and one another project owns is
    /// copied for it, with its takes pointed at the copy.
    fn own_project_recordings(&self, project_id: ProjectId) {
        let named = {
            let projects = self.inner.projects.lock();
            let mut named = HashSet::new();

            if let Some(project) = projects.get(&project_id) {
                for track in &project.tracks {
                    track.recordings(&mut named);
                }
            }

            named
        };

        let foreign = self
            .inner
            .recordings
            .lock()
            .values()
            .filter(|r| named.contains(&r.id) && r.project.is_some_and(|p| p != project_id))
            .map(|r| r.id)
            .collect::<Vec<_>>();

        let mut copies = HashMap::new();

        for recording_id in foreign {
            if let Some(copy) = self.copy_recording(recording_id, Some(project_id)) {
                copies.insert(recording_id, copy);
            }
        }

        if !copies.is_empty() {
            let mut projects = self.inner.projects.lock();

            if let Some(project) = projects.get_mut(&project_id) {
                for track in &mut project.tracks {
                    for snippet in &mut track.snippets {
                        for part in &mut snippet.parts {
                            if let Some(&copy) = copies.get(&part.recording_id) {
                                part.recording_id = copy;
                            }
                        }
                    }
                }
            }
        }

        let adopted = self.set_recording_owners(None, Some(project_id), |r| named.contains(&r.id));

        if adopted || !copies.is_empty() {
            self.notify(ClientEvent::LibraryFoldersChanged);
        }
    }

    /// **Give every unowned recording a project**, once, for a desk from
    /// before recordings had owners.
    ///
    /// A recording goes to each project whose saved takes play it, and the
    /// timeline counts as the open project's (or as no project's, with none
    /// open). The first keeps the recording; every further project gets a copy
    /// of its own naming the same file, and its saved takes are pointed at the
    /// copy. A recording nothing plays goes to a new project named Unsorted.
    /// Each kept folder goes to every Library with a recording filed in or
    /// under it, and an empty one to Unsorted where there is one.
    pub(crate) fn assign_recording_owners(&self, saved: u64) -> OwnersAssigned {
        let open = self.open_project_id();

        let live = {
            let mut live = self
                .inner
                .tracks
                .lock()
                .values()
                .flat_map(|t| t.snippets.values())
                .flat_map(|s| s.parts.iter().map(|part| part.recording_id))
                .collect::<HashSet<_>>();
            self.inner.undo.lock().recordings(&mut live);
            live
        };

        let uses = self
            .inner
            .projects
            .lock()
            .values()
            .map(|project| {
                let mut named = HashSet::new();

                for track in &project.tracks {
                    track.recordings(&mut named);
                }

                (project.id, named)
            })
            .collect::<BTreeMap<_, _>>();

        let mut unowned = self
            .inner
            .recordings
            .lock()
            .values()
            .filter(|r| r.project.is_none())
            .map(|r| r.id)
            .collect::<Vec<_>>();
        unowned.sort();

        let mut assigned = OwnersAssigned::default();
        let mut unsorted = None;
        let mut owners = Vec::new();
        let mut copies = Vec::new();

        for recording_id in unowned {
            let mut to = Vec::new();

            if live.contains(&recording_id) {
                to.push(open);
            }

            for (&project_id, named) in &uses {
                if named.contains(&recording_id) && !to.contains(&Some(project_id)) {
                    to.push(Some(project_id));
                }
            }

            if to.is_empty() {
                to.push(Some(*unsorted.get_or_insert_with(ProjectId::random)));
                assigned.unsorted += 1;
            }

            let mut to = to.into_iter();
            owners.extend(to.next().map(|first| (recording_id, first)));

            for project_id in to.flatten() {
                copies.push((recording_id, RecordingId::random(), project_id));
            }
        }

        if let Some(project_id) = unsorted {
            let mut projects = self.inner.projects.lock();
            let mut name = String::from("Unsorted");
            let mut n = 2u32;

            while projects.values().any(|p| p.name == name) {
                name = format!("Unsorted ({n})");
                n += 1;
            }

            projects.insert(
                project_id,
                Project::of(project_id, name, saved, String::new(), Vec::new()),
            );
        }

        {
            let mut recordings = self.inner.recordings.lock();

            for &(recording_id, owner) in &owners {
                if let Some(recording) = recordings.get_mut(&recording_id) {
                    recording.project = owner;
                }
            }

            for &(from, copy, project_id) in &copies {
                if let Some(recording) = recordings.get(&from) {
                    let copied = Recording {
                        id: copy,
                        project: Some(project_id),
                        revision: 0,
                        ..recording.clone()
                    };
                    recordings.insert(copy, copied);
                }
            }
        }

        let repointed = {
            let mut projects = self.inner.projects.lock();
            let mut repointed = BTreeSet::new();

            for &(from, copy, project_id) in &copies {
                let Some(project) = projects.get_mut(&project_id) else {
                    continue;
                };

                for track in &mut project.tracks {
                    for snippet in &mut track.snippets {
                        for part in &mut snippet.parts {
                            if part.recording_id == from {
                                part.recording_id = copy;
                                repointed.insert(project_id);
                            }
                        }
                    }
                }
            }

            repointed
        };

        let folders_moved = {
            let filed = self
                .inner
                .recordings
                .lock()
                .values()
                .map(|r| (r.project, r.folder.clone()))
                .collect::<Vec<_>>();

            let mut folders = self.inner.library_folders.lock();
            let kept = folders
                .iter()
                .filter(|(owner, _)| owner.is_none())
                .map(|(_, folder)| folder.clone())
                .collect::<Vec<_>>();
            let mut moved = 0;

            for folder in kept {
                let inside = format!("{folder}/");
                let mut to = filed
                    .iter()
                    .filter(|(_, f)| *f == folder || f.starts_with(&inside))
                    .map(|(owner, _)| *owner)
                    .collect::<BTreeSet<_>>();

                if to.is_empty() {
                    to.extend(unsorted.map(Some));
                }

                if to.is_empty() || (to.len() == 1 && to.contains(&None)) {
                    continue;
                }

                if !to.contains(&None) {
                    folders.remove(&(None, folder.clone()));
                }

                for owner in to {
                    folders.insert((owner, folder.clone()));
                }

                moved += 1;
            }

            moved
        };

        assigned.owned = owners.len();
        assigned.copies = copies.len();
        assigned.folders = folders_moved;
        assigned.projects = repointed.len();

        if let Some(project_id) = unsorted {
            self.notify_created(ClientEvent::ProjectUpdated(project_id));
        }

        for (recording_id, _) in owners {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }

        for (_, copy, _) in copies {
            self.notify_created(ClientEvent::RecordingUpdated(copy));
        }

        for project_id in repointed {
            self.notify(ClientEvent::ProjectUpdated(project_id));
        }

        if assigned.owned > 0 || folders_moved > 0 {
            self.notify(ClientEvent::LibraryFoldersChanged);
        }

        assigned
    }

    /// **Every recording something still names**: a take on the timeline, a
    /// step of the edit history, or a take of a saved project.
    fn recording_references(&self) -> HashSet<RecordingId> {
        let mut named = {
            let tracks = self.inner.tracks.lock();
            tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .flat_map(|s| s.parts.iter().map(|part| part.recording_id))
                .collect()
        };

        self.inner.undo.lock().recordings(&mut named);

        for project in self.inner.projects.lock().values() {
            for track in &project.tracks {
                track.recordings(&mut named);
            }
        }

        named
    }

    /// **Forget the recording rows `gone` picks**, of those nothing names --
    /// see [`Self::recording_references`]. Meant for a row whose audio has
    /// been deleted for good: a row something still names is kept, since the
    /// take naming it would otherwise lose even its mark as broken. Answers
    /// the ids forgotten.
    pub(crate) fn forget_recordings(&self, gone: impl Fn(&Recording) -> bool) -> Vec<RecordingId> {
        let named = self.recording_references();

        let forgotten = {
            let mut recordings = self.inner.recordings.lock();

            let forgotten = recordings
                .values()
                .filter(|r| !named.contains(&r.id) && gone(r))
                .map(|r| r.id)
                .collect::<Vec<_>>();

            for id in &forgotten {
                recordings.remove(id);
            }

            forgotten
        };

        for &id in &forgotten {
            self.notify(ClientEvent::RecordingRemoved(id));
        }

        forgotten
    }

    /// **Take a recording out of the library, or bring it back in** --
    /// `crate::web::remove_recording` and a restore from the retired list,
    /// respectively. Unlike [`Self::forget_recordings`], nothing here is
    /// deleted: a take still naming this id is left exactly where it is,
    /// still finding the row -- just not, once its file is really set aside,
    /// a file still there to read.
    pub(crate) fn set_recording_removed(&self, recording_id: RecordingId, removed: bool) {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return;
            };

            if recording.removed == removed {
                return;
            }

            recording.removed = removed;
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
    }

    /// Whether a recording other than `recording_id` and not in Trash names
    /// `file`, which keeps the file where it is.
    pub(crate) fn file_in_use_elsewhere(&self, recording_id: RecordingId, file: &str) -> bool {
        self.inner
            .recordings
            .lock()
            .values()
            .any(|r| r.id != recording_id && !r.removed && r.file == file)
    }

    /// Whether a recording other than `recording_id`, in Trash or not, names
    /// `file`, which keeps the file on the disk.
    pub(crate) fn file_named_elsewhere(&self, recording_id: RecordingId, file: &str) -> bool {
        self.inner
            .recordings
            .lock()
            .values()
            .any(|r| r.id != recording_id && r.file == file)
    }

    /// **A file name for `recording_id` that no other recording names and
    /// nothing is kept under**, of the same kind as `like`: its own name
    /// where that is free, otherwise a fresh one.
    pub(crate) fn free_file_for(&self, recording_id: RecordingId, like: &str) -> String {
        let files = self.track_files();
        let recordings = self.inner.recordings.lock();
        let mut file = crate::tracks::own_file(recording_id, like);

        for _ in 0..8 {
            let named = recordings
                .values()
                .any(|r| r.id != recording_id && r.file == file);

            if !named && !files.storage().exists(&files.directory().join(&file)) {
                break;
            }

            file = crate::tracks::own_file(RecordingId::random(), like);
        }

        file
    }

    /// **Give `recording_id` a file of its own** where another recording
    /// names the one it plays, so what is written to it next reaches no
    /// other: the file is copied under a name of its own and only this
    /// recording is pointed at the copy. Answers the file it plays.
    pub(crate) async fn own_file(&self, recording_id: RecordingId) -> anyhow::Result<String> {
        let file = self
            .recording(recording_id)
            .map(|r| r.file)
            .ok_or_else(|| anyhow::anyhow!("no recording {recording_id:?}"))?;

        if file.is_empty() || !self.file_named_elsewhere(recording_id, &file) {
            return Ok(file);
        }

        let to = self.free_file_for(recording_id, &file);
        let files = self.track_files();

        {
            let files = files.clone();
            let from = files.directory().join(&file);
            let to = to.clone();
            blocking::spawn("own-file", move || {
                crate::tracks::import::copy_in(&files, &from, &to)
            })
            .await??;
        }

        let switched = {
            let mut recordings = self.inner.recordings.lock();

            match recordings.get_mut(&recording_id) {
                Some(recording) if recording.file == file => {
                    recording.file = to.clone();
                    true
                }
                _ => false,
            }
        };

        if !switched {
            _ = files.storage().remove(&files.directory().join(&to));
            anyhow::bail!("{recording_id:?} moved off {file} while it was copied");
        }

        tracing::info!(
            ?recording_id,
            from = file,
            to,
            "Gave a recording a file of its own"
        );
        self.notify_created(ClientEvent::RecordingUpdated(recording_id));
        Ok(to)
    }

    /// Bring back every recording in Trash that names `file`.
    pub(crate) fn restore_recordings_naming(&self, file: &str) {
        let restored = self
            .inner
            .recordings
            .lock()
            .values()
            .filter(|r| r.removed && r.file == file)
            .map(|r| r.id)
            .collect::<Vec<_>>();

        for recording_id in restored {
            self.set_recording_removed(recording_id, false);
        }
    }

    /// What a recording is: its file, and what that file holds.
    pub(crate) fn recording(&self, recording_id: RecordingId) -> Option<Recording> {
        self.inner.recordings.lock().get(&recording_id).cloned()
    }

    pub(crate) fn recording_history(
        &self,
        recording_id: RecordingId,
    ) -> Option<Vec<api::RecordingHistoryEntry>> {
        self.inner
            .recordings
            .lock()
            .get(&recording_id)
            .map(|recording| recording.history.clone())
    }

    pub(crate) fn add_recording_history(
        &self,
        recording_id: RecordingId,
        action: api::RecordingHistoryAction,
        outcome: api::RecordingHistoryOutcome,
        detail: Option<api::RecordingHistoryDetail>,
    ) {
        self.add_recording_history_at(recording_id, 0, action, outcome, detail);
    }

    pub(crate) fn add_recording_history_at(
        &self,
        recording_id: api::RecordingId,
        at: u64,
        action: api::RecordingHistoryAction,
        outcome: api::RecordingHistoryOutcome,
        detail: Option<api::RecordingHistoryDetail>,
    ) {
        let changed = {
            let mut recordings = self.inner.recordings.lock();
            let Some(recording) = recordings.get_mut(&recording_id) else {
                return;
            };
            let at = if at == 0 {
                recording
                    .history
                    .first()
                    .map_or(0, |entry| entry.at.saturating_add(1))
                    .max(crate::tracks::file::now_millis())
            } else {
                at
            };
            recording.history.insert(
                0,
                api::RecordingHistoryEntry {
                    at,
                    action,
                    outcome,
                    detail,
                },
            );
            recording
                .history
                .sort_by_key(|entry| std::cmp::Reverse(entry.at));
            true
        };
        if changed {
            self.notify(ClientEvent::RecordingUpdated(recording_id));
        }
    }

    /// Every recording, for a bulk re-sync and for persistence.
    pub(crate) fn recordings(&self) -> &Mutex<HashMap<RecordingId, Recording>> {
        &self.inner.recordings
    }

    /// Store one of the library's own configuration values for a recording:
    /// its display name, or the folder it is filed under.
    pub(crate) fn set_recording_config(
        &self,
        recording_id: RecordingId,
        key: ConfigKey,
        value: Value,
    ) -> bool {
        {
            let mut recordings = self.inner.recordings.lock();

            let Some(recording) = recordings.get_mut(&recording_id) else {
                return false;
            };

            if !recording.set_config(key, &value) {
                return false;
            }
        }

        self.notify(ClientEvent::RecordingUpdated(recording_id));
        true
    }

    /// Every recording the desk holds, whether or not a live take still plays
    /// it, each with the takes that do.
    #[cfg(test)]
    pub(crate) fn library_recordings(&self) -> Vec<api::LibraryRecording> {
        self.listed_recordings(|_| true)
    }

    /// **`owner`'s Library**: its recordings, and its folders.
    pub(crate) fn library_of(&self, owner: Option<ProjectId>) -> api::LibraryRecordingsResponse {
        api::LibraryRecordingsResponse {
            project: owner,
            recordings: self.listed_recordings(|project| project == owner),
            folders: self.listed_library_folders(owner),
        }
    }

    /// The Library the desk shows: the open project's, or the unowned
    /// recordings' with none open.
    pub(crate) fn open_library(&self) -> api::LibraryRecordingsResponse {
        self.library_of(self.open_project_id())
    }

    fn listed_recordings(
        &self,
        owner: impl Fn(Option<ProjectId>) -> bool,
    ) -> Vec<api::LibraryRecording> {
        let mut uses: HashMap<RecordingId, Vec<api::LibraryUse>> = HashMap::new();

        for track in self.inner.tracks.lock().values() {
            for snippet in track.snippets.values() {
                uses.entry(snippet.recording_id())
                    .or_default()
                    .push(api::LibraryUse {
                        track_id: track.id,
                        snippet_id: snippet.id,
                    });
            }
        }

        self.inner
            .recordings
            .lock()
            .values()
            .filter(|r| !r.file.is_empty() && !r.removed && owner(r.project))
            .map(|r| api::LibraryRecording {
                recording_id: r.id,
                file: r.file.clone(),
                name: r.library_name().to_owned(),
                folder: r.library_folder().to_owned(),
                rate: r.rate,
                signal: r.signal,
                channels: r.channels,
                format: r.format,
                frames: r.frames,
                started: r.started,
                modified: r.modified(),
                uses: uses.remove(&r.id).unwrap_or_default(),
                too_loud: r.too_loud(),
                clipped: r.clipped(),
            })
            .collect()
    }

    /// The tracks settings, as stored.
    pub(crate) fn tracks_config(&self) -> api::TracksConfig {
        self.inner
            .config
            .lock()
            .get(&api::TracksConfig::KEY)
            .and_then(api::TracksConfig::decode)
            .unwrap_or_default()
    }

    /// Play, stop, record or seek.
    pub(crate) fn set_transport(&self, command: api::TransportCommand) {
        let _commanding = self.inner.commanding.lock();

        let transport = &self.inner.transport;
        let before = transport.load();

        match command {
            api::TransportCommand::Play => {
                if !before.playing {
                    transport.mark(before.position);
                }

                transport.set_running(true, before.armed);
            }
            api::TransportCommand::Stop => {
                transport.set_running(false, false);

                if before.playing && self.tracks_config().return_on_stop {
                    transport.seek(transport.load().mark);
                }
            }
            api::TransportCommand::Record => {
                let armed = !before.armed;
                transport.set_armed(armed);

                if before.playing {
                    transport.set_running(true, armed);
                }
            }
            api::TransportCommand::Seek { position } => {
                if before.recording {
                    transport.set_running(before.playing, false);
                }

                transport.seek(position);

                transport.mark(position);
            }
        }

        let after = transport.load();

        if before != after {
            self.notify(ClientEvent::TransportChanged);
        }
    }
}

/// A Library folder and every folder above it, outermost first: `a/b` is `a`
/// and `a/b`. Nothing for the top.
fn library_folder_and_above(folder: &str) -> impl Iterator<Item = String> + '_ {
    folder
        .match_indices('/')
        .map(|(at, _)| &folder[..at])
        .chain((!folder.is_empty()).then_some(folder))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::Storage;
    use crate::storage::{Handle, Memory};
    use crate::tracks::midi;

    const RATE: u32 = 48_000;
    const DIRECTORY: &str = "/takes";

    /// Measures the synchronous publication after a note edit, without file IO
    /// or competing lock holders. Run explicitly; timing is not a CI assertion.
    #[test]
    #[ignore = "explicit restate_lanes measurement"]
    fn measure_restate_lanes() {
        use std::hint::black_box;
        use std::sync::atomic::Ordering;
        use std::time::Instant;

        println!("lanes,snippets_per_lane,total_snippets,min_us,median_us,p95_us,max_us");
        for lanes in [1, 32, 128, 512] {
            for snippets in [0, 8, 64] {
                let config = crate::config::Config::new();
                let shared = Shared::from_config(
                    &config,
                    std::sync::Arc::new(crate::storage::Memory::new()),
                )
                .unwrap();
                let state = shared.shared();
                {
                    let mut tracks = state.inner.tracks.lock();
                    tracks.clear();
                    for lane in 1..=lanes {
                        let id = TrackId::new(lane);
                        let mut track =
                            Track::new(id, lane as u32, String::new(), None, Insertion::PostFader);
                        for index in 0..snippets {
                            let snippet_id = SnippetId::new(lane * 1000 + index);
                            track.snippets.insert(
                                snippet_id,
                                Snippet::one(
                                    snippet_id,
                                    RecordingId::new(lane),
                                    index * 48_000,
                                    0,
                                    48_000,
                                    index as u32,
                                    false,
                                ),
                            );
                        }
                        tracks.insert(id, track);
                    }
                }
                // A recording unique to lane 1 would affect only that lane,
                // but the global note revision republishes all of them.
                let mut times = Vec::with_capacity(100);
                for revision in 1..=110 {
                    state.inner.note_revision.store(revision, Ordering::Relaxed);
                    let start = Instant::now();
                    state.restate_lanes();
                    let elapsed = start.elapsed();
                    if revision > 10 {
                        times.push(elapsed.as_secs_f64() * 1e6);
                    }
                    // Validate every publication outside the timed section.
                    let tracks = state.inner.tracks.lock();
                    assert_eq!(tracks.len(), lanes as usize);
                    for track in tracks.values() {
                        assert_eq!(track.snippets.len(), snippets as usize);
                        assert_eq!(
                            black_box(track.arrangement.load(Ordering::Relaxed)),
                            arrangement_of(&track.snippets, revision)
                        );
                    }
                }
                times.sort_by(f64::total_cmp);
                println!(
                    "{lanes},{snippets},{},{:.3},{:.3},{:.3},{:.3}",
                    lanes * snippets,
                    times[0],
                    (times[49] + times[50]) / 2.0,
                    times[94],
                    times[99]
                );
            }
        }
    }

    #[derive(Default)]
    struct Failing {
        inner: Memory,
        failure: std::sync::Mutex<Vec<WriteAttempt>>,
        writes: std::sync::Mutex<Vec<PathBuf>>,
        rename_failure: std::sync::Mutex<Option<PathBuf>>,
        remove_failure: std::sync::Mutex<Option<PathBuf>>,
    }

    #[derive(Clone, Copy)]
    enum WriteFault {
        Before,
        Short,
        Flush,
        Rename,
        Cleanup,
    }

    struct WriteAttempt {
        path: PathBuf,
        fault: Option<WriteFault>,
        pause: Option<(Arc<tokio::sync::Notify>, std::sync::mpsc::Receiver<()>)>,
    }

    impl Failing {
        fn fail_write(&self, path: &Path) {
            self.fault(path, WriteFault::Before);
        }

        fn fault(&self, path: &Path, fault: WriteFault) {
            self.failure.lock().unwrap().push(WriteAttempt {
                path: path.to_owned(),
                fault: Some(fault),
                pause: None,
            });
        }

        fn pause_write(
            &self,
            path: &Path,
            fail: bool,
        ) -> (Arc<tokio::sync::Notify>, std::sync::mpsc::Sender<()>) {
            let entered = Arc::new(tokio::sync::Notify::new());
            let (resume, waiting) = std::sync::mpsc::channel();
            self.failure.lock().unwrap().push(WriteAttempt {
                path: path.to_owned(),
                fault: fail.then_some(WriteFault::Before),
                pause: Some((entered.clone(), waiting)),
            });
            (entered, resume)
        }

        fn writes(&self) -> Vec<PathBuf> {
            std::mem::take(&mut *self.writes.lock().unwrap())
        }
    }

    impl Storage for Failing {
        fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
            self.inner.open(path)
        }

        fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
            self.inner.create(path)
        }

        fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
            self.inner.list(directory)
        }

        fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
            self.inner.directories(directory)
        }

        fn is_dir(&self, path: &Path) -> bool {
            self.inner.is_dir(path)
        }

        fn create_dir(&self, path: &Path) -> io::Result<()> {
            self.inner.create_dir(path)
        }

        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            self.inner.remove_dir(path)
        }

        fn rename_dir(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.inner.rename_dir(from, to)
        }

        fn remove(&self, path: &Path) -> io::Result<()> {
            let mut failure = self.remove_failure.lock().unwrap();
            if failure.as_deref() == Some(path) {
                failure.take();
                return Err(io::Error::other("test cleanup refused"));
            }
            self.inner.remove(path)
        }

        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            let mut failure = self.rename_failure.lock().unwrap();
            if failure.as_deref() == Some(to) {
                failure.take();
                return Err(io::Error::other("test publication refused"));
            }
            self.inner.rename(from, to)
        }

        fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            let target = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".editing"))
                .and_then(|name| name.rsplit_once('.'))
                .map(|(name, _)| path.with_file_name(name))
                .unwrap_or_else(|| path.to_owned());
            self.writes.lock().unwrap().push(target.clone());
            let failure = {
                let mut failure = self.failure.lock().unwrap();
                failure
                    .iter()
                    .position(|failure| failure.path == target)
                    .map(|index| failure.remove(index))
            };
            if let Some(failure) = failure {
                if let Some((entered, resume)) = failure.pause {
                    entered.notify_one();
                    let _ = resume.recv();
                }
                match failure.fault {
                    Some(WriteFault::Before) => {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "test write refused",
                        ));
                    }
                    Some(WriteFault::Short | WriteFault::Cleanup) => {
                        self.inner.write(path, &bytes[..bytes.len() / 2])?;
                        if matches!(failure.fault, Some(WriteFault::Cleanup)) {
                            *self.remove_failure.lock().unwrap() = Some(path.to_owned());
                        }
                        return Err(io::Error::new(io::ErrorKind::WriteZero, "test short write"));
                    }
                    Some(WriteFault::Flush) => {
                        self.inner.write(path, bytes)?;
                        return Err(io::Error::other("test flush refused"));
                    }
                    Some(WriteFault::Rename) => {
                        *self.rename_failure.lock().unwrap() = Some(target);
                    }
                    None => {}
                }
            }
            self.inner.write(path, bytes)?;
            Ok(())
        }
    }

    /// **Memory that takes its time over a read.** Two rewrites of one take
    /// that are not serialized against each other both read the file before
    /// either has written it, and the delay is what makes that reliable rather
    /// than a matter of which thread woke first.
    struct Slow {
        inner: Memory,
        delay: Duration,
    }

    impl Storage for Slow {
        fn open(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
            std::thread::sleep(self.delay);
            self.inner.open(path)
        }

        fn create(&self, path: &Path) -> io::Result<Box<dyn Handle>> {
            self.inner.create(path)
        }

        fn list(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
            self.inner.list(directory)
        }

        fn directories(&self, directory: &Path) -> io::Result<Vec<PathBuf>> {
            self.inner.directories(directory)
        }

        fn is_dir(&self, path: &Path) -> bool {
            self.inner.is_dir(path)
        }

        fn create_dir(&self, path: &Path) -> io::Result<()> {
            self.inner.create_dir(path)
        }

        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            self.inner.remove_dir(path)
        }

        fn rename_dir(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.inner.rename_dir(from, to)
        }

        fn remove(&self, path: &Path) -> io::Result<()> {
            self.inner.remove(path)
        }

        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.inner.rename(from, to)
        }
    }

    fn note(at: u64, len: u64, pitch: u8, velocity: u8) -> api::Note {
        api::Note {
            at,
            len,
            channel: 0,
            note: pitch,
            velocity,
        }
    }

    /// Storage that reads slowly, for a test that races a read against
    /// something else. Constructed by the caller, before
    /// [`crate::Shared::from_config`], so the service itself holds it.
    fn slow_storage() -> Arc<dyn Storage> {
        Arc::new(Slow {
            inner: Memory::new(),
            delay: Duration::from_millis(100),
        })
    }

    fn take_on_storage(
        state: &SharedState<'_>,
        messages: &[(u64, &[u8])],
        storage: Arc<dyn Storage>,
    ) -> (SnippetId, PathBuf) {
        state.set_tracks_directory(PathBuf::from(DIRECTORY));

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Midi, 1, 0)
            .expect("a take");

        let stem = crate::tracks::file::stem(0, recording_id);
        state.name_recording(recording_id, midi::name(&stem));

        let path = midi::path(Path::new(DIRECTORY), &stem);
        let mut writer = midi::create(&*storage, &path, RATE).expect("a take to write");

        for &(frame, data) in messages {
            writer.push(frame, 2, data).expect("a message to write");
        }

        writer.finalize().expect("a take to finish");

        state.extend_take(recording_id, snippet_id, 480, false);

        (snippet_id, path)
    }

    #[tokio::test]
    async fn capture_rejects_mute_and_lane_removal_until_every_writer_finishes() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let baseline = state.inner.undo.lock().steps.len();
        let mut takes = Vec::new();
        for signal in [api::Signal::Audio, api::Signal::Midi] {
            let (recording, snippet) = state.begin_recording(track, 0, RATE, signal, 1, 0).unwrap();
            state.extend_take(recording, snippet, 120, true);
            state.set_snippet_mute(snippet, true);
            state.remove_track(track);
            assert!(state.tracks().lock().contains_key(&track));
            assert!(!state.tracks().lock()[&track].snippets[&snippet].muted);
            assert_eq!(state.inner.undo.lock().steps.len(), baseline);
            state.extend_take(recording, snippet, 600, true);
            takes.push((recording, snippet));
        }
        for (index, &(recording, snippet)) in takes.iter().enumerate() {
            state.remove_track(track);
            assert!(state.tracks().lock().contains_key(&track));
            state.finish_recording(recording, snippet, 960);
            assert_eq!(state.inner.undo.lock().steps.len(), baseline + index + 1);
        }
        for &(_, snippet) in &takes {
            state.set_snippet_mute(snippet, true);
            assert!(state.tracks().lock()[&track].snippets[&snippet].muted);
            assert!(state.undo().await);
            let tracks = state.tracks().lock();
            let take = &tracks[&track].snippets[&snippet];
            assert!(!take.muted);
            assert!(!take.recording);
            assert_eq!(take.len(), 960);
        }
        state.remove_track(track);
        assert!(!state.tracks().lock().contains_key(&track));
        assert!(state.undo().await);
        for &(_, snippet) in &takes {
            let tracks = state.tracks().lock();
            let take = &tracks[&track].snippets[&snippet];
            assert!(!take.recording);
            assert_eq!(take.len(), 960);
        }
        assert!(state.redo().await);
        assert!(!state.tracks().lock().contains_key(&track));
    }

    fn gesture_selection(state: &SharedState<'_>) -> Vec<(TrackId, Snippet)> {
        let mut selected = state
            .tracks()
            .lock()
            .values()
            .flat_map(|track| track.snippets.values().map(|s| (track.id, s.clone())))
            .collect::<Vec<_>>();
        selected.sort_by_key(|(track, snippet)| (*track, snippet.id));
        selected
    }

    /// Distinct placement, ordering and part data make a partial restore observable.
    fn gesture_takes(state: &SharedState<'_>) -> Vec<(TrackId, Snippet)> {
        let storage = Arc::new(Memory::new());
        for index in 0..3 {
            let (id, _) = take_on_storage(state, &[], storage.clone());
            let mut tracks = state.tracks().lock();
            let snippet = tracks
                .values_mut()
                .find_map(|t| t.snippets.get_mut(&id))
                .unwrap();
            snippet.at = 120 * (index + 1);
            snippet.ord = (index * 3 + 2) as u32;
            snippet.muted = index == 1;
            snippet.parts[0].offset = index * 7;
            snippet.parts[0].len = 400 - index * 19;
            snippet.parts[0].fade_in = index * 5;
        }
        gesture_selection(state)
    }

    #[tokio::test]
    async fn gesture_move_undo_and_redo_restore_the_whole_selection() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let before = gesture_takes(&state);
        let moves = before
            .iter()
            .enumerate()
            .map(|(index, (_, s))| api::MoveSnippetRequest {
                snippet_id: s.id,
                at: s.at + 900,
                track_id: Some(before[(index + 1) % before.len()].0),
            })
            .collect::<Vec<_>>();
        state.move_snippets(&moves, None);
        let after = gesture_selection(&state);
        for request in &moves {
            let (track, snippet) = after
                .iter()
                .find(|(_, s)| s.id == request.snippet_id)
                .unwrap();
            let original = &before.iter().find(|(_, s)| s.id == snippet.id).unwrap().1;
            assert_eq!(Some(*track), request.track_id);
            assert_eq!(snippet.at, original.at + 900);
            assert_eq!(snippet.parts, original.parts);
        }
        assert_ne!(before, after, "positive control: every take moved");
        assert!(state.undo().await);
        assert_eq!(
            gesture_selection(&state),
            before,
            "one undo restores every take"
        );
        assert!(state.redo().await);
        assert_eq!(
            gesture_selection(&state),
            after,
            "one redo restores every take"
        );
    }

    #[tokio::test]
    async fn gesture_delete_undo_and_redo_restore_the_whole_selection() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let before = gesture_takes(&state);
        let ids = before.iter().map(|(_, s)| s.id).collect::<Vec<_>>();
        state.remove_snippets(&ids);
        assert!(
            gesture_selection(&state).is_empty(),
            "positive control: all takes removed"
        );
        assert!(state.undo().await);
        assert_eq!(
            gesture_selection(&state),
            before,
            "one undo restores all part data and order"
        );
        assert!(state.redo().await);
        assert!(
            gesture_selection(&state).is_empty(),
            "one redo removes the whole selection"
        );
    }

    #[tokio::test]
    async fn gesture_paste_undo_and_redo_restore_the_whole_selection() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let before = gesture_takes(&state);
        let copies = before
            .iter()
            .map(|(track, s)| api::CopySnippetRequest {
                snippet_id: s.id,
                at: s.at + 1200,
                track_id: Some(*track),
            })
            .collect::<Vec<_>>();
        state.copy_snippets(&copies);
        let after = gesture_selection(&state);
        assert_eq!(after.len(), before.len() * 2);
        for (track, original) in &before {
            let copied = &after
                .iter()
                .find(|(t, s)| t == track && s.id != original.id)
                .unwrap()
                .1;
            let mut expected = original.clone();
            expected.id = copied.id;
            expected.at += 1200;
            expected.ord += 1;
            assert_eq!(
                copied, &expected,
                "positive control: each pasted take preserves its parts"
            );
        }
        assert!(state.undo().await);
        assert_eq!(
            gesture_selection(&state),
            before,
            "one undo removes all copies only"
        );
        assert!(state.redo().await);
        assert_eq!(
            gesture_selection(&state),
            after,
            "one redo restores the same copies"
        );
    }

    #[tokio::test]
    async fn gesture_restack_undo_and_redo_restore_every_order() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let takes = gesture_takes(&state);
        for (_, snippet) in &takes[1..] {
            state.move_snippet(snippet.id, snippet.at, Some(takes[0].0));
        }
        let before = gesture_selection(&state);
        let selected = takes.iter().min_by_key(|(_, s)| s.ord).unwrap().1.id;
        state.reorder_snippet(selected, 2);
        let after = gesture_selection(&state);
        let mut order = after.iter().map(|(_, s)| (s.ord, s.id)).collect::<Vec<_>>();
        order.sort_unstable();
        assert_eq!(
            order.iter().map(|(ord, _)| *ord).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(
            order.last().unwrap().1,
            selected,
            "positive control: selected take is on top"
        );
        assert!(state.undo().await);
        assert_eq!(
            gesture_selection(&state),
            before,
            "one undo restores every original ord"
        );
        assert!(state.redo().await);
        assert_eq!(
            gesture_selection(&state),
            after,
            "one redo restores every restacked ord"
        );
    }

    #[tokio::test]
    async fn gesture_quantize_undo_and_redo_restore_every_part() {
        let storage = Arc::new(Memory::new());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let mut paths = Vec::new();
        let mut edits = Vec::new();
        for pitch in [60, 64, 67] {
            let (id, path) = take_on_storage(
                &state,
                &[(30, &[0x90, pitch, 100]), (150, &[0x80, pitch, 0])],
                storage.clone(),
            );
            paths.push(path);
            edits.push(api::EditNotesRequest {
                snippet_id: id,
                part: 0,
                remove: vec![note(30, 120, pitch, 100)],
                add: vec![note(0, 120, pitch, 100)],
            });
        }
        // Two edited parts belong to one take; another take shares its first
        // recording. Quantize must remember the physical edits together.
        {
            let mut tracks = state.tracks().lock();
            let part = tracks
                .values()
                .find_map(|t| t.snippets.get(&edits[0].snippet_id))
                .unwrap()
                .parts[0]
                .clone();
            let snippet = tracks
                .values_mut()
                .find_map(|t| t.snippets.get_mut(&edits[1].snippet_id))
                .unwrap();
            snippet.parts.push(part);
        }
        edits[0].snippet_id = edits[1].snippet_id;
        edits[0].part = 1;
        let read = || {
            paths
                .iter()
                .map(|path| midi::open(&*storage, path).unwrap().notes(480))
                .collect::<Vec<_>>()
        };
        let before = read();
        let placements = gesture_selection(&state);
        assert_eq!(state.edit_notes_batch(&edits).await, [true, true, true]);
        let after = read();
        assert_eq!(
            after,
            edits
                .iter()
                .map(|edit| edit.add.clone())
                .collect::<Vec<_>>(),
            "positive control: every part changed"
        );
        assert!(state.undo().await);
        assert_eq!(read(), before, "one undo restores notes in every part");
        assert!(state.redo().await);
        assert_eq!(read(), after, "one redo quantizes every part");
        assert_eq!(
            gesture_selection(&state),
            placements,
            "note edits preserve all placement data"
        );
    }

    #[tokio::test]
    async fn gesture_empty_or_refused_batches_preserve_redo() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let before = gesture_takes(&state);
        state.move_snippets(
            &[api::MoveSnippetRequest {
                snippet_id: before[0].1.id,
                at: 999,
                track_id: None,
            }],
            None,
        );
        let after = gesture_selection(&state);
        assert!(state.undo().await);
        let history = state.history_blob().unwrap();
        state.move_snippets(&[], None);
        state.copy_snippets(&[]);
        state.remove_snippets(&[SnippetId::new(0)]);
        assert_eq!(
            state
                .edit_notes_batch(&[api::EditNotesRequest {
                    snippet_id: SnippetId::new(0),
                    part: 0,
                    remove: vec![],
                    add: vec![],
                }])
                .await,
            [false]
        );
        assert_eq!(state.history_blob().unwrap(), history);
        assert!(state.redo().await);
        assert_eq!(gesture_selection(&state), after);
    }

    #[tokio::test]
    async fn gesture_drag_restacks_and_moves_in_one_step() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let takes = gesture_takes(&state);
        for (_, snippet) in &takes[1..] {
            state.move_snippet(snippet.id, snippet.at, Some(takes[0].0));
        }
        let before = gesture_selection(&state);
        let selected = takes.iter().min_by_key(|(_, s)| s.ord).unwrap().1.id;
        let moves = before
            .iter()
            .map(|(_, s)| api::MoveSnippetRequest {
                snippet_id: s.id,
                at: s.at + 900,
                track_id: None,
            })
            .collect::<Vec<_>>();
        state.move_snippets(
            &moves,
            Some(&api::ReorderSnippetRequest {
                snippet_id: selected,
                delta: 2,
            }),
        );
        let after = gesture_selection(&state);
        for (_, snippet) in &after {
            let original = &before.iter().find(|(_, s)| s.id == snippet.id).unwrap().1;
            assert_eq!(snippet.at, original.at + 900);
        }
        assert_eq!(
            after.iter().find(|(_, s)| s.id == selected).unwrap().1.ord,
            2
        );
        assert!(state.undo().await);
        assert_eq!(
            gesture_selection(&state),
            before,
            "one undo restores position and every order"
        );
        assert!(state.redo().await);
        assert_eq!(gesture_selection(&state), after);
    }

    #[tokio::test]
    async fn completed_recordings_undo_individually_and_redo_at_their_final_length() {
        for signal in [api::Signal::Audio, api::Signal::Midi] {
            let shared = crate::Shared::from_config(
                &crate::config::Config::new(),
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .unwrap();
            let state = shared.shared();
            let track = state.add_track(None, api::Insertion::PostFader).unwrap();
            let baseline = state.inner.undo.lock().steps.len();
            let mut takes = Vec::new();

            for at in [0, 960] {
                let (recording, snippet) = state
                    .begin_recording(track, at, RATE, signal, 1, 0)
                    .unwrap();
                for frames in [120, 240, 480] {
                    state.extend_take(recording, snippet, frames, true);
                }
                assert_eq!(state.inner.undo.lock().steps.len(), baseline + takes.len());
                state.finish_recording(recording, snippet, 600);
                state.finish_recording(recording, snippet, 600);
                takes.push((snippet, at));
                assert_eq!(state.inner.undo.lock().steps.len(), baseline + takes.len());
            }

            for &(snippet, _) in takes.iter().rev() {
                assert!(state.undo().await);
                assert!(
                    !state.tracks().lock()[&track]
                        .snippets
                        .contains_key(&snippet)
                );
            }
            assert!(state.tracks().lock()[&track].snippets.is_empty());

            for &(snippet, at) in &takes {
                assert!(state.redo().await);
                let tracks = state.tracks().lock();
                let take = &tracks[&track].snippets[&snippet];
                assert_eq!(take.at, at);
                assert_eq!(take.len(), 600);
                assert!(!take.recording);
            }
            assert!(!state.redo().await);
        }
    }

    fn retirement_take(
        state: &SharedState<'_>,
        signal: api::Signal,
    ) -> (TrackId, SnippetId, PathBuf) {
        let track = state.add_track(None, api::Insertion::PostFader).unwrap();
        let (recording, snippet) = state.begin_recording(track, 0, RATE, signal, 1, 0).unwrap();
        let stem = crate::tracks::file::stem(0, recording);
        let files = state.track_files();
        let path = match signal {
            api::Signal::Audio => {
                let path = crate::tracks::file::wav_path(files.directory(), &stem);
                let mut writer =
                    crate::tracks::file::create(files.storage(), &path, RATE, 1).unwrap();
                for _ in 0..480 {
                    writer.write_sample(0.25f32).unwrap();
                }
                writer.finalize().unwrap();
                path
            }
            api::Signal::Midi => {
                let path = midi::path(files.directory(), &stem);
                let mut writer = midi::create(files.storage(), &path, RATE).unwrap();
                writer.push(0, 2, &[0x90, 60, 100]).unwrap();
                writer.push(120, 2, &[0x80, 60, 0]).unwrap();
                writer.finalize().unwrap();
                path
            }
        };
        state.name_recording(
            recording,
            path.file_name().unwrap().to_str().unwrap().to_owned(),
        );
        state.extend_take(recording, snippet, 480, false);
        (track, snippet, path)
    }

    /// **A take of notes may be longer than the notes it holds; a take of audio
    /// may not.** A MIDI take is a container, and the empty stretch either side
    /// of its notes is where more notes go - so an edge dragged out there is
    /// asking for something the take can have. Audio has no samples out there
    /// to play, so its edges are still held to what was recorded.
    ///
    /// Both edges are pulled at once, because they were wrong in different
    /// ways: the tail was one length clamped to the material, and the head
    /// could not move at all once the take began at the recording's own first
    /// frame.
    #[tokio::test]
    async fn a_take_of_notes_resizes_past_its_material_and_a_take_of_audio_does_not() {
        for signal in [api::Signal::Audio, api::Signal::Midi] {
            let storage = Arc::new(Memory::new());
            let shared =
                crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
            let state = shared.shared();
            state.set_tracks_directory(PathBuf::from(DIRECTORY));

            let (track, snippet, _) = retirement_take(&state, signal);
            state.move_snippet(snippet, 480, None);

            // The tail out past the material, and the head out in front of it:
            // the take begins 480 frames earlier with its material where it is.
            state.resize_snippet(snippet, 0, 480, 0, 960);

            let tracks = state.tracks().lock();
            let take = &tracks[&track].snippets[&snippet];

            let notes = signal.is_midi();

            assert_eq!(
                take.lead(),
                if notes { 480 } else { 0 },
                "{signal:?}: the empty stretch in front of the material"
            );

            assert_eq!(
                take.played(),
                if notes { 960 } else { 480 },
                "{signal:?}: how much of the take is material"
            );

            assert_eq!(
                take.len(),
                if notes { 1_440 } else { 480 },
                "{signal:?}: how long the take is"
            );

            assert_eq!(
                take.offset(),
                0,
                "{signal:?}: the material still begins at the recording's first frame"
            );
        }
    }

    /// **A deleted take or lane leaves its audio and notes on disk when the
    /// step that could bring it back falls out of the history.** The desk
    /// never sets a recording aside by itself; the Library keeps it.
    #[tokio::test]
    async fn evicting_a_deleted_take_or_lane_keeps_audio_and_midi_on_disk() {
        for whole_lane in [false, true] {
            for signal in [api::Signal::Audio, api::Signal::Midi] {
                let storage = Arc::new(Memory::new());
                let shared =
                    crate::Shared::from_config(&crate::config::Config::new(), storage.clone())
                        .unwrap();
                let state = shared.shared();
                state.set_tracks_directory(PathBuf::from(DIRECTORY));
                let (track, snippet, path) = retirement_take(&state, signal);
                let recording = state.tracks().lock()[&track].snippets[&snippet].recording_id();
                let original = storage.read(&path).unwrap();
                let peaks = state.track_files().peaks_path(recording).unwrap();
                storage.write(&peaks, b"companion marker").unwrap();
                if whole_lane {
                    state.remove_track(track);
                } else {
                    state.remove_snippet(snippet);
                }
                for _ in 0..UNDO_DEPTH {
                    state.remember(Undo::Batch(Vec::new()));
                }
                assert!(state.inner.undo.lock().steps.iter().all(|step| matches!(
                    step,
                    Undo::Batch(steps) if steps.is_empty()
                )));
                tokio::task::yield_now().await;
                assert_eq!(storage.read(&path).unwrap(), original, "{signal:?}");
                assert_eq!(storage.read(&peaks).unwrap(), b"companion marker");
                assert!(state.recording(recording).is_some(), "{signal:?}");
                assert!(
                    crate::tracks::retired::list(
                        &*storage,
                        Path::new(DIRECTORY),
                        &crate::tracks::retired::Known::new()
                    )
                    .unwrap()
                    .is_empty(),
                    "{signal:?}: nothing is set aside"
                );
            }
        }
    }

    #[tokio::test]
    async fn placed_parts_keep_their_files_on_both_sides_of_history_and_after_eviction() {
        for signal in [api::Signal::Audio, api::Signal::Midi] {
            let storage = Arc::new(Memory::new());
            let shared =
                crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
            let state = shared.shared();
            state.set_tracks_directory(PathBuf::from(DIRECTORY));
            let (track, first, first_path) = retirement_take(&state, signal);
            let (_, second, second_path) = retirement_take(&state, signal);
            state.move_snippet(second, 240, Some(track));
            let joined = state
                .join_snippets(first, second, api::FadeShape::default())
                .unwrap();
            let placed = state.placed(joined).unwrap();
            let parts = state.tracks().lock()[&track].snippets[&joined]
                .parts
                .clone();
            let split = state.part_snippet(joined).unwrap();
            state.remove_snippet(split[1]);
            // Isolate the placement step: no deleted-snippet snapshot may
            // accidentally protect the part which undo has to put back.
            state.restore_history(History {
                steps: vec![placed],
                at: 1,
                claim: None,
            });
            let bytes = storage.read(&second_path).unwrap();
            for redo in [false, true] {
                assert_eq!(storage.read(&second_path).unwrap(), bytes);
                assert!(state.recording(parts[1].recording_id).is_some());
                if redo {
                    assert!(state.redo().await);
                    assert_eq!(
                        state.tracks().lock()[&track].snippets[&joined].parts.len(),
                        1
                    );
                } else {
                    assert!(state.undo().await);
                    assert_eq!(
                        state.tracks().lock()[&track].snippets[&joined].parts.len(),
                        2
                    );
                }
            }
            assert_eq!(storage.read(&second_path).unwrap(), bytes);
            for _ in 0..UNDO_DEPTH {
                state.remember(Undo::Batch(Vec::new()));
            }
            tokio::task::yield_now().await;
            assert_eq!(storage.read(&second_path).unwrap(), bytes);
            assert!(storage.open(&first_path).is_ok());
            assert!(state.recording(parts[0].recording_id).is_some());
            assert!(state.recording(parts[1].recording_id).is_some());
            assert!(
                crate::tracks::retired::list(
                    &*storage,
                    Path::new(DIRECTORY),
                    &crate::tracks::retired::Known::new()
                )
                .unwrap()
                .is_empty()
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_evicted_note_claim_keeps_its_file_and_publishes_a_working_inverse() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let (snippet, path) = take_on_storage(&state, &[], storage.clone());
        let recording = state
            .tracks()
            .lock()
            .values()
            .find_map(|track| track.snippets.get(&snippet))
            .unwrap()
            .recording_id();
        let added = note(0, 120, 60, 100);
        assert!(state.edit_notes(snippet, 0, &[], &[added]).await);
        let (entered, resume) = storage.pause_write(&path, false);
        let evict = async {
            tokio::time::timeout(Duration::from_secs(5), entered.notified())
                .await
                .expect("undo reached its staged file write");
            state.remove_snippet(snippet);
            for _ in 0..UNDO_DEPTH {
                state.remember(Undo::Batch(Vec::new()));
            }
            assert_eq!(state.inner.undo.lock().claim.as_ref().unwrap().index, None);
            assert!(state.recording(recording).is_some());
            assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [added]);
            assert!(
                crate::tracks::retired::list(
                    &*storage,
                    Path::new(DIRECTORY),
                    &crate::tracks::retired::Known::new()
                )
                .unwrap()
                .is_empty()
            );
            resume.send(()).unwrap();
        };
        let (applied, ()) = tokio::join!(state.undo(), evict);
        assert!(applied);
        assert!(midi::open(&*storage, &path).unwrap().notes(480).is_empty());
        assert!(
            state.redo().await,
            "the retained recording makes the inverse usable"
        );
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [added]);
        assert!(state.undo().await);
        assert!(midi::open(&*storage, &path).unwrap().notes(480).is_empty());
        state.remember(Undo::Batch(Vec::new()));
        tokio::task::yield_now().await;
        assert!(
            storage.open(&path).is_ok(),
            "discarding the last inverse leaves the recording's file"
        );
        assert!(state.recording(recording).is_some());
        assert!(
            crate::tracks::retired::list(
                &*storage,
                Path::new(DIRECTORY),
                &crate::tracks::retired::Known::new()
            )
            .unwrap()
            .is_empty()
        );
    }

    #[tokio::test]
    async fn note_undo_inverts_the_file_change_not_its_requested_lists() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let (snippet, path) = take_on_storage(
            &state,
            &[(0, &[0x90, 60, 100]), (120, &[0x80, 60, 0])],
            storage.clone(),
        );
        let original = note(0, 120, 60, 100);
        let intervening = note(0, 240, 60, 80);
        assert!(state.edit_notes(snippet, 0, &[original], &[]).await);
        let recording_id = state
            .tracks()
            .lock()
            .values()
            .find_map(|track| track.snippets.get(&snippet))
            .unwrap()
            .recording_id();
        state
            .run_note_work(NoteWork {
                recording_id,
                remove: Vec::new(),
                add: vec![intervening],
            })
            .await
            .expect("intervening file edit without replacing history");
        assert!(state.undo().await);
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [original]);
        assert!(state.redo().await);
        assert_eq!(
            midi::open(&*storage, &path).unwrap().notes(480),
            [intervening],
            "redo must restore the note undo actually displaced"
        );
        assert!(state.undo().await);
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [original]);
    }

    /// **Editing a MIDI recording's notes counts as modifying it**, and an
    /// edit that is refused does not.
    #[tokio::test]
    async fn editing_notes_moves_a_recordings_modified_time() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let (snippet, _) = take_on_storage(&state, &[], storage.clone());
        let recording = state
            .tracks()
            .lock()
            .values()
            .find_map(|track| track.snippets.get(&snippet))
            .unwrap()
            .recording_id();
        let modified = || state.recording(recording).unwrap().modified();

        assert_eq!(state.recording(recording).unwrap().notes_edited, 0);
        let before = crate::tracks::file::now_millis();
        let added = note(0, 120, 60, 100);
        assert!(state.edit_notes(snippet, 0, &[], &[added]).await);
        let edited = state.recording(recording).unwrap().notes_edited;
        assert!(edited >= before, "the edit was not stamped");
        assert_eq!(modified(), edited);

        let absent = note(240, 120, 62, 100);
        assert!(!state.edit_notes(snippet, 0, &[absent], &[]).await);
        assert_eq!(state.recording(recording).unwrap().notes_edited, edited);
        assert_eq!(modified(), edited);
    }

    #[tokio::test]
    async fn a_failed_note_file_write_preserves_undo_and_redo_for_retry() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let (snippet, path) = take_on_storage(&state, &[], storage.clone());
        let added = note(0, 120, 60, 100);
        assert!(state.edit_notes(snippet, 0, &[], &[added]).await);
        for undoing in [true, false] {
            let history = state.history_blob().unwrap();
            let bytes = storage.read(&path).unwrap();
            let revision = state.inner.note_revision.load(Ordering::Relaxed);
            storage.fail_write(&path);
            assert!(!if undoing {
                state.undo().await
            } else {
                state.redo().await
            });
            assert_eq!(
                state.history_blob().unwrap(),
                history,
                "failed press moved history"
            );
            assert_eq!(
                storage.read(&path).unwrap(),
                bytes,
                "failed publication changed the take"
            );
            assert_eq!(state.inner.note_revision.load(Ordering::Relaxed), revision);
            assert!(if undoing {
                state.undo().await
            } else {
                state.redo().await
            });
            let wanted = if undoing { vec![] } else { vec![added] };
            assert_eq!(
                midi::open(&*storage, &path).unwrap().notes(480),
                wanted,
                "retry must apply once, without duplicating a note"
            );
        }
    }

    fn snippet_at(state: &SharedState<'_>, snippet: SnippetId) -> u64 {
        state
            .tracks()
            .lock()
            .values()
            .find_map(|track| track.snippets.get(&snippet))
            .unwrap()
            .at
    }

    async fn note_batch(
        state: &SharedState<'_>,
        storage: &Arc<Failing>,
        count: u8,
    ) -> Vec<(SnippetId, PathBuf, api::Note)> {
        let mut takes = Vec::new();
        let mut steps = Vec::new();
        for index in 0..count {
            let (snippet, path) = take_on_storage(state, &[], storage.clone());
            let added = note(0, 120, 60 + index, 100);
            assert!(state.edit_notes(snippet, 0, &[], &[added]).await);
            steps.push(state.inner.undo.lock().steps.last().unwrap().clone());
            takes.push((snippet, path, added));
        }
        state.restore_history(History {
            steps: vec![Undo::Batch(steps)],
            at: 1,
            claim: None,
        });
        storage.writes();
        takes
    }

    async fn history_press(state: &SharedState<'_>, redo: bool) -> bool {
        if redo {
            state.redo().await
        } else {
            state.undo().await
        }
    }

    fn assert_note_files(
        storage: &Failing,
        takes: &[(SnippetId, PathBuf, api::Note)],
        present: &[bool],
    ) {
        for ((_, path, note), present) in takes.iter().zip(present) {
            assert_eq!(
                midi::open(storage, path).unwrap().notes(480),
                if *present { vec![*note] } else { vec![] },
                "actual notes in {}",
                path.display(),
            );
        }
    }

    #[tokio::test]
    async fn partial_note_batches_retry_only_failures_in_both_directions() {
        for redo in [false, true] {
            let storage = Arc::new(Failing::default());
            let shared =
                crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
            let state = shared.shared();
            let takes = note_batch(&state, &storage, 5).await;
            if redo {
                assert!(state.undo().await);
                storage.writes();
            }
            for index in [1, 3] {
                storage.fail_write(&takes[index].1);
            }
            assert!(history_press(&state, redo).await, "some parts progressed");
            let order: Vec<_> = if redo {
                (0..5).collect()
            } else {
                (0..5).rev().collect()
            };
            assert_eq!(
                storage.writes(),
                order
                    .iter()
                    .map(|i| takes[*i].1.clone())
                    .collect::<Vec<_>>()
            );
            assert_note_files(&storage, &takes, &[redo, !redo, redo, !redo, redo]);

            // Persisting the split must retain both sides, not the original
            // requested batch or merely its successful inverse.
            let bytes = state.history_blob().unwrap();
            state.restore_history_blob(&bytes).unwrap();
            for index in [1, 3] {
                storage.fail_write(&takes[index].1);
            }
            assert!(!history_press(&state, redo).await);
            assert_eq!(
                state.history_blob().unwrap(),
                bytes,
                "failed retry lost its opposite-side inverse"
            );
            let remaining: Vec<_> = order
                .iter()
                .filter(|i| **i == 1 || **i == 3)
                .map(|i| takes[*i].1.clone())
                .collect();
            assert_eq!(storage.writes(), remaining);
            assert_note_files(&storage, &takes, &[redo, !redo, redo, !redo, redo]);

            assert!(history_press(&state, redo).await);
            assert_eq!(
                storage.writes(),
                remaining,
                "a successful part was replayed"
            );
            assert_note_files(&storage, &takes, &[redo; 5]);
            assert!(
                !history_press(&state, redo).await,
                "all parts have completed"
            );

            assert!(history_press(&state, !redo).await);
            assert_note_files(&storage, &takes, &[redo, !redo, redo, !redo, redo]);
            assert!(history_press(&state, !redo).await);
            assert_note_files(&storage, &takes, &[!redo; 5]);
        }
    }

    #[tokio::test]
    async fn partial_undo_redo_and_undo_keep_the_unapplied_remainder() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let takes = note_batch(&state, &storage, 2).await;
        storage.fail_write(&takes[0].1);
        assert!(state.undo().await);
        assert_note_files(&storage, &takes, &[true, false]);
        storage.writes();
        assert!(state.redo().await);
        assert_eq!(storage.writes(), [takes[1].1.clone()]);
        assert_note_files(&storage, &takes, &[true, true]);
        assert!(state.undo().await);
        assert_eq!(storage.writes(), [takes[1].1.clone()]);
        assert_note_files(&storage, &takes, &[true, false]);
        assert!(
            state.undo().await,
            "the previously failed part still exists"
        );
        assert_eq!(storage.writes(), [takes[0].1.clone()]);
        assert_note_files(&storage, &takes, &[false, false]);
        assert!(state.redo().await);
        assert!(state.redo().await);
        assert_note_files(&storage, &takes, &[true, true]);
    }

    #[tokio::test]
    async fn a_partial_step_at_the_depth_limit_keeps_both_sides_of_the_split() {
        for (redo, signal) in [
            (false, api::Signal::Audio),
            (true, api::Signal::Audio),
            (false, api::Signal::Midi),
            (true, api::Signal::Midi),
        ] {
            let storage = Arc::new(Failing::default());
            let shared =
                crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
            let state = shared.shared();
            state.set_tracks_directory(PathBuf::from(DIRECTORY));
            let mut removed = Vec::new();
            for _ in 0..2 {
                let track = state.add_track(None, api::Insertion::PostFader).unwrap();
                let (recording, snippet) =
                    state.begin_recording(track, 0, RATE, signal, 1, 0).unwrap();
                let stem = crate::tracks::file::stem(0, recording);
                let (name, path) = match signal {
                    api::Signal::Audio => (
                        crate::tracks::file::wav_name(&stem),
                        crate::tracks::file::wav_path(Path::new(DIRECTORY), &stem),
                    ),
                    api::Signal::Midi => {
                        (midi::name(&stem), midi::path(Path::new(DIRECTORY), &stem))
                    }
                };
                state.name_recording(recording, name);
                state.extend_take(recording, snippet, 480, false);
                storage.inner.write(&path, b"recording marker").unwrap();
                state.remove_snippet(snippet);
                removed.push((state.inner.undo.lock().steps.last().unwrap().clone(), path));
            }
            let takes = note_batch(&state, &storage, 2).await;
            if redo {
                assert!(state.undo().await);
            }
            let future = state.placed(takes[0].0).unwrap();
            {
                let mut history = state.inner.undo.lock();
                history
                    .steps
                    .extend(std::iter::repeat_n(future, UNDO_DEPTH - 3));
                history
                    .steps
                    .extend(removed.iter().map(|(step, _)| step.clone()));
            }
            let failed = usize::from(redo);
            storage.fail_write(&takes[failed].1);
            assert!(history_press(&state, redo).await);
            assert_note_files(&storage, &takes, &[true, false]);
            tokio::task::yield_now().await;
            for (_, path) in &removed {
                assert_eq!(
                    storage.read(path).unwrap(),
                    b"recording marker",
                    "an evicted step leaves its recording's file"
                );
            }
            assert!(
                crate::tracks::retired::list(
                    &*storage,
                    Path::new(DIRECTORY),
                    &crate::tracks::retired::Known::new()
                )
                .unwrap()
                .is_empty()
            );
            {
                let history = state.inner.undo.lock();
                assert_eq!((history.at, history.steps.len()), (1, UNDO_DEPTH));
            }
            let split = state.history_blob().unwrap();
            storage.fail_write(&takes[failed].1);
            assert!(!history_press(&state, redo).await);
            assert_eq!(state.history_blob().unwrap(), split);
            assert!(
                history_press(&state, !redo).await,
                "depth must not evict the successful inverse"
            );
            assert_note_files(&storage, &takes, &[!redo; 2]);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn partial_note_work_preserves_newer_moves_and_respects_history_replacement() {
        for redo in [false, true] {
            for replace in [false, true] {
                let storage = Arc::new(Failing::default());
                let shared =
                    crate::Shared::from_config(&crate::config::Config::new(), storage.clone())
                        .unwrap();
                let state = shared.shared();
                let takes = note_batch(&state, &storage, 2).await;
                if redo {
                    assert!(state.undo().await);
                }
                let first = usize::from(!redo);
                let last = 1 - first;
                let (entered, resume) = storage.pause_write(&takes[last].1, true);
                let edit = async {
                    tokio::time::timeout(Duration::from_secs(5), entered.notified())
                        .await
                        .unwrap();
                    assert_note_files(&storage, &takes, &[true, false]);
                    if replace {
                        let moved = state.placed(takes[0].0).unwrap();
                        state.move_snippet(takes[0].0, 100, None);
                        state.restore_history(History {
                            steps: vec![moved],
                            at: 1,
                            claim: None,
                        });
                    } else {
                        state.move_snippet(takes[0].0, 100, None);
                    }
                    resume.send(()).unwrap();
                };
                let (applied, ()) = tokio::join!(history_press(&state, redo), edit);
                assert!(applied);
                assert_eq!(snippet_at(&state, takes[0].0), 100);
                if redo && !replace {
                    assert!(
                        state.undo().await,
                        "the completed redo is newer than the move"
                    );
                    assert_eq!(snippet_at(&state, takes[0].0), 100);
                }
                assert!(state.undo().await, "the move still occupies its own slot");
                assert_eq!(snippet_at(&state, takes[0].0), 0);
                if !redo && !replace {
                    assert!(
                        state.undo().await,
                        "failed undo remains below the newer move"
                    );
                    assert_note_files(&storage, &takes, &[false, false]);
                } else {
                    assert!(
                        !state.undo().await,
                        "discarded/replaced history must not reappear"
                    );
                }
                if replace {
                    assert_note_files(&storage, &takes, &[true, false]);
                    assert_eq!(state.inner.undo.lock().steps.len(), 1);
                }
            }
        }
    }

    #[tokio::test]
    async fn failed_note_publication_never_replaces_the_original_take() {
        for redo in [false, true] {
            for fault in [
                WriteFault::Short,
                WriteFault::Flush,
                WriteFault::Rename,
                WriteFault::Cleanup,
            ] {
                let storage = Arc::new(Failing::default());
                let shared =
                    crate::Shared::from_config(&crate::config::Config::new(), storage.clone())
                        .unwrap();
                let state = shared.shared();
                let takes = note_batch(&state, &storage, 1).await;
                if redo {
                    assert!(state.undo().await);
                }
                let path = &takes[0].1;
                let original = storage.read(path).unwrap();
                let history = state.history_blob().unwrap();
                let revision = state.inner.note_revision.load(Ordering::Relaxed);
                let unrelated = path.with_extension("unrelated.editing");
                storage
                    .inner
                    .write(&unrelated, b"unrelated staging bytes")
                    .unwrap();
                storage.fault(path, fault);
                assert!(!history_press(&state, redo).await);
                assert_eq!(storage.read(path).unwrap(), original);
                assert_eq!(state.history_blob().unwrap(), history);
                assert_eq!(state.inner.note_revision.load(Ordering::Relaxed), revision);
                let before_retry = storage.list(Path::new(DIRECTORY)).unwrap();
                assert_eq!(
                    before_retry.len(),
                    if matches!(fault, WriteFault::Cleanup) {
                        3
                    } else {
                        2
                    }
                );
                let retained: Vec<_> = before_retry
                    .iter()
                    .filter(|file| *file != path)
                    .map(|file| (file.clone(), storage.read(file).unwrap()))
                    .collect();
                assert!(history_press(&state, redo).await);
                assert_note_files(&storage, &takes, &[redo]);
                assert_eq!(storage.list(Path::new(DIRECTORY)).unwrap(), before_retry);
                for (file, bytes) in retained {
                    assert_eq!(
                        storage.read(&file).unwrap(),
                        bytes,
                        "retry overwrote or removed a different staging file"
                    );
                }
            }
        }
    }

    #[tokio::test]
    async fn partial_and_failed_history_results_reach_the_log_reader() {
        let tap = logging::tap();

        let pending_step = |state: &SharedState<'_>| {
            let history = state.inner.undo.lock();
            format!("step={:?}", Some(&history.steps[history.at - 1]))
        };
        let matches = |entry: &api::LogEntry, message: &str, step: &str| {
            entry.level == api::LogLevel::Warn
                && entry.message.contains(message)
                && entry.message.contains("action=undo")
                && entry.message.ends_with(step)
        };

        // Produce the sibling's failed undo in this test too, so rejecting its
        // warning does not depend on the test runner scheduling it beside us.
        let sibling_storage = Arc::new(Failing::default());
        let sibling =
            crate::Shared::from_config(&crate::config::Config::new(), sibling_storage.clone())
                .unwrap();
        let sibling_state = sibling.shared();
        let sibling_takes = note_batch(&sibling_state, &sibling_storage, 1).await;
        sibling_storage.fail_write(&sibling_takes[0].1);
        assert!(!sibling_state.undo().await);
        let sibling_logs = tap.entries();
        let failed = "Nothing changed; the step remains";
        assert!(sibling_logs.iter().any(|entry| {
            entry.level == api::LogLevel::Warn
                && entry.message.contains(failed)
                && entry.message.contains("action=undo")
        }));

        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let takes = note_batch(&state, &storage, 2).await;
        let partial_step = pending_step(&state);
        storage.fail_write(&takes[0].1);
        assert!(
            state.undo().await,
            "true means partial progress here, not full completion"
        );
        let failed_step = pending_step(&state);
        assert!(
            !sibling_logs
                .iter()
                .any(|entry| matches(entry, failed, &failed_step)),
            "another history's failed undo must not satisfy this press"
        );
        storage.fail_write(&takes[0].1);
        assert!(!state.undo().await, "this retry made no progress");
        let logs = tap.entries();
        for (message, step) in [
            ("Successful changes were kept", partial_step),
            (failed, failed_step),
        ] {
            assert!(
                logs.iter().any(|entry| matches(entry, message, &step)),
                "batch outcome was not available to the Logs endpoint: {message}, {step}"
            );
        }
    }

    #[tokio::test]
    async fn a_note_batch_inverts_dependent_changes_in_reverse_completion_order() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let (snippet, path) = take_on_storage(&state, &[], storage.clone());
        let first = note(0, 120, 60, 100);
        let second = note(0, 240, 60, 80);
        assert!(state.edit_notes(snippet, 0, &[], &[first]).await);
        let add = state.inner.undo.lock().steps.last().unwrap().clone();
        assert!(state.edit_notes(snippet, 0, &[first], &[second]).await);
        let replace = state.inner.undo.lock().steps.last().unwrap().clone();
        state.restore_history(History {
            steps: vec![Undo::Batch(vec![add, replace])],
            at: 1,
            claim: None,
        });
        for _ in 0..2 {
            assert!(state.undo().await);
            assert!(midi::open(&*storage, &path).unwrap().notes(480).is_empty());
            assert!(state.redo().await);
            assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [second]);
            let history = state.inner.undo.lock();
            assert_eq!((history.at, history.steps.len()), (1, 1));
        }
    }

    #[tokio::test]
    async fn a_failed_note_step_defers_its_recording_dependencies_but_not_other_files() {
        for redo in [false, true] {
            let storage = Arc::new(Failing::default());
            let shared =
                crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
            let state = shared.shared();
            let (snippet, path) = take_on_storage(
                &state,
                &[(0, &[0x90, 60, 100]), (120, &[0x80, 60, 0])],
                storage.clone(),
            );
            let original = note(0, 120, 60, 100);
            let replacement = note(0, 240, 60, 80);
            assert!(state.edit_notes(snippet, 0, &[original], &[]).await);
            let remove = state.inner.undo.lock().steps.last().unwrap().clone();
            assert!(state.edit_notes(snippet, 0, &[], &[replacement]).await);
            let add = state.inner.undo.lock().steps.last().unwrap().clone();
            let (other, other_path) = take_on_storage(&state, &[], storage.clone());
            let independent = note(0, 120, 67, 100);
            assert!(state.edit_notes(other, 0, &[], &[independent]).await);
            let other_step = state.inner.undo.lock().steps.last().unwrap().clone();
            state.restore_history(History {
                // The dependency crosses a nested batch boundary too.
                steps: vec![Undo::Batch(vec![
                    remove,
                    Undo::Batch(vec![add, other_step]),
                ])],
                at: 1,
                claim: None,
            });
            if redo {
                assert!(state.undo().await);
            }
            storage.writes();
            storage.fail_write(&path);
            assert!(
                history_press(&state, redo).await,
                "the independent file progressed"
            );
            let attempted = storage.writes();
            assert_eq!(
                attempted.iter().filter(|file| **file == path).count(),
                1,
                "a later same-recording step must not invalidate the failed removal"
            );
            assert_eq!(
                attempted.iter().filter(|file| **file == other_path).count(),
                1
            );
            assert_eq!(
                midi::open(&*storage, &path).unwrap().notes(480),
                [if redo { original } else { replacement }]
            );
            assert_eq!(
                midi::open(&*storage, &other_path).unwrap().notes(480),
                if redo { vec![independent] } else { vec![] }
            );
            let split = state.history_blob().unwrap();
            storage.fail_write(&path);
            assert!(!history_press(&state, redo).await);
            assert_eq!(storage.writes(), [path.clone()]);
            assert_eq!(state.history_blob().unwrap(), split);
            assert!(
                history_press(&state, redo).await,
                "the failed removal and deferred dependent step remain applicable"
            );
            assert_eq!(storage.writes(), [path.clone(), path.clone()]);
            assert_eq!(
                midi::open(&*storage, &path).unwrap().notes(480),
                [if redo { replacement } else { original }]
            );
            assert!(history_press(&state, !redo).await);
            assert!(history_press(&state, !redo).await);
            assert_eq!(
                midi::open(&*storage, &path).unwrap().notes(480),
                [if redo { original } else { replacement }]
            );
            assert_eq!(
                midi::open(&*storage, &other_path).unwrap().notes(480),
                if redo { vec![] } else { vec![independent] }
            );
        }
    }

    #[tokio::test]
    async fn a_published_note_edit_remembers_before_another_note_transaction_runs() {
        let storage = Arc::new(Failing::default());
        let shared =
            crate::Shared::from_config(&crate::config::Config::new(), storage.clone()).unwrap();
        let state = shared.shared();
        let (snippet, path) = take_on_storage(&state, &[], storage.clone());
        state.restore_history(History::default());
        let first = [note(0, 120, 60, 100)];
        let second = [note(0, 240, 60, 80)];
        let entered = tokio::sync::Notify::new();
        let resume = tokio::sync::Notify::new();
        let one = state.edit_notes_inner(snippet, 0, &[], &first, Some((&entered, &resume)));
        let two = async {
            entered.notified().await;
            assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), first);
            assert!(
                state.inner.note_work.try_lock().is_ok(),
                "file work has finished"
            );
            assert!(
                state.inner.stepping.try_lock().is_err(),
                "inverse publication still owns the transaction"
            );
            assert!(
                state.inner.undo.lock().steps.is_empty(),
                "first inverse is not remembered yet"
            );
            let mut edit = std::pin::pin!(state.edit_notes(snippet, 0, &first, &second));
            std::future::poll_fn(|cx| {
                assert!(
                    std::future::Future::poll(edit.as_mut(), cx).is_pending(),
                    "a later file edit passed an unpublished inverse"
                );
                std::task::Poll::Ready(())
            })
            .await;
            state.move_snippet(snippet, 100, None);
            assert_eq!(
                snippet_at(&state, snippet),
                100,
                "synchronous take edits remain available"
            );
            resume.notify_one();
            edit.await
        };
        let (one, two) = tokio::join!(one, two);
        assert!(one && two);
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), second);
        assert!(state.undo().await);
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), first);
        assert!(state.undo().await);
        assert!(midi::open(&*storage, &path).unwrap().notes(480).is_empty());
        assert_eq!(snippet_at(&state, snippet), 100);
        assert!(state.undo().await);
        assert_eq!(snippet_at(&state, snippet), 0);
        assert!(!state.undo().await);
        assert!(state.redo().await);
        assert!(state.redo().await);
        assert!(state.redo().await);
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), second);
    }

    #[tokio::test]
    async fn empty_history_presses_do_not_publish_or_create_steps() {
        let shared = crate::Shared::from_config(
            &crate::config::Config::new(),
            std::sync::Arc::new(crate::storage::Memory::new()),
        )
        .unwrap();
        let state = shared.shared();
        let before = state.history_blob().unwrap();
        let revision = state.inner.note_revision.load(Ordering::Relaxed);
        assert!(!state.undo().await);
        assert!(!state.redo().await);
        assert_eq!(state.history_blob().unwrap(), before);
        assert_eq!(state.inner.note_revision.load(Ordering::Relaxed), revision);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn note_history_completion_preserves_edits_remembered_during_file_work() {
        for redo in [false, true] {
            for fail in [false, true] {
                let storage = Arc::new(Failing::default());
                let shared =
                    crate::Shared::from_config(&crate::config::Config::new(), storage.clone())
                        .unwrap();
                let state = shared.shared();
                let (snippet, path) = take_on_storage(&state, &[], storage.clone());
                let added = note(0, 120, 60, 100);
                assert!(state.edit_notes(snippet, 0, &[], &[added]).await);
                if redo {
                    assert!(state.undo().await);
                }
                let (entered, resume) = storage.pause_write(&path, fail);
                let press = async {
                    if redo {
                        state.redo().await
                    } else {
                        state.undo().await
                    }
                };
                let edit = async {
                    tokio::time::timeout(Duration::from_secs(5), entered.notified())
                        .await
                        .expect("file work entered");
                    state.move_snippet(snippet, 100, None);
                    resume.send(()).unwrap();
                };
                let (applied, ()) = tokio::join!(press, edit);
                assert_eq!(applied, !fail);
                assert_eq!(snippet_at(&state, snippet), 100);
                let sounding = if redo { !fail } else { fail };
                assert_eq!(
                    midi::open(&*storage, &path).unwrap().notes(480),
                    if sounding { vec![added] } else { vec![] }
                );
                if redo && !fail {
                    assert!(
                        state.undo().await,
                        "the completed redo is the newest file change"
                    );
                    assert_eq!(snippet_at(&state, snippet), 100);
                    assert!(midi::open(&*storage, &path).unwrap().notes(480).is_empty());
                }
                assert!(
                    state.undo().await,
                    "newer remembered take move was not overwritten or skipped"
                );
                assert_eq!(snippet_at(&state, snippet), 0);
                if !redo && !fail {
                    assert!(state.redo().await, "redo the newer move first");
                    assert_eq!(snippet_at(&state, snippet), 100);
                    assert!(midi::open(&*storage, &path).unwrap().notes(480).is_empty());
                    assert!(state.redo().await, "then restore the undone note");
                    assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [added]);
                }
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_in_flight_note_step_respects_history_clearing_and_depth() {
        for clear in [false, true] {
            for fail in [false, true] {
                let storage = Arc::new(Failing::default());
                let shared =
                    crate::Shared::from_config(&crate::config::Config::new(), storage.clone())
                        .unwrap();
                let state = shared.shared();
                let (snippet, path) = take_on_storage(&state, &[], storage.clone());
                let added = note(0, 120, 60, 100);
                assert!(state.edit_notes(snippet, 0, &[], &[added]).await);
                let before = state.history_blob().unwrap();
                let (entered, resume) = storage.pause_write(&path, fail);
                let edit = async {
                    tokio::time::timeout(Duration::from_secs(5), entered.notified())
                        .await
                        .expect("file work entered");
                    assert_eq!(
                        state.history_blob().unwrap(),
                        before,
                        "claim metadata must not change stored history"
                    );
                    if clear {
                        state.restore_history(History::default());
                        state.move_snippet(snippet, 100, None);
                    } else {
                        for index in 1..=UNDO_DEPTH {
                            state.move_snippet(snippet, index as u64 * 100, None);
                        }
                    }
                    resume.send(()).unwrap();
                };
                let (applied, ()) = tokio::join!(state.undo(), edit);
                assert_eq!(applied, !fail);
                {
                    let history = state.inner.undo.lock();
                    assert_eq!(history.steps.len(), if clear { 1 } else { UNDO_DEPTH });
                    assert_eq!(
                        history.at,
                        if clear {
                            1
                        } else {
                            UNDO_DEPTH - usize::from(!fail)
                        }
                    );
                    assert!(history.claim.is_none());
                }
                assert!(
                    state.undo().await,
                    "the latest move survives the in-flight claim"
                );
                assert_eq!(
                    snippet_at(&state, snippet),
                    if clear {
                        0
                    } else {
                        (UNDO_DEPTH as u64 - 1) * 100
                    }
                );
                assert_eq!(
                    midi::open(&*storage, &path).unwrap().notes(480),
                    if fail { vec![added] } else { vec![] }
                );
            }
        }
    }

    /// **Two edits of one take in flight at once are two whole rewrites of its
    /// file.** Nothing holds the recording between the read and the write, so
    /// both start from the file as it was before either of them and whichever
    /// writes last is the only one left on disk - while `edit_notes` answered
    /// yes to both and put a history step in for each.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_note_edits_at_once_do_not_overwrite_each_other() {
        let config = crate::config::Config::new();
        let storage = slow_storage();
        let shared = crate::Shared::from_config(&config, storage.clone()).expect("a desk");
        let state = shared.shared();

        let (snippet_id, path) = take_on_storage(&state, &[], storage.clone());

        let first = note(0, 120, 60, 100);
        let second = note(240, 120, 67, 90);

        let one = [first];
        let two = [second];

        let (a, b) = tokio::join!(
            state.edit_notes(snippet_id, 0, &[], &one),
            state.edit_notes(snippet_id, 0, &[], &two),
        );

        assert!(a, "the first edit was taken");
        assert!(b, "the second edit was taken");

        let take = midi::open(&*storage, &path).expect("a take to read");

        assert_eq!(
            take.notes(360),
            [first, second],
            "an edit that was answered yes is missing from the file"
        );
    }

    #[tokio::test]
    async fn a_cut_note_is_edited_only_from_its_onset_and_only_once() {
        let config = crate::config::Config::new();
        let storage = slow_storage();
        let shared = crate::Shared::from_config(&config, storage.clone()).expect("a desk");
        let state = shared.shared();
        let (head, path) = take_on_storage(
            &state,
            &[(120, &[0x90, 60, 100]), (360, &[0x80, 60, 0])],
            storage.clone(),
        );
        let tail = state
            .cut_snippet(head, 240)
            .expect("a razor cut inside the note");
        let original = note(120, 240, 60, 100);
        let moved = note(100, 240, 60, 100);
        assert!(
            !state.edit_notes(tail, 0, &[original], &[]).await,
            "the visible tail cannot delete the head's note"
        );
        assert!(
            !state
                .edit_notes(head, 0, &[original], &[note(240, 240, 60, 100)])
                .await,
            "an onset cannot leave its owning part"
        );
        assert!(
            state
                .edit_notes(head, 0, &[original, original], &[moved, moved])
                .await
        );
        assert!(
            !state
                .edit_notes(tail, 0, &[original], &[note(240, 240, 60, 100)])
                .await
        );
        assert!(
            !state
                .edit_notes(head, 0, &[original], &[note(110, 240, 60, 100)])
                .await,
            "a stale copy cannot duplicate the replacement"
        );
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [moved]);
        assert!(state.undo().await, "one accepted edit is one undo step");
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [original]);
    }

    #[tokio::test]
    async fn editing_onto_an_existing_onset_keeps_one_note_and_undo_restores_both() {
        let config = crate::config::Config::new();
        let storage = slow_storage();
        let shared = crate::Shared::from_config(&config, storage.clone()).expect("a desk");
        let state = shared.shared();
        let (snippet, path) = take_on_storage(
            &state,
            &[
                (0, &[0x90, 60, 100]),
                (100, &[0x80, 60, 0]),
                (240, &[0x90, 60, 90]),
                (360, &[0x80, 60, 0]),
            ],
            storage.clone(),
        );
        let first = note(0, 100, 60, 100);
        let second = note(240, 120, 60, 90);
        let moved = note(240, 100, 60, 100);
        assert!(state.edit_notes(snippet, 0, &[first], &[moved]).await);
        assert_eq!(midi::open(&*storage, &path).unwrap().notes(480), [moved]);
        assert!(state.undo().await);
        assert_eq!(
            midi::open(&*storage, &path).unwrap().notes(480),
            [first, second]
        );
    }

    /// **A press of undo and a press of redo that arrive together take one
    /// step each, not the same step twice.** Moving the cursor under the lock
    /// stops two undos claiming one step; it does not stop an undo and a redo,
    /// because the undo's claim moves the cursor onto the step the redo then
    /// reads and neither has written its inverse back yet. Both apply the same
    /// step, so the notes it adds go in twice.
    ///
    /// The history is left with the cursor between two steps that both add a
    /// note, so whichever press goes first collides on an add and the
    /// duplicate shows.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn undo_and_redo_at_once_do_not_take_the_same_step() {
        let config = crate::config::Config::new();
        let storage = slow_storage();
        let shared = crate::Shared::from_config(&config, storage.clone()).expect("a desk");
        let state = shared.shared();

        let (snippet_id, path) = take_on_storage(
            &state,
            &[(0, &[0x90, 60, 100]), (120, &[0x80, 60, 0])],
            storage.clone(),
        );

        let first = note(0, 120, 60, 100);
        let second = note(240, 120, 67, 90);

        let out = [first];
        let back_in = [second];

        assert!(
            state.edit_notes(snippet_id, 0, &out, &[]).await,
            "the note came out"
        );

        assert!(
            state.edit_notes(snippet_id, 0, &[], &back_in).await,
            "and another went in"
        );

        assert!(state.undo().await, "which is a step to take back");

        let (undone, redone) = tokio::join!(state.undo(), state.redo());
        assert!(undone && redone, "both presses were taken");

        let take = midi::open(&*storage, &path).expect("a take to read");
        let notes = take.notes(480);

        let mut keys = notes.iter().map(|n| n.key()).collect::<Vec<_>>();
        keys.sort();

        let mut once = keys.clone();
        once.dedup();

        assert_eq!(
            keys, once,
            "one step was applied by both presses, so its notes went in twice"
        );
    }

    /// **Two presses of undo that arrive together take their steps in the
    /// order they claimed them.** Claiming is under the lock and applying is
    /// not, so the second press can reach the tracks lock first and put the
    /// take where the earlier step says rather than the later one. `Undo::
    /// PlaceSnippet` carries an absolute `at`, so the loser of that race is
    /// the one that decides where the take ends up: two undos leave it at 100
    /// where it belongs at 0.
    ///
    /// The window is the few hundred nanoseconds between releasing the history
    /// lock and taking the tracks lock, so this is a stress test rather than a
    /// staged one. Measured before the fix at 39 wrong landings in 20,000
    /// tries, which puts a green run at this count somewhere around one in
    /// twenty thousand.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_undos_at_once_take_their_steps_in_order() {
        let handle = tokio::runtime::Handle::current();
        let mut wrong = Vec::new();

        for _ in 0..5_000 {
            let config = crate::config::Config::new();
            let shared = crate::Shared::from_config(
                &config,
                std::sync::Arc::new(crate::storage::Memory::new()),
            )
            .expect("a desk");
            let state = shared.shared();

            let track_id = state
                .add_track(None, api::Insertion::PostFader)
                .expect("a lane");

            let (recording_id, snippet_id) = state
                .begin_recording(track_id, 0, RATE, api::Signal::Audio, 2, 0)
                .expect("a take");

            state.extend_take(recording_id, snippet_id, 480, false);

            state.move_snippet(snippet_id, 100, None);
            state.move_snippet(snippet_id, 200, None);

            std::thread::scope(|scope| {
                scope.spawn(|| handle.block_on(state.undo()));
                scope.spawn(|| handle.block_on(state.undo()));
            });

            let at = state
                .tracks()
                .lock()
                .values()
                .find_map(|t| t.snippets.get(&snippet_id).map(|s| s.at));

            if at != Some(0) {
                wrong.push(at);
            }
        }

        assert!(
            wrong.is_empty(),
            "two undos landed the take somewhere other than where the older \
             step puts it: {wrong:?}"
        );
    }

    /// **A batch whose sub-steps fail is not a step taken.** `apply_undo`'s
    /// Batch arm extended the inverse over each sub-step's answer, and
    /// extending over `None` adds nothing - so a Batch answered `Some` however
    /// much of it failed, the press reported success, and the step was
    /// replaced by whatever inverse survived. A sub-step fails before it
    /// changes anything, so a batch that applied nothing is a failed press:
    /// the cursor goes back and the step stays there to be retried.
    #[tokio::test]
    async fn a_batch_whose_sub_steps_fail_is_not_a_step_taken() {
        let config = crate::config::Config::new();
        let shared =
            crate::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .expect("a desk");
        let state = shared.shared();

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Audio, 2, 0)
            .expect("a take");

        state.extend_take(recording_id, snippet_id, 480, false);

        // Two sub-steps naming takes that are not on any lane: the way a
        // sub-step fails when the take it names went away some other way.
        state.remember(Undo::Batch(vec![
            Undo::DropSnippet {
                snippet_id: api::SnippetId::new(9_001),
            },
            Undo::DropSnippet {
                snippet_id: api::SnippetId::new(9_002),
            },
        ]));

        assert!(
            !state.undo().await,
            "a batch that applied nothing is not a step taken"
        );

        let there = state
            .tracks()
            .lock()
            .values()
            .any(|t| t.snippets.contains_key(&snippet_id));
        assert!(there, "nothing was applied");

        let history = state.inner.undo.lock();
        assert_eq!(
            history.at,
            history.steps.len(),
            "the cursor is back where it was"
        );

        let Some(Undo::Batch(steps)) = history.steps.last() else {
            panic!("the batch was replaced by something else");
        };

        assert_eq!(
            steps.len(),
            2,
            "the step was replaced by what survived it, so it cannot be retried"
        );
    }

    /// **What survives of a batch's inverse is exactly what was applied.** A
    /// sub-step that fails contributes nothing to it, so the sub-steps the
    /// batch did take are the sub-steps its redo takes - no more, no less.
    #[tokio::test]
    async fn a_batch_with_a_failed_sub_step_inverts_exactly_what_it_applied() {
        let config = crate::config::Config::new();
        let shared =
            crate::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .expect("a desk");
        let state = shared.shared();

        let track_id = state
            .add_track(None, api::Insertion::PostFader)
            .expect("a lane");

        let (recording_id, snippet_id) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Audio, 2, 0)
            .expect("a take");

        state.extend_take(recording_id, snippet_id, 480, false);

        state.remember(Undo::Batch(vec![
            Undo::DropSnippet { snippet_id },
            Undo::DropSnippet {
                snippet_id: api::SnippetId::new(9_001),
            },
        ]));

        // Taken in reverse: the sub-step naming a take that is not there
        // fails, and the take's removal after it is taken.
        assert!(state.undo().await, "the sub-step that could be taken was");

        let there = |state: &SharedState| {
            state
                .tracks()
                .lock()
                .values()
                .any(|t| t.snippets.contains_key(&snippet_id))
        };

        assert!(!there(&state), "the take the batch could remove went");

        assert!(state.redo().await, "and the surviving inverse puts it back");
        assert!(there(&state), "and nothing else came back with it");
    }

    /// **A track's record and playback taps start equal, and diverge only
    /// when asked.** The two used to be one field, so a track with no
    /// explicit feed could not tap one point to record and another to
    /// monitor.
    #[test]
    fn a_tracks_record_and_playback_taps_start_equal_and_diverge_on_request() {
        let config = crate::config::Config::new();
        let shared =
            crate::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .expect("a desk");
        let state = shared.shared();

        let bus_id = *config.buses.keys().next().expect("the seeded main bus");
        let target = TrackTarget::Bus { id: bus_id };

        let track_id = state
            .add_track(Some(target), api::Insertion::PreFader)
            .expect("a lane");

        assert_eq!(
            state.tracks().lock().get(&track_id).unwrap().feeds(),
            Some((target, api::Insertion::PreFader)),
            "a fresh track plays back through the same point it records from"
        );

        state.set_track_config(
            track_id,
            api::ConfigField::PlaybackInsertion.key(),
            api::Value::i64(api::Insertion::PostFaderEffects.to_stored()),
        );

        let tracks = state.tracks().lock();
        let track = tracks.get(&track_id).expect("the lane");

        assert_eq!(
            track.insertion,
            api::Insertion::PreFader,
            "the record tap is untouched by a playback-only change"
        );
        assert_eq!(
            track.feeds(),
            Some((target, api::Insertion::PostFaderEffects)),
            "only the playback tap moved"
        );
    }

    /// **A track made on a strip takes its audio layout and fits a mismatch,
    /// and a refusal chosen on purpose survives a layout switch into one.**
    #[test]
    fn a_track_inherits_its_strips_layout_and_keeps_its_fold_when_switched() {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, std::sync::Arc::new(Memory::new())).unwrap();
        let state = shared.shared();
        let port = state.add_port(api::Direction::Input, api::Kind::Mono, false);

        let track = state
            .add_track(Some(TrackTarget::Port { id: port }), Insertion::Unknown)
            .unwrap();
        let read = |f: fn(&Track) -> (api::TrackAudioLayout, api::Fold)| {
            f(state.tracks().lock().get(&track).unwrap())
        };
        assert_eq!(
            read(|t| (t.audio_layout, t.fold)),
            (api::TrackAudioLayout::Mono, api::Fold::Natural)
        );

        let unset = state.add_track(None, Insertion::Unknown).unwrap();
        assert_eq!(
            state.tracks().lock().get(&unset).unwrap().audio_layout,
            api::TrackAudioLayout::MISSING
        );

        state.set_track_fold(track, api::Fold::Refuse);
        state.set_track_config(
            track,
            ConfigField::AudioLayout.key(),
            Value::i64(api::TrackAudioLayout::Stereo.to_stored()),
        );
        assert_eq!(
            read(|t| (t.audio_layout, t.fold)),
            (api::TrackAudioLayout::Stereo, api::Fold::Refuse)
        );
    }

    /// **A recording and its first take are named for the strip that started
    /// them alone, whatever its tap, and keep that name when the strip is
    /// renamed later.**
    #[test]
    fn recordings_name_the_strip_that_started_them() {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, std::sync::Arc::new(Memory::new())).unwrap();
        let state = shared.shared();
        let bus_id = *config.buses.keys().next().unwrap();
        let target = TrackTarget::Bus { id: bus_id };

        state.set_bus_config(
            bus_id,
            ConfigField::Name.key(),
            Value::from(String::from("Music")),
        );
        let track = state.add_track(Some(target), Insertion::PreFader).unwrap();

        for insertion in [
            Insertion::PreFader,
            Insertion::PreFaderEffects,
            Insertion::PostFader,
            Insertion::PostFaderEffects,
        ] {
            state.set_track_tap(track, Some(target), insertion, ChannelMap::AUTO);
            let (recording, snippet) = state
                .begin_recording(track, 0, RATE, api::Signal::Audio, 1, 0)
                .unwrap();
            assert_eq!(state.recording(recording).unwrap().name, "Music");
            assert_eq!(
                state.tracks().lock().get(&track).unwrap().snippets[&snippet].name,
                "Music"
            );
        }

        let (recording, snippet) = state
            .begin_recording(track, 0, RATE, api::Signal::Audio, 1, 0)
            .unwrap();
        state.set_bus_config(
            bus_id,
            ConfigField::Name.key(),
            Value::from(String::from("Renamed")),
        );
        state.set_track_tap(track, Some(target), Insertion::PreFader, ChannelMap::AUTO);
        assert_eq!(state.recording(recording).unwrap().name, "Music");
        assert_eq!(
            state.tracks().lock().get(&track).unwrap().snippets[&snippet].name,
            "Music"
        );

        assert!(state.set_recording_config(
            recording,
            ConfigField::Name.key(),
            Value::from(String::from("Explicit recording")),
        ));
        state.set_snippet_name(snippet, "Explicit take");
        assert_eq!(
            state.recording(recording).unwrap().name,
            "Explicit recording"
        );
        assert_eq!(
            state.tracks().lock().get(&track).unwrap().snippets[&snippet].name,
            "Explicit take"
        );
    }

    /// **The library says which track a recording still plays on**, the
    /// thing the browser cannot work out on its own: it only ever learns of a
    /// recording reactively, through the snippet that names it.
    #[test]
    fn the_library_names_the_track_a_recording_still_plays_on() {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, Arc::new(crate::storage::Memory::new())).unwrap();
        let state = shared.shared();

        let track_id = state.add_track(None, api::Insertion::PostFader).unwrap();

        let imported = crate::tracks::import::Imported {
            rate: RATE,
            channels: 1,
            format: api::SampleFormat::Float32,
            frames: 100,
            signal: api::Signal::Audio,
            container: crate::tracks::file::Container::Wav,
        };

        let id = RecordingId::random();
        assert!(
            state
                .import_recording(id, track_id, 0, &imported, 1)
                .is_some()
        );

        let library = state.library_recordings();
        assert_eq!(library.len(), 1, "{library:?}");
        assert_eq!(library[0].uses[0].track_id, track_id);
        assert_eq!(library[0].uses.len(), 1, "{:?}", library[0].uses);
    }

    #[test]
    fn track_audio_layout_config_preserves_midi_and_notifies_changes() {
        let shared =
            Shared::from_config(&crate::config::Config::new(), Arc::new(Memory::new())).unwrap();
        let client = shared.notify_client();
        let state = client.shared();
        let id = state.add_track(None, Insertion::PostFader).unwrap();
        assert_eq!(
            state.tracks().lock()[&id].audio_layout,
            api::TrackAudioLayout::Stereo
        );
        while client.next().is_some() {}
        for layout in [
            api::TrackAudioLayout::None,
            api::TrackAudioLayout::Mono,
            api::TrackAudioLayout::Stereo,
        ] {
            state.set_track_config(
                id,
                ConfigField::AudioLayout.key(),
                Value::i64(layout.to_stored()),
            );
            {
                let tracks = state.tracks().lock();
                let track = &tracks[&id];
                assert_eq!(track.audio_layout, layout);
                assert_eq!(
                    track.config(ConfigField::AudioLayout).unwrap().to_i64(),
                    Some(layout.to_stored())
                );
                assert_eq!(track.capture, api::TrackCapture::Both);
            }
            assert!(std::iter::from_fn(|| client.next()).any(|(_, event)| matches!(event,
                ClientEvent::TrackConfigChanged(changed, key) if changed == id && key == ConfigField::AudioLayout.key())));
            state.set_track_config(
                id,
                ConfigField::AudioLayout.key(),
                Value::i64(layout.to_stored()),
            );
            assert!(client.next().is_none());
        }
        for invalid in [-1, 3, 99] {
            state.set_track_config(id, ConfigField::AudioLayout.key(), Value::i64(invalid));
            assert_eq!(
                state.tracks().lock()[&id].audio_layout,
                api::TrackAudioLayout::Stereo
            );
            assert!(client.next().is_none());
        }
    }

    #[tokio::test]
    async fn track_audio_layout_history_round_trips_and_rejects_other_envelopes() {
        let shared =
            Shared::from_config(&crate::config::Config::new(), Arc::new(Memory::new())).unwrap();
        let state = shared.shared();
        for layout in [
            api::TrackAudioLayout::None,
            api::TrackAudioLayout::Mono,
            api::TrackAudioLayout::Stereo,
        ] {
            let id = state.add_track(None, Insertion::PostFader).unwrap();
            state.set_track_config(
                id,
                ConfigField::AudioLayout.key(),
                Value::i64(layout.to_stored()),
            );
            state.remove_track(id);
            let bytes = state.history_blob().unwrap();
            assert!(bytes.starts_with(HISTORY_MAGIC));
            for version in [0u32, 2] {
                let mut unsupported = bytes.clone();
                unsupported[HISTORY_MAGIC.len()..HISTORY_MAGIC.len() + 4]
                    .copy_from_slice(&version.to_le_bytes());
                assert!(state.restore_history_blob(&unsupported).is_err());
                assert_eq!(state.history_blob().unwrap(), bytes);
            }
            let unversioned = musli::storage::to_vec(&*state.inner.undo.lock()).unwrap();
            assert!(state.restore_history_blob(&unversioned).is_err());
            assert_eq!(state.history_blob().unwrap(), bytes);
            state.restore_history(History::default());
            state.restore_history_blob(&bytes).unwrap();
            assert!(state.undo().await);
            assert_eq!(state.tracks().lock()[&id].audio_layout, layout);
        }
    }

    #[test]
    fn placements_preserve_the_authoritative_recording_identity() {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, Arc::new(Memory::new())).unwrap();
        let state = shared.shared();
        let track = state.add_track(None, Insertion::PostFader).unwrap();
        let (recording_id, snippet_id) = state
            .begin_recording(track, 0, RATE, api::Signal::Audio, 1, 0)
            .unwrap();
        state.name_recording(recording_id, "take.wav".into());
        for name in ["take.wav", "renamed.wav"] {
            state.name_recording(recording_id, name.into());
            let recording = state.recording_placement(recording_id, 0, 64).unwrap();
            let snippet = state.snippet_placement(snippet_id, 0).unwrap();
            assert_eq!(recording.recording_id, recording_id);
            assert_eq!(snippet.recording_id, recording_id);
            assert_eq!(recording.file, name);
            assert_eq!(snippet.file, name);
        }
    }

    #[test]
    fn recording_config_reports_missing_and_changed_outcomes() {
        let config = crate::config::Config::new();
        let shared = Shared::from_config(&config, Arc::new(Memory::new())).unwrap();
        let state = shared.shared();
        let track_id = state.add_track(None, Insertion::PostFader).unwrap();
        let missing = RecordingId::random();

        assert!(!state.set_recording_config(
            missing,
            ConfigField::Name.key(),
            Value::from(String::from("lost")),
        ));

        let (recording_id, _) = state
            .begin_recording(track_id, 0, RATE, api::Signal::Audio, 1, 0)
            .unwrap();
        assert!(state.set_recording_config(
            recording_id,
            ConfigField::Name.key(),
            Value::from(String::from("renamed")),
        ));
        assert_eq!(state.recording(recording_id).unwrap().name, "renamed");
    }

    /// **Reset and fresh agree, strip by strip.** A track's reset-to-default
    /// tap sent a literal post-fader-plus-fx, so resetting a track on a bus
    /// moved it somewhere creating one there never would. Both halves now say
    /// the never-written sentinel and let the desk resolve it per strip -- and
    /// an output port, the one strip whose default really is
    /// post-fader-plus-fx, still gets it, so an over-broad fix fails here.
    #[test]
    fn a_reset_tap_lands_where_a_fresh_track_on_that_strip_lands() {
        let config = crate::config::Config::new();
        let shared =
            crate::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .expect("a desk");
        let state = shared.shared();

        let bus = TrackTarget::Bus {
            id: *config.buses.keys().next().expect("the seeded main bus"),
        };
        let input = TrackTarget::Port {
            id: state.add_port(api::Direction::Input, api::Kind::Stereo, false),
        };
        let output = TrackTarget::Port {
            id: state.add_port(api::Direction::Output, api::Kind::Stereo, false),
        };

        let tap = |track_id| {
            state
                .tracks()
                .lock()
                .get(&track_id)
                .expect("the lane")
                .insertion
        };

        for (strip, default, what) in [
            (bus, api::Insertion::PreFader, "a bus"),
            (input, api::Insertion::PreFader, "an input port"),
            (output, api::Insertion::PostFaderEffects, "an output port"),
        ] {
            let fresh = state
                .add_track(Some(strip), api::Insertion::Unknown)
                .expect("a lane");

            assert_eq!(tap(fresh), default, "a track created on {what}");

            let moved = state
                .add_track(Some(strip), api::Insertion::PostFader)
                .expect("a lane");

            assert_eq!(
                tap(moved),
                api::Insertion::PostFader,
                "a lane on {what} put somewhere by hand first"
            );

            state.set_track_tap(
                moved,
                Some(strip),
                api::Insertion::Unknown,
                ChannelMap::AUTO,
            );

            assert_eq!(
                tap(moved),
                default,
                "and resetting it on {what} lands where the fresh one did"
            );
        }
    }

    /// **The sentinel is resolved on the way in, never stored.** A playback
    /// point reset to the never-written value becomes the track's own record
    /// tap, which is what a fresh track is given; a feed point reset becomes
    /// the point that strip would have given a track created on it. Neither
    /// leaves `Unknown` in state, where it would be persisted and would draw
    /// in a picker as a tap nobody chose.
    #[test]
    fn a_reset_playback_or_feed_point_resolves_rather_than_storing_the_sentinel() {
        let config = crate::config::Config::new();
        let shared =
            crate::Shared::from_config(&config, std::sync::Arc::new(crate::storage::Memory::new()))
                .expect("a desk");
        let state = shared.shared();

        let bus = TrackTarget::Bus {
            id: *config.buses.keys().next().expect("the seeded main bus"),
        };
        let output = TrackTarget::Port {
            id: state.add_port(api::Direction::Output, api::Kind::Stereo, false),
        };

        let track_id = state
            .add_track(Some(bus), api::Insertion::Unknown)
            .expect("a lane");

        state.set_track_config(
            track_id,
            api::ConfigField::PlaybackInsertion.key(),
            api::Value::i64(api::Insertion::PostFaderEffects.to_stored()),
        );

        state.set_track_config(
            track_id,
            api::ConfigField::PlaybackInsertion.key(),
            api::Value::i64(api::Insertion::Unknown.to_stored()),
        );

        assert_eq!(
            state.tracks().lock().get(&track_id).unwrap().feeds(),
            Some((bus, api::Insertion::PreFader)),
            "a reset playback point is the record tap again, as a fresh track's is"
        );

        state.set_track_feed(
            track_id,
            Some(api::TrackFeed {
                target: output,
                insertion: api::Insertion::Unknown,
            }),
        );

        assert_eq!(
            state.tracks().lock().get(&track_id).unwrap().feeds(),
            Some((output, api::Insertion::PostFaderEffects)),
            "and a feed point reset onto an output port takes that strip's own default"
        );

        state.set_track_feed(
            track_id,
            Some(api::TrackFeed {
                target: bus,
                insertion: api::Insertion::Unknown,
            }),
        );

        assert_eq!(
            state.tracks().lock().get(&track_id).unwrap().feeds(),
            Some((bus, api::Insertion::PreFader)),
            "while onto a bus it takes the bus's, which post-fader-plus-fx never was"
        );
    }
}
