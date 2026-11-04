//! Where recorded audio is kept.

use std::path::PathBuf;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Value, ValueExt};

/// Bumped only if the shape changes incompatibly. An unrecognized version falls
/// back to the default, which for this setting means the data directory livemix
/// picks for itself — never a guessed path, since a guess would be a mixer
/// quietly recording somewhere nobody named.
const VERSION: u32 = 1;

/// JSON envelope for [`TracksConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    #[musli(skip_default)]
    directory: Option<String>,
    #[musli(skip_default)]
    peaks_directory: Option<String>,
    #[musli(skip_default)]
    zoom_focus: ZoomFocus,
    #[musli(skip_default)]
    return_on_stop: bool,
    #[musli(skip_default)]
    snap: bool,
    #[musli(skip_default)]
    grid: Option<f64>,
    #[musli(skip_default)]
    head_width: Option<u32>,
    #[musli(skip_default)]
    editor_split: Option<f64>,
    #[musli(skip_default)]
    tempo: Option<Tempo>,
    #[musli(skip_default)]
    quantize_note: Option<NoteValue>,
    #[musli(skip_default)]
    quantize_grid: Option<f64>,
    #[musli(skip_default)]
    take_format: TakeFormat,
}

/// A tempo and a time signature, for a grid measured in beats.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Tempo {
    pub bpm: f64,
    pub beats: u32,
    pub unit: u32,
}

impl Default for Tempo {
    /// Four four at a hundred and twenty, which is what a metronome does when
    /// nobody has said otherwise.
    #[inline]
    fn default() -> Self {
        Self {
            bpm: 120.0,
            beats: 4,
            unit: 4,
        }
    }
}

impl Tempo {
    /// The slowest and fastest worth offering, and the widest bar.
    pub const MIN_BPM: f64 = 20.0;
    pub const MAX_BPM: f64 = 400.0;
    pub const MAX_BEATS: u32 = 32;

    /// The smallest note the lower half of a time signature may name.
    pub const MAX_UNIT: u32 = 32;

    /// Which note gets the beat, bounded.
    #[inline]
    pub fn unit(&self) -> u32 {
        self.unit.clamp(1, Self::MAX_UNIT)
    }

    /// How long a whole note lasts, in seconds.
    ///
    /// The tempo counts quarter notes - [`Tempo::beat`] is what converts one
    /// into whichever note the time signature puts on the bottom - so a whole
    /// note is four of them whatever the time signature says.
    pub fn whole(&self) -> f64 {
        240.0 / self.bpm.clamp(Self::MIN_BPM, Self::MAX_BPM)
    }

    /// How long one beat is, in seconds, which is one of whichever note the
    /// time signature puts on the bottom. Held to the same bounds
    /// [`Tempo::unit`] holds, so that the beat is exactly the note value the
    /// signature names and quantize following the grid lands where the grid is
    /// drawn.
    pub fn beat(&self) -> f64 {
        self.whole() / f64::from(self.unit())
    }

    /// How many beats to the bar, bounded.
    #[inline]
    pub fn beats(&self) -> u32 {
        self.beats.clamp(1, Self::MAX_BEATS)
    }

    /// Which bar and beat a moment falls on, **counted from one**.
    pub fn at(&self, seconds: f64) -> (u64, u64) {
        let beat = self.beat();

        if beat <= 0.0 || beat.is_nan() || !seconds.is_finite() {
            return (1, 1);
        }

        let beats = (seconds / beat).round().max(0.0) as u64;
        let per = u64::from(self.beats());

        (beats / per + 1, beats % per + 1)
    }

    /// A moment as a musician would write it: the bar, then the beat in it.
    pub fn label(&self, seconds: f64) -> String {
        let (bar, beat) = self.at(seconds);
        format!("{bar}.{beat}")
    }
}

/// **A note value**, which is what a musician quantizes to: how many of it fill
/// a whole note, and whether it is a triplet.
///
/// A triplet is two thirds of the straight note it is named after, which is the
/// whole of what the flag means: three eighth-note triplets occupy one quarter
/// note, where three straight eighths would occupy one and a half.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct NoteValue {
    /// How many of this note fill a whole note: 1 is a whole note, 4 a quarter,
    /// 16 a sixteenth.
    pub division: u32,
    pub triplet: bool,
}

impl Default for NoteValue {
    /// A straight quarter note, which is the beat of the time signature a
    /// tempo starts in.
    #[inline]
    fn default() -> Self {
        Self {
            division: 4,
            triplet: false,
        }
    }
}

impl NoteValue {
    /// The note values offered outright, from a whole note down to a
    /// sixty-fourth. Each is offered straight and as a triplet, which is the
    /// flag beside them rather than a second list.
    pub const DIVISIONS: [u32; 7] = [1, 2, 4, 8, 16, 32, 64];

    /// The coarsest and finest a division may be. A time signature may put a
    /// note on the bottom that is not one of the stops, and that note is a
    /// value quantize can be asked for.
    pub const MIN_DIVISION: u32 = 1;
    pub const MAX_DIVISION: u32 = 64;

    /// A straight note value.
    #[inline]
    pub const fn straight(division: u32) -> Self {
        Self {
            division,
            triplet: false,
        }
    }

    /// The same value, held to the divisions a grid has a word for.
    #[inline]
    pub fn bounded(self) -> Self {
        Self {
            division: self.division.clamp(Self::MIN_DIVISION, Self::MAX_DIVISION),
            ..self
        }
    }

    /// How long this note lasts at `tempo`, in seconds.
    ///
    /// Left exact rather than held to the grid's own bounds: a note value is a
    /// fraction of a beat by definition, and a sixty-fourth-note triplet at the
    /// fastest tempo on offer is shorter than the narrowest grid livemix draws.
    /// Rounding it would quantize to something nobody asked for.
    pub fn seconds(&self, tempo: &Tempo) -> f64 {
        let straight = tempo.whole() / f64::from(self.bounded().division);

        match self.triplet {
            true => straight * 2.0 / 3.0,
            false => straight,
        }
    }
}

/// What a zoom on the tracks timeline keeps where it is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ZoomFocus {
    #[default]
    Playhead,
    Pointer,
}

impl ZoomFocus {
    /// Both of them, for a picker to draw. Exhaustive by construction: a variant
    /// added later is one the settings page draws without anybody remembering
    /// to add it.
    pub const ALL: [ZoomFocus; 2] = [ZoomFocus::Playhead, ZoomFocus::Pointer];
}

/// **How a new audio take is kept.** Absent means WAV, which is what every
/// desk did before there was a choice.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum TakeFormat {
    #[default]
    Wav,
    /// Recorded as a WAV, then compressed to FLAC once it has stopped.
    FlacAfterStop,
    /// Recorded straight to FLAC, clipping anything past full scale.
    FlacRecorded,
}

impl TakeFormat {
    /// Every one of them, for a picker to draw.
    pub const ALL: [TakeFormat; 3] = [
        TakeFormat::Wav,
        TakeFormat::FlacAfterStop,
        TakeFormat::FlacRecorded,
    ];
}

/// Where takes are written, and read back from.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TracksConfig {
    pub directory: Option<PathBuf>,
    /// Where waveform summaries are kept. They are a cache rebuilt from the
    /// audio, so a change applies at once and leaves the old folder as it is.
    pub peaks_directory: Option<PathBuf>,
    pub zoom_focus: ZoomFocus,
    pub snap: bool,
    pub grid: Option<f64>,
    pub tempo: Option<Tempo>,
    /// What quantize aligns to, which is asked twice because the grid is: a
    /// note value while the grid is tempo-based, an interval in seconds while
    /// it is clock time. Either unset follows the grid, which is what quantize
    /// did before there was anything else to say.
    pub quantize_note: Option<NoteValue>,
    pub quantize_grid: Option<f64>,
    pub return_on_stop: bool,
    pub head_width: Option<u32>,
    pub editor_split: Option<f64>,
    pub take_format: TakeFormat,
}

impl TracksConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Tracks.key();

    /// Where a mixer keeps its recordings is the machine's business, not one
    /// viewer's: every session is looking at the same tape.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// How wide a lane's head is when nothing has said.
    pub const HEAD_WIDTH: u32 = 256;

    /// The narrowest and widest it may be dragged.
    pub const MIN_HEAD_WIDTH: u32 = 160;
    pub const MAX_HEAD_WIDTH: u32 = 480;

    pub const MIN_EDITOR_SPLIT: f64 = 0.2;
    pub const MAX_EDITOR_SPLIT: f64 = 0.8;

    /// How much of the box the take list keeps before the seam is dragged.
    ///
    /// Not half. The pane below spends 71.6px of its share on its bar, its
    /// ruler and its border, and the velocity strip then takes 30% of what is
    /// left -- so the roll keeps 70% of a remainder rather than a remainder
    /// outright, and a key row is a flat percentage of that. An even split
    /// draws 7.74px rows in a 688px-tall window, and the keyboard withholds a
    /// key's name below 8px; 0.47 draws 8.47px rows there.
    ///
    /// The strip is a share only while the roll box is under 160px, which is
    /// where a window this size puts it. Give the pane more height and the
    /// strip stops growing at 48px, after which the roll does keep every pixel
    /// the seam hands it.
    pub const EDITOR_SPLIT: f64 = 0.47;

    /// Keep both halves reachable, even when raw settings supplied the value.
    pub fn editor_split(&self) -> f64 {
        self.editor_split
            .filter(|at| at.is_finite())
            .unwrap_or(Self::EDITOR_SPLIT)
            .clamp(Self::MIN_EDITOR_SPLIT, Self::MAX_EDITOR_SPLIT)
    }

    /// How wide a head is, resolved.
    #[inline]
    pub fn head_width(&self) -> u32 {
        self.head_width
            .unwrap_or(Self::HEAD_WIDTH)
            .clamp(Self::MIN_HEAD_WIDTH, Self::MAX_HEAD_WIDTH)
    }

    /// The directory name livemix appends to whatever data directory the
    /// platform hands it, when nothing has been set.
    pub const DEFAULT_DIRECTORY: &str = "tracks";

    /// How far apart the grid lines are when nothing has been chosen.
    pub const DEFAULT_GRID: f64 = 1.0;

    /// The grid resolutions offered outright, in seconds.
    pub const GRIDS: [f64; 7] = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0];

    /// The narrowest and widest a grid may be, in seconds.
    pub const MIN_GRID: f64 = 0.01;
    pub const MAX_GRID: f64 = 3600.0;

    /// How far apart the grid lines actually are.
    pub fn grid(&self) -> f64 {
        if let Some(tempo) = &self.tempo {
            return tempo.beat();
        }

        match self.grid {
            Some(grid) if grid > 0.0 && grid.is_finite() => {
                grid.clamp(Self::MIN_GRID, Self::MAX_GRID)
            }
            _ => Self::DEFAULT_GRID,
        }
    }

    /// How many grid lines make a bar, where the grid is musical.
    #[inline]
    pub fn bar(&self) -> Option<u32> {
        self.tempo.as_ref().map(Tempo::beats)
    }

    /// Whether there is a grid at all.
    pub fn has_grid(&self) -> bool {
        self.tempo.is_some() || !matches!(self.grid, Some(grid) if grid <= 0.0 || grid.is_nan())
    }

    /// Whether the grid is counted in beats rather than in clock time, which is
    /// what decides which of the two quantize intervals is the one in force.
    #[inline]
    pub fn is_musical(&self) -> bool {
        self.tempo.is_some()
    }

    /// **The note value quantize aligns to**, where the grid is tempo-based.
    ///
    /// Nothing chosen is the note the time signature puts on the bottom, so a
    /// quantize nobody has configured lands on the beat - which is where it
    /// landed before the value could be chosen at all.
    pub fn note_value(&self) -> NoteValue {
        match self.quantize_note {
            Some(note) => note.bounded(),
            None => NoteValue::straight(self.tempo.map_or(4, |tempo| tempo.unit())),
        }
    }

    /// **The interval quantize aligns to**, where the grid is clock time.
    /// Nothing chosen follows the grid's own spacing.
    ///
    /// Deliberately the *clock* grid rather than [`TracksConfig::grid`], which
    /// answers with the beat once there is a tempo. This is the answer the
    /// greyed control reads under a tempo, and a control saying the beat in
    /// milliseconds would be reading out the other mode's answer.
    pub fn quantize_spacing(&self) -> f64 {
        let usable = |grid: &f64| *grid > 0.0 && grid.is_finite();

        self.quantize_grid
            .filter(usable)
            .or(self.grid.filter(usable))
            .unwrap_or(Self::DEFAULT_GRID)
            .clamp(Self::MIN_GRID, Self::MAX_GRID)
    }

    /// **How far apart the lines quantize puts a note on actually are**, which
    /// is not [`TracksConfig::grid`]: the grid is what the eye reads a take
    /// against, and quantize may be asked for something finer than the lines
    /// that are drawn.
    pub fn quantize(&self) -> f64 {
        match &self.tempo {
            Some(tempo) => self.note_value().seconds(tempo),
            None => self.quantize_spacing(),
        }
    }

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            directory: stored.directory.map(PathBuf::from),
            peaks_directory: stored.peaks_directory.map(PathBuf::from),
            zoom_focus: stored.zoom_focus,
            return_on_stop: stored.return_on_stop,
            snap: stored.snap,
            grid: stored.grid,
            head_width: stored.head_width,
            editor_split: stored.editor_split,
            tempo: stored.tempo,
            quantize_note: stored.quantize_note,
            quantize_grid: stored.quantize_grid,
            take_format: stored.take_format,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            directory: self
                .directory
                .as_deref()
                .map(|path| path.to_string_lossy().into_owned()),
            peaks_directory: self
                .peaks_directory
                .as_deref()
                .map(|path| path.to_string_lossy().into_owned()),
            zoom_focus: self.zoom_focus,
            return_on_stop: self.return_on_stop,
            snap: self.snap,
            grid: self.grid,
            head_width: self.head_width,
            editor_split: self.editor_split,
            tempo: self.tempo,
            quantize_note: self.quantize_note,
            quantize_grid: self.quantize_grid,
            take_format: self.take_format,
        })
    }
}

#[cfg(test)]
mod tests {
    /// A stored payload, as the column holds it. Written out as JSON in these
    /// tests because that is what an older livemix left behind and what this has
    /// to go on reading — a `Stored` built in Rust would only ever test this
    /// build against itself.
    fn stored(json: &str) -> crate::Value {
        crate::value_from_json(json).expect("a payload is JSON")
    }

    /// The other way round: what a setting actually leaves in the column.
    fn json(config: &TracksConfig) -> String {
        use crate::ValueExt;
        config.encode().and_then(|v| v.to_json()).expect("encodes")
    }

    use std::path::PathBuf;

    use super::{NoteValue, TakeFormat, Tempo, TracksConfig, VERSION, ZoomFocus};

    /// **Bars and beats are counted from one**, which is how music is counted:
    /// the downbeat of the first bar is *one one*, and a ruler saying otherwise
    /// would be the one thing on screen disagreeing with the person reading it.
    #[test]
    fn a_moment_is_read_as_a_bar_and_a_beat() {
        let tempo = Tempo {
            bpm: 120.0,
            beats: 4,
            unit: 4,
        };

        assert_eq!(tempo.beat(), 0.5);
        assert_eq!(tempo.at(0.0), (1, 1), "the start is one one, never zero");
        assert_eq!(tempo.at(0.5), (1, 2));
        assert_eq!(tempo.at(1.5), (1, 4));
        assert_eq!(tempo.at(2.0), (2, 1), "and the next bar begins");
        assert_eq!(tempo.at(9.0), (5, 3));
        assert_eq!(tempo.label(9.0), "5.3");

        let eight = Tempo {
            bpm: 120.0,
            beats: 6,
            unit: 8,
        };

        assert_eq!(eight.beat(), 0.25);
        assert_eq!(eight.at(1.5), (2, 1), "six quavers to the bar");

        assert_eq!(tempo.at(2.0 - 1e-9), (2, 1));

        assert_eq!(tempo.at(f64::NAN), (1, 1));
        assert_eq!(tempo.at(-5.0), (1, 1));
    }

    #[test]
    fn a_chosen_directory_survives_the_round_trip() {
        let config = TracksConfig {
            directory: Some(PathBuf::from("/srv/takes")),
            peaks_directory: Some(PathBuf::from("/srv/peaks")),
            zoom_focus: ZoomFocus::Pointer,
            return_on_stop: true,
            snap: true,
            grid: Some(0.25),
            head_width: Some(320),
            editor_split: Some(0.35),
            tempo: Some(Tempo {
                bpm: 96.0,
                beats: 6,
                unit: 8,
            }),
            quantize_note: Some(NoteValue {
                division: 16,
                triplet: true,
            }),
            quantize_grid: Some(0.125),
            take_format: TakeFormat::FlacAfterStop,
        };

        let payload = config.encode().unwrap();
        assert_eq!(TracksConfig::decode(&payload), Some(config));
    }

    /// An unreadable payload has to leave livemix picking the directory rather
    /// than recording into whatever half a decode produced.
    #[test]
    fn an_unreadable_setting_leaves_it_to_livemix() {
        let ahead = format!(r#"{{"version":{}}}"#, VERSION + 1);
        assert_eq!(TracksConfig::decode(&stored(&ahead)), None);
        assert_eq!(TracksConfig::decode(&stored("null")), None);
        assert_eq!(TracksConfig::default().directory, None);
    }

    /// The row seeded into a fresh database is a version and nothing else, which
    /// has to read back as no opinion.
    #[test]
    fn a_row_with_nothing_chosen_reads_as_no_opinion() {
        let payload = format!(r#"{{"version":{VERSION}}}"#);

        assert_eq!(
            TracksConfig::decode(&stored(&payload)),
            Some(TracksConfig {
                directory: None,
                peaks_directory: None,
                zoom_focus: ZoomFocus::Playhead,
                return_on_stop: false,
                snap: false,
                grid: None,
                head_width: None,
                editor_split: None,
                tempo: None,
                quantize_note: None,
                quantize_grid: None,
                take_format: TakeFormat::Wav,
            })
        );
    }

    /// **WAV is written down as nothing**, and a chosen format by its name.
    #[test]
    fn the_take_format_is_stored_by_name_and_wav_not_at_all() {
        let payload = json(&TracksConfig::default());
        assert!(!payload.contains("take-format"), "{payload}");

        let config = TracksConfig {
            take_format: TakeFormat::FlacAfterStop,
            ..TracksConfig::default()
        };
        let payload = json(&config);
        assert!(
            payload.contains(r#""take-format":"flac-after-stop""#),
            "{payload}"
        );
        assert_eq!(TracksConfig::decode(&stored(&payload)), Some(config));

        let config = TracksConfig {
            take_format: TakeFormat::FlacRecorded,
            ..TracksConfig::default()
        };
        let payload = json(&config);
        assert!(
            payload.contains(r#""take-format":"flac-recorded""#),
            "{payload}"
        );
        assert_eq!(TracksConfig::decode(&stored(&payload)), Some(config));
    }

    /// The default is written out as nothing at all, so a row says what somebody
    /// chose rather than restating what livemix does anyway.
    #[test]
    fn the_default_focus_is_not_written_down() {
        let payload = json(&TracksConfig::default());
        assert!(!payload.contains("zoom-focus"), "{payload}");

        let payload = json(&TracksConfig {
            zoom_focus: ZoomFocus::Pointer,
            ..TracksConfig::default()
        });

        assert!(payload.contains(r#""zoom-focus":"pointer""#), "{payload}");
    }

    #[test]
    fn the_editor_split_is_stored_and_keeps_both_halves_reachable() {
        let config = TracksConfig {
            editor_split: Some(0.35),
            ..TracksConfig::default()
        };
        let saved = json(&config);
        assert!(saved.contains("editor-split"));
        assert_eq!(
            TracksConfig::decode(&stored(&saved))
                .unwrap()
                .editor_split(),
            0.35
        );
        assert_eq!(
            TracksConfig::default().editor_split(),
            TracksConfig::EDITOR_SPLIT
        );
        for (at, expected) in [
            (f64::NAN, TracksConfig::EDITOR_SPLIT),
            (f64::INFINITY, TracksConfig::EDITOR_SPLIT),
            (-1.0, 0.2),
            (2.0, 0.8),
        ] {
            assert_eq!(
                TracksConfig {
                    editor_split: Some(at),
                    ..TracksConfig::default()
                }
                .editor_split(),
                expected
            );
        }
    }

    /// A grid is any interval in seconds, not only one of the stops offered, and
    /// what is read back is held to bounds whichever way it was set.
    #[test]
    fn a_grid_is_any_interval_within_bounds() {
        let of = |grid| {
            TracksConfig {
                grid: Some(grid),
                ..TracksConfig::default()
            }
            .grid()
        };

        assert_eq!(of(0.75), 0.75);

        assert_eq!(of(1e-9), TracksConfig::MIN_GRID);
        assert_eq!(of(1e9), TracksConfig::MAX_GRID);

        assert!(
            !TracksConfig {
                grid: Some(0.0),
                ..TracksConfig::default()
            }
            .has_grid()
        );

        assert_eq!(of(0.0), TracksConfig::DEFAULT_GRID);
        assert_eq!(of(f64::NAN), TracksConfig::DEFAULT_GRID);

        assert_eq!(
            TracksConfig {
                grid: Some(0.75),
                tempo: Some(Tempo {
                    bpm: 120.0,
                    beats: 4,
                    unit: 4,
                }),
                ..TracksConfig::default()
            }
            .grid(),
            0.5
        );
    }

    /// **A note value is a fraction of a whole note**, and the tempo counts
    /// quarter notes whatever the time signature says: six eight and four four
    /// at the same tempo hold a quarter note for the same length of time.
    #[test]
    fn a_note_value_is_a_fraction_of_a_whole_note() {
        let four = Tempo {
            bpm: 120.0,
            beats: 4,
            unit: 4,
        };

        assert_eq!(four.whole(), 2.0);

        assert_eq!(NoteValue::straight(1).seconds(&four), 2.0, "a whole note");
        assert_eq!(NoteValue::straight(2).seconds(&four), 1.0, "a half note");
        assert_eq!(NoteValue::straight(4).seconds(&four), 0.5, "a quarter");
        assert_eq!(NoteValue::straight(8).seconds(&four), 0.25, "an eighth");
        assert_eq!(NoteValue::straight(16).seconds(&four), 0.125);
        assert_eq!(NoteValue::straight(64).seconds(&four), 0.03125);

        let eight = Tempo {
            bpm: 120.0,
            beats: 6,
            unit: 8,
        };

        assert_eq!(
            NoteValue::straight(4).seconds(&eight),
            0.5,
            "the bottom of the time signature does not change what a quarter is"
        );

        // A hundred and twenty is twice sixty, and every value halves with it.
        let slow = Tempo { bpm: 60.0, ..four };

        assert_eq!(NoteValue::straight(4).seconds(&slow), 1.0);

        // Out of range at both ends, held to the tempo's own bounds.
        for (bpm, quarter) in [
            (1.0, 60.0 / Tempo::MIN_BPM),
            (10_000.0, 60.0 / Tempo::MAX_BPM),
        ] {
            assert_eq!(
                NoteValue::straight(4).seconds(&Tempo { bpm, ..four }),
                quarter
            );
        }

        // A division out of range is held rather than dividing by nothing.
        assert_eq!(NoteValue::straight(0).seconds(&four), 2.0);
        assert_eq!(NoteValue::straight(1_000).seconds(&four), 2.0 / 64.0);
    }

    /// **Three triplets of a value occupy two of it**, which is the whole of
    /// what the flag means: three eighth-note triplets fill one quarter note.
    #[test]
    fn three_triplets_fill_the_space_of_two_straight_notes() {
        let tempo = Tempo::default();

        for division in NoteValue::DIVISIONS {
            let straight = NoteValue::straight(division).seconds(&tempo);

            let triplet = NoteValue {
                division,
                triplet: true,
            }
            .seconds(&tempo);

            assert!(
                (triplet * 3.0 - straight * 2.0).abs() < 1e-12,
                "three 1/{division} triplets do not fill two 1/{division} notes"
            );
        }

        let eighth = NoteValue {
            division: 8,
            triplet: true,
        };

        assert!(
            (eighth.seconds(&tempo) * 3.0 - NoteValue::straight(4).seconds(&tempo)).abs() < 1e-12,
            "three eighth-note triplets do not fill a quarter-note beat"
        );
    }

    /// **Quantize has an interval of its own, and follows the grid until it is
    /// given one.** Nothing chosen has to land where quantize landed before the
    /// interval could be chosen at all: on the grid's own spacing under a clock
    /// grid, and on the beat under a musical one.
    #[test]
    fn quantize_follows_the_grid_until_it_is_told_otherwise() {
        let clock = TracksConfig {
            grid: Some(0.25),
            ..TracksConfig::default()
        };

        assert_eq!(clock.quantize(), 0.25);
        assert!(!clock.is_musical());

        let chosen = TracksConfig {
            quantize_grid: Some(0.05),
            ..clock.clone()
        };

        assert_eq!(chosen.quantize(), 0.05, "a quantize interval of its own");
        assert_eq!(chosen.grid(), 0.25, "and the grid is left where it was");

        // Out of range at either end, and nonsense, fall back to the grid.
        for grid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                TracksConfig {
                    quantize_grid: Some(grid),
                    ..clock.clone()
                }
                .quantize(),
                0.25
            );
        }

        assert_eq!(
            TracksConfig {
                quantize_grid: Some(1e9),
                ..clock.clone()
            }
            .quantize(),
            TracksConfig::MAX_GRID
        );

        let musical = TracksConfig {
            tempo: Some(Tempo {
                bpm: 120.0,
                beats: 6,
                unit: 8,
            }),
            ..clock.clone()
        };

        assert!(musical.is_musical());
        assert_eq!(musical.note_value(), NoteValue::straight(8));
        assert_eq!(
            musical.quantize_spacing(),
            0.25,
            "the clock-time answer stays the clock grid rather than the beat,              so the control that is greyed under a tempo reads its own mode"
        );
        assert_eq!(musical.quantize(), musical.grid(), "the beat, as before");
        assert_eq!(musical.quantize(), 0.25);

        // A note value is asked for under a musical grid, and the clock-time
        // interval is left alone for the grid it belongs to.
        let sixteenths = TracksConfig {
            quantize_note: Some(NoteValue {
                division: 16,
                triplet: true,
            }),
            quantize_grid: Some(0.05),
            ..musical.clone()
        };

        assert!((sixteenths.quantize() - 0.125 * 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(sixteenths.grid(), 0.25, "the drawn lines are still beats");

        // And the note value is ignored while the grid is clock time.
        assert_eq!(
            TracksConfig {
                quantize_note: Some(NoteValue {
                    division: 32,
                    triplet: true,
                }),
                ..clock.clone()
            }
            .quantize(),
            0.25
        );
    }
}
