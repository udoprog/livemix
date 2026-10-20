//! **A project written out as a file**, and read back in.
//!
//! An explicit type rather than [`StoredTrack`] or the database rows, so the
//! file says what it holds in words somebody can read, and a change to how the
//! desk keeps a lane is not silently a change to a file already written.
//! Identifiers of lanes and takes are left out: they belong to the desk that
//! wrote them, and a project read in gets new ones. Recordings are named by id
//! and by name and never carried; a take whose recording this desk lacks is
//! read in anyway and shows as missing.

use musli::{Decode, Encode};

use super::*;

/// What every project file says it is.
pub(crate) const PROJECT_FORMAT: &str = "livemix-project";

/// The version of [`ProjectFile`] this build writes and the only one it reads.
pub(crate) const PROJECT_VERSION: u32 = 1;

/// The whole of a project file.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct ProjectFile {
    pub(crate) format: String,
    pub(crate) version: u32,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub(crate) name: String,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub(crate) lanes: Vec<LaneFile>,
}

/// The two fields read before anything else, so that a file from a newer
/// build is told apart from one that is not a project file at all.
#[derive(Decode)]
struct Envelope {
    format: String,
    version: u32,
}

/// One lane, in the order it stands.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct LaneFile {
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub(crate) name: String,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub(crate) color: String,
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub(crate) text_color: String,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub(crate) target: Option<api::TrackTarget>,
    pub(crate) insertion: api::Insertion,
    pub(crate) playback_insertion: api::Insertion,
    pub(crate) audio_layout: api::TrackAudioLayout,
    pub(crate) channels: api::ChannelMap,
    #[musli(default, skip_encoding_if = Option::is_none)]
    pub(crate) feed: Option<api::TrackFeed>,
    pub(crate) fold: api::Fold,
    pub(crate) capture: api::TrackCapture,
    pub(crate) armed: bool,
    pub(crate) gain: f32,
    pub(crate) muted: bool,
    pub(crate) soloed: bool,
    pub(crate) height: u32,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub(crate) takes: Vec<TakeFile>,
}

/// One take on a lane.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct TakeFile {
    pub(crate) at: u64,
    /// Which of two overlapping takes is in front.
    pub(crate) order: u32,
    pub(crate) muted: bool,
    /// Its own name, or empty for the name of the recording it plays.
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub(crate) name: String,
    #[musli(default, skip_encoding_if = Vec::is_empty)]
    pub(crate) parts: Vec<PartFile>,
}

/// One stretch of one recording inside a take.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) struct PartFile {
    pub(crate) recording: RecordingId,
    /// What the recording was called on the desk that wrote the file, so a
    /// reader can tell which recording is meant.
    #[musli(default, skip_encoding_if = String::is_empty)]
    pub(crate) recording_name: String,
    pub(crate) start: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) fade_in: u64,
    pub(crate) fade_out: u64,
    pub(crate) shape: api::FadeShape,
    pub(crate) fade_shape: api::FadeShape,
}

impl ProjectFile {
    /// A file of `tracks`, naming each recording a take plays from
    /// `recordings`.
    pub(crate) fn of(
        name: &str,
        tracks: &[StoredTrack],
        recordings: &HashMap<RecordingId, Recording>,
    ) -> Self {
        let lanes = tracks
            .iter()
            .map(|track| LaneFile::of(track, recordings))
            .collect();

        Self {
            format: PROJECT_FORMAT.to_owned(),
            version: PROJECT_VERSION,
            name: name.to_owned(),
            lanes,
        }
    }

    /// Indented, so the file reads in any text editor.
    pub(crate) fn to_json(&self) -> Result<String, musli::json::Error> {
        musli::json::to_string_pretty(self)
    }

    /// Read a project file, refusing one from a newer build as a whole.
    pub(crate) fn from_json(json: &str) -> Result<Self, api::ProjectImportRefusal> {
        let envelope = musli::json::from_str::<Envelope>(json)
            .map_err(|_| api::ProjectImportRefusal::Malformed)?;

        if envelope.format != PROJECT_FORMAT {
            return Err(api::ProjectImportRefusal::Malformed);
        }

        if envelope.version > PROJECT_VERSION {
            return Err(api::ProjectImportRefusal::Newer);
        }

        if envelope.version != PROJECT_VERSION {
            return Err(api::ProjectImportRefusal::Malformed);
        }

        let file = musli::json::from_str::<Self>(json)
            .map_err(|_| api::ProjectImportRefusal::Malformed)?;

        for lane in &file.lanes {
            lane.color
                .parse::<api::Color>()
                .map_err(|_| api::ProjectImportRefusal::Malformed)?;
            lane.text_color
                .parse::<api::Color>()
                .map_err(|_| api::ProjectImportRefusal::Malformed)?;
        }

        Ok(file)
    }

    /// The lanes as a project holds them, under identifiers of their own.
    pub(crate) fn stored_tracks(&self) -> Vec<StoredTrack> {
        self.lanes
            .iter()
            .enumerate()
            .map(|(order, lane)| lane.stored(order as u32))
            .collect()
    }
}

impl LaneFile {
    fn of(track: &StoredTrack, recordings: &HashMap<RecordingId, Recording>) -> Self {
        let mut takes = track.snippets.iter().collect::<Vec<_>>();
        takes.sort_by_key(|snippet| (snippet.at, snippet.ord, snippet.id));

        Self {
            name: track.name.clone(),
            color: colour_of(track.color).to_string(),
            text_color: colour_of(track.text_color).to_string(),
            target: track.target,
            insertion: track.insertion,
            playback_insertion: track.playback_insertion,
            audio_layout: track.audio_layout,
            channels: track.channels,
            feed: track.feed,
            fold: track.fold,
            capture: track.capture,
            armed: track.armed,
            gain: track.gain,
            muted: track.muted,
            soloed: track.soloed,
            height: track.height,
            takes: takes
                .into_iter()
                .map(|snippet| TakeFile::of(snippet, recordings))
                .collect(),
        }
    }

    /// `from_json` has already checked both colours read.
    fn stored(&self, order: u32) -> StoredTrack {
        let colour = |text: &str| {
            text.parse::<api::Color>()
                .map(colour_bytes)
                .unwrap_or_default()
        };

        StoredTrack {
            id: TrackId::random(),
            order,
            name: self.name.clone(),
            color: colour(&self.color),
            text_color: colour(&self.text_color),
            target: self.target,
            insertion: self.insertion,
            playback_insertion: self.playback_insertion,
            audio_layout: self.audio_layout,
            channels: self.channels,
            feed: self.feed,
            fold: self.fold,
            capture: self.capture,
            armed: self.armed,
            gain: self.gain,
            muted: self.muted,
            soloed: self.soloed,
            height: self.height,
            snippets: self.takes.iter().map(TakeFile::stored).collect(),
        }
    }
}

impl TakeFile {
    fn of(snippet: &Snippet, recordings: &HashMap<RecordingId, Recording>) -> Self {
        Self {
            at: snippet.at,
            order: snippet.ord,
            muted: snippet.muted,
            name: snippet.name.clone(),
            parts: snippet
                .parts
                .iter()
                .map(|part| PartFile {
                    recording: part.recording_id,
                    recording_name: recordings
                        .get(&part.recording_id)
                        .map(|r| r.library_name().to_owned())
                        .unwrap_or_default(),
                    start: part.start,
                    offset: part.offset,
                    len: part.len,
                    fade_in: part.fade_in,
                    fade_out: part.fade_out,
                    shape: part.shape,
                    fade_shape: part.fade_shape,
                })
                .collect(),
        }
    }

    /// A take read in is never one still being written.
    fn stored(&self) -> Snippet {
        Snippet {
            id: SnippetId::random(),
            at: self.at,
            ord: self.order,
            recording: false,
            muted: self.muted,
            parts: self
                .parts
                .iter()
                .map(|part| Part {
                    recording_id: part.recording,
                    start: part.start,
                    offset: part.offset,
                    len: part.len,
                    fade_in: part.fade_in,
                    fade_out: part.fade_out,
                    shape: part.shape,
                    fade_shape: part.fade_shape,
                })
                .collect(),
            name: self.name.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(recording: u64, len: u64) -> Part {
        api::parts::whole(RecordingId::new(recording), 0, len)
    }

    fn sample() -> Vec<StoredTrack> {
        let mut first = Track::new(
            TrackId::new(1),
            0,
            "Vocals".to_owned(),
            Some(api::TrackTarget::Port {
                id: api::PortId::new(7),
            }),
            api::Insertion::PostFader,
        );
        first.audio_layout = api::TrackAudioLayout::Mono;
        first.state.gain = 0.75;
        first.state.muted = true;
        first.height = 96;

        let mut take = Snippet::one(
            SnippetId::new(10),
            RecordingId::new(100),
            4_800,
            0,
            48_000,
            1,
            false,
        );
        take.name = "Verse".to_owned();
        take.parts[0].fade_in = 120;
        first.snippets.insert(take.id, take);

        let mut crossed = Snippet::one(
            SnippetId::new(11),
            RecordingId::new(101),
            96_000,
            0,
            1_000,
            0,
            false,
        );
        let mut tail = part(102, 2_000);
        tail.start = 500;
        crossed.parts.push(tail);
        crossed.muted = true;
        first.snippets.insert(crossed.id, crossed);

        let second = Track::new(
            TrackId::new(2),
            1,
            "Room".to_owned(),
            None,
            api::Insertion::PreFader,
        );

        vec![StoredTrack::of(&first), StoredTrack::of(&second)]
    }

    fn recordings() -> HashMap<RecordingId, Recording> {
        let mut recordings = HashMap::new();

        recordings.insert(
            RecordingId::new(100),
            Recording {
                id: RecordingId::new(100),
                file: "take-100.wav".to_owned(),
                rate: 48_000,
                signal: api::Signal::default(),
                channels: 1,
                format: api::SampleFormat::default(),
                frames: 48_000,
                started: 0,
                revision: 0,
                name: "Vocal take".to_owned(),
                folder: String::new(),
                removed: false,
                notes_edited: 0,
                history: Vec::new(),
            },
        );

        recordings
    }

    /// **Written out and read back, a project is the same project**, down to
    /// every lane setting and take, and the file names the recordings it
    /// knows by name as well as by id.
    #[test]
    fn a_project_file_round_trips() {
        let recordings = recordings();
        let file = ProjectFile::of("Second set", &sample(), &recordings);
        let json = file.to_json().expect("encodes");

        assert!(json.lines().count() > 1, "{json}");
        assert!(json.contains("\"livemix-project\""), "{json}");
        assert!(json.contains("\"Vocal take\""), "{json}");

        crate::testing::assert_export_json(&json);
        assert!(json.contains("\"text-color\""), "{json}");
        assert!(json.contains("\"playback-insertion\""), "{json}");
        assert!(json.contains("\"fade-in\""), "{json}");
        assert!(json.contains("\"muted\": false"), "{json}");
        assert!(json.contains("\"offset\": 0"), "{json}");
        let read = ProjectFile::from_json(&json).expect("reads");
        assert_eq!(read, file);

        let again = ProjectFile::of("Second set", &read.stored_tracks(), &recordings);
        assert_eq!(again, file);
    }

    #[test]
    fn an_empty_project_omits_its_name_and_lanes_and_reads_back() {
        let file = ProjectFile::of("", &[], &HashMap::new());
        let json = file.to_json().unwrap();
        crate::testing::assert_export_json(&json);
        assert!(!json.contains("\"lanes\""));
        assert!(!json.contains("\"name\""));
        assert_eq!(ProjectFile::from_json(&json).unwrap(), file);
    }

    /// **A project read in gets identifiers of its own**, so it never lands on
    /// a lane or take of the project it was exported from.
    #[test]
    fn a_read_project_mints_new_identifiers() {
        let file = ProjectFile::of("Set", &sample(), &HashMap::new());
        let tracks = file.stored_tracks();

        assert_eq!(tracks.len(), 2);
        assert!(
            tracks
                .iter()
                .all(|t| t.id != TrackId::new(1) && t.id != TrackId::new(2))
        );
        assert_eq!(tracks.iter().map(|t| t.order).collect::<Vec<_>>(), [0, 1]);
        assert!(
            tracks[0]
                .snippets
                .iter()
                .all(|s| s.id != SnippetId::new(10) && s.id != SnippetId::new(11))
        );
    }

    /// **A file from a newer build is refused as newer**, and anything that is
    /// not a project file as malformed.
    #[test]
    fn unreadable_files_are_refused() {
        let file = ProjectFile::of("Set", &sample(), &HashMap::new());

        let with_version = |version| {
            let mut file = file.clone();
            file.version = version;
            file.to_json().expect("encodes")
        };

        let newer = with_version(2);
        assert_eq!(
            ProjectFile::from_json(&newer),
            Err(api::ProjectImportRefusal::Newer)
        );

        let newer_shape = r#"{"format":"livemix-project","version":9,"lanes":"elsewhere"}"#;
        assert_eq!(
            ProjectFile::from_json(newer_shape),
            Err(api::ProjectImportRefusal::Newer)
        );

        for malformed in [
            "",
            "not json",
            "{}",
            r#"{"format":"something-else","version":1,"name":"x","lanes":[]}"#,
            &with_version(0),
        ] {
            assert_eq!(
                ProjectFile::from_json(malformed),
                Err(api::ProjectImportRefusal::Malformed),
                "{malformed}"
            );
        }
    }
}
