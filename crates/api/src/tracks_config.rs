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

use serde::{Deserialize, Serialize};

use crate::{ConfigField, ConfigKey, ConfigScope, is_default};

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
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Stored {
    version: u32,
    /// Absent is livemix having no opinion, which means the data directory it
    /// works out for itself. Left out when it is absent for the reason every
    /// other stored envelope leaves a default out: what is in the row is then
    /// what somebody actually set.
    #[serde(default, skip_serializing_if = "is_default")]
    directory: Option<PathBuf>,
    /// What a zoom holds still. Left out when it is livemix's own answer, like
    /// every other default here.
    #[serde(default, skip_serializing_if = "is_default")]
    zoom_focus: ZoomFocus,
    /// Whether stopping puts the playhead back where the pass began.
    #[serde(default, skip_serializing_if = "is_default")]
    return_on_stop: bool,
    /// What a drag lands on.
    #[serde(default, skip_serializing_if = "is_default")]
    snap: Snap,
    /// How far apart the grid lines are, in seconds. Absent is livemix's own
    /// answer, which is [`TracksConfig::DEFAULT_GRID`].
    #[serde(default, skip_serializing_if = "is_default")]
    grid: Option<f64>,
    /// How wide a lane's head is. Absent is livemix's own answer, and adding it
    /// costs no version bump for the reason every optional field here does not:
    /// a payload from before it reads as one nobody has set, which is exactly
    /// what it was.
    #[serde(default, skip_serializing_if = "is_default")]
    head_width: Option<u32>,
}

/// What a take being dragged lands on.
///
/// A timeline with nothing to land on is one where two takes meant to start
/// together never quite do, and a timeline that only lands on a grid is one you
/// cannot put a take exactly where you are listening. So there are two things
/// worth landing on and this says which of them are in force.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Snap {
    /// The grid, and the playhead when a drag comes near it.
    #[default]
    Grid,
    /// The playhead only. For placing a take against something you have just
    /// heard rather than against a division of the clock.
    Playhead,
    /// Nothing: a take lands exactly where it was dropped.
    Off,
}

impl Snap {
    /// Every one of them, for a picker to draw.
    pub const ALL: [Snap; 3] = [Snap::Grid, Snap::Playhead, Snap::Off];

    /// Whether the grid is one of the things a drag lands on.
    #[inline]
    pub fn grid(self) -> bool {
        matches!(self, Snap::Grid)
    }

    /// Whether the playhead is.
    ///
    /// True for the grid as well, because a grid you cannot override by putting
    /// something exactly where you are listening is a grid that gets in the way
    /// of the one placement that is never arbitrary.
    #[inline]
    pub fn playhead(self) -> bool {
        matches!(self, Snap::Grid | Snap::Playhead)
    }
}

/// What a zoom on the tracks timeline keeps where it is.
///
/// A zoom has to hold *something* still or the view snaps somewhere else, and
/// there are exactly two things worth holding: where you are listening, and
/// where you are pointing. Which is right depends on what the hand is doing —
/// following a take being recorded, or picking over one already there — so it is
/// a setting rather than a decision.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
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
    /// What a drag lands on.
    pub snap: Snap,
    /// How far apart the grid lines are, in seconds.
    ///
    /// `None` is livemix's own answer rather than any particular number, exactly
    /// as an unset directory is: see [`TracksConfig::grid`], which resolves it.
    pub grid: Option<f64>,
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

    /// The grid resolutions offered, in seconds.
    ///
    /// A run of stops rather than a free number, for the reason the zoom is a
    /// run of stops: a grid is a thing you land *on*, so the useful values are
    /// few and picking between them should not mean aiming.
    pub const GRIDS: [f64; 7] = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0];

    /// How far apart the grid lines actually are.
    ///
    /// Resolved here so that "nothing chosen" and "one second" are one answer
    /// rather than a question every reader has to remember to ask. A stored
    /// value that is not a positive number is livemix's own as well: a grid of
    /// zero would be every point on the timeline, which is no grid at all said
    /// expensively.
    pub fn grid(&self) -> f64 {
        match self.grid {
            Some(grid) if grid > 0.0 => grid,
            _ => Self::DEFAULT_GRID,
        }
    }

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub fn decode(payload: &str) -> Option<Self> {
        let stored: Stored = serde_json::from_str(payload).ok()?;

        if stored.version != VERSION {
            return None;
        }

        Some(Self {
            directory: stored.directory,
            zoom_focus: stored.zoom_focus,
            return_on_stop: stored.return_on_stop,
            snap: stored.snap,
            grid: stored.grid,
            head_width: stored.head_width,
        })
    }

    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&Stored {
            version: VERSION,
            directory: self.directory.clone(),
            zoom_focus: self.zoom_focus,
            return_on_stop: self.return_on_stop,
            snap: self.snap,
            grid: self.grid,
            head_width: self.head_width,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Snap, TracksConfig, VERSION, ZoomFocus};

    #[test]
    fn a_chosen_directory_survives_the_round_trip() {
        let config = TracksConfig {
            directory: Some(PathBuf::from("/srv/takes")),
            zoom_focus: ZoomFocus::Pointer,
            return_on_stop: true,
            snap: Snap::Off,
            grid: Some(0.25),
            head_width: Some(320),
        };

        let payload = config.encode().unwrap();
        assert_eq!(TracksConfig::decode(&payload), Some(config));
    }

    /// An unreadable payload has to leave livemix picking the directory rather
    /// than recording into whatever half a decode produced.
    #[test]
    fn an_unreadable_setting_leaves_it_to_livemix() {
        let ahead = format!(r#"{{"version":{}}}"#, VERSION + 1);
        assert_eq!(TracksConfig::decode(&ahead), None);
        assert_eq!(TracksConfig::decode("null"), None);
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
            TracksConfig::decode(&payload),
            Some(TracksConfig {
                directory: None,
                zoom_focus: ZoomFocus::Playhead,
                return_on_stop: false,
                snap: Snap::Grid,
                grid: None,
                head_width: None,
            })
        );
    }

    /// The default is written out as nothing at all, so a row says what somebody
    /// chose rather than restating what livemix does anyway.
    #[test]
    fn the_default_focus_is_not_written_down() {
        let payload = TracksConfig::default().encode().unwrap();
        assert!(!payload.contains("zoom-focus"), "{payload}");

        let payload = TracksConfig {
            zoom_focus: ZoomFocus::Pointer,
            ..TracksConfig::default()
        }
        .encode()
        .unwrap();

        assert!(payload.contains(r#""zoom-focus":"pointer""#), "{payload}");
    }
}
