//! Where recorded audio is kept.
//!
//! Defined here rather than in the web crate for the reason [`GraphConfig`] and
//! [`ServerConfig`] are: the server is what acts on it. A browser can set the
//! directory, but it is the server that writes takes into it and reads them back,
//! and on a mixer reached from another machine the two are not even looking at
//! the same filesystem.
//!
//! [`GraphConfig`]: crate::GraphConfig
//! [`ServerConfig`]: crate::ServerConfig

use std::path::PathBuf;

use musli::{Decode, Encode};

use crate::{ConfigField, ConfigKey, ConfigScope, Global, Value, is_default};

/// Bumped only if the shape changes incompatibly. An unrecognized version falls
/// back to the default, which for this setting means the data directory livemix
/// picks for itself — never a guessed path, since a guess would be a mixer
/// quietly recording somewhere nobody named.
const VERSION: u32 = 1;

/// JSON envelope for [`TracksConfig`].
///
/// Kebab-case like every other key livemix stores, spelled on the envelope
/// rather than field by field so that the first multi-word field added here is
/// not a decision.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct Stored {
    version: u32,
    /// Absent is livemix having no opinion, which means the data directory it
    /// works out for itself. Left out when it is absent for the reason every
    /// other stored envelope leaves a default out: what is in the row is then
    /// what somebody actually set.
    ///
    /// **Text rather than a `PathBuf`**, because this envelope is read in a
    /// browser as well as on the server: musli has no path encoding for
    /// `wasm32-unknown-unknown`, which is neither Unix nor Windows, and what
    /// belongs in JSON is the name as it was typed anyway. A path that is not
    /// valid UTF-8 is one nobody can type into the field that sets it.
    #[musli(default, skip_encoding_if = is_default)]
    directory: Option<String>,
    /// What a zoom holds still. Left out when it is livemix's own answer, like
    /// every other default here.
    #[musli(default, skip_encoding_if = is_default)]
    zoom_focus: ZoomFocus,
    /// Whether stopping puts the playhead back where the pass began.
    #[musli(default, skip_encoding_if = is_default)]
    return_on_stop: bool,
    /// Whether a drag lands on things.
    #[musli(default, skip_encoding_if = is_default)]
    snap: bool,
    /// How far apart the grid lines are, in seconds. Absent is livemix's own
    /// answer, which is [`TracksConfig::DEFAULT_GRID`].
    #[musli(default, skip_encoding_if = is_default)]
    grid: Option<f64>,
    /// How wide a lane's head is. Absent is livemix's own answer, and adding it
    /// costs no version bump for the reason every optional field here does not:
    /// a payload from before it reads as one nobody has set, which is exactly
    /// what it was.
    #[musli(default, skip_encoding_if = is_default)]
    head_width: Option<u32>,
    /// A tempo and a time signature, where the grid is musical.
    #[musli(default, skip_encoding_if = is_default)]
    tempo: Option<Tempo>,
}

/// A tempo and a time signature, for a grid measured in beats.
///
/// **Bars are what a musical grid is for.** A grid of even seconds says where
/// things are; a grid of beats says where they *belong*, and the line that
/// matters most is the one at the top of each bar — which is why a bar is drawn
/// differently from the beats inside it rather than being left to be counted.
#[derive(Debug, Clone, Copy, PartialEq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub struct Tempo {
    /// Beats per minute.
    pub bpm: f64,
    /// How many beats to the bar: the upper number of the signature.
    pub beats: u32,
    /// Which note gets the beat: the lower number. Four is a crotchet, eight a
    /// quaver.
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
    ///
    /// Bounded because these are divided by: a tempo of zero is a grid line
    /// every no seconds, which is every point on the timeline.
    pub const MIN_BPM: f64 = 20.0;
    pub const MAX_BPM: f64 = 400.0;
    pub const MAX_BEATS: u32 = 32;

    /// How long one beat is, in seconds.
    ///
    /// The unit matters: at 120 in 6/8 the beat is a quaver, which is half what
    /// it is in 6/4 at the same tempo. Taking the lower number as read is how a
    /// grid comes out at twice the spacing somebody asked for.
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
    ///
    /// From one because that is how music is counted: the downbeat of the first
    /// bar is *one one*, not zero zero, and a ruler that said otherwise would be
    /// the one thing on screen disagreeing with the person reading it.
    ///
    /// Rounded to the nearest beat rather than truncated. Every line this labels
    /// is a whole number of beats from the start by construction, and the
    /// arithmetic that put it there is floating point — so a downbeat arriving
    /// as 3.9999 would otherwise be printed as the beat before it.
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
///
/// A zoom has to hold *something* still or the view snaps somewhere else, and
/// there are exactly two things worth holding: where you are listening, and
/// where you are pointing. Which is right depends on what the hand is doing —
/// following a take being recorded, or picking over one already there — so it is
/// a setting rather than a decision.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub enum ZoomFocus {
    /// The playhead. The default: it is where the sound is, it is the one point
    /// on the timeline that means something without the pointer being anywhere,
    /// and it is what a keyboard zoom would have to use anyway.
    #[default]
    Playhead,
    /// Whatever the pointer is over, the way a map zooms.
    Pointer,
}

impl ZoomFocus {
    /// Both of them, for a picker to draw. Exhaustive by construction: a variant
    /// added later is one the settings page draws without anybody remembering
    /// to add it.
    pub const ALL: [ZoomFocus; 2] = [ZoomFocus::Playhead, ZoomFocus::Pointer];
}

/// Where takes are written, and read back from.
///
/// `PartialEq` and not `Eq`, because the grid is a number of seconds and `f64`
/// is not `Eq`. Everything that compares two of these is asking whether a
/// setting actually moved before writing a row, which is exactly what partial
/// equality answers.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TracksConfig {
    /// Where recordings are kept, or `None` to leave it to livemix.
    ///
    /// `None` is not a sentinel for a particular path: what livemix picks for
    /// itself depends on the platform and on the environment it was started in
    /// (`$XDG_DATA_HOME` on a Linux desktop), and resolving it here would mean
    /// this crate — which the browser also compiles — deciding something only
    /// the server can know. The server resolves it and reports where it landed.
    pub directory: Option<PathBuf>,
    /// What a zoom on the timeline holds still.
    pub zoom_focus: ZoomFocus,
    /// Whether a drag lands on things, rather than exactly where it was let go.
    ///
    /// **One switch, and what it turns on is everything worth landing on**: the
    /// playhead, the edges of other takes, and the grid where there is one. It
    /// was a choice between them, which asked the wrong question — the grid is a
    /// setting about the *ruler*, and which of three modes you are in is not
    /// something a hand thinks about mid-drag. What it wants to know is whether
    /// things stick.
    pub snap: bool,
    /// How far apart the grid lines are, in seconds.
    ///
    /// `None` is livemix's own answer rather than any particular number, exactly
    /// as an unset directory is; `Some(0.0)` is **no grid at all**, which is a
    /// choice somebody made rather than an absence. See [`TracksConfig::grid`],
    /// which resolves the first, and [`TracksConfig::has_grid`], which answers
    /// the second.
    pub grid: Option<f64>,
    /// A tempo and a time signature, where the grid is musical rather than
    /// clock time.
    ///
    /// **It overrides the spacing above** rather than sitting beside it: a grid
    /// is one set of lines, and two answers to how far apart they are is a grid
    /// that has to be asked twice. Choosing a spacing gives up the tempo and
    /// choosing a tempo gives up the spacing, which is what the menu does.
    pub tempo: Option<Tempo>,
    /// Whether stopping puts the playhead back where the pass began.
    ///
    /// What every desk and every sequencer calls **return to start position on
    /// stop**, and what it is for is playing the same passage again: without it
    /// each pass ends where the last one left off and you have to find the
    /// beginning again by hand, which is the one gesture rehearsing something
    /// makes you do most.
    ///
    /// Off by default, because the other reading — the playhead stays where you
    /// stopped it — is what makes stopping a way of *finding* a moment, and that
    /// is what somebody editing rather than rehearsing wants.
    pub return_on_stop: bool,
    /// How wide a lane's head is, in pixels, or `None` for the default.
    ///
    /// One number for the whole window rather than one per lane: the heads are a
    /// grid column, and a column of lanes can only be read across if every
    /// fader, arm and name starts at the same place. That is the same reason the
    /// takes are drawn against one ruler.
    ///
    /// A setting rather than interaction state, because how much room a name
    /// needs depends on what the channels are called — and on a desk with long
    /// names it is a decision you make once.
    pub head_width: Option<u32>,
}

impl TracksConfig {
    /// The configuration key these settings are stored under.
    pub const KEY: ConfigKey = ConfigField::Tracks.key();

    /// Where a mixer keeps its recordings is the machine's business, not one
    /// viewer's: every session is looking at the same tape.
    pub const SCOPE: ConfigScope = ConfigScope::Global;

    /// How wide a lane's head is when nothing has said.
    ///
    /// Room for the name, the line under it saying what it records, and a row of
    /// four buttons beside the playback trim — which is what a head holds, and
    /// what the narrower default used to clip.
    pub const HEAD_WIDTH: u32 = 256;

    /// The narrowest and widest it may be dragged.
    ///
    /// The lower bound is what the button row needs before it starts squeezing
    /// its blocks below a comfortable target; the upper is where a head stops
    /// being a label for the timeline and starts being most of the window.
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
    ///
    /// Named here rather than at the one place that resolves it so that the two
    /// halves of the setting — what was chosen, and what is used when nothing
    /// was — are written down together.
    pub const DEFAULT_DIRECTORY: &str = "tracks";

    /// How far apart the grid lines are when nothing has been chosen.
    ///
    /// A second, which is the one division of a timeline that means the same
    /// thing whatever is being recorded — livemix has no tempo, so anything
    /// finer would be a grid measuring nothing in particular.
    pub const DEFAULT_GRID: f64 = 1.0;

    /// The grid resolutions offered outright, in seconds.
    ///
    /// A run of stops because a grid is a thing you land *on*, so the values
    /// worth reaching for are few and picking between them should not mean
    /// aiming. It is not the whole of what can be set, though — anything else in
    /// seconds is typed beside them ([`Self::MIN_GRID`]). A list of stops with
    /// no way past it is a setting that is only usable for the material somebody
    /// happened to think of: 0.75 is a perfectly ordinary interval and was
    /// unreachable.
    pub const GRIDS: [f64; 7] = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0];

    /// The narrowest and widest a grid may be, in seconds.
    ///
    /// Ten milliseconds is finer than the ruler draws a distinguishable line at
    /// any zoom this window offers, and an hour is longer than the timeline
    /// shows at the widest; outside those two a grid stops being something to
    /// land on and becomes either a wash or a single line.
    ///
    /// Applied where the grid is *read* rather than only where it is typed, so
    /// that a payload edited by hand on the raw settings page is held to the
    /// same bounds as a number typed into the menu.
    pub const MIN_GRID: f64 = 0.01;
    pub const MAX_GRID: f64 = 3600.0;

    /// How far apart the grid lines actually are.
    ///
    /// Resolved here so that "nothing chosen" and "one second" are one answer
    /// rather than a question every reader has to remember to ask. Ask
    /// [`TracksConfig::has_grid`] whether there is one at all: this answers what
    /// it would be, which for a mixer with the grid turned off is still the
    /// number it would come back to.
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
    ///
    /// `None` for a grid of clock time, which has no bars: every line is the
    /// same kind of line, and marking one of them out would be inventing a
    /// downbeat nobody played.
    #[inline]
    pub fn bar(&self) -> Option<u32> {
        self.tempo.as_ref().map(Tempo::beats)
    }

    /// Whether there is a grid at all.
    ///
    /// **Zero is a choice, not an absence.** `None` is "nobody has said", which
    /// resolves to livemix's own answer; `Some(0.0)` is somebody having said
    /// *no grid*, and a timeline with no lines on it is a perfectly ordinary way
    /// to work — you land on the playhead and on other takes instead.
    pub fn has_grid(&self) -> bool {
        self.tempo.is_some() || !matches!(self.grid, Some(grid) if grid <= 0.0 || grid.is_nan())
    }

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(value: &Value<Global>) -> Option<Self> {
        let stored: Stored = crate::value_to(value)?;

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

    pub fn encode(&self) -> Option<Value<Global>> {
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
    fn stored(json: &str) -> crate::Value<crate::Global> {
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
    ///
    /// This is also what says `zoom_focus` did not need a version bump when it
    /// was added: a payload from before it existed reads as the default, which
    /// is livemix's own behaviour, exactly as `solo`'s later fields do.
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
    ///
    /// The bounds are checked where the grid is *read* rather than only where it
    /// is typed, because there are two ways in: the menu, which can be held to a
    /// range by the field itself, and the raw settings page, which is the whole
    /// payload as text and cannot be. A grid of a microsecond is a ruler drawn
    /// as a solid wash across a window, at whatever the cost of drawing a line
    /// per pixel of it turns out to be.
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
