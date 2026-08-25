//! The realtime analyzer (RTA) panel.
//!
//! Combines every channel that has analysis enabled into one coloured bar per
//! frequency band on a shared perceptual-frequency axis, in the style of an
//! X32's on-screen RTA. Hovering a band reveals its frequency range and the
//! level, in dB, of every enabled analyzer.
//!
//! Ports contribute one trace each; a bus contributes one trace per enabled link
//! (that is what the audio engine publishes). A stereo source is analyzed a
//! channel at a time, so its level readout has one entry per side, labelled `L`
//! and `R` the way the mixer labels them. Native band magnitudes and their exact
//! frequency ranges arrive together.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};

use api::{BusId, ChainHost, Insertion, PortId, SampleTarget, ValueExt};
use musli::{Decode, Encode};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{Clamped, JsCast, UnwrapThrowExt};
use web_sys::{
    CanvasRenderingContext2d, Element, HtmlCanvasElement, ImageData, MouseEvent, ResizeObserver,
};
use yew::prelude::*;

use crate::components::ballistics::{Attack, Ballistics, FrameClock, Release};
use crate::components::plugin_curve::{EqOverlay, Viewport};
use crate::components::seam::{Seam, Seamed};
use crate::components::{Headroom, MeterConfig};
use crate::l10n::{L10n, args};
use crate::state::{Change, Listener};
use crate::stored::is_default;
use crate::{Global, GlobalSamples};

/// Plot viewBox. The plot fills the whole box (`preserveAspectRatio="none"`), so
/// a pointer's horizontal fraction maps linearly onto this width.
const VB_W: f64 = 1000.0;
const VB_H: f64 = 300.0;

/// Where a trace's colour ramp turns, as a multiple of the configured headroom.
///
/// **The upper turn is the headroom itself** (`MeterConfig::headroom`), so the
/// analyzer calls "close to clipping" what every meter and every peak readout
/// calls it — it was a `-18.0` written here, true of the default and of nothing
/// else. The lower turn is twice that, which is what keeps the ramp its own
/// shape whichever answer the headroom is set to.
const BAND1_OF_BAND2: f32 = 2.0;

/// Stored under the database's `analyzer` config key. Bumped only if the shape
/// changes incompatibly; an unrecognized version falls back to the defaults
/// rather than to a half-read setting.
const ANALYZER_VERSION: u32 = 1;

/// JSON envelope for [`AnalyzerConfig`].
///
/// Kebab-case like every other key livemix stores, and every field optional
/// against its own default, so a row written by a build that knew of one of
/// them still reads.
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredAnalyzer {
    version: u32,
    /// Its own pair of predicates rather than [`is_default`], because the
    /// default here is not `u32`'s: a range of zero is a plot with no height to
    /// read anything over. The same shape `DspView::span` takes, and for the
    /// same reason — the number became a number the day it could be typed.
    #[musli(default = default_range, skip_encoding_if = is_default_range)]
    range: AnalyzerRange,
    #[musli(default, skip_encoding_if = is_default)]
    scheme: AnalyzerScheme,
}

fn default_range() -> AnalyzerRange {
    DEFAULT_RANGE
}

fn is_default_range(range: &AnalyzerRange) -> bool {
    *range == DEFAULT_RANGE
}

/// How every analyzer on the surface is read: how far down its plot reaches,
/// and the ramp the levels on it are coloured against.
///
/// **Beside the meters rather than inside them.** A meter is a ladder read by
/// height and an analyzer is a field read by colour, so how far each reaches
/// and what its colours mean are two questions — see
/// [`api::ConfigField::Analyzer`]. The one answer they do share stays shared:
/// where a level stops being comfortable is [`MeterConfig::headroom`], and it
/// is what both ramps here turn on, so the desk agrees with itself about when
/// something is getting loud.
///
/// Global for the reason the meters are: an analyzer is read by comparison, and
/// two plots ruled differently could not be compared at a glance. **Which is
/// what makes it a *default* rather than the answer** — one analyzer window is
/// often opened to look further down than the rest, and that is the window's
/// own business; see [`Props::range`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AnalyzerConfig {
    pub(crate) range: AnalyzerRange,
    pub(crate) scheme: AnalyzerScheme,
}

/// **Written out rather than derived**, since the range became a number: `u32`'s
/// own default is zero, which is a plot with no height to read anything over,
/// and a derive would have handed that to every surface that asks what livemix
/// ships with.
impl Default for AnalyzerConfig {
    fn default() -> Self {
        Self {
            range: DEFAULT_RANGE,
            scheme: AnalyzerScheme::default(),
        }
    }
}

impl AnalyzerConfig {
    /// The configuration key these settings are stored under.
    pub(crate) const KEY: api::ConfigKey = api::ConfigField::Analyzer.key();

    /// Global, like the meter settings beside it.
    pub(crate) const SCOPE: api::ConfigScope = api::ConfigScope::Global;

    /// Read the settings back, or `None` if the payload is not a version this
    /// build understands.
    pub(crate) fn decode(value: &api::Value) -> Option<Self> {
        let stored: StoredAnalyzer = value.decode()?;

        if stored.version != ANALYZER_VERSION {
            return None;
        }

        Some(Self {
            range: stored.range,
            scheme: stored.scheme,
        })
    }

    pub(crate) fn encode(&self) -> Option<api::Value> {
        api::value_of(&StoredAnalyzer {
            version: ANALYZER_VERSION,
            range: self.range,
            scheme: self.scheme,
        })
    }
}

/// How far below full scale an analyzer's plot reaches: `0 dB` at the top,
/// `-range` at the bottom, whatever the labelled scale beside it says. Also the
/// default of that scale, which is the analyzer's own use of this plot, where
/// the two coincide. See [`Props::floor_db`].
///
/// **A nearly closed set**, like the buffer size and the sample rate and unlike
/// the headroom beside it: the five below are the ranges a spectrum is usually
/// worth reading over, and the answer need not be one of them. It was a closed
/// enum of exactly those five, which is a setting that cannot say -66 — and a
/// range is a number with nothing to choose between, so the one time none of the
/// five is right the answer is typed. See [`crate::components::NumberSelect`],
/// which is that shape said once.
///
/// Fifty-four decibels is what livemix has always drawn and so is still what it
/// comes up with — a setting that changed the picture before anybody touched it
/// would be a redesign wearing a setting's clothes.
///
/// **Expanding it is not zooming out.** Everything on the plot is placed against
/// this number: the bars stand taller for the same signal, the waterfall's ramp
/// spreads over more of the range, and the ballistics move at the same
/// *fraction of the display* per second, so a Slow release still takes its named
/// time to cross the plot.
pub(crate) type AnalyzerRange = u32;

/// The ranges offered by name, in the order they are read: shallowest first, so
/// the list runs the way the plot deepens.
pub(crate) const RANGE_CHOICES: [AnalyzerRange; 5] = [36, 54, 72, 96, 120];

/// What livemix draws before anybody has said otherwise.
pub(crate) const DEFAULT_RANGE: AnalyzerRange = 54;

/// What a typed range is held to.
///
/// **livemix's own bounds, not a signal's**, exactly as the buffer size's are.
/// Neither is a claim about what is worth looking at — that is what the five
/// choices are for — but outside them the picture stops being one.
///
/// The deepest is `dsp::SILENCE_DB`: past the level everything else calls
/// silence, a plot spends its height on a region that is zero by definition.
///
/// The shallowest has to clear the **deepest headroom** (`Headroom::Db24`),
/// because every scheme turns its colours where the headroom is set — which is
/// what makes a colour say a signal is getting loud. A plot that stopped above
/// that turn would put it off the bottom of its own scale and paint the whole
/// picture in one band, so the setting would be quietly cancelling the other
/// one. `every_offered_range_is_one_that_could_be_typed` holds the pair
/// together.
pub(crate) const MIN_RANGE: AnalyzerRange = 30;
pub(crate) const MAX_RANGE: AnalyzerRange = -dsp::SILENCE_DB as AnalyzerRange;

/// What a range reads as, wherever one is named.
///
/// The value itself with its unit on it, not a key: it is the same in every
/// language livemix is read in, exactly as `Headroom::label` is. Negative,
/// because the number is how far *below* full scale the plot reaches and the
/// axis it labels is signed.
pub(crate) fn range_label(range: AnalyzerRange) -> AttrValue {
    AttrValue::from(format!("-{range} dB"))
}

/// A colour ramp, as the levels it turns at paired with the colour it reaches
/// there.
///
/// **In decibels rather than in fractions of the plot.** A ramp then says where
/// it turns in the units the thing it colours is measured in — the very number
/// the headroom is set to — and does not quietly move the moment the range
/// under the plot is expanded. Where each stop lands on a picture is worked out
/// where the picture is drawn, which is the one place that knows how far down
/// it reaches.
type Ramp = Vec<(f32, [u8; 3])>;

/// What the levels on an analyzer are coloured by.
///
/// **Two ramps and not one, deliberately.** A bar says its level by how *tall*
/// it is, so colour there is a qualifier and may start at a bright blue; the
/// waterfall has nothing but colour, so its ramp has to run up out of the
/// plot's own dark or silence is drawn as a solid sheet with the loud parts
/// merely different. A scheme states both, and the schemes that read the two
/// pictures off one ramp take the ground stop off the bars' copy of it — a bar
/// drawn in the plot's own ground is a bar you cannot see.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum AnalyzerScheme {
    /// livemix's own, and the one an X32 reads like: bars from blue through
    /// orange into red, over a waterfall that runs from the dark through violet
    /// and fire to white. The two agree about *where* they turn and say it in
    /// two vocabularies, which is what each picture needs of a colour.
    #[default]
    Level,
    /// One vocabulary for both: the bars take the waterfall's own heat, so a
    /// colour means the same thing wherever it is on the plot. What it costs is
    /// the bars' bright blue bottom — quiet bands go dark as well as short.
    Heat,
    /// No hue at all. Level is said by brightness alone, which is what to reach
    /// for when the colours are being read as something else — a curve laid over
    /// the plot, or a screen that is not showing them faithfully.
    Mono,
}

impl AnalyzerScheme {
    pub(crate) const ALL: [Self; 3] = [Self::Level, Self::Heat, Self::Mono];

    /// The message this scheme is named by. A key rather than the name: these
    /// are *words*, so they are read in whatever language the surface is in —
    /// where [`AnalyzerRange::label`] beside it is a number and is not.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Level => "analyzer-scheme-level",
            Self::Heat => "analyzer-scheme-heat",
            Self::Mono => "analyzer-scheme-mono",
        }
    }

    /// The ramp a **bar** is filled from.
    fn bars(self, headroom: Headroom, floor: f64) -> Ramp {
        match self {
            // X32-style, and the one ramp here that is not measured against the
            // floor at all: a bar's colour is a qualifier on a height, so where
            // it turns is a fact about the *signal* — the headroom, and twice
            // it — and expanding the range under the plot must not move it.
            Self::Level => {
                let band2 = headroom.db();
                let band1 = band2 * BAND1_OF_BAND2;

                vec![
                    (band1, [45, 137, 255]),
                    (band2, [255, 152, 0]),
                    (0.0, [244, 52, 52]),
                ]
            }
            // The waterfall's own ramp with its ground taken off; see the type's
            // own note.
            Self::Heat | Self::Mono => {
                let mut stops = self.field(headroom, floor);

                if stops.len() > 1 {
                    stops.remove(0);
                }

                stops
            }
        }
    }

    /// The ramp the **waterfall** is painted from, and the key under it.
    ///
    /// The turn into the hot half is placed at the configured headroom, which is
    /// what every meter and every peak readout on the desk calls "close to
    /// clipping"; see [`AnalyzerScheme::bars`], which puts its own turn in the
    /// same place. So the two readings of one signal agree about when it is
    /// getting loud, and a headroom of −12 moves both.
    fn field(self, headroom: Headroom, floor: f64) -> Ramp {
        let floor = floor as f32;

        // Held inside the plot whatever either setting says, so the stops stay
        // in order and the ramp keeps both of its halves. Nothing livemix
        // offers reaches this — the deepest headroom is -24 dB and the
        // shallowest range 36 — but the two are set apart and one of them
        // growing a new answer must not silently invert a ramp.
        let hot = headroom.db().clamp(-floor * 0.95, -floor * 0.05);

        // Where the two stops under the turn fall, and the one over it: the
        // dark half is spent getting to the turn and the bright half is spent
        // past it, so the ramp keeps its shape whichever range it is drawn over.
        let under = |amount: f32| -floor + (hot + floor) * amount;

        let colors: [[u8; 3]; 6] = match self {
            Self::Level | Self::Heat => [
                // The plot's own ground: nothing here.
                [0, 0, 0],
                [24, 15, 82],
                [104, 26, 122],
                // Where the headroom lands, and where the ramp turns hot.
                [204, 62, 78],
                [246, 148, 30],
                [252, 252, 191],
            ],
            Self::Mono => [
                [0, 0, 0],
                [40, 42, 46],
                [86, 89, 95],
                [140, 144, 151],
                [198, 201, 208],
                [255, 255, 255],
            ],
        };

        let levels = [-floor, under(0.35), under(0.7), hot, hot * 0.5, 0.0];

        levels.into_iter().zip(colors).collect()
    }

    /// What a browser test presses this answer by; see
    /// [`AnalyzerRange::test_name`].
    pub(crate) fn test_name(self) -> &'static str {
        match self {
            Self::Level => "level",
            Self::Heat => "heat",
            Self::Mono => "mono",
        }
    }
}

/// One level's colour on a ramp.
///
/// Below the first stop and above the last it is that stop's own colour: a ramp
/// says what it says between its ends and does not extrapolate past them.
fn ramp_color(stops: &[(f32, [u8; 3])], db: f32) -> [u8; 3] {
    let Some(&(_, first)) = stops.first() else {
        return [0; 3];
    };

    let mut upper = 1;

    while upper < stops.len() - 1 && db > stops[upper].0 {
        upper += 1;
    }

    let Some((&(lower_at, from), &(upper_at, to))) = stops.get(upper - 1).zip(stops.get(upper))
    else {
        return first;
    };

    let span = upper_at - lower_at;
    let amount = if span > 0.0 {
        ((db - lower_at) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mix = |channel: usize| {
        (f32::from(from[channel]) + (f32::from(to[channel]) - f32::from(from[channel])) * amount)
            .round() as u8
    };

    [mix(0), mix(1), mix(2)]
}

/// The same ramp as a CSS gradient, for the key drawn under the plot.
///
/// Off the same stops rather than a list written out beside them: a legend that
/// disagreed with the picture it explains is worse than no legend, and it would
/// disagree silently the first time the headroom or the range moved. This is
/// where a ramp's decibels become positions, which is the plot's own business
/// and so needs the floor it is drawn over.
fn ramp_gradient(stops: &[(f32, [u8; 3])], floor: f64) -> String {
    let mut gradient = String::from("background: linear-gradient(to right");

    for &(db, [r, g, b]) in stops {
        let at = ((f64::from(db) + floor) / floor).clamp(0.0, 1.0);
        gradient.push_str(&format!(", rgb({r}, {g}, {b}) {:.1}%", at * 100.0));
    }

    gradient.push(')');
    gradient
}

/// One bar's fill, as the stylesheet wants it.
fn magnitude_color(stops: &[(f32, [u8; 3])], db: f32) -> String {
    let [r, g, b] = ramp_color(stops, db);
    format!("rgb({r}, {g}, {b})")
}

static NEXT_VIEW_ID: AtomicU32 = AtomicU32::new(1);

/// One pointer location translated onto the plot's live axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PlotPoint {
    pub(crate) freq: f64,
    pub(crate) db: f64,
}

/// Distinct trace colours, cycled by series index. A dedicated palette keeps
/// overlaid traces legible regardless of the channels' own (often similar)
/// colours.
const PALETTE: [&str; 8] = [
    "#4fc3f7", "#ff8a65", "#81c784", "#ba68c8", "#ffd54f", "#4db6ac", "#f06292", "#a1887f",
];

/// The gridlines and labels for a plot running from `ceiling` down to `-floor`.
///
/// Stepped out from unity in both directions rather than down from the top, so
/// that 0 dB always carries a line: it is the one value on this axis that means
/// something on its own, whether the plot is measuring a level against full
/// scale or a curve against flat.
///
/// The step is picked so that the plot is ruled about as often whichever scale
/// it is drawn at — twelve for an equalizer's twenty-four either side of unity
/// and for the analyzer's shallowest range, ten for the middle of them, twenty
/// once a plot is reading a hundred decibels or more. A range expanded to
/// [`AnalyzerRange::Db120`] would otherwise be thirteen lines and thirteen
/// labels down a picture two hundred pixels tall.
fn db_lines(ceiling: f64, floor: f64) -> Vec<f64> {
    let step = match ceiling + floor {
        span if span > 100.0 => 20.0,
        span if span > 48.0 => 10.0,
        _ => 12.0,
    };
    let mut lines = Vec::new();

    let above = (ceiling / step).floor() as i32;
    let below = (floor / step).floor() as i32;

    for n in (1..=above).rev() {
        lines.push(f64::from(n) * step);
    }

    for n in 0..=below {
        lines.push(-f64::from(n) * step);
    }

    lines
}

/// Frequency gridlines/labels (Hz), drawn only where they fall within range.
const FREQ_LINES: [f64; 5] = [0.0, 100.0, 1000.0, 10000.0, 20000.0];

/// How far across the plot a frequency mark has to be before its label is hung
/// from the right edge instead of centred on the mark.
///
/// A little short of the edge itself, because what has to fit is half a label
/// rather than none of one, and the plot is measured in its own units here where
/// the text is measured in pixels.
const LABEL_EDGE_FRACTION: f64 = 0.94;

/// Every analyzer trace's displayed levels, moved under the shared ballistics.
///
/// The analyzer's span is its whole dB range, so "Slow" here covers the same
/// visual distance in the same time as it does on a channel meter — which is
/// why the span is passed in rather than read off a constant: a plot expanded
/// to a hundred and twenty decibels is still crossed in the named time, so the
/// rates go on meaning what they are called ([`AnalyzerRange`]).
#[derive(Default)]
struct BallisticsDisplay {
    clock: FrameClock,
    levels: BTreeMap<(SampleTarget, usize), Vec<f32>>,
}

impl BallisticsDisplay {
    /// Start one display frame and return its elapsed time. The clock is shared
    /// by every series so channels decay in lockstep.
    fn begin_frame(&mut self) -> f32 {
        self.clock.tick()
    }

    /// Move rising and falling bars at their independently selected rates.
    fn apply(
        &mut self,
        key: (SampleTarget, usize),
        incoming: Vec<f32>,
        elapsed: f32,
        ballistics: Ballistics,
        span: f32,
    ) -> Vec<f32> {
        let held = self.levels.entry(key).or_insert_with(|| incoming.clone());

        if held.len() != incoming.len() {
            *held = incoming;
            return held.clone();
        }

        for (displayed, next) in held.iter_mut().zip(incoming) {
            *displayed = ballistics.advance(*displayed, next, elapsed, span);
        }

        held.clone()
    }
}

/// One reading of the analyzer's data — the thing a toggle in the run names.
///
/// Bars say what the signal *is* across the spectrum right now, and a waterfall
/// says what it has been — the same magnitudes, with time on the axis the level
/// was on and the level carried by colour instead. A mode that rings, a room
/// that comes and goes with a door, a gate chattering on a snare: each of those
/// is one bar twitching in the first reading and a shape you can point at in the
/// second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RtaReading {
    Bars,
    Spectrogram,
}

impl RtaReading {
    /// In signal order, which here is the order they are stacked in: what the
    /// signal is now above what it has been.
    const ALL: [Self; 2] = [Self::Bars, Self::Spectrogram];

    /// The message this reading is named by; see [`Attack::label`].
    fn label(self) -> &'static str {
        match self {
            Self::Bars => "rta-view-bars",
            Self::Spectrogram => "rta-view-spectrogram",
        }
    }

    /// What the browser suite names this button by. Not the label: that is
    /// whatever language the surface is in, and a test written against it is a
    /// test that breaks on a translation.
    fn test_name(self) -> &'static str {
        match self {
            Self::Bars => "bars",
            Self::Spectrogram => "spectrogram",
        }
    }
}

/// Which readings the analyzer is drawing.
///
/// **Two switches, and this is what they can add up to.** Neither reading is the
/// absence of the other, so each is turned on and off on its own — and the
/// question a hand on a fader is usually asking, *is that ring still there, is
/// that the room or the source*, is answered by watching a bar move while
/// seeing what it has been doing. What makes it one stored answer rather than
/// two bools is the state that is missing from it: a plot showing neither
/// reading is not a reading of anything, so [`RtaView::toggled`] refuses the
/// press that would leave one and the run has no way to say it.
///
/// The two of them divide the plot rather than sharing it: the frequency axis
/// runs the whole height and belongs to both, where level and time are each
/// measured against a share of it, because a decibel scale beside a picture that
/// is not measured in decibels is a ruler against the wrong thing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum RtaView {
    #[default]
    Bars,
    Both,
    Spectrogram,
}

impl RtaView {
    /// Whether `reading` is one of the ones showing.
    fn shows(self, reading: RtaReading) -> bool {
        match reading {
            RtaReading::Bars => matches!(self, Self::Bars | Self::Both),
            RtaReading::Spectrogram => matches!(self, Self::Spectrogram | Self::Both),
        }
    }

    /// This reading with `reading` switched, or `None` when that press would
    /// leave the plot drawing nothing.
    fn toggled(self, reading: RtaReading) -> Option<Self> {
        match (self, reading) {
            (Self::Both, RtaReading::Bars) => Some(Self::Spectrogram),
            (Self::Both, RtaReading::Spectrogram) => Some(Self::Bars),
            (Self::Bars, RtaReading::Spectrogram) | (Self::Spectrogram, RtaReading::Bars) => {
                Some(Self::Both)
            }
            // The last one standing. It stays lit and stops answering rather
            // than turning the plot off.
            (Self::Bars, RtaReading::Bars) | (Self::Spectrogram, RtaReading::Spectrogram) => None,
        }
    }

    /// How much of the plot's height the bars are drawn into, measured from the
    /// top. **The one place the division is decided**: the bars, the decibel
    /// grid and its labels are scaled by it, the waterfall and its clock take
    /// what is left, and a second number anywhere would be the two readings
    /// disagreeing about where they meet.
    ///
    /// `split` is where a hand has put the seam, and nothing outside these
    /// bounds is drawable: a division dragged shut hides a reading somebody
    /// would then have to know was there. Unset is even, which is what two
    /// readings of one signal are worth until somebody says otherwise — the
    /// same thing `WinUi::share` means of two boxes in a dock.
    fn span(self, split: Option<f64>) -> f64 {
        match self {
            Self::Bars => 1.0,
            Self::Both => split.unwrap_or(EVEN).clamp(SPLIT_MIN, SPLIT_MAX),
            Self::Spectrogram => 0.0,
        }
    }
}

/// An even division, and how near the ends a hand may put one.
const EVEN: f64 = 0.5;
const SPLIT_MIN: f64 = 0.15;
const SPLIT_MAX: f64 = 0.85;

/// How much of the recent past the waterfall holds, and how finely it is ruled.
///
/// Eight seconds is about as far back as a thing you just heard is still the
/// thing you are looking for; past that a waterfall is a log rather than an
/// instrument, and this one is read while a hand is on a fader.
const SPECTROGRAM_SECONDS: f32 = 8.0;
const SPECTROGRAM_ROWS: usize = 240;

/// **A row is a slice of time, not a redraw.** The panel re-renders whenever
/// anything it watches moves, which is not the clock the spectra arrive on — so
/// a waterfall ruled by renders would run at whatever rate the rest of the
/// window happened to be busy at, and two of them side by side would disagree
/// about how long a second is.
const ROW_SECONDS: f32 = SPECTROGRAM_SECONDS / SPECTROGRAM_ROWS as f32;

/// The waterfall's own memory: what the folded spectrum has been, newest first.
#[derive(Default)]
struct Spectrogram {
    /// Newest at the front, because that is the end the drawing starts from:
    /// row zero is the top of the picture and the moment being watched.
    rows: VecDeque<Vec<f32>>,
    /// The row being written, folded over however many frames land inside it.
    /// A burst shorter than a row still marks the row it fell in.
    pending: Vec<f32>,
    /// How much of a row's worth of time `pending` has collected.
    filled: f32,
    /// Bumped whenever `rows` moves, so the canvas is repainted for a new row
    /// rather than for every render of the window it is in.
    revision: u64,
}

impl Spectrogram {
    /// Fold one frame's levels in, committing a row each time its time passes.
    fn advance(&mut self, levels: &[f32], elapsed: f32) {
        if levels.is_empty() {
            return;
        }

        // The resolution moved — the panel was resized, so the bands were asked
        // for again — and what is arriving now is not the same shape as what
        // was written before it. The history goes with it: a waterfall whose
        // rows are ruled differently from each other is one where a frequency
        // is in a different place on every line, which is worse than an empty
        // one and takes a few seconds to become obviously wrong.
        if self.pending.len() != levels.len() {
            self.rows.clear();
            self.pending = vec![f32::NEG_INFINITY; levels.len()];
            self.filled = 0.0;
            self.revision = self.revision.wrapping_add(1);
        }

        for (held, &level) in self.pending.iter_mut().zip(levels) {
            *held = held.max(level);
        }

        self.filled += elapsed;

        if self.filled < ROW_SECONDS {
            return;
        }

        // One row for however long the gap was, never a row per row's worth of
        // it: a window that was off screen for a minute has nothing to say
        // about that minute, and drawing the level it came back at across the
        // whole picture is a sustained note that never happened.
        self.filled = 0.0;

        let row = std::mem::replace(&mut self.pending, vec![f32::NEG_INFINITY; levels.len()]);
        self.rows.push_front(row);
        self.rows.truncate(SPECTROGRAM_ROWS);
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Where the waterfall is ruled across, in seconds back from now.
const TIME_LINES: [f32; 5] = [0.0, 2.0, 4.0, 6.0, 8.0];

/// One analyzer trace: a name, colour, and its per-band levels in dB.
struct Series {
    name: AttrValue,
    color: &'static str,
    db: Vec<f32>,
}

/// One native logarithmic range and its exact horizontal extent.
struct Band {
    f_lo: f64,
    f_hi: f64,
    t_lo: f64,
    t_hi: f64,
}

fn analyzer_bands(view: &Viewport, ranges: &[api::SpectrumBand]) -> Vec<Band> {
    ranges
        .iter()
        .map(|range| Band {
            f_lo: f64::from(range.lower_hz),
            f_hi: f64::from(range.upper_hz),
            t_lo: view.x_of(f64::from(range.lower_hz)) / view.width,
            t_hi: view.x_of(f64::from(range.upper_hz)) / view.width,
        })
        .collect()
}

fn bands_for_width(width: f64) -> usize {
    let bands = (width / 6.0).round() as usize;
    let quantized = bands.div_ceil(4) * 4;
    quantized.clamp(api::MIN_SPECTRUM_BANDS, api::MAX_SPECTRUM_BANDS)
}

pub(crate) enum Msg {
    /// Something this component reads moved.
    Changed,
    /// The connection was remade, so the analyzer view has to be
    /// registered with the server again.
    Reconnected,
    SetL10n(L10n),
    SetSamples(GlobalSamples),
    /// The meter settings moved, which is where the colour ramps' turns come
    /// from; see [`AnalyzerScheme`].
    SetMeters(MeterConfig),
    Hover(Option<f64>),
    /// The analyzer settings moved: how far a plot reaches by default, and the
    /// ramp its levels are coloured on.
    SetAnalyzer(AnalyzerConfig),
    SetAttack(Attack),
    SetRelease(Release),
    /// Read this plot down to here.
    ///
    /// The range pressed, never the override: **picking the answer the setting
    /// is already at is following the setting again**, which is the way back
    /// from a window pinned to a range, and the only one — a chip run saying
    /// "the setting" beside five decibel figures would be one answer standing
    /// for whichever of the other five is stored.
    SetRange(AnalyzerRange),
    Resize(f64),
    /// Drop one source from the analyzer, by turning its own toggle off.
    RemoveSource(SampleTarget),
    /// Take one source out of the *drawing*, leaving its analysis running.
    ///
    /// A different question from [`Msg::RemoveSource`], and the reason both
    /// exist: removing is about what the mixer is measuring, filtering is about
    /// what this panel is showing. A stereo pair drawn over the one trace you
    /// are trying to read is a reason to stop looking at it, not a reason to
    /// stop analyzing it — and stopping the analysis is what costs the setting
    /// on the strip, which is somebody else's answer.
    FilterSource(SampleTarget),
    /// Switch one of the two readings on or off.
    ToggleReading(RtaReading),
    /// A hand on the seam between the two readings.
    Seam(Seamed),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    /// Restrict the analyzer to one mixer target. `None` is the main RTA,
    /// which combines every target whose analyzer is enabled.
    #[prop_or_default]
    pub(crate) target: Option<SampleTarget>,
    /// Where on that target to read.
    ///
    /// The view's own rather than the strip's: an analyzer inside a plugin has
    /// to read where the plugin sits, which neither is where the strip's meter
    /// reads nor should follow it when it moves. The strip's own RTA passes the
    /// strip's setting and so is unchanged.
    #[prop_or_default]
    pub(crate) insertion: Insertion,
    /// Explicit response curves for an embedded equalizer editor.
    #[prop_or_default]
    pub(crate) equalizers: Vec<crate::state::Plugin>,
    /// Fallback sample rate before the first spectrum frame reaches the UI.
    #[prop_or_default]
    pub(crate) sample_rate: f32,
    /// Extra headroom for response curves that boost above unity.
    #[prop_or_default]
    pub(crate) ceiling_db: f64,
    /// How far below unity the labelled scale reaches.
    ///
    /// Unset is the analyzer's own [`AnalyzerRange`], which is the dynamic range
    /// a spectrum is read over. An equalizer editor asks for its band range
    /// instead: the scale there is describing a *curve*, and sixty decibels of
    /// it spent on cuts nothing can be dialled to leaves the whole of what the
    /// equalizer does crammed into the top third of the plot.
    ///
    /// This is the scale the grid, its labels and the response curve are drawn
    /// against. The spectrum is not: it keeps its own range whatever the scale
    /// says, because the two are different quantities that happen to share an
    /// axis (one is a level against full scale, the other a gain against flat),
    /// and squeezing the spectrum into an equalizer's range would flatten
    /// everything quieter than a cut it could make into the floor.
    #[prop_or_default]
    pub(crate) floor_db: Option<f64>,
    /// Anything the owner wants laid over the plot, given the viewport the plot
    /// was drawn in.
    ///
    /// A render callback rather than plain children: where a frequency and a
    /// level land depends on the live sample rate and the band resolution the
    /// plot settled on, both of which are decided here. Handing the viewport out
    /// is what keeps an overlay on the same axes as the spectrum instead of on
    /// its own idea of them.
    #[prop_or_default]
    pub(crate) overlay: Option<Callback<Viewport, Html>>,
    /// Reports a double-click on the plot backdrop in axis coordinates.
    #[prop_or_default]
    pub(crate) onplotdoubleclick: Callback<PlotPoint>,
    /// Controlled attack setting for the main RTA. Embedded analyzers leave
    /// this unset and retain their own local selection.
    #[prop_or_default]
    pub(crate) attack: Option<Attack>,
    /// Reports an attack selection to the layout-owning window manager.
    #[prop_or_default]
    pub(crate) onattack: Callback<Attack>,
    /// Controlled release setting for the main RTA. Embedded analyzers leave
    /// this unset and retain their own local selection.
    #[prop_or_default]
    pub(crate) release: Option<Release>,
    /// Reports a release selection to the layout-owning window manager.
    #[prop_or_default]
    pub(crate) onrelease: Callback<Release>,
    /// How far down this plot reaches, when this window has said otherwise.
    ///
    /// **Unset is the setting, and stays the setting.** Not a value copied out
    /// of it at first sight: a window holding one of these is a window somebody
    /// went looking further down in, and every other analyzer on the surface
    /// goes on following [`AnalyzerConfig::range`] — including this one, if it
    /// is put back. Which is what pressing the chip the setting is already at
    /// does; see [`Msg::SetRange`].
    #[prop_or_default]
    pub(crate) range: Option<AnalyzerRange>,
    /// Reports the range this window is asking for, or `None` to follow the
    /// setting again.
    #[prop_or_default]
    pub(crate) onrange: Callback<Option<AnalyzerRange>>,
    /// The sources this panel is *not* drawing.
    ///
    /// Wholly the owner's, with no local fallback — unlike the two ballistics
    /// above, which an embedded analyzer keeps for itself. An embedded one is
    /// fixed to a single target and lists no sources at all, so the only panel
    /// that can filter is the analyzer window, and that one always has a
    /// window manager behind it holding the answer.
    #[prop_or_default]
    pub(crate) hidden: BTreeSet<SampleTarget>,
    /// Reports that one source's visibility was flipped. The target, not the
    /// whole set: the owner holds the set and this says which of it moved.
    #[prop_or_default]
    pub(crate) onfilter: Callback<SampleTarget>,
    /// Controlled reading for the main RTA. Embedded analyzers leave it unset
    /// and stay on the bars: an equalizer's plot is a *curve* over a spectrum,
    /// and a waterfall under a response curve is two pictures of two different
    /// things sharing one frame.
    #[prop_or_default]
    pub(crate) mode: Option<RtaView>,
    /// Reports a reading to the layout-owning window manager.
    #[prop_or_default]
    pub(crate) onview: Callback<RtaView>,
    /// Where the seam between the two readings stands, when both are showing.
    /// Unset is even.
    #[prop_or_default]
    pub(crate) split: Option<f64>,
    /// Reports where a hand has left that seam. **On the release and not on the
    /// move**: what is on the other end of this is a stored row, and a drag
    /// reports a hundred positions on the way to the one worth remembering.
    #[prop_or_default]
    pub(crate) onsplit: Callback<Option<f64>>,
}

pub(crate) struct Rta {
    global: Global,
    _global_handle: ContextHandle<Global>,
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    _connection: Listener<()>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    /// Read for one setting: where a level stops being comfortable, which is
    /// where a trace's colour turns.
    meters: MeterConfig,
    _meters_handle: ContextHandle<MeterConfig>,
    /// How far this plot reaches by default, and what its levels are coloured
    /// on. The range is a *default*: see [`Props::range`], which is one
    /// window's answer over it.
    analyzer: AnalyzerConfig,
    _analyzer_handle: ContextHandle<AnalyzerConfig>,
    hover: Option<f64>,
    svg_ref: NodeRef,
    canvas_ref: NodeRef,
    attack: Attack,
    release: Release,
    /// This window's own range, if it has asked for one. Held here as well as
    /// stored, exactly as `mode` is.
    range: Option<AnalyzerRange>,
    mode: RtaView,
    /// Where the seam between the two readings stands.
    ///
    /// **Held here as well as stored**, exactly as `mode` is, and for one more
    /// reason: a drag reports every position it passes through and only the
    /// last is worth writing down, so this is what the picture follows while a
    /// hand is on it and the owner is told once, on the release.
    split: Option<f64>,
    displayed: RefCell<BallisticsDisplay>,
    /// What the waterfall has seen. Written where the bars are folded — the
    /// same fold, so the two readings cannot come to disagree — and read where
    /// the canvas is painted.
    ///
    /// **Kept whichever reading is showing.** Switching to the waterfall would
    /// otherwise start it empty and take eight seconds to say anything, which
    /// is exactly the eight seconds somebody switching to it wants to look at.
    spectrogram: RefCell<Spectrogram>,
    /// Which revision of it is on the canvas, so a render that changed nothing
    /// about the past does not repaint it.
    painted: Option<u64>,
    view_id: u32,
    requested_bands: usize,
    registered: bool,
    resize_observer: Option<ResizeObserver>,
    resize_callback: Option<Closure<dyn FnMut()>>,
}

impl Component for Rta {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        // The analyzer draws what is being analyzed and the equalizer curves
        // shaping it, so it watches the strips that carry an analyzer toggle and
        // the chains behind them.
        let link = ctx.link();
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _plugins = global.on_plugins(link.callback(|_| Msg::Changed));
        let _connection = global.on_connection(link.callback(|()| Msg::Reconnected));

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");
        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetSamples))
            .expect_throw("missing global samples");
        let (meters, _meters_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetMeters))
            .expect_throw("missing meter config");
        let (analyzer, _analyzer_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetAnalyzer))
            .expect_throw("missing analyzer config");
        Self {
            global,
            _global_handle,
            _ports,
            _buses,
            _plugins,
            _connection,
            l10n,
            _l10n_handle,
            samples,
            _samples_handle,
            meters,
            _meters_handle,
            analyzer,
            _analyzer_handle,
            hover: None,
            svg_ref: NodeRef::default(),
            canvas_ref: NodeRef::default(),
            attack: ctx.props().attack.unwrap_or_default(),
            release: ctx.props().release.unwrap_or_default(),
            range: ctx.props().range,
            mode: ctx.props().mode.unwrap_or_default(),
            split: ctx.props().split,
            displayed: RefCell::new(BallisticsDisplay::default()),
            spectrogram: RefCell::new(Spectrogram::default()),
            painted: None,
            view_id: NEXT_VIEW_ID.fetch_add(1, Ordering::Relaxed),
            requested_bands: api::DEFAULT_SPECTRUM_BANDS,
            registered: false,
            resize_observer: None,
            resize_callback: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => {}
            Msg::Reconnected => {
                // What this view registered with the server went with the old
                // connection, so it has to be asked for again.
                self.registered = false;

                if let Some(element) = self.svg_ref.cast::<Element>() {
                    ctx.link()
                        .send_message(Msg::Resize(element.get_bounding_client_rect().width()));
                }
            }
            Msg::SetL10n(l10n) => self.l10n = l10n,
            Msg::SetSamples(samples) => self.samples = samples,
            // Both of these move the ramp the waterfall is painted from, and
            // the bitmap is repainted only when the *history* has moved — so a
            // setting changed while nothing is arriving would otherwise land on
            // the bars and the key and leave the picture between them on the
            // old ramp until the next row.
            Msg::SetMeters(meters) => {
                self.meters = meters;
                self.painted = None;
            }
            Msg::SetAnalyzer(analyzer) => {
                self.analyzer = analyzer;
                self.painted = None;
            }
            Msg::Hover(hover) => self.hover = hover,
            Msg::SetAttack(attack) => {
                if self.attack == attack {
                    return false;
                }

                self.attack = attack;
                ctx.props().onattack.emit(attack);
            }
            Msg::SetRelease(release) => {
                if self.release == release {
                    return false;
                }

                self.release = release;
                ctx.props().onrelease.emit(release);
            }
            Msg::SetRange(range) => {
                // The setting's own answer is not an override, it is following
                // the setting — which is the way back from a window pinned to a
                // range.
                let next = (range != self.analyzer.range).then_some(range);

                if self.range == next {
                    return false;
                }

                self.range = next;
                // The waterfall's ramp is measured from the floor; see
                // `Msg::SetAnalyzer`.
                self.painted = None;
                ctx.props().onrange.emit(next);
            }
            Msg::Resize(width) => {
                let bands = bands_for_width(width);

                if self.registered && bands == self.requested_bands {
                    return false;
                }

                self.requested_bands = bands;
                self.registered = true;
                self.global.set_analyzer_setting(
                    self.view_id,
                    ctx.props().target,
                    ctx.props().insertion,
                    "bands",
                    api::Value::i64(bands as i64),
                );
                return false;
            }
            Msg::RemoveSource(target) => {
                // A source leaves the analyzer the same way it joined it: by its
                // own toggle. Nothing here is analyzer-only state, so the strip
                // the source belongs to stays in step without being told.
                match target {
                    SampleTarget::Port { id } => self.global.set_port_analyze(id, false),
                    SampleTarget::Bus { id } => self.global.set_bus_analyze(id, false),
                    SampleTarget::BusInput { bus, port } => {
                        self.global.set_bus_input_analyze(bus, port, false)
                    }
                    // A plugin has no persistent analyzer toggle to clear: its
                    // spectrum exists for exactly as long as its editor is open,
                    // and this list only ever holds the sources of the combined
                    // RTA, which a plugin is never one of.
                    SampleTarget::Plugin { .. } | SampleTarget::PluginOut { .. } => {}
                }

                return false;
            }
            Msg::FilterSource(target) => {
                // Nothing is held here: the set is the window's, so the answer
                // comes back as a prop and the redraw comes with it. Answering
                // locally as well would be the same fact in two places, and the
                // one that is not stored is the one that would win.
                ctx.props().onfilter.emit(target);
                return false;
            }
            Msg::ToggleReading(reading) => {
                // The last reading standing answers `None`. Nothing to do and
                // nothing to say: the button is already `disabled`, and this is
                // the keyboard and everything else arriving at the same rule.
                let Some(mode) = self.mode.toggled(reading) else {
                    return false;
                };

                self.mode = mode;

                // The canvas that was painted has left the document, or the one
                // that comes back is a different element with nothing on it. A
                // `NodeRef` does not say so — it goes on answering with the
                // node it was last given — so what stops the next paint being
                // skipped as unchanged is forgetting here.
                self.painted = None;
                ctx.props().onview.emit(mode);
            }
            // **The move is drawn and the release is reported.** What is on the
            // other end of `onsplit` is a stored row, so a drag that wrote as it
            // went would spend a hundred writes reaching the one position
            // anybody meant.
            Msg::Seam(Seamed::Moving(at)) => {
                if self.split == Some(at) {
                    return false;
                }

                self.split = Some(at);
            }
            Msg::Seam(Seamed::Settled) => {
                ctx.props().onsplit.emit(self.split);
                return false;
            }
            Msg::Seam(Seamed::Even) => {
                if self.split.is_none() {
                    return false;
                }

                self.split = None;
                ctx.props().onsplit.emit(None);
            }
        }

        true
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        if let Some(attack) = ctx.props().attack {
            self.attack = attack;
        }

        if let Some(release) = ctx.props().release {
            self.release = release;
        }

        if let Some(mode) = ctx.props().mode
            && self.mode != mode
        {
            self.mode = mode;
            // See `Msg::ToggleReading`: a fresh canvas has nothing on it,
            // whatever the history's revision says.
            self.painted = None;
        }

        // Adopted whichever way it moved, `None` included: unset is a division
        // and not the absence of one, so a seam put back to even by another
        // panel of the same window has to arrive here as even.
        if ctx.props().split != old.split {
            self.split = ctx.props().split;
        }

        // The same rule, and for the same reason: unset is *following the
        // setting* rather than the absence of an answer, so a window put back
        // to it elsewhere has to arrive here as unset.
        if ctx.props().range != old.range {
            self.range = ctx.props().range;
            self.painted = None;
        }

        if ctx.props().target != old.target {
            self.registered = false;
            let width = self
                .svg_ref
                .cast::<Element>()
                .map(|element| element.get_bounding_client_rect().width())
                .unwrap_or(380.0);
            ctx.link().send_message(Msg::Resize(width));
        }

        true
    }

    fn rendered(&mut self, ctx: &Context<Self>, _: bool) {
        if self.resize_observer.is_none() {
            let svg_ref = self.svg_ref.clone();
            let link = ctx.link().clone();
            let callback = Closure::new(move || {
                let Some(element) = svg_ref.cast::<Element>() else {
                    return;
                };

                link.send_message(Msg::Resize(element.get_bounding_client_rect().width()));
            });
            let observer = ResizeObserver::new(callback.as_ref().unchecked_ref())
                .expect_throw("resize observer");

            self.resize_observer = Some(observer);
            self.resize_callback = Some(callback);
        }

        // The main analyzer initially renders a waiting state without an SVG.
        // Observe on every render so the plot is picked up as soon as its first
        // spectrum arrives; observing the same element again is idempotent.
        if let (Some(observer), Some(element)) = (
            self.resize_observer.as_ref(),
            self.svg_ref.cast::<Element>(),
        ) {
            observer.observe(&element);
        }

        self.paint_spectrogram();
    }

    fn destroy(&mut self, _: &Context<Self>) {
        if let Some(observer) = self.resize_observer.take() {
            observer.disconnect();
        }

        // Sending is synchronous, and the model outlives this component, so the
        // reply is still accounted for even though nothing here is left to hear
        // it.
        self.global.remove_analyzer_view(self.view_id);
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let global = &self.global;
        let samples = &self.samples;

        // Hover position is a fraction across the plot width (0..1), or None.
        let hover = self.hover;

        // How far down this plot reads, which everything measured against full
        // scale on it is placed by: this window's own answer if it has asked
        // for one, and the setting otherwise. The *labelled* scale is a
        // different question and is `Props::floor_db`, which only an equalizer
        // editor answers.
        let range = self.range.unwrap_or(self.analyzer.range);
        let floor = f64::from(range);
        let labelled = ctx.props().floor_db.unwrap_or(floor);

        // Collect the analyzed targets, in a stable order, with a display name
        // and the point each is read at.
        //
        // A view aimed at one target reads where that view asked to. The
        // aggregate analyzer is the other case: it shows each strip's *own*
        // analyzer, which reads where that strip's meter does, so the point
        // comes from the strip rather than from here.
        //
        // Resolved through `SampleTarget::tap`, exactly as `set_analyzer_setting`
        // does on the way out. A plugin is one target with one tap, so what it
        // is *read* at has to be what it was *registered* at: asking for one
        // and looking up the other is a spectrum that is published and never
        // found.
        let mut targets: Vec<(SampleTarget, Insertion, AttrValue)> = Vec::new();
        if let Some(target) = ctx.props().target {
            targets.push((
                target,
                target.tap(ctx.props().insertion),
                target_name(global, &self.l10n, target),
            ));
        } else {
            let ports = global.ports().borrow();
            let buses = global.buses().borrow();

            for p in ports.values() {
                if p.analyze {
                    targets.push((
                        SampleTarget::Port { id: p.id },
                        p.meter,
                        AttrValue::from(p.name.clone()),
                    ));
                }
            }

            for b in buses.values() {
                // The bus and each route into it carry their own
                // toggles, so one can be examined without the rest of the bus
                // drawing traces beside it.
                if b.analyze {
                    targets.push((
                        SampleTarget::Bus { id: b.id },
                        b.meter,
                        AttrValue::from(b.name.clone()),
                    ));
                }

                // Sort links for a stable trace order across frames.
                let mut links: Vec<_> = b
                    .inputs
                    .iter()
                    .filter(|(_, l)| l.enabled && l.analyze)
                    .map(|(&port, l)| (port, l.meter))
                    .collect();

                links.sort();

                for (port, meter) in links {
                    let name = AttrValue::from(match ports.get(&port) {
                        Some(from) => format!("{} · {}", b.name, from.name),
                        None => b.name.clone(),
                    });

                    targets.push((SampleTarget::BusInput { bus: b.id, port }, meter, name));
                }
            }
        }

        let borrow = samples.samples().borrow();
        let sample_rate = f64::from((borrow.sample_rate() as f32).max(ctx.props().sample_rate));

        // Expand each target into one entry per channel it published, so a stereo
        // source draws a trace per side rather than being summarized by one. The
        // channel count comes from the frame itself, so it always matches the data.
        let traces: Vec<(SampleTarget, Insertion, usize, AttrValue)> = targets
            .iter()
            .flat_map(|(target, at, name)| {
                let at = *at;
                let channels = borrow.spectrum_channels(*target, at);

                (0..channels).map(move |channel| {
                    // A mono target is just its name; a stereo one names its sides,
                    // matching how the mixer labels them.
                    let name = if channels > 1 {
                        let side = if channel == 0 { "L" } else { "R" };
                        AttrValue::from(format!("{name} {side}"))
                    } else {
                        name.clone()
                    };

                    (*target, at, channel, name)
                })
            })
            .collect();

        let published_count = traces
            .iter()
            .filter_map(|(t, at, channel, ..)| borrow.spectrum(*t, *at, *channel))
            .map(<[f32]>::len)
            .find(|&n| n >= 3);

        // The main analyzer waits for real spectrum data. An embedded equalizer
        // can draw its response immediately, before its first analyzer frame.
        let waiting =
            (published_count.is_none() && ctx.props().target.is_none()) || sample_rate <= 0.0;

        // **The plot is what is waiting, not the panel.** This used to return
        // the whole window as one line of text, which took the list of sources
        // with it — so somebody who had turned three analyzers on and was
        // looking at a mixer with no signal in it could neither see which three
        // nor turn one back off, and the one door out was to go and find each
        // strip again. The list says what is being analyzed whether or not
        // anything is arriving; that is the question it answers.
        let plot = if waiting {
            html! {
                <div class="rta-plot-wrap">
                    <div class="rta-empty">{self.l10n.text("rta-waiting")}</div>
                </div>
            }
        } else {
            let f_max = sample_rate / 2.0;
            let published = borrow.spectrum_bands();

            // A frame's own ranges are only usable when they describe the magnitudes
            // that arrived with it. An embedded equalizer draws before its first
            // frame, when there are neither, and falls back to the resolution it
            // asked for, since otherwise it would have no axis to place anything on.
            let ranges = if !published.is_empty() && published.len() == published_count.unwrap_or(0)
            {
                published.to_vec()
            } else {
                (0..self.requested_bands)
                    .map(|index| {
                        api::spectrum_band(index, self.requested_bands, sample_rate as u32)
                    })
                    .collect()
            };

            let view = Viewport {
                width: VB_W,
                height: VB_H,
                f_min: 0.0,
                f_max,
                zero_fraction: 1.0 / ranges.len().max(1) as f64,
                floor_db: labelled,
                ceiling_db: ctx.props().ceiling_db,
            };

            let bands = analyzer_bands(&view, &ranges);

            let x_of = |f: f64| view.x_of(f);
            let y_of = |db: f64| view.y_of(db);

            // A spectrum is a level against full scale, and is drawn over the whole
            // height whatever scale the grid is labelled in; see `Props::floor_db`.
            // On the analyzer the two are the same mapping, which is why this was one
            // of them until an equalizer wanted a scale of its own.
            let spectrum_y = |db: f64| ((-db) / floor).clamp(0.0, 1.0) * VB_H;

            // Build a trace (per-band dB) for each analyzed channel that has data.
            let mut displayed = self.displayed.borrow_mut();
            let elapsed = displayed.begin_frame();
            let ballistics = Ballistics::new(self.attack, self.release);

            let series: Vec<Series> = traces
                .iter()
                .enumerate()
                .filter_map(|(i, (target, at, channel, name))| {
                    // Filtered out of the drawing, and *after* the numbering:
                    // `i` is what picks the colour, so a source dropped out of
                    // the picture must not shuffle the colours of the ones left
                    // in it. A trace that changed colour when its neighbour was
                    // hidden would undo the whole point of hiding it.
                    if ctx.props().hidden.contains(target) {
                        return None;
                    }

                    let magnitudes = borrow.spectrum(*target, *at, *channel)?;

                    if magnitudes.len() < 3 {
                        return None;
                    }

                    // Floored at the level this project treats as silence, so a
                    // band that has decayed away reads as gone rather than as an
                    // arbitrarily small number.
                    let incoming = magnitudes
                        .iter()
                        .take(bands.len())
                        .map(|&mag| dsp::to_db(mag))
                        .collect();
                    let db = displayed.apply(
                        (*target, *channel),
                        incoming,
                        elapsed,
                        ballistics,
                        floor as f32,
                    );

                    Some(Series {
                        name: name.clone(),
                        color: PALETTE[i % PALETTE.len()],
                        db,
                    })
                })
                .collect();

            // Where the ramp turns, which is what every meter in the application
            // calls "close to clipping"; see `AnalyzerScheme::field`. Both ramps
            // are built once here rather than per band: a bar asks for a colour
            // for every band on every frame, and the stops are the same list
            // each time.
            let headroom = self.meters.headroom;
            let bar_stops = self.analyzer.scheme.bars(headroom, floor);

            // **One fold, read two ways.** Every source that is being drawn
            // contributes its loudest value to each band; that is what a bar is,
            // and it is what one line of the waterfall is. Folded once here
            // rather than once per drawing, so the two readings of one signal
            // cannot come to disagree about what the signal was.
            let folded = (0..bands.len())
                .map(|band| {
                    series
                        .iter()
                        .filter_map(|series| series.db.get(band))
                        .copied()
                        .fold(-floor as f32, f32::max)
                })
                .collect::<Vec<_>>();

            // Written whichever reading is showing; see `Rta::spectrogram`. It
            // is the same `elapsed` the bars move on, so a row is a slice of
            // the same clock.
            self.spectrogram.borrow_mut().advance(&folded, elapsed);

            // How the box is divided between the two readings. One number, and
            // everything measured down the plot is placed against it: what is
            // in decibels is scaled into the top of it, what is in seconds
            // takes what is left. With one reading showing, the share is the
            // whole and the arithmetic falls away to what it was.
            let bars_shown = self.mode.shows(RtaReading::Bars);
            let waterfall = self.mode.shows(RtaReading::Spectrogram);
            let span = self.mode.span(self.split);

            let db_lines = db_lines(ctx.props().ceiling_db, labelled);

            // The SVG contains only geometry. Labels are HTML overlays so their text
            // remains the same physical size when a floating window is resized.
            // **A vertical axis belongs to the reading it measures**, and goes
            // no further than that reading does: level down the bars' share of
            // the plot, time down the waterfall's. A decibel scale beside a
            // picture that is not measured in decibels is a ruler against the
            // wrong thing, whether that picture is the whole box or half of it.
            // What the waterfall says about level it says in the key underneath.
            let db_grid = bars_shown.then(|| {
                db_lines.iter().map(|&db| {
        let y = y_of(db) * span;
        html! { <line class="rta-grid" x1="0" y1={y.to_string()} x2={VB_W.to_string()} y2={y.to_string()} /> }
    }).collect::<Html>()
            });

            let db_labels = bars_shown.then(|| {
                db_lines
                    .iter()
                    .map(|&db| {
                        let y = y_of(db) * span;
                        let edge = if db >= ctx.props().ceiling_db {
                            "rta-axis-label-top"
                        } else if db <= -labelled {
                            "rta-axis-label-bottom"
                        } else {
                            "rta-axis-label-middle"
                        };

                        html! {
                            <span
                                class={classes!("rta-axis-label", "rta-db-label", edge)}
                                style={format!("top: {}%", y / VB_H * 100.0)}
                            >
                                {format!("{db:.0} dB")}
                            </span>
                        }
                    })
                    .collect::<Html>()
            });

            // How far back down the picture a moment is. Now is the top of the
            // waterfall's own share, which is the way round one is read: the
            // newest line arrives where the eye already is and the past falls
            // away from it. Shown beside the bars, that top is where the bars
            // end — so the newest line is the one nearest what the bars are
            // saying, and the two readings meet at the present moment.
            let time_labels = waterfall.then(|| {
                TIME_LINES
                    .iter()
                    .map(|&seconds| {
                        let down = span + f64::from(seconds / SPECTROGRAM_SECONDS) * (1.0 - span);
                        let edge = if seconds <= 0.0 {
                            "rta-axis-label-top"
                        } else if seconds >= SPECTROGRAM_SECONDS {
                            "rta-axis-label-bottom"
                        } else {
                            "rta-axis-label-middle"
                        };

                        html! {
                            <span
                                class={classes!("rta-axis-label", "rta-db-label", edge)}
                                style={format!("top: {}%", down * 100.0)}
                            >
                                {if seconds <= 0.0 {
                                    self.l10n.text("rta-now")
                                } else {
                                    AttrValue::from(format!("-{seconds:.0} s"))
                                }}
                            </span>
                        }
                    })
                    .collect::<Html>()
            });

            // Frequency marks within range. Collected rather than filtered twice
            // because the labels need to know which of them is the last one.
            let freqs = FREQ_LINES
                .iter()
                .copied()
                .filter(|&f| f < f_max)
                .collect::<Vec<_>>();

            let freq_grid = freqs
            .iter()
            .map(|&f| {
                let x = x_of(f);
                html! { <line class="rta-grid" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
            })
            .collect::<Html>();

            let freq_labels = freqs.iter().map(|&f| {
                let x = x_of(f);

                // A label at either end is pulled inside rather than centred on its
                // own mark. Half of one hanging past the edge is not merely untidy:
                // these are absolutely positioned, so a box past the edge is
                // scrollable overflow, and the panel grows a horizontal scrollbar
                // over a few pixels of text.
                //
                // Decided by where the mark is, not by it being the last one. The
                // top mark is 20 kHz and the plot reaches Nyquist, so the last mark
                // is against the edge at the usual rates and well inside it at the
                // ones that do not get that far, and a label pulled in from a mark
                // that had room is a label no longer over the line it names.
                let edge = if f == 0.0 {
                    Some("rta-frequency-label-start")
                } else if x / VB_W >= LABEL_EDGE_FRACTION {
                    Some("rta-frequency-label-end")
                } else {
                    None
                };

                html! {
                    <span
                        class={classes!("rta-axis-label", "rta-frequency-label", edge)}
                        style={format!("left: {}%", x / VB_W * 100.0)}
                    >
                        {fmt_freq(f)}
                    </span>
                }
            });

            // The analyzer has one bar per frequency band. Multiple enabled sources
            // contribute their loudest value to it; their individual values remain in
            // the hover readout below.
            let gap = VB_W / bands.len().max(1) as f64 * 0.14;

            // Every bar stands on the foot of the bars' own share of the plot,
            // which is the whole of it unless the waterfall is under them.
            let floor_y = VB_H * span;

            let bars = bars_shown.then(|| {
                bands
                    .iter()
                    .enumerate()
                    .map(|(band_index, band)| {
                        let db = folded.get(band_index).copied().unwrap_or(-floor as f32);
                        let slot_x = band.t_lo * VB_W;
                        let slot_width = (band.t_hi - band.t_lo) * VB_W;
                        let bar_width = (slot_width - gap).max(1.0);
                        let x = slot_x + (slot_width - bar_width) * 0.5;
                        let y = spectrum_y(db as f64) * span;

                        html! {
                            <rect
                                class="rta-bar"
                                x={x.to_string()}
                                y={y.to_string()}
                                width={bar_width.to_string()}
                                height={(floor_y - y).max(0.0).to_string()}
                                style={format!("fill: {}", magnitude_color(&bar_stops, db))}
                            />
                        }
                    })
                    .collect::<Html>()
            });

            // Where the two readings meet, drawn only when there are two. The
            // bars stand on this line and the newest row of the waterfall hangs
            // from it, so it is the present moment as well as a floor — and
            // without it the tallest bars and the loudest row read as one
            // picture that happens to change colour halfway down.
            let split = bars_shown && waterfall;

            let divide = split.then(|| {
                html! {
                    <line
                        class="rta-grid rta-plot-divide"
                        x1="0"
                        y1={floor_y.to_string()}
                        x2={VB_W.to_string()}
                        y2={floor_y.to_string()}
                    />
                }
            });

            // And the hand on that line. **How much of the plot each reading
            // gets is a decision, not a constant**: a waterfall is what you
            // want most of the box for while you are hunting a ring, and the
            // bars are what you want it for while you are riding a fader.
            // Double-clicking it puts the two back level, which is the way back
            // from a division dragged nearly shut — the same answer the dividers
            // between two docked boxes give.
            let seam = split.then(|| {
                html! {
                    <Seam
                        at={span}
                        min={SPLIT_MIN}
                        max={SPLIT_MAX}
                        title={self.l10n.text("rta-split")}
                        onseam={ctx.link().callback(Msg::Seam)}
                    />
                }
            });

            // The waterfall itself, under the grid and the cursor: it is the
            // ground the rest of the plot is read against, exactly as the bars
            // are drawn over the same lines. Painted in `paint_spectrogram`,
            // which is the whole of what this component does outside the
            // virtual DOM.
            //
            // **Its share is written here rather than in the stylesheet**, off
            // the very number the clock beside it is placed with: a rule saying
            // half and a label saying half are two places to say where the two
            // readings meet, and a picture whose axis has slipped off it is a
            // picture that lies quietly.
            let canvas = waterfall.then(|| {
                html! {
                    <canvas
                        ref={self.canvas_ref.clone()}
                        class="rta-spectrogram"
                        style={format!("top: {}%; height: {}%", span * 100.0, (1.0 - span) * 100.0)}
                    />
                }
            });

            // What a colour on it means, since colour is the only thing the
            // waterfall has to say a level with. Off the same stops the picture
            // is painted from: a key that disagreed with its picture would be
            // worse than none, and it would start disagreeing silently the
            // first time somebody moved the headroom.
            let key = waterfall.then(|| {
                html! {
                    <div class="rta-key">
                        <span class="rta-key-label">{fmt_level(-floor as f32)}</span>
                        <span
                            class="rta-key-ramp"
                            style={ramp_gradient(&self.analyzer.scheme.field(headroom, floor), floor)}
                        />
                        <span class="rta-key-label">{"0 dB"}</span>
                    </div>
                }
            });

            // Only what the owner handed down, which is the equalizer editor's own
            // curve over its own spectrum. The analyzer window draws none: it is
            // there to show what the signal *is*, and every analyzed channel's chain
            // laid over it made it a picture of what several unrelated equalizers
            // are doing instead: a wall of curves belonging to strips you were not
            // looking at, in colours that only meant which trace they came from.
            let explicit_overlay = (!ctx.props().equalizers.is_empty()).then(|| {
                html! {
                    <EqOverlay
                        plugins={ctx.props().equalizers.clone()}
                        rate={sample_rate as f32}
                        view={view}
                        color={"#4fc3f7".to_owned()}
                    />
                }
            });

            // Hover cursor + readout.
            let cursor = hover.map(|t| {
        let x = t * VB_W;
        html! { <line class="rta-cursor" x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H.to_string()} /> }
    });

            // The band the hover falls in: the one whose extent covers it, or the
            // last, since nothing lies beyond the right edge. A plot that has not
            // settled on a resolution yet has no bands to report at all.
            let hovered = hover.and_then(|t| {
                let last = bands.len().checked_sub(1)?;
                let index = bands.iter().position(|b| t < b.t_hi).unwrap_or(last);
                Some((index, bands.get(index)?))
            });

            let readout = match hovered {
                Some((bi, band)) => {
                    let rows = series.iter().map(|s| {
                    let db = s.db.get(bi).copied().unwrap_or(dsp::SILENCE_DB);
                    html! {
                        <div class="rta-readout-row">
                            <span class="rta-swatch" style={format!("background: {}", s.color)} />
                            <span class="rta-readout-name">{s.name.clone()}</span>
                            <span class="rta-readout-db">{fmt_level(db)}</span>
                        </div>
                    }
                });

                    html! {
                        <div class="rta-readout">
                            <div class="rta-readout-freq">{format!("{} – {}", fmt_freq(band.f_lo), fmt_freq(band.f_hi))}</div>
                            { for rows }
                        </div>
                    }
                }
                None => html! {
                    <div class="rta-readout rta-readout-idle">{self.l10n.text("rta-hover")}</div>
                },
            };

            let onmousemove = {
                let link = ctx.link().clone();
                let svg_ref = self.svg_ref.clone();
                Callback::from(move |e: MouseEvent| {
                    let Some(el) = svg_ref.cast::<Element>() else {
                        return;
                    };

                    // Measure the svg directly (client_x is viewport-relative), so the
                    // reading is correct no matter which child the event bubbled
                    // from. Yew's delegated dispatch makes `current_target` unreliable.
                    let rect = el.get_bounding_client_rect();
                    let w = rect.width();

                    if w > 0.0 {
                        let t = ((e.client_x() as f64 - rect.left()) / w).clamp(0.0, 1.0);
                        link.send_message(Msg::Hover(Some(t)));
                    }
                })
            };

            let onmouseleave = ctx.link().callback(|_: MouseEvent| Msg::Hover(None));
            let onplotdoubleclick = {
                let svg_ref = self.svg_ref.clone();
                let callback = ctx.props().onplotdoubleclick.clone();

                Callback::from(move |event: MouseEvent| {
                    let Some(svg) = svg_ref.cast::<Element>() else {
                        return;
                    };

                    let rect = svg.get_bounding_client_rect();
                    if rect.width() <= 0.0 || rect.height() <= 0.0 {
                        return;
                    }

                    let across = ((f64::from(event.client_x()) - rect.left()) / rect.width())
                        .clamp(0.0, 1.0);
                    let down = ((f64::from(event.client_y()) - rect.top()) / rect.height())
                        .clamp(0.0, 1.0);

                    callback.emit(PlotPoint {
                        freq: view.freq_at(across),
                        db: view.db_at(down),
                    });
                })
            };

            html! {
                <>
                    <div class="rta-plot-wrap" ondblclick={onplotdoubleclick}>
                        { canvas }
                        <svg
                            ref={self.svg_ref.clone()}
                            class="rta-plot"
                            tabindex="0"
                            viewBox={format!("0 0 {VB_W} {VB_H}")}
                            preserveAspectRatio="none"
                            {onmousemove}
                            {onmouseleave}
                        >
                            { db_grid }
                            { freq_grid }
                            { bars }
                            { divide }
                            { explicit_overlay }
                            { cursor }
                        </svg>
                        { db_labels }
                        { time_labels }
                        { for freq_labels }
                        { seam }
                        { readout }
                        // Last, so anything interactive an owner lays over the plot
                        // is on top of the readout rather than under it.
                        { ctx.props().overlay.as_ref().map(|overlay| overlay.emit(view)) }
                    </div>
                    { key }
                </>
            }
        };

        // How far down this plot reads. **A run of the ranges themselves, with
        // no chip standing for the setting**: what is lit is the range in
        // force, which is the setting's own answer until somebody presses
        // another, and pressing the lit one back is how a window goes back to
        // following it (see `Msg::SetRange`). A sixth chip would be a second
        // way of saying whichever of the five that is.
        //
        // The window's alone, like the run of readings beside it: an embedded
        // analyzer is one strip's picture inside somebody else's editor, and
        // the range it is read over is the surface's answer rather than that
        // editor's.
        let range_controls = ctx.props().target.is_none().then(|| {
            // The offered five, plus whatever this window is actually at when
            // that is none of them: a range can be typed now, and a run of chips
            // with none of them lit reads as the setting having been lost. The
            // chip-run spelling of `select::include_current`, and the reason
            // this run is on its way out — see `TODO.md`.
            let mut offered = RANGE_CHOICES.to_vec();

            if !offered.contains(&range) {
                let at = offered.partition_point(|&value| value < range);
                offered.insert(at, range);
            }

            let chips = offered
                .into_iter()
                .map(|next| {
                    let selected = range == next;
                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::SetRange(next));

                    html! {
                        <button
                            type="button"
                            class={classes!("chip", selected.then_some("selected"))}
                            data-test={format!("rta-range-{next}")}
                            aria-pressed={selected.to_string()}
                            {onclick}
                        >
                            {range_label(next)}
                        </button>
                    }
                })
                .collect::<Html>();

            html! {
                <div class="rta-ballistics">
                    <span class="rta-ballistics-label">{self.l10n.text("rta-range")}</span>
                    <div class="chips" role="group" aria-label="RTA range">
                        { chips }
                    </div>
                </div>
            }
        });

        let attack_controls = Attack::ALL.into_iter().map(|next| {
            let selected = self.attack == next;
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetAttack(next));

            html! {
                <button
                    type="button"
                    class={classes!("chip", selected.then_some("selected"))}
                    aria-pressed={selected.to_string()}
                    {onclick}
                >
                    {self.l10n.text(next.label())}
                </button>
            }
        });

        let release_controls = Release::ALL.into_iter().map(|next| {
            let selected = self.release == next;
            let onclick = ctx
                .link()
                .callback(move |_: MouseEvent| Msg::SetRelease(next));

            html! {
                <button
                    type="button"
                    class={classes!("chip", selected.then_some("selected"))}
                    aria-pressed={selected.to_string()}
                    {onclick}
                >
                    {self.l10n.text(next.label())}
                </button>
            }
        });

        // Which readings are showing. The window's alone: an embedded analyzer
        // is a *curve* over a spectrum, and a waterfall under a response curve
        // is two pictures of two different things sharing one frame.
        //
        // **One switch per reading, and no button standing for the pair.** They
        // are two readings of one signal and neither is the absence of the
        // other, so what each answers is whether it is drawn — a third chip
        // saying "both" would be the run restating what two of its own members
        // already say, and a press on it would be two answers given at once.
        // The same run the two ballistics beside it are, since it is the same
        // kind of question about the same plot.
        let view_controls = ctx.props().target.is_none().then(|| {
            let chips = RtaReading::ALL
                .into_iter()
                .map(|reading| {
                    let selected = self.mode.shows(reading);

                    // **The last reading standing cannot be switched off**: a
                    // plot drawing neither is not a reading of anything. It
                    // stays lit and stops answering, which is what it means —
                    // this is what is showing — where a dimmed one would say it
                    // was bypassed.
                    let only = self.mode.toggled(reading).is_none();

                    let onclick = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::ToggleReading(reading));

                    html! {
                        <button
                            type="button"
                            class={classes!("chip", selected.then_some("selected"))}
                            data-test={format!("rta-view-{}", reading.test_name())}
                            aria-pressed={selected.to_string()}
                            disabled={only}
                            title={only.then(|| self.l10n.text("rta-view-only"))}
                            {onclick}
                        >
                            {self.l10n.text(reading.label())}
                        </button>
                    }
                })
                .collect::<Html>();

            html! {
                <div class="rta-ballistics">
                    <span class="rta-ballistics-label">{self.l10n.text("rta-view")}</span>
                    <div class="chips" role="group" aria-label="RTA reading">
                        { chips }
                    </div>
                </div>
            }
        });

        // What the analyzer is drawing, listed under the plot so it can be read
        // off the panel and so a source can be dropped without going back to
        // find the strip it came from. An embedded analyzer is fixed to one
        // target and has nothing to list.
        let sources = ctx.props().target.is_none().then(|| {
            let rows = targets
                .iter()
                .map(|(target, _, name)| {
                    let target = *target;
                    let hidden = ctx.props().hidden.contains(&target);

                    // The swatch is the colour of the source's first trace, so a
                    // row and the trace it names are recognisably the same
                    // thing. A source that has not published a frame yet has no
                    // trace to take a colour from.
                    //
                    // Filtered out, it is the same colour drawn hollow — the
                    // row still says which trace it *would* be, which is what
                    // makes putting it back a decision rather than a guess.
                    let color = traces
                        .iter()
                        .position(|(t, ..)| *t == target)
                        .map(|i| PALETTE[i % PALETTE.len()])
                        .map(|color| {
                            if hidden {
                                format!("box-shadow: inset 0 0 0 1px {color}")
                            } else {
                                format!("background: {color}")
                            }
                        });

                    let onremove = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::RemoveSource(target));
                    let onfilter = ctx
                        .link()
                        .callback(move |_: MouseEvent| Msg::FilterSource(target));

                    let title = if hidden { "rta-show" } else { "rta-hide" };

                    html! {
                        <div
                            class={classes!("rta-source", hidden.then_some("rta-source-hidden"))}
                            data-test="rta-source"
                        >
                            // The swatch and the name are one press, and the
                            // bin is another beside it: a button inside a button
                            // is markup the browser takes apart, which is the
                            // same reason a tab carries its own close.
                            <button
                                class="rta-source-filter"
                                data-test="rta-source-filter"
                                aria-pressed={(!hidden).to_string()}
                                title={self.l10n.msg(title, &args([("name", name.as_str())]))}
                                onclick={onfilter}
                            >
                                <span class="rta-swatch" style={color} />
                                <span class="rta-source-name">{name.clone()}</span>
                            </button>
                            <button
                                class="rta-source-remove"
                                data-test="rta-source-remove"
                                title={self.l10n.msg("rta-stop", &args([("name", name.as_str())]))}
                                onclick={onremove}
                            >
                                <span class="icon x-mark" />
                            </button>
                        </div>
                    }
                })
                .collect::<Vec<_>>();

            // The panel stays open with nothing in it, so it has to say why it
            // is empty rather than just looking broken.
            if rows.is_empty() {
                return html! {
                    <div class="rta-sources rta-sources-empty">
                        {self.l10n.text("rta-empty")}
                    </div>
                };
            }

            html! { <div class="rta-sources">{ for rows }</div> }
        });

        html! {
            <div class={classes!("rta", ctx.props().target.is_some().then_some("rta-embedded"))}>
                <div class="rta-toolbar">
                    { view_controls }
                    <div class="rta-ballistics">
                        <span class="rta-ballistics-label">{self.l10n.text("meters-attack")}</span>
                        <div class="chips" role="group" aria-label="RTA bar attack time">
                            { for attack_controls }
                        </div>
                    </div>
                    <div class="rta-ballistics">
                        <span class="rta-ballistics-label">{self.l10n.text("meters-release")}</span>
                        <div class="chips" role="group" aria-label="RTA bar release time">
                            { for release_controls }
                        </div>
                    </div>
                    { range_controls }
                </div>
                {plot}
                {sources}
            </div>
        }
    }
}

impl Rta {
    /// Paint the waterfall, and only when there is something new to paint.
    ///
    /// **Imperative, and it has to be.** A row is a few hundred pixels and
    /// there are two hundred and forty rows: as SVG that is fifty thousand
    /// elements rebuilt sixty times a second, which is not a drawing, it is a
    /// document. The canvas is the whole of what this component does outside
    /// the virtual DOM, and it is why the picture is written here rather than
    /// in `view`.
    ///
    /// The bitmap is exactly one pixel per band per row and the element is
    /// stretched over the plot by the stylesheet, so what smooths the picture
    /// is the browser's own scaling — the same thing that makes the bars line
    /// up with the axis, since a band's index *is* its position across.
    fn paint_spectrogram(&mut self) {
        let Some(canvas) = self.canvas_ref.cast::<HtmlCanvasElement>() else {
            // Bars are showing, or the plot is still waiting. Forget what was
            // painted: the canvas that held it is gone, so the next one to
            // appear is blank however unchanged the history is.
            self.painted = None;
            return;
        };

        let history = self.spectrogram.borrow();

        if self.painted == Some(history.revision) {
            return;
        }

        let Some(width) = history
            .rows
            .front()
            .map(Vec::len)
            .filter(|&width| width > 0)
        else {
            return;
        };

        let height = SPECTROGRAM_ROWS;

        // Resizing a canvas clears it, so it is only ever done when the size
        // really moved — which is the resolution changing, and the history was
        // dropped with it.
        if canvas.width() != width as u32 {
            canvas.set_width(width as u32);
        }

        if canvas.height() != height as u32 {
            canvas.set_height(height as u32);
        }

        // Transparent where the waterfall has not filled yet, so a panel just
        // opened shows the plot's own ground below what it has seen rather than
        // eight seconds of black claiming to be silence.
        let mut rgba = vec![0u8; width * height * 4];
        // The ramp this window is painted from — the same one the key under the
        // plot is drawn off, and built once for the whole bitmap rather than
        // once per pixel.
        let floor = f64::from(self.range.unwrap_or(self.analyzer.range));
        let stops = self.analyzer.scheme.field(self.meters.headroom, floor);

        for (y, row) in history.rows.iter().enumerate().take(height) {
            for (x, &db) in row.iter().take(width).enumerate() {
                let [r, g, b] = ramp_color(&stops, db);
                let at = (y * width + x) * 4;
                rgba[at] = r;
                rgba[at + 1] = g;
                rgba[at + 2] = b;
                rgba[at + 3] = u8::MAX;
            }
        }

        let Ok(image) = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&rgba),
            width as u32,
            height as u32,
        ) else {
            return;
        };

        let Some(context) = canvas
            .get_context("2d")
            .ok()
            .flatten()
            .and_then(|context| context.dyn_into::<CanvasRenderingContext2d>().ok())
        else {
            return;
        };

        if context.put_image_data(&image, 0.0, 0.0).is_err() {
            return;
        }

        self.painted = Some(history.revision);
    }
}

fn target_name(global: &Global, l10n: &L10n, target: SampleTarget) -> AttrValue {
    match target {
        SampleTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .map(|port| AttrValue::from(port.name.clone()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-port")),
        SampleTarget::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .map(|bus| AttrValue::from(bus.name.clone()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-bus")),
        SampleTarget::BusInput { bus, port } => {
            let bus = global
                .buses()
                .borrow()
                .get(&bus)
                .map(|bus| AttrValue::from(bus.name.clone()))
                .unwrap_or_else(|| l10n.text("rta-unnamed-bus"));
            let port = global
                .ports()
                .borrow()
                .get(&port)
                .map(|port| port.name.clone());

            port.map(|port| AttrValue::from(format!("{bus} · {port}")))
                .unwrap_or(bus)
        }
        // Only ever reached if a plugin's spectrum is drawn somewhere that names
        // its sources, which its editor does not; and an output's meter is drawn
        // beside a name the matrix has already written.
        SampleTarget::Plugin { host, id } | SampleTarget::PluginOut { host, id, .. } => global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == id)
            .map(|p| AttrValue::from(p.kind.label()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-plugin")),
    }
}

/// Format a band level for the readout.
///
/// A band that has decayed to the analyzer's floor is not at some very small
/// level, it is silent, and saying so is both shorter and truer than the number
/// the floor happens to be.
fn fmt_level(db: f32) -> String {
    if db <= dsp::SILENCE_DB {
        "-∞ dB".to_owned()
    } else {
        format!("{db:.1} dB")
    }
}

/// Format a frequency compactly for axis labels and the readout.
fn fmt_freq(f: f64) -> String {
    if f >= 1000.0 {
        format!("{:.1} kHz", f / 1000.0)
    } else {
        format!("{f:.0} Hz")
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AnalyzerConfig, AnalyzerScheme, Attack, BAND1_OF_BAND2, Ballistics, BallisticsDisplay,
        DEFAULT_RANGE, Headroom, MAX_RANGE, MIN_RANGE, RANGE_CHOICES, ROW_SECONDS, Release,
        RtaReading, RtaView, SPECTROGRAM_ROWS, Spectrogram, Viewport, analyzer_bands,
        bands_for_width, magnitude_color, ramp_color, ramp_gradient,
    };
    use api::{PortId, SampleTarget};

    /// The range every assertion below that is not about the setting is written
    /// at: the one livemix comes up with, and the one the plot has always been
    /// drawn over.
    const FLOOR_DB: f64 = 54.0;

    /// How far a tenth of a second moves a value at the rates below.
    ///
    /// Worked out from the display rather than written down as decibels. A rate
    /// is a *time to cross the whole display* (see `ballistics`), so what a
    /// tenth of a second is worth depends on the range the plot is read over,
    /// and that is a visual decision, which has moved before and took these
    /// expectations with it. Both rates named here happen to be 0.6 s, but they
    /// are two different settings on two different enums, so they are stated
    /// twice.
    const RELEASE_MEDIUM: f32 = (FLOOR_DB / 0.6 * 0.1) as f32;
    const ATTACK_SLOW: f32 = (FLOOR_DB / 0.6 * 0.1) as f32;

    #[test]
    fn release_falls_at_the_selected_rate() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = BallisticsDisplay::default();
        let ballistics = Ballistics::new(Attack::Fast, Release::Medium);

        assert_eq!(
            display.apply((target, 0), vec![-30.0], 0.0, ballistics, FLOOR_DB as f32),
            vec![-30.0]
        );

        // A fast attack has no rate at all: it is wherever the level is.
        assert_eq!(
            display.apply((target, 0), vec![-20.0], 0.1, ballistics, FLOOR_DB as f32),
            vec![-20.0]
        );

        // Falling is rated, so a tenth of a second gets one step of the way
        // towards the level rather than to it.
        assert_eq!(
            display.apply((target, 0), vec![-40.0], 0.1, ballistics, FLOOR_DB as f32),
            vec![-20.0 - RELEASE_MEDIUM]
        );
    }

    #[test]
    fn attack_rises_at_the_selected_rate() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = BallisticsDisplay::default();
        let ballistics = Ballistics::new(Attack::Slow, Release::Medium);

        assert_eq!(
            display.apply((target, 0), vec![-50.0], 0.0, ballistics, FLOOR_DB as f32),
            vec![-50.0]
        );

        // Well short of the level it is climbing towards: a slow attack takes
        // the whole display in 0.6 s, and this is a tenth of a second of it.
        assert_eq!(
            display.apply((target, 0), vec![-10.0], 0.1, ballistics, FLOOR_DB as f32),
            vec![-50.0 + ATTACK_SLOW]
        );
    }

    /// Each series keeps its own displayed levels, so one trace moving cannot
    /// drag another with it.
    #[test]
    fn series_are_held_apart_by_their_key() {
        let target = SampleTarget::Port { id: PortId::new(1) };
        let mut display = BallisticsDisplay::default();
        let ballistics = Ballistics::new(Attack::Fast, Release::Medium);

        display.apply((target, 0), vec![-10.0], 0.0, ballistics, FLOOR_DB as f32);
        display.apply((target, 1), vec![-50.0], 0.0, ballistics, FLOOR_DB as f32);

        // Each falls one step from where *it* was, rather than from where the
        // other one was, which is the whole of what a key is for here.
        assert_eq!(
            display.apply((target, 0), vec![-60.0], 0.1, ballistics, FLOOR_DB as f32),
            vec![-10.0 - RELEASE_MEDIUM]
        );
        assert_eq!(
            display.apply((target, 1), vec![-60.0], 0.1, ballistics, FLOOR_DB as f32),
            vec![-50.0 - RELEASE_MEDIUM]
        );
    }

    /// Written against the thresholds rather than against particular decibels.
    /// Where the bands sit is a visual decision: it has moved once already,
    /// which left every line of this test asserting a colour for a level that
    /// was no longer a threshold or a midpoint of anything. It is a *setting*
    /// now, so it is asked of every answer rather than of the default.
    #[test]
    fn magnitude_colour_uses_thresholds_and_smooth_transitions() {
        for headroom in Headroom::ALL {
            for range in RANGE_CHOICES {
                let stops = AnalyzerScheme::Level.bars(headroom, f64::from(range));
                let band2 = headroom.db();
                let band1 = band2 * BAND1_OF_BAND2;

                // The three stops the ramp is built from.
                assert_eq!(magnitude_color(&stops, band1), "rgb(45, 137, 255)");
                assert_eq!(magnitude_color(&stops, band2), "rgb(255, 152, 0)");
                assert_eq!(magnitude_color(&stops, 0.0), "rgb(244, 52, 52)");

                // Nothing below the first stop is bluer than blue.
                assert_eq!(magnitude_color(&stops, band1 - 10.0), "rgb(45, 137, 255)");

                // And halfway between two stops is the two of them mixed, which
                // is what "smooth" is being asserted about.
                assert_eq!(
                    magnitude_color(&stops, (band1 + band2) / 2.0),
                    "rgb(150, 145, 128)"
                );
                assert_eq!(magnitude_color(&stops, band2 / 2.0), "rgb(250, 102, 26)");
            }
        }
    }

    /// **A bar's colour is a fact about the signal, not about the picture.**
    /// It is a qualifier on a height, so where it turns is the headroom and
    /// twice it — and expanding the range under the plot changes how tall the
    /// bar is drawn without changing what its colour is saying. The waterfall's
    /// ramp is the opposite and is asserted so below: it has nothing but colour,
    /// so it has to spend all of it on whatever range is being read.
    #[test]
    fn expanding_the_range_leaves_the_bars_colour_where_it_was() {
        for headroom in Headroom::ALL {
            let narrow = AnalyzerScheme::Level.bars(headroom, f64::from(MIN_RANGE));
            let wide = AnalyzerScheme::Level.bars(headroom, f64::from(MAX_RANGE));

            assert_eq!(narrow, wide);
        }
    }

    /// **Every scheme reaches from the floor to full scale**, whichever range
    /// the plot is read over: a ramp that stopped short would paint the quietest
    /// part of an expanded plot in a colour that no longer meant the bottom of
    /// it, and one that ran past would spend colours nothing on the picture can
    /// reach.
    #[test]
    fn every_scheme_spans_the_range_it_is_drawn_over() {
        for scheme in AnalyzerScheme::ALL {
            for headroom in Headroom::ALL {
                // The two bounds as well as the five offered: a range is typed
                // now, so the ends of what may be typed are exactly where a ramp
                // that did not span its plot would first show.
                for range in RANGE_CHOICES.into_iter().chain([MIN_RANGE, MAX_RANGE]) {
                    let floor = f64::from(range);
                    let stops = scheme.field(headroom, floor);

                    assert_eq!(
                        stops.first().map(|&(db, _)| db),
                        Some(-floor as f32),
                        "{scheme:?} does not start at the floor of {range:?}"
                    );
                    assert_eq!(
                        stops.last().map(|&(db, _)| db),
                        Some(0.0),
                        "{scheme:?} does not reach full scale"
                    );

                    // And it only ever climbs, so two levels never land on the
                    // one colour by the ramp doubling back.
                    assert!(
                        stops.windows(2).all(|pair| pair[0].0 < pair[1].0),
                        "{scheme:?} doubles back over {range:?} at {headroom:?}"
                    );
                }
            }
        }
    }

    /// **The default is what livemix has always drawn.** A setting that moved
    /// the picture before anybody touched it would be a redesign wearing a
    /// setting's clothes, and the ballistics above are written against this
    /// number as well.
    #[test]
    fn the_shipped_range_is_the_one_the_plot_was_drawn_at() {
        assert_eq!(f64::from(AnalyzerConfig::default().range), FLOOR_DB);
        assert_eq!(AnalyzerConfig::default().range, DEFAULT_RANGE);
    }

    /// A stored payload comes back as what was stored. Worth its own test
    /// because what it guards is a *row*: an envelope this build cannot read
    /// falls back to the defaults, which looks exactly like a setting nobody
    /// has touched.
    #[test]
    fn analyzer_settings_survive_being_stored() {
        // A range that is none of the offered five, because that is the case a
        // stored *number* had to be able to carry and a stored enum could not.
        let config = AnalyzerConfig {
            range: 66,
            scheme: AnalyzerScheme::Mono,
        };

        let payload = config.encode().expect("the settings to encode");

        assert_eq!(AnalyzerConfig::decode(&payload), Some(config));
    }

    /// **What may be typed is held to livemix's own bounds**, and the offered
    /// answers have to be inside them: a choice on the list that the field
    /// beside it would refuse is a row that disagrees with itself.
    #[test]
    fn every_offered_range_is_one_that_could_be_typed() {
        for range in RANGE_CHOICES {
            assert!(
                (MIN_RANGE..=MAX_RANGE).contains(&range),
                "{range} is offered and cannot be typed"
            );
        }

        assert!(RANGE_CHOICES.contains(&DEFAULT_RANGE));

        // The deepest is where everything else calls silence: past it a plot
        // spends its height on a region that is zero by definition.
        assert_eq!(f64::from(MAX_RANGE), -f64::from(dsp::SILENCE_DB));

        // **And the shallowest clears every headroom**, or a plot could be set
        // shallower than the level its own colours turn at — which would put
        // that turn off the bottom of the scale and paint the whole picture in
        // one band, one setting quietly cancelling the other.
        for headroom in Headroom::ALL {
            assert!(
                f64::from(MIN_RANGE) > -f64::from(headroom.db()),
                "a plot may be set to {MIN_RANGE} dB, which is above the {headroom:?} turn"
            );
        }
    }

    #[test]
    fn native_bands_are_contiguous_in_frequency_and_display_space() {
        let view = Viewport {
            width: 1000.0,
            height: 300.0,
            f_min: 0.0,
            f_max: 24_000.0,
            zero_fraction: 1.0 / api::DEFAULT_SPECTRUM_BANDS as f64,
            floor_db: FLOOR_DB,
            ceiling_db: 0.0,
        };
        let ranges = (0..api::DEFAULT_SPECTRUM_BANDS)
            .map(|index| api::spectrum_band(index, api::DEFAULT_SPECTRUM_BANDS, 48_000))
            .collect::<Vec<_>>();
        let bands = analyzer_bands(&view, &ranges);

        assert_eq!(bands.first().map(|band| band.f_lo), Some(0.0));
        assert_eq!(bands.last().map(|band| band.f_hi), Some(24_000.0));
        assert!(bands.windows(2).all(|pair| {
            (pair[0].f_hi - pair[1].f_lo).abs() < 0.01 && (pair[0].t_hi - pair[1].t_lo).abs() < 1e-9
        }));
    }

    /// A row is a slice of time, and what happens inside it is folded into it.
    #[test]
    fn a_waterfall_row_is_a_slice_of_time() {
        let mut waterfall = Spectrogram::default();

        // Nothing is committed until a row's worth of time has passed, so a
        // panel rendering at sixty frames a second does not lay down sixty
        // lines of the same moment.
        waterfall.advance(&[-40.0], ROW_SECONDS * 0.4);
        assert!(waterfall.rows.is_empty());

        // The loudest thing that happened inside the row is what the row says.
        // A transient shorter than a line still marks the line it fell in,
        // which is the whole reason a waterfall is worth looking at.
        waterfall.advance(&[-6.0], ROW_SECONDS * 0.4);
        waterfall.advance(&[-40.0], ROW_SECONDS * 0.4);

        assert_eq!(waterfall.rows.front().map(Vec::as_slice), Some(&[-6.0][..]));
        assert_eq!(waterfall.rows.len(), 1);
    }

    /// Newest first, and no deeper than the picture it is drawn into.
    #[test]
    fn a_waterfall_is_bounded_and_ordered_newest_first() {
        let mut waterfall = Spectrogram::default();

        for step in 0..SPECTROGRAM_ROWS + 20 {
            waterfall.advance(&[-(step as f32)], ROW_SECONDS);
        }

        assert_eq!(waterfall.rows.len(), SPECTROGRAM_ROWS);

        // The front is the last thing that happened; the back is the oldest
        // row still in the picture, and everything before it has fallen off.
        let newest = -((SPECTROGRAM_ROWS + 19) as f32);
        let oldest = -((20) as f32);

        assert_eq!(
            waterfall.rows.front().map(Vec::as_slice),
            Some(&[newest][..])
        );
        assert_eq!(
            waterfall.rows.back().map(Vec::as_slice),
            Some(&[oldest][..])
        );
    }

    /// **A resolution change takes the history with it.** The bands are asked
    /// for again whenever the panel is resized, and rows ruled differently from
    /// each other put one frequency in a different place on every line — which
    /// is worse than an empty picture and takes a few seconds to look wrong.
    #[test]
    fn resizing_the_panel_drops_what_was_ruled_at_the_old_resolution() {
        let mut waterfall = Spectrogram::default();

        waterfall.advance(&[-10.0, -20.0], ROW_SECONDS);
        assert_eq!(waterfall.rows.len(), 1);

        waterfall.advance(&[-10.0, -20.0, -30.0], ROW_SECONDS);

        assert_eq!(waterfall.rows.len(), 1);
        assert_eq!(waterfall.rows.front().map(Vec::len), Some(3));
    }

    /// The waterfall's ramp runs from the plot's own dark and turns hot exactly
    /// where the bars beside it do — the configured headroom, which is what
    /// every meter on the desk calls "close to clipping".
    ///
    /// Asked of every scheme and every range, not of the default of either: this
    /// is what a colour on the waterfall *means*, and it has to go on meaning it
    /// wherever the two settings are left.
    #[test]
    fn the_temperature_ramp_turns_where_the_headroom_is() {
        for scheme in AnalyzerScheme::ALL {
            for headroom in Headroom::ALL {
                // **The offered ranges only, and not the bounds either side of
                // them.** `field` holds the turn inside the plot on purpose
                // (`hot.clamp`), so a -6 dB headroom on a plot reading 144 dB is
                // pulled down to -7.2 rather than drawn a hair off the ceiling.
                // That is the designed answer and not a turn in the wrong place;
                // what it means is that this assertion only holds where the two
                // settings are far enough apart for no clamping to happen, which
                // is every pairing livemix *offers*.
                //
                // The bounds are exercised by
                // `every_scheme_spans_the_range_it_is_drawn_over`, which asks
                // the question that does hold everywhere: that the ramp still
                // reaches both ends and never doubles back.
                for range in RANGE_CHOICES {
                    let floor = f64::from(range);
                    let stops = scheme.field(headroom, floor);

                    // Silence is the ground. A spectrogram has nothing but
                    // colour to say a level with, so anything else here is a
                    // solid sheet with the loud parts merely different.
                    assert_eq!(ramp_color(&stops, -floor as f32), [0, 0, 0]);

                    // Full scale is the top of the ramp.
                    assert_eq!(
                        ramp_color(&stops, 0.0),
                        stops.last().expect("a ramp to have an end").1
                    );

                    // And the turn lands on the stop it was placed at, whichever
                    // headroom is set — which is the half of this that a fixed
                    // ramp would get wrong the moment somebody moved it. Read
                    // off the stops rather than written out, since which colour
                    // that is is the ramp's business and this is about *where*
                    // it falls.
                    assert_eq!(
                        ramp_color(&stops, headroom.db()),
                        stops[3].1,
                        "the turn is not at the headroom for {headroom:?}"
                    );

                    // **The ramp only ever gets brighter.** A spectrogram says
                    // level with brightness before it says it with hue — hue is
                    // what tells two loud things apart, brightness is what says
                    // they are loud — so a ramp that dipped anywhere would draw
                    // a quiet band as though it were louder than the one beside
                    // it.
                    let luminance = |[r, g, b]: [u8; 3]| {
                        0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
                    };

                    let mut previous = -1.0;

                    for step in 0..=floor as i32 {
                        let db = -(floor as f32) + step as f32;
                        let next = luminance(ramp_color(&stops, db));

                        assert!(
                            next >= previous,
                            "{scheme:?} dips at {db} dB for {headroom:?}: {previous} then {next}"
                        );

                        previous = next;
                    }
                }
            }
        }
    }

    /// The key under the plot is built from the very stops the picture is
    /// painted from, so the two cannot come to disagree — and where each of
    /// them lands on that key is worked out from the range the plot is being
    /// read over, which is the one thing a ramp in decibels does not carry.
    #[test]
    fn the_key_is_the_same_ramp_the_picture_is_painted_from() {
        for scheme in AnalyzerScheme::ALL {
            for headroom in Headroom::ALL {
                // The two bounds as well as the five offered: a range is typed
                // now, so the ends of what may be typed are exactly where a ramp
                // that did not span its plot would first show.
                for range in RANGE_CHOICES.into_iter().chain([MIN_RANGE, MAX_RANGE]) {
                    let floor = f64::from(range);
                    let stops = scheme.field(headroom, floor);
                    let gradient = ramp_gradient(&stops, floor);

                    for &(db, [r, g, b]) in &stops {
                        let at = ((f64::from(db) + floor) / floor).clamp(0.0, 1.0);
                        let stop = format!("rgb({r}, {g}, {b}) {:.1}%", at * 100.0);

                        assert!(
                            gradient.contains(&stop),
                            "the key is missing {stop}: {gradient}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rendered_width_selects_a_bounded_quantized_resolution() {
        assert_eq!(bands_for_width(96.0), api::MIN_SPECTRUM_BANDS);
        assert_eq!(bands_for_width(380.0), 64);
        assert_eq!(bands_for_width(10_000.0), api::MAX_SPECTRUM_BANDS);
    }

    /// **A reading takes all of the plot or none of it, and the two of them
    /// together take it all between them.** Every position measured down the
    /// picture — the bars' feet, the decibel grid, the waterfall's top edge and
    /// its clock — is placed from this one number, so a reading that was drawn
    /// somewhere its own axis is not would be a picture that lies quietly.
    #[test]
    fn the_two_readings_divide_the_plot_between_them() {
        for view in [RtaView::Bars, RtaView::Both, RtaView::Spectrogram] {
            let span = view.span(None);

            for reading in RtaReading::ALL {
                let drawn = match reading {
                    RtaReading::Bars => span > 0.0,
                    RtaReading::Spectrogram => span < 1.0,
                };

                assert_eq!(
                    view.shows(reading),
                    drawn,
                    "{view:?} says it shows {reading:?} and gives it no room"
                );
            }
        }

        assert_eq!(RtaView::Bars.span(None), 1.0);
        assert_eq!(RtaView::Spectrogram.span(None), 0.0);

        // Unset is even. It is what two readings of one signal are worth until
        // somebody has said otherwise, and it is what a double-click on the
        // seam puts back.
        assert_eq!(RtaView::Both.span(None), 0.5);
    }

    /// **A division dragged shut would hide a reading**, and what is hidden
    /// here is not a panel with a handle on it but half of a picture: the run
    /// of chips would go on saying that both are showing.
    #[test]
    fn a_seam_cannot_be_dragged_over_either_reading() {
        for at in [-1.0, 0.0, 0.01, 1.0, 2.0] {
            let span = RtaView::Both.span(Some(at));

            assert!(
                span > 0.0 && span < 1.0,
                "a split of {at} leaves a reading nothing: {span}"
            );
        }
    }

    /// **Neither reading is the absence of the other, and the plot has to draw
    /// one of them.** Two switches over three answers: every press moves to
    /// another of the three, except the one that would leave the plot empty,
    /// which is refused rather than obeyed.
    #[test]
    fn the_last_reading_standing_cannot_be_switched_off() {
        assert_eq!(RtaView::Bars.toggled(RtaReading::Bars), None);
        assert_eq!(
            RtaView::Spectrogram.toggled(RtaReading::Spectrogram),
            None,
            "the waterfall alone can be switched off"
        );

        // And every other press is a reading joining or leaving the one that
        // stays, which between them is the whole of what the two switches can
        // say.
        assert_eq!(
            RtaView::Bars.toggled(RtaReading::Spectrogram),
            Some(RtaView::Both)
        );
        assert_eq!(
            RtaView::Spectrogram.toggled(RtaReading::Bars),
            Some(RtaView::Both)
        );
        assert_eq!(
            RtaView::Both.toggled(RtaReading::Bars),
            Some(RtaView::Spectrogram)
        );
        assert_eq!(
            RtaView::Both.toggled(RtaReading::Spectrogram),
            Some(RtaView::Bars)
        );
    }
}
