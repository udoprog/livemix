//! The realtime analyzer (RTA) panel.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};

use api::{BusId, ChainHost, Insertion, PortId, SampleTarget, ValueExt};
use musli::{Decode, Encode};
use sockel::{Align, Gap, Justify, cluster, stack};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{Clamped, JsCast, UnwrapThrowExt};
use web_sys::{
    CanvasRenderingContext2d, Element, HtmlCanvasElement, ImageData, MouseEvent, ResizeObserver,
};
use yew::prelude::*;

use crate::class;
use crate::components::ballistics::{Attack, Ballistics, FrameClock, Release};
use crate::components::plugin_curve::{EqOverlay, Viewport};
use crate::components::seam::{Seam, Seamed};
use crate::components::{
    AnalyzerMenu, BarHost, Headroom, MeterConfig, RelatedItem, RelatedToolbar, Toggle,
};
use crate::ctx::link_ctx;
use crate::l10n::{Phrases, args};
use crate::state::{Change, Listener};
use crate::ui::ContextMenu;
use crate::{Global, GlobalSamples};

/// Plot viewBox. The plot fills the whole box (`preserveAspectRatio="none"`), so
/// a pointer's horizontal fraction maps linearly onto this width.
const VB_W: f64 = 1000.0;
const VB_H: f64 = 300.0;

/// The two extents as an attribute spells them. The grid draws a line per
/// division on every frame, and `f64::to_string` allocates each time.
const VB_W_TEXT: &str = "1000";
const VB_H_TEXT: &str = "300";

/// Where a trace's colour ramp turns, as a multiple of the configured headroom.
const BAND1_OF_BAND2: f32 = 2.0;

/// Stored under the database's `analyzer` config key. Bumped only if the shape
/// changes incompatibly; an unrecognized version falls back to the defaults
/// rather than to a half-read setting.
const ANALYZER_VERSION: u32 = 1;

/// JSON envelope for [`AnalyzerConfig`].
#[derive(Debug, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
struct StoredAnalyzer {
    version: u32,
    #[musli(skip_default, default = default_range)]
    range: AnalyzerRange,
    #[musli(skip_default)]
    scheme: AnalyzerScheme,
}

fn default_range() -> AnalyzerRange {
    DEFAULT_RANGE
}

/// How every analyzer on the surface is read: how far down its plot reaches,
/// and the ramp the levels on it are coloured against.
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
pub(crate) type AnalyzerRange = u32;

/// The ranges offered by name, in the order they are read: shallowest first, so
/// the list runs the way the plot deepens.
pub(crate) const RANGE_CHOICES: [AnalyzerRange; 5] = [36, 54, 72, 96, 120];

/// What livemix draws before anybody has said otherwise.
pub(crate) const DEFAULT_RANGE: AnalyzerRange = 54;

/// What a typed range is held to.
pub(crate) const MIN_RANGE: AnalyzerRange = 30;
pub(crate) const MAX_RANGE: AnalyzerRange = -dsp::SILENCE_DB as AnalyzerRange;

/// What a range reads as, wherever one is named.
pub(crate) fn range_label(range: AnalyzerRange) -> AttrValue {
    AttrValue::from(format!("-{range} dB"))
}

/// A colour ramp, as the levels it turns at paired with the colour it reaches
/// there.
type Ramp = Vec<(f32, [u8; 3])>;

/// What the levels on an analyzer are coloured by.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[musli(Text, name_all = "kebab-case")]
pub(crate) enum AnalyzerScheme {
    #[default]
    Level,
    Heat,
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
            Self::Level => {
                let band2 = headroom.db();
                let band1 = band2 * BAND1_OF_BAND2;

                vec![
                    (band1, [45, 137, 255]),
                    (band2, [255, 152, 0]),
                    (0.0, [244, 52, 52]),
                ]
            }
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
    fn field(self, headroom: Headroom, floor: f64) -> Ramp {
        let floor = floor as f32;

        let hot = headroom.db().clamp(-floor * 0.95, -floor * 0.05);

        let under = |amount: f32| -floor + (hot + floor) * amount;

        let colors: [[u8; 3]; 6] = match self {
            Self::Level | Self::Heat => [
                [0, 0, 0],
                [24, 15, 82],
                [104, 26, 122],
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
const LABEL_EDGE_FRACTION: f64 = 0.94;

/// A generous width per character of a frequency label at the detail size,
/// so an estimate errs toward dropping a label rather than overlapping it.
const LABEL_CHAR_PX: f64 = 7.5;

/// How far an edge label is inset from its mark, matching the stylesheet.
const LABEL_INSET_PX: f64 = 4.0;

/// The least clear space kept between two neighbouring frequency labels.
const LABEL_GAP_PX: f64 = 8.0;

/// Where a frequency label hangs from its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LabelAnchor {
    Start,
    Middle,
    End,
}

impl LabelAnchor {
    /// The anchor for a mark `fraction` of the way across the plot.
    fn of(f: f64, fraction: f64) -> Self {
        if f == 0.0 {
            Self::Start
        } else if fraction >= LABEL_EDGE_FRACTION {
            Self::End
        } else {
            Self::Middle
        }
    }

    fn class(self) -> Option<&'static str> {
        match self {
            Self::Start => Some(class::RTA_FREQUENCY_LABEL_START),
            Self::Middle => None,
            Self::End => Some(class::RTA_FREQUENCY_LABEL_END),
        }
    }

    /// The horizontal pixel extent of a label `text_px` wide hung from a mark
    /// at `x_px`.
    fn span(self, x_px: f64, text_px: f64) -> (f64, f64) {
        match self {
            Self::Start => (x_px + LABEL_INSET_PX, x_px + LABEL_INSET_PX + text_px),
            Self::Middle => (x_px - text_px / 2.0, x_px + text_px / 2.0),
            Self::End => (x_px - LABEL_INSET_PX - text_px, x_px - LABEL_INSET_PX),
        }
    }
}

/// Which of the frequency labels, given left to right as their fraction across
/// the plot, anchor and text, fit on a plot `width` pixels wide. A label that
/// would run into the last one kept is dropped, so a narrow plot thins its axis
/// instead of drawing labels over each other.
fn fitting_labels(width: f64, labels: &[(f64, LabelAnchor, &str)]) -> Vec<bool> {
    let mut end = f64::NEG_INFINITY;

    labels
        .iter()
        .map(|&(fraction, anchor, text)| {
            let text_px = text.chars().count() as f64 * LABEL_CHAR_PX;
            let (lo, hi) = anchor.span(fraction * width, text_px);
            let fits = lo >= end + LABEL_GAP_PX && lo >= 0.0 && hi <= width;

            if fits {
                end = hi;
            }

            fits
        })
        .collect()
}

/// Every analyzer trace's displayed levels, moved under the shared ballistics.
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
            (Self::Bars, RtaReading::Bars) | (Self::Spectrogram, RtaReading::Spectrogram) => None,
        }
    }

    /// How much of the plot's height the bars are drawn into, measured from the
    /// top. **The one place the division is decided**: the bars, the decibel
    /// grid and its labels are scaled by it, the waterfall and its clock take
    /// what is left, and a second number anywhere would be the two readings
    /// disagreeing about where they meet.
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
    rows: VecDeque<Vec<f32>>,
    pending: Vec<f32>,
    filled: f32,
    revision: u64,
}

impl Spectrogram {
    /// Fold one frame's levels in, committing a row each time its time passes.
    fn advance(&mut self, levels: &[f32], elapsed: f32) {
        if levels.is_empty() {
            return;
        }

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
    Changed,
    Reconnected,
    SetL10n(Phrases),
    SetSamples(GlobalSamples),
    SetMeters(MeterConfig),
    Hover(Option<f64>),
    SetAnalyzer(AnalyzerConfig),
    SetAttack(Attack),
    SetRelease(Release),
    SetRange(AnalyzerRange),
    SetScheme(AnalyzerScheme),
    ViewMenu(bool),
    Resize(f64),
    RemoveSource(SampleTarget),
    FilterSource(SampleTarget),
    ToggleReading(RtaReading),
    Seam(Seamed),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    #[prop_or_default]
    pub(crate) floating: bool,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
    #[prop_or_default]
    pub(crate) target: Option<SampleTarget>,
    #[prop_or_default]
    pub(crate) insertion: Insertion,
    #[prop_or_default]
    pub(crate) equalizers: Vec<crate::state::Plugin>,
    #[prop_or_default]
    pub(crate) sample_rate: f32,
    #[prop_or_default]
    pub(crate) ceiling_db: f64,
    #[prop_or_default]
    pub(crate) floor_db: Option<f64>,
    #[prop_or_default]
    pub(crate) overlay: Option<Callback<Viewport, Html>>,
    #[prop_or_default]
    pub(crate) onplotdoubleclick: Callback<PlotPoint>,
    #[prop_or_default]
    pub(crate) attack: Option<Attack>,
    #[prop_or_default]
    pub(crate) onattack: Callback<Attack>,
    #[prop_or_default]
    pub(crate) release: Option<Release>,
    #[prop_or_default]
    pub(crate) onrelease: Callback<Release>,
    #[prop_or_default]
    pub(crate) hidden: BTreeSet<SampleTarget>,
    #[prop_or_default]
    pub(crate) onfilter: Callback<SampleTarget>,
    #[prop_or_default]
    pub(crate) mode: Option<RtaView>,
    #[prop_or_default]
    pub(crate) onview: Callback<RtaView>,
    #[prop_or_default]
    pub(crate) split: Option<f64>,
    #[prop_or_default]
    pub(crate) onsplit: Callback<Option<f64>>,
}

pub(crate) struct Rta {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    _ports: Listener<Change<PortId>>,
    _buses: Listener<Change<BusId>>,
    _plugins: Listener<Change<ChainHost>>,
    _connection: Listener<()>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    meters: MeterConfig,
    _meters_handle: Option<ContextHandle<MeterConfig>>,
    analyzer: AnalyzerConfig,
    _analyzer_handle: Option<ContextHandle<AnalyzerConfig>>,
    hover: Option<f64>,
    svg_ref: NodeRef,
    canvas_ref: NodeRef,
    attack: Attack,
    release: Release,
    view_menu: bool,
    view_ref: NodeRef,
    mode: RtaView,
    split: Option<f64>,
    displayed: RefCell<BallisticsDisplay>,
    spectrogram: RefCell<Spectrogram>,
    painted: Option<u64>,
    view_id: u32,
    requested_bands: usize,
    plot_width: Option<f64>,
    registered: bool,
    resize_observer: Option<ResizeObserver>,
    resize_callback: Option<Closure<dyn FnMut()>>,
}

impl Component for Rta {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let link = ctx.link();
        let _ports = global.on_ports(link.callback(|_| Msg::Changed));
        let _buses = global.on_buses(link.callback(|_| Msg::Changed));
        let _plugins = global.on_plugins(link.callback(|_| Msg::Changed));
        let _connection = global.on_connection(link.callback(|()| Msg::Reconnected));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));
        let (samples, _samples_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetSamples));
        let (meters, _meters_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetMeters));
        let (analyzer, _analyzer_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetAnalyzer));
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
            view_menu: false,
            view_ref: NodeRef::default(),
            mode: ctx.props().mode.unwrap_or_default(),
            split: ctx.props().split,
            displayed: RefCell::new(BallisticsDisplay::default()),
            spectrogram: RefCell::new(Spectrogram::default()),
            painted: None,
            view_id: NEXT_VIEW_ID.fetch_add(1, Ordering::Relaxed),
            requested_bands: api::DEFAULT_SPECTRUM_BANDS,
            plot_width: None,
            registered: false,
            resize_observer: None,
            resize_callback: None,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::Changed => {}
            Msg::Reconnected => {
                self.registered = false;

                if let Some(element) = self.svg_ref.cast::<Element>() {
                    ctx.link()
                        .send_message(Msg::Resize(element.get_bounding_client_rect().width()));
                }
            }
            Msg::SetL10n(l10n) => self.l10n = l10n,
            Msg::SetSamples(samples) => self.samples = samples,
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
                return self.store(AnalyzerConfig {
                    range,
                    ..self.analyzer
                });
            }
            Msg::SetScheme(scheme) => {
                return self.store(AnalyzerConfig {
                    scheme,
                    ..self.analyzer
                });
            }
            Msg::ViewMenu(open) => {
                if self.view_menu == open {
                    return false;
                }

                self.view_menu = open;
            }
            Msg::Resize(width) => {
                let resized = self.plot_width != Some(width);
                self.plot_width = Some(width);
                let bands = bands_for_width(width);

                if self.registered && bands == self.requested_bands {
                    return resized;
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
                match target {
                    SampleTarget::Port { id } => self.global.set_port_analyze(id, false),
                    SampleTarget::Bus { id } => self.global.set_bus_analyze(id, false),
                    SampleTarget::BusInput { bus, port } => {
                        self.global.set_bus_input_analyze(bus, port, false)
                    }
                    SampleTarget::Plugin { .. }
                    | SampleTarget::PluginOut { .. }
                    | SampleTarget::PluginIn { .. }
                    | SampleTarget::ChainIn { .. }
                    | SampleTarget::ChainOut { .. }
                    | SampleTarget::Arriving { .. }
                    | SampleTarget::Tap { .. } => {}
                }

                return false;
            }
            Msg::FilterSource(target) => {
                ctx.props().onfilter.emit(target);
                return false;
            }
            Msg::ToggleReading(reading) => {
                let Some(mode) = self.mode.toggled(reading) else {
                    return false;
                };

                self.mode = mode;

                self.painted = None;
                ctx.props().onview.emit(mode);
            }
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
            self.painted = None;
        }

        if ctx.props().split != old.split {
            self.split = ctx.props().split;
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

        self.global.remove_analyzer_view(self.view_id);
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let global = &self.global;
        let samples = &self.samples;

        let hover = self.hover;

        let floor = f64::from(self.analyzer.range);
        let labelled = ctx.props().floor_db.unwrap_or(floor);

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
                        p.meter.primary(),
                        AttrValue::from(p.name.clone()),
                    ));
                }
            }

            for b in buses.values() {
                if b.analyze {
                    targets.push((
                        SampleTarget::Bus { id: b.id },
                        b.meter.primary(),
                        AttrValue::from(b.name.clone()),
                    ));
                }

                let mut links: Vec<_> = b
                    .inputs
                    .iter()
                    .filter(|(_, l)| l.enabled && l.analyze)
                    .map(|(&port, l)| (port, l.meter))
                    .collect();

                links.sort();

                for (port, meter) in links {
                    let name = AttrValue::from(match ports.get(&port) {
                        Some(from) => format!("{}: {}", b.name, from.name),
                        None => b.name.clone(),
                    });

                    targets.push((SampleTarget::BusInput { bus: b.id, port }, meter, name));
                }
            }
        }

        let borrow = samples.samples().borrow();
        let sample_rate = f64::from((borrow.sample_rate() as f32).max(ctx.props().sample_rate));

        let traces: Vec<(SampleTarget, Insertion, usize, AttrValue)> = targets
            .iter()
            .flat_map(|(target, at, name)| {
                let at = *at;
                let channels = borrow.spectrum_channels(*target, at);

                (0..channels).map(move |channel| {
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

        let waiting =
            (published_count.is_none() && ctx.props().target.is_none()) || sample_rate <= 0.0;

        let plot = if waiting {
            html! {
                <div class={classes!(class::RTA_PLOT_WRAP, ctx.props().floating.then_some(class::RTA_PLOT_FILL))}>
                    <div class={class::RTA_EMPTY}>{self.l10n.text("rta-waiting")}</div>
                </div>
            }
        } else {
            let f_max = sample_rate / 2.0;
            let published = borrow.spectrum_bands();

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

            let spectrum_y = |db: f64| ((-db) / floor).clamp(0.0, 1.0) * VB_H;

            let mut displayed = self.displayed.borrow_mut();
            let elapsed = displayed.begin_frame();
            let ballistics = Ballistics::new(self.attack, self.release);

            let series: Vec<Series> = traces
                .iter()
                .enumerate()
                .filter_map(|(i, (target, at, channel, name))| {
                    if ctx.props().hidden.contains(target) {
                        return None;
                    }

                    let magnitudes = borrow.spectrum(*target, *at, *channel)?;

                    if magnitudes.len() < 3 {
                        return None;
                    }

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

            let headroom = self.meters.headroom;
            let bar_stops = self.analyzer.scheme.bars(headroom, floor);

            let folded = (0..bands.len())
                .map(|band| {
                    series
                        .iter()
                        .filter_map(|series| series.db.get(band))
                        .copied()
                        .fold(-floor as f32, f32::max)
                })
                .collect::<Vec<_>>();

            self.spectrogram.borrow_mut().advance(&folded, elapsed);

            let bars_shown = self.mode.shows(RtaReading::Bars);
            let waterfall = self.mode.shows(RtaReading::Spectrogram);
            let span = self.mode.span(self.split);

            let db_lines = db_lines(ctx.props().ceiling_db, labelled);

            let db_grid = bars_shown.then(|| {
                db_lines.iter().map(|&db| {
        let y = y_of(db) * span;
        html! { <line class={class::RTA_GRID} x1="0" y1={y.to_string()} x2={VB_W_TEXT} y2={y.to_string()} /> }
    }).collect::<Html>()
            });

            let db_labels = bars_shown.then(|| {
                db_lines
                    .iter()
                    .map(|&db| {
                        let y = y_of(db) * span;
                        let edge = if db >= ctx.props().ceiling_db {
                            class::RTA_AXIS_LABEL_TOP
                        } else if db <= -labelled {
                            class::RTA_AXIS_LABEL_BOTTOM
                        } else {
                            class::RTA_AXIS_LABEL_MIDDLE
                        };

                        html! {
                            <span
                                class={classes!(class::RTA_AXIS_LABEL, class::RTA_DB_LABEL, edge)}
                                style={format!("top: {}%", y / VB_H * 100.0)}
                            >
                                {format!("{db:.0} dB")}
                            </span>
                        }
                    })
                    .collect::<Html>()
            });

            let time_labels = waterfall.then(|| {
                TIME_LINES
                    .iter()
                    .map(|&seconds| {
                        let down = span + f64::from(seconds / SPECTROGRAM_SECONDS) * (1.0 - span);
                        let edge = if seconds <= 0.0 {
                            class::RTA_AXIS_LABEL_TOP
                        } else if seconds >= SPECTROGRAM_SECONDS {
                            class::RTA_AXIS_LABEL_BOTTOM
                        } else {
                            class::RTA_AXIS_LABEL_MIDDLE
                        };

                        html! {
                            <span
                                class={classes!(class::RTA_AXIS_LABEL, class::RTA_DB_LABEL, edge)}
                                style={format!("top: {}%", down * 100.0)}
                            >
                                {if seconds <= 0.0 {
                                    self.l10n.text("rta-now").into()
                                } else {
                                    AttrValue::from(format!("-{seconds:.0} s"))
                                }}
                            </span>
                        }
                    })
                    .collect::<Html>()
            });

            let freqs = FREQ_LINES
                .iter()
                .copied()
                .filter(|&f| f < f_max)
                .collect::<Vec<_>>();

            let freq_grid = freqs
            .iter()
            .map(|&f| {
                let x = x_of(f);
                html! { <line class={class::RTA_GRID} x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H_TEXT} /> }
            })
            .collect::<Html>();

            let freq_labels = freqs
                .iter()
                .filter(|&&f| !(bars_shown && f == 0.0))
                .map(|&f| {
                    let fraction = x_of(f) / VB_W;
                    (fraction, LabelAnchor::of(f, fraction), fmt_freq(f))
                })
                .collect::<Vec<_>>();

            let fits = self.plot_width.map(|width| {
                let labels = freq_labels
                    .iter()
                    .map(|(fraction, anchor, text)| (*fraction, *anchor, text.as_str()))
                    .collect::<Vec<_>>();
                fitting_labels(width, &labels)
            });

            let freq_labels = freq_labels
                .into_iter()
                .enumerate()
                .filter(|(index, _)| {
                    fits.as_ref()
                        .is_none_or(|fits| fits.get(*index).copied().unwrap_or(true))
                })
                .map(|(_, (fraction, anchor, text))| {
                    html! {
                        <span
                            class={classes!(class::RTA_AXIS_LABEL, class::RTA_FREQUENCY_LABEL, anchor.class())}
                            style={format!("left: {}%", fraction * 100.0)}
                        >
                            {text}
                        </span>
                    }
                });

            let gap = VB_W / bands.len().max(1) as f64 * 0.14;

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
                                class={class::RTA_BAR}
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

            let split = bars_shown && waterfall;

            let divide = split.then(|| {
                html! {
                    <line
                        class={classes!(class::RTA_GRID, class::RTA_PLOT_DIVIDE)}
                        x1="0"
                        y1={floor_y.to_string()}
                        x2={VB_W_TEXT}
                        y2={floor_y.to_string()}
                    />
                }
            });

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

            let canvas = waterfall.then(|| {
                html! {
                    <canvas
                        ref={self.canvas_ref.clone()}
                        class={class::RTA_SPECTROGRAM}
                        style={format!("top: {}%; height: {}%", span * 100.0, (1.0 - span) * 100.0)}
                    />
                }
            });

            let key = waterfall.then(|| {
                html! {
                    <div class={classes!(cluster(Gap::Snug, Justify::Start, Align::Center, false, false), class::RTA_KEY)}>
                        <span class={class::RTA_KEY_LABEL}>{fmt_level(-floor as f32)}</span>
                        <span
                            class={class::RTA_KEY_RAMP}
                            style={ramp_gradient(&self.analyzer.scheme.field(headroom, floor), floor)}
                        />
                        <span class={class::RTA_KEY_LABEL}>{"0 dB"}</span>
                    </div>
                }
            });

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

            let cursor = hover.map(|t| {
        let x = t * VB_W;
        html! { <line class={class::RTA_CURSOR} x1={x.to_string()} y1="0" x2={x.to_string()} y2={VB_H_TEXT} /> }
    });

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
                        <div class={cluster(Gap::Snug, Justify::Start, Align::Center, false, false)}>
                            <span class={class::RTA_SWATCH} style={format!("background: {}", s.color)} />
                            <span class={class::RTA_READOUT_NAME}>{s.name.clone()}</span>
                            <span class={class::RTA_READOUT_DB}>{fmt_level(db)}</span>
                        </div>
                    }
                });

                    html! {
                        <div class={classes!(stack(Gap::Tight), class::RTA_READOUT)}>
                            <div class={class::RTA_READOUT_FREQ}>{format!("{} - {}", fmt_freq(band.f_lo), fmt_freq(band.f_hi))}</div>
                            { for rows }
                        </div>
                    }
                }
                None => html! {
                    <span class={class::RTA_HINT} data-test="rta-hint">{self.l10n.text("rta-hover")}</span>
                },
            };

            let onmousemove = {
                let link = ctx.link().clone();
                let svg_ref = self.svg_ref.clone();
                Callback::from(move |e: MouseEvent| {
                    let Some(el) = svg_ref.cast::<Element>() else {
                        return;
                    };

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
                    <div
                        class={classes!(class::RTA_PLOT_WRAP, ctx.props().floating.then_some(class::RTA_PLOT_FILL))}
                        ondblclick={onplotdoubleclick}
                    >
                        { canvas }
                        <svg
                            ref={self.svg_ref.clone()}
                            class={class::RTA_PLOT}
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
                        { ctx.props().overlay.as_ref().map(|overlay| overlay.emit(view)) }
                    </div>
                    { key }
                </>
            }
        };

        let tools = ctx.props().target.is_none().then(|| {
            let items = vec![RelatedItem {
                test: "rta-view",
                icon: "eye",
                tooltip: self.l10n.text("rta-view-hint").into(),
                label: Some(self.l10n.text("rta-view").into()),
                opens: true,
                node_ref: self.view_ref.clone(),
                onpress: ctx.link().callback(|_: MouseEvent| Msg::ViewMenu(true)),
                ..Default::default()
            }];

            html! {
                <RelatedToolbar
                    label={self.l10n.text("window-tools-label")}
                    host={ctx.props().menus.clone()}
                    {items}
                />
            }
        });

        let sources = ctx.props().target.is_none().then(|| {
            let rows = targets
                .iter()
                .map(|(target, _, name)| {
                    let target = *target;
                    let hidden = ctx.props().hidden.contains(&target);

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
                            class={classes!(cluster(Gap::Snug, Justify::Start, Align::Center, false, false))}
                            data-test="rta-source"
                        >
                            <Toggle
                                class={class::RTA_SOURCE_FILTER}
                                test="rta-source-filter"
                                pressed={!hidden}
                                title={self.l10n.msg(title, &args([("name", name.as_str())]))}
                                onclick={onfilter}
                            >
                                <span class={class::RTA_SWATCH} style={color} />
                                <span class={classes!(class::RTA_SOURCE_NAME, hidden.then_some(class::RTA_SOURCE_HIDDEN))}>
                                    {name.clone()}
                                </span>
                            </Toggle>
                            <button
                                class={class::RTA_SOURCE_REMOVE}
                                data-test="rta-source-remove"
                                title={self.l10n.msg("rta-stop", &args([("name", name.as_str())]))}
                                onclick={onremove}
                            >
                                <icon name="x-mark" />
                            </button>
                        </div>
                    }
                })
                .collect::<Vec<_>>();

            if rows.is_empty() {
                return html! {
                    <div class={classes!(stack(Gap::Tight), class::RTA_SOURCES, class::EMPTY_NOTE)}>
                        {self.l10n.text("rta-empty")}
                    </div>
                };
            }

            html! { <div class={classes!(stack(Gap::Tight), class::RTA_SOURCES)}>{for rows}</div> }
        });

        html! {
            <div class={classes!(
                stack(Gap::Tight),
                class::RTA,
                ctx.props().target.is_some().then_some(class::RTA_EMBEDDED),
                ctx.props().floating.then_some(class::FLOATING))}>
                {tools}
                {plot}
                {sources}
                {self.view_menu(ctx)}
            </div>
        }
    }
}

impl Rta {
    /// **What this analyzer shows and how it reads**, behind the View button on
    /// the analyzer's own toolbar.
    ///
    /// Both of these were bands around the plot: the readings stood above it
    /// and every analyzer setting there is stood below it, in a panel that grew
    /// downwards out of the plot's own height when it was opened. They are the
    /// window's rather than any one source's, so they go where the window's
    /// other menus are, and the plot keeps the height they took.
    ///
    /// The readings need no second route on the bar the way a mixer's switches
    /// did. Which of them is drawing is read off the plot itself -- bars, a
    /// waterfall, or the two sharing the height -- so this is not a state that
    /// can only be read by opening a menu.
    ///
    /// Attack and release are answered while the plot is watched responding,
    /// which is why they are not in the settings window with the rest of the
    /// shared settings. A menu serves that better than the panel did: it stands
    /// over the plot instead of shortening it, and it stays up while the answer
    /// is given, so the plot is running the whole time.
    ///
    /// The per-source rows are not here. Those are each one source's and stay
    /// beside the source they name.
    fn view_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.view_menu || ctx.props().target.is_some() {
            return Html::default();
        }

        let link = ctx.link();

        let readings = RtaReading::ALL.into_iter().map(|reading| {
            let showing = self.mode.shows(reading);
            let only = self.mode.toggled(reading).is_none();

            let onclick = link.callback(move |_: MouseEvent| Msg::ToggleReading(reading));

            html! {
                <sockel::MenuItem
                    testid={format!("rta-view-{}", reading.test_name())}
                    class={classes!(showing.then_some(class::ACTIVE))}
                    pressed={Some(showing)}
                    disabled={only}
                    title={only.then(|| self.l10n.text("rta-view-only"))}
                    {onclick}
                    icon={html! { <icon name={if showing { "eye" } else { "eye-slash" }} /> }}
                >
                    {self.l10n.text(reading.label())}
                </sockel::MenuItem>
            }
        });

        html! {
            <ContextMenu
                icon="eye"
                prompt={self.l10n.text("rta-view")}
                anchor={self.view_ref.clone()}
                on_close={link.callback(|()| Msg::ViewMenu(false))}
            >
                <menu-label>{self.l10n.text("rta-view-readings")}</menu-label>
                <menu-group>
                    {for readings}
                </menu-group>

                <separator />

                <AnalyzerMenu
                    analyzer={self.analyzer}
                    onrange={link.callback(Msg::SetRange)}
                    onscheme={link.callback(Msg::SetScheme)}
                    attack={self.attack}
                    release={self.release}
                    onattack={link.callback(Msg::SetAttack)}
                    onrelease={link.callback(Msg::SetRelease)}
                />
            </ContextMenu>
        }
    }

    /// Write the analyzer settings, from the panel they are about.
    fn store(&mut self, next: AnalyzerConfig) -> bool {
        if next == self.analyzer {
            return false;
        }

        let Some(payload) = next.encode() else {
            return false;
        };

        self.global
            .set_config(AnalyzerConfig::KEY, payload, AnalyzerConfig::SCOPE);

        false
    }

    /// Paint the waterfall, and only when there is something new to paint.
    fn paint_spectrogram(&mut self) {
        let Some(canvas) = self.canvas_ref.cast::<HtmlCanvasElement>() else {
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

        if canvas.width() != width as u32 {
            canvas.set_width(width as u32);
        }

        if canvas.height() != height as u32 {
            canvas.set_height(height as u32);
        }

        let mut rgba = vec![0u8; width * height * 4];
        let floor = f64::from(self.analyzer.range);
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

/// What a trace is called. A chain end borrows the name of the strip hosting
/// it, the way its line on the routing matrix does.
fn target_name(global: &Global, l10n: &Phrases, target: SampleTarget) -> AttrValue {
    let target = match target {
        SampleTarget::ChainIn { host }
        | SampleTarget::ChainOut { host }
        | SampleTarget::Arriving { host }
        | SampleTarget::Tap { host, .. } => match host {
            ChainHost::Port { id } => SampleTarget::Port { id },
            ChainHost::Bus { id } => SampleTarget::Bus { id },
        },
        target => target,
    };

    match target {
        SampleTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .map(|port| AttrValue::from(port.name.clone()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-port").into()),
        SampleTarget::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .map(|bus| AttrValue::from(bus.name.clone()))
            .unwrap_or_else(|| l10n.text("rta-unnamed-bus").into()),
        SampleTarget::BusInput { bus, port } => {
            let bus = global
                .buses()
                .borrow()
                .get(&bus)
                .map(|bus| AttrValue::from(bus.name.clone()))
                .unwrap_or_else(|| l10n.text("rta-unnamed-bus").into());
            let port = global
                .ports()
                .borrow()
                .get(&port)
                .map(|port| port.name.clone());

            port.map(|port| AttrValue::from(format!("{bus}: {port}")))
                .unwrap_or(bus)
        }
        SampleTarget::Plugin { host, id }
        | SampleTarget::PluginOut { host, id, .. }
        | SampleTarget::PluginIn { host, id, .. } => global
            .plugins()
            .borrow()
            .chain(host)
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.title(l10n))
            .unwrap_or_else(|| l10n.text("rta-unnamed-plugin").into()),
        SampleTarget::ChainIn { .. }
        | SampleTarget::ChainOut { .. }
        | SampleTarget::Arriving { .. }
        | SampleTarget::Tap { .. } => l10n.text("rta-unnamed-port").into(),
    }
}

/// Format a band level for the readout.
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
        DEFAULT_RANGE, Headroom, LabelAnchor, MAX_RANGE, MIN_RANGE, RANGE_CHOICES, ROW_SECONDS,
        Release, RtaReading, RtaView, SPECTROGRAM_ROWS, Spectrogram, VB_H, VB_H_TEXT, VB_W,
        VB_W_TEXT, Viewport, analyzer_bands, bands_for_width, fitting_labels, magnitude_color,
        ramp_color, ramp_gradient,
    };

    /// The written extents drift the moment somebody retunes the viewBox, and
    /// nothing else would notice.
    #[test]
    fn the_written_view_box_matches_its_numbers() {
        assert_eq!(VB_W_TEXT, VB_W.to_string());
        assert_eq!(VB_H_TEXT, VB_H.to_string());
    }
    use api::{PortId, SampleTarget};

    /// The range every assertion below that is not about the setting is written
    /// at: the one livemix comes up with, and the one the plot has always been
    /// drawn over.
    const FLOOR_DB: f64 = 54.0;

    /// How far a tenth of a second moves a value at the rates below.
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

        assert_eq!(
            display.apply((target, 0), vec![-20.0], 0.1, ballistics, FLOOR_DB as f32),
            vec![-20.0]
        );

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

                assert_eq!(magnitude_color(&stops, band1), "rgb(45, 137, 255)");
                assert_eq!(magnitude_color(&stops, band2), "rgb(255, 152, 0)");
                assert_eq!(magnitude_color(&stops, 0.0), "rgb(244, 52, 52)");

                assert_eq!(magnitude_color(&stops, band1 - 10.0), "rgb(45, 137, 255)");

                assert_eq!(
                    magnitude_color(&stops, (band1 + band2) / 2.0),
                    "rgb(150, 145, 128)"
                );
                assert_eq!(magnitude_color(&stops, band2 / 2.0), "rgb(250, 102, 26)");
            }
        }
    }

    /// A bar's colour is a fact about the signal, not the picture: it qualifies a
    /// height, so it turns at the headroom and twice it however the range is
    /// expanded. The waterfall's ramp is the opposite, having nothing but colour to
    /// spend on the range being read.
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

        assert_eq!(f64::from(MAX_RANGE), -f64::from(dsp::SILENCE_DB));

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

        waterfall.advance(&[-40.0], ROW_SECONDS * 0.4);
        assert!(waterfall.rows.is_empty());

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
    #[test]
    fn the_temperature_ramp_turns_where_the_headroom_is() {
        for scheme in AnalyzerScheme::ALL {
            for headroom in Headroom::ALL {
                for range in RANGE_CHOICES {
                    let floor = f64::from(range);
                    let stops = scheme.field(headroom, floor);

                    assert_eq!(ramp_color(&stops, -floor as f32), [0, 0, 0]);

                    assert_eq!(
                        ramp_color(&stops, 0.0),
                        stops.last().expect("a ramp to have an end").1
                    );

                    assert_eq!(
                        ramp_color(&stops, headroom.db()),
                        stops[3].1,
                        "the turn is not at the headroom for {headroom:?}"
                    );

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

    /// The top two marks sit about a tenth of the plot apart: a docked plot
    /// has room for only one of them, a wide one for both.
    #[test]
    fn a_narrow_plot_drops_the_label_that_would_collide() {
        let labels = [
            (0.0, LabelAnchor::Start, "0 Hz"),
            (0.23, LabelAnchor::Middle, "100 Hz"),
            (0.55, LabelAnchor::Middle, "1.0 kHz"),
            (0.88, LabelAnchor::Middle, "10.0 kHz"),
            (0.97, LabelAnchor::End, "20.0 kHz"),
        ];

        assert_eq!(
            fitting_labels(320.0, &labels),
            [true, true, true, true, false]
        );
        assert_eq!(fitting_labels(1600.0, &labels), [true; 5]);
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
