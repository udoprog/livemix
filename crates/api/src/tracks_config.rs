//! Where recorded audio is kept.

use std::path::PathBuf;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Value, ValueExt, is_default};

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
    #[musli(default, skip_encoding_if = is_default)]
    directory: Option<String>,
    #[musli(default, skip_encoding_if = is_default)]
    zoom_focus: ZoomFocus,
    #[musli(default, skip_encoding_if = is_default)]
    return_on_stop: bool,
    #[musli(default, skip_encoding_if = is_default)]
    snap: bool,
    #[musli(default, skip_encoding_if = is_default)]
    grid: Option<f64>,
    #[musli(default, skip_encoding_if = is_default)]
    head_width: Option<u32>,
    #[musli(default, skip_encoding_if = is_default)]
    tempo: Option<Tempo>,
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

    /// How long one beat is, in seconds.
    pub fn beat(&self) -> f64 {
        let bpm = self.bpm.clamp(Self::MIN_BPM, Self::MAX_BPM);
        let unit = self.unit.max(1) as f64;

        60.0 / bpm * (4.0 / unit)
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

/// Where takes are written, and read back from.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TracksConfig {
    pub directory: Option<PathBuf>,
    pub zoom_focus: ZoomFocus,
    pub snap: bool,
    pub grid: Option<f64>,
    pub tempo: Option<Tempo>,
    pub return_on_stop: bool,
    pub head_width: Option<u32>,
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
        // A tempo says how far apart the lines are in beats, which is the same
        // question answered in the other unit; see `TracksConfig::tempo`.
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

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value) -> Option<Self> {
        let stored: Stored = value.decode()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            directory: stored.directory.map(PathBuf::from),
            zoom_focus: stored.zoom_focus,
            return_on_stop: stored.return_on_stop,
            snap: stored.snap,
            grid: stored.grid,
            head_width: stored.head_width,
            tempo: stored.tempo,
        })
    }

    pub fn encode(&self) -> Option<Value> {
        crate::value_of(&Stored {
            version: VERSION,
            // A path with no text form is dropped rather than refusing the whole
            // envelope: every other setting in the row is still worth keeping,
            // and a directory nobody can spell is one nobody chose here.
            directory: self
                .directory
                .as_deref()
                .map(|path| path.to_string_lossy().into_owned()),
            zoom_focus: self.zoom_focus,
            return_on_stop: self.return_on_stop,
            snap: self.snap,
            grid: self.grid,
            head_width: self.head_width,
            tempo: self.tempo,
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

    use super::{Tempo, TracksConfig, VERSION, ZoomFocus};

    /// **Bars and beats are counted from one**, which is how music is counted:
    /// the downbeat of the first bar is *one one*, and a ruler saying otherwise
    /// would be the one thing on screen disagreeing with the person reading it.
    #[test]
    fn a_moment_is_read_as_a_bar_and_a_beat() {
        // Four four at 120: half a second to the beat, two seconds to the bar.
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

        // **The unit is honoured.** At the same tempo in 6/8 the beat is a
        // quaver, which is half what it is in 6/4 — taking the lower number as
        // read is how a grid comes out at twice the spacing somebody asked for.
        let eight = Tempo {
            bpm: 120.0,
            beats: 6,
            unit: 8,
        };

        assert_eq!(eight.beat(), 0.25);
        assert_eq!(eight.at(1.5), (2, 1), "six quavers to the bar");

        // Rounded rather than truncated: every line this labels is a whole
        // number of beats from the start, and the arithmetic that put it there
        // is floating point, so a downbeat arriving a hair under would otherwise
        // print as the beat before it.
        assert_eq!(tempo.at(2.0 - 1e-9), (2, 1));

        // Nonsense in, something readable out: a ruler with no numbers on it is
        // worse than one showing the start.
        assert_eq!(tempo.at(f64::NAN), (1, 1));
        assert_eq!(tempo.at(-5.0), (1, 1));
    }

    #[test]
    fn a_chosen_directory_survives_the_round_trip() {
        let config = TracksConfig {
            directory: Some(PathBuf::from("/srv/takes")),
            zoom_focus: ZoomFocus::Pointer,
            return_on_stop: true,
            snap: true,
            grid: Some(0.25),
            head_width: Some(320),
            tempo: Some(Tempo {
                bpm: 96.0,
                beats: 6,
                unit: 8,
            }),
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
                zoom_focus: ZoomFocus::Playhead,
                return_on_stop: false,
                snap: false,
                grid: None,
                head_width: None,
                tempo: None,
            })
        );
    }

    /// The default is written out as nothing at all, so a row says what somebody
    /// chose rather than restating what livemix does anyway.
    #[test]
    fn the_default_focus_is_not_written_down() {
        // Asserted on the JSON rather than on the value, because the whole of
        // what `skip_encoding_if` is for is what the *row* ends up holding.
        let payload = json(&TracksConfig::default());
        assert!(!payload.contains("zoom-focus"), "{payload}");

        let payload = json(&TracksConfig {
            zoom_focus: ZoomFocus::Pointer,
            ..TracksConfig::default()
        });

        assert!(payload.contains(r#""zoom-focus":"pointer""#), "{payload}");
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

        // Not one of `GRIDS`, and kept exactly.
        assert_eq!(of(0.75), 0.75);

        assert_eq!(of(1e-9), TracksConfig::MIN_GRID);
        assert_eq!(of(1e9), TracksConfig::MAX_GRID);

        // Zero is *no grid* rather than the finest one there is, which is what
        // `has_grid` answers; the spacing it would come back to is the default.
        assert!(
            !TracksConfig {
                grid: Some(0.0),
                ..TracksConfig::default()
            }
            .has_grid()
        );

        assert_eq!(of(0.0), TracksConfig::DEFAULT_GRID);
        assert_eq!(of(f64::NAN), TracksConfig::DEFAULT_GRID);

        // A tempo answers the same question in the other unit, so it wins
        // outright; see `TracksConfig::grid`.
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
}
