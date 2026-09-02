//! Every recording track, as lanes of takes against one ruler.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::{ChannelMap, Insertion, SnippetId, TrackId, TrackTarget, TransportCommand};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use yew::prelude::*;
use yew::virtual_dom::Key;

use musli_web::web03::prelude::*;

use crate::Global;
use crate::components::{
    Block, ControlAddress, GridMenu, Readout, Rotary, Swatch, TextInput, TransportBar, Waveform,
    insertion_toggle, menu_row, row, tap_glyph, timecode,
};
use crate::gain;
use crate::l10n::{L10n, args};
use crate::state::{
    ById, Change, GlobalSamples, Listener, Peaks, PeaksTail, Recording, Snippet, Track, reordered,
};
use web_sys::HtmlInputElement;

use crate::components::{Confirm, Format};
use crate::error::{Error, ErrorSink, Message};
use crate::ui::{ContextMenu, SizeWatch, is_typing};

/// How much of the timeline is on screen, in seconds, before anything is
/// zoomed.
const DEFAULT_SPAN: f64 = 60.0;

/// The closest the timeline zooms in, in seconds across.
const MIN_SPAN: f64 = 5.0;

/// The furthest it zooms out. An hour, which is a session.
const MAX_SPAN: f64 = 3600.0;

/// What one notch of the wheel multiplies or divides the span by.
const ZOOM_STEP: f64 = 1.25;

/// The spans the zoom menu offers, in seconds.
const ZOOM_STOPS: [f64; 6] = [5.0, 15.0, 60.0, 300.0, 900.0, 3600.0];

/// How much more than the material a fit shows.
const FIT_MARGIN: f64 = 1.05;

/// The most columns a waveform is worth drawing across the whole view.
const VIEW_COLUMNS: f64 = 2048.0;

/// How much either side of the view a waveform is fetched for, as a share of the
/// view.
const VIEW_MARGIN: f64 = 0.25;

/// How tall a lane is before anybody has resized one, in pixels.
const LANE_HEIGHT: u32 = 108;

/// The shortest a lane may be dragged.
const MIN_LANE_HEIGHT: u32 = 48;

/// The tallest, so a slip cannot leave one lane filling the window with the rest
/// somewhere below the fold.
const MAX_LANE_HEIGHT: u32 = 480;

/// How near the playhead a drag has to come to land on it, as a fraction of
/// what is on screen.
const SNAP_NEAR: f64 = 0.005;

/// The most grid lines worth drawing across one view.
const MAX_GRID_LINES: f64 = 200.0;

/// What a strip picker is being opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picking {
    Add,
    Strip(TrackId),
    Feed(TrackId),
}

/// **What a press on the timeline means.** Modal, because the two answers want
/// the same gesture: a razor that needed a modifier held would be a razor you
/// cannot use with the hand that is holding the mouse.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    #[default]
    Hand,
    Cut,
}

/// A lane being dragged up or down the column of heads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LaneDrag {
    source: TrackId,
    landing: Option<TrackId>,
}

/// Which of a lane's two points a menu is asking about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    Tap,
    Feed,
}

/// A take being dragged, and where it would land.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    snippet: SnippetId,
    from: u64,
    to: u64,
    from_lane: usize,
    to_lane: usize,
    restack: i32,
}

/// A menu that was asked for by pointing: what it is about, and where the
/// pointer was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Aimed<T> {
    at: T,
    x: f64,
    y: f64,
}

impl<T> Aimed<T> {
    /// What the menu says it is about, whether or not it is this one.
    fn of(at: T, e: &MouseEvent) -> Self {
        Self {
            at,
            x: f64::from(e.client_x()),
            y: f64::from(e.client_y()),
        }
    }

    /// Where to place it.
    fn point(&self) -> (f64, f64) {
        (self.x, self.y)
    }
}

/// A sweep across the timeline, selecting whatever it covers.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Band {
    from_at: u64,
    to_at: u64,
    from_y: f64,
    to_y: f64,
}

impl Band {
    /// The two corners put in order, which is what a sweep in any direction has
    /// to come down to before anything can be asked whether it is inside.
    fn bounds(&self) -> (u64, u64, f64, f64) {
        (
            self.from_at.min(self.to_at),
            self.from_at.max(self.to_at),
            self.from_y.min(self.to_y),
            self.from_y.max(self.to_y),
        )
    }
}

/// What a press on the surface has begun, before it is known which it is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gesture {
    Take {
        snippet: SnippetId,
        grab: u64,
        lane: usize,
    },
    Sweep {
        at: u64,
        y: f64,
    },
    Edge {
        snippet: SnippetId,
        right: bool,
        grab: u64,
        at: u64,
        offset: u64,
        len: u64,
    },
    Pan {
        from: f64,
        start: f64,
    },
}

/// What fits in a lane head at a given height.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Room {
    stacked: bool,
    source: bool,
}

impl Room {
    /// Off `$input-height` (32px), the head's 4px padding and its 4px gaps: a
    /// row of buttons is 32, the name about 20 and the line under it about 15.
    /// Each number is where the thing it names stops fitting under the ones
    /// above it — a control drawn where there is no room is one the head clips,
    /// which reads as broken rather than as put away.
    fn of(height: u32) -> Self {
        Self {
            stacked: height >= 68,
            source: height >= 84,
        }
    }
}

/// What is being placed, which decides what it may land on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Landing {
    Take,
    Playhead,
}

/// What a fade shape is called on the menu that picks it.
fn shape_key(shape: api::FadeShape) -> &'static str {
    match shape {
        api::FadeShape::Linear => "tracks-shape-linear",
        api::FadeShape::EqualPower => "tracks-shape-equal-power",
        api::FadeShape::Exponential => "tracks-shape-exponential",
        api::FadeShape::SCurve => "tracks-shape-s-curve",
    }
}

/// A head or tail fade being dragged. See [`Tracks::fade`].
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fading {
    snippet_id: SnippetId,
    part: usize,
    tail: bool,
    anchor: Option<f64>,
    frames: u64,
}

/// A crossfade being dragged. See [`Tracks::seam`].
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seam {
    snippet_id: SnippetId,
    part: usize,
    anchor: Option<f64>,
    start: u64,
}

/// What a lane last asked for a take's waveform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ask {
    recording_id: api::RecordingId,
    offset: u64,
    len: u64,
    bucket: u32,
    from: u32,
    to: u32,
}

/// Whether `ask` is the same question as `was` reaching further, so what is held
/// can be kept and only the tail fetched.
fn continues(was: &Ask, ask: &Ask) -> bool {
    was.bucket == ask.bucket
        && was.from == ask.from
        && was.offset == ask.offset
        && was.len <= ask.len
        && was.to <= ask.to
}

/// One item of a menu: the button a head wears, carrying its glyph and a word
/// for what it does.
fn menu_item(
    purpose: &'static str,
    test: &'static str,
    title: String,
    label: String,
    glyph: Html,
    pressed: Option<bool>,
    onclick: Callback<MouseEvent>,
) -> Html {
    menu_block(purpose, test, title, label, glyph, pressed, onclick).render()
}

/// The same, as the [`Block`] itself.
fn menu_block(
    purpose: &'static str,
    test: &'static str,
    title: String,
    label: String,
    glyph: Html,
    pressed: Option<bool>,
    onclick: Callback<MouseEvent>,
) -> Block {
    let mut block = Block::new(purpose, test, title).extra("lane-item").fill();

    if let Some(pressed) = pressed {
        block = block.pressed(pressed);
    }

    block
        .body(html! {
            <>
                {glyph}
                <span class="lane-item-label">{label}</span>
            </>
        })
        .onclick(onclick)
}

/// How far to push a take through its lane's run so that `want` of the takes it
/// is drawn over end up above it.
fn pushed_to(column: &[usize], from: usize, want: usize) -> i32 {
    if column.is_empty() {
        return 0;
    }

    let above = column.iter().filter(|&&index| index > from).count();

    if want == above {
        return 0;
    }

    let target = if want < above {
        column[column.len() - 1 - want]
    } else {
        column[column.len() - want]
    };

    target as i32 - from as i32
}

/// How far a selection may travel, given where its earliest take starts.
fn held_delta(delta: i64, earliest: u64) -> i64 {
    delta.max(-(earliest as i64))
}

/// Where a take's edge lands, as the three numbers that say so.
fn resized(right: bool, delta: i64, at: u64, offset: u64, len: u64) -> (u64, u64, u64) {
    if right {
        return (at, offset, len.saturating_add_signed(delta).max(1));
    }

    let delta = delta.max(-(offset as i64)).min(len as i64 - 1);

    (
        at.saturating_add_signed(delta),
        offset.saturating_add_signed(delta),
        len.saturating_add_signed(-delta),
    )
}

/// Pack a lane's takes into rows, so two that overlap are both visible.
fn stack(mut ordered: Vec<Placed<'_>>) -> (Vec<(Placed<'_>, usize)>, usize) {
    ordered.sort_by_key(|p| std::cmp::Reverse((p.ord, p.at, p.snippet.id)));

    let mut rows: Vec<Vec<(u64, u64)>> = Vec::new();
    let mut placed = Vec::with_capacity(ordered.len());

    for take in ordered {
        let span = take.span();

        let row = rows
            .iter()
            .position(|row| row.iter().all(|&(from, to)| span.1 <= from || span.0 >= to))
            .unwrap_or_else(|| {
                rows.push(Vec::new());
                rows.len() - 1
            });

        rows[row].push(span);
        placed.push((take, row));
    }

    let stacked = rows.len().max(1);
    (placed, stacked)
}

/// One take as the surface is about to draw it.
#[derive(Clone, Copy)]
struct Placed<'a> {
    snippet: &'a Snippet,
    at: u64,
    ord: u32,
}

/// A take exactly as the model holds it, for the walks no gesture is steering.
fn placed_at(snippet: &Snippet) -> Placed<'_> {
    Placed {
        snippet,
        at: snippet.at,
        ord: snippet.ord,
    }
}

impl Placed<'_> {
    /// The stretch of the transport it covers, which is what decides whether two
    /// takes can share a row.
    #[inline]
    fn span(&self) -> (u64, u64) {
        (self.at, self.at.saturating_add(self.snippet.len()))
    }

    /// Whether two takes are drawn over the same stretch, and so cannot share a
    /// row — which is also exactly the set a vertical drag can reorder against.
    #[inline]
    fn overlaps(&self, other: (u64, u64)) -> bool {
        let (from, to) = self.span();
        from < other.1 && to > other.0
    }
}

/// How many readings a ruler that wide has room for.
fn ruler_ticks(width: f64) -> usize {
    /// What one reading needs, including the space that keeps it from touching
    /// the next.
    const PER_TICK: f64 = 96.0;

    if width <= 0.0 {
        return MAX_TICKS;
    }

    ((width / PER_TICK) as usize).clamp(2, MAX_TICKS)
}

/// The most readings a ruler is ever given.
const MAX_TICKS: usize = 10;

pub(crate) enum Msg {
    SetL10n(L10n),
    Changed,
    Frame,
    Reconnected,
    CarryLane(TrackId),
    CarryLaneEnd,
    CarryOverLane(TrackId),
    CarryOffLane(TrackId),
    CarryDropLane(TrackId),
    ZoomMenu(Option<(f64, f64)>),
    SetSpan(f64),
    ZoomToFit,
    SetZoomFocus(api::ZoomFocus),
    SnapMenu(bool),
    ToggleSnap,
    PressEdge {
        snippet: SnippetId,
        right: bool,
        grab: f64,
    },
    ToggleSolo(TrackId),
    SelectTrack(TrackId),
    GrabHead(i32),
    DragHead(i32),
    DropHead,
    AddDetached,
    Copy,
    Paste,
    MenuFor(Option<Aimed<SnippetId>>),
    LaneMenu(Option<Aimed<TrackId>>),
    PlayheadTo(u64),
    SeekEnd,
    GrabPlayhead(f64, bool),
    DragPlayhead(f64, bool, bool),
    DropPlayhead,
    LeftTimeline,
    RulerWidth(f64),
    Zoom(i32, f64),
    ToggleArm(TrackId),
    ToggleMute(TrackId),
    ToggleTakeMute(SnippetId),
    SetGain(TrackId, f32),
    Remove(TrackId),
    Editing(TrackId, String),
    Rename(TrackId),
    Revert(TrackId),
    ResetName(TrackId),
    Reorder(TrackId, i32),
    AddOn(TrackTarget),
    RetapStrip(TrackId, TrackTarget),
    Feed(TrackId, Option<TrackTarget>),
    FeedPoint(TrackId, Insertion),
    SetFold(TrackId, api::Fold),
    ArmRemove(Option<TrackId>),
    ArmRemoveTakes(bool),
    Import(TrackId),
    Imported,
    RetapPoint(TrackId, Insertion),
    Pick(Option<Picking>),
    PointAt(Option<Aimed<(TrackId, Point)>>),
    ClearSelection,
    Cut,
    SetTool(Tool),
    CutAt(f64),
    RemoveSnippet,
    Restack(i32),
    GrabLane(TrackId, i32),
    DragLane(i32),
    DropLane,
    Export(bool),
    PressTake {
        snippet: SnippetId,
        grab: f64,
        extend: bool,
        draggable: bool,
    },
    PressSurface {
        at: f64,
        y: f64,
        pan: bool,
    },
    PanBy(f64),
    Moved {
        shifted: bool,
        at: f64,
        y: f64,
        held: bool,
    },
    Released,
    Seek(f64),
    Peaks((SnippetId, usize), Option<PeaksTail>),
    GrabSeam(SnippetId, usize),
    SeamMenu(Option<(SnippetId, usize, (f64, f64))>),
    FadeMenu(Option<(SnippetId, usize, bool, (f64, f64))>),
    ResetFade(SnippetId, usize, bool),
    SetShape(SnippetId, usize, api::FadeShape, bool),
    GrabFade(SnippetId, usize, bool),
    JoinSelected,
    PartSelected,
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
}

pub(crate) struct Tracks {
    global: Global,
    _global_handle: ContextHandle<Global>,
    samples: GlobalSamples,
    _samples_handle: ContextHandle<GlobalSamples>,
    l10n: L10n,
    _l10n_handle: ContextHandle<L10n>,
    _tracks: Listener<Change<TrackId>>,
    _transport: Listener<()>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _connection: Listener<()>,
    span: f64,
    start: f64,
    tool: Tool,
    selected: HashSet<SnippetId>,
    drag: Option<Drag>,
    clipboard: Vec<(SnippetId, u64, usize)>,
    track: Option<TrackId>,
    pressed: Option<Gesture>,
    band: Option<Band>,
    lanes: NodeRef,
    width: SizeWatch,
    ruler_width: f64,
    shifted: bool,
    drafts: HashMap<TrackId, String>,
    hovering: Option<u64>,
    seam: Option<Seam>,
    fade: Option<Fading>,
    seam_menu: Option<(SnippetId, usize, (f64, f64))>,
    fade_menu: Option<(SnippetId, usize, bool, (f64, f64))>,
    grabbing: bool,
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    snap_open: bool,
    snap_anchor: NodeRef,
    import_input: NodeRef,
    importing: Option<TrackId>,
    removing: Option<TrackId>,
    remove_lane_anchor: NodeRef,
    removing_takes: bool,
    remove_takes_anchor: NodeRef,
    menu: Option<Aimed<SnippetId>>,
    head_sizing: Option<(i32, u32)>,
    head_drag: Option<u32>,
    sizing: Option<(TrackId, i32, u32)>,
    picking: Option<Picking>,
    anchor: NodeRef,
    pointing: Option<Aimed<(TrackId, Point)>>,
    menu_lane: Option<Aimed<TrackId>>,
    zoom_menu: Option<(f64, f64)>,
    lane_drag: Option<LaneDrag>,
    anchors: RefCell<HashMap<TrackId, (NodeRef, NodeRef)>>,
    ruler: NodeRef,
    peaks: HashMap<(SnippetId, usize), Rc<Peaks>>,
    asking: HashMap<(SnippetId, usize), ws::Request>,
    drawn: HashMap<(SnippetId, usize), Ask>,
}

impl Component for Tracks {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = ctx
            .link()
            .context::<Global>(Callback::noop())
            .expect_throw("missing global");

        let _tracks = global.on_tracks(ctx.link().callback(|_| Msg::Changed));
        let _transport = global.on_transport(ctx.link().callback(|()| Msg::Changed));
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));

        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));

        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(|_| Msg::Frame))
            .expect_throw("missing samples");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        let (errors, _errors_handle) = ctx
            .link()
            .context::<ErrorSink>(Callback::noop())
            .expect_throw("missing error sink");

        Self {
            global,
            errors,
            _errors_handle,
            _global_handle,
            samples,
            _samples_handle,
            l10n,
            _l10n_handle,
            _tracks,
            _transport,
            _ports,
            _buses,
            _connection,
            span: DEFAULT_SPAN,
            start: 0.0,
            tool: Tool::default(),
            selected: HashSet::new(),
            drag: None,
            picking: None,
            menu_lane: None,
            zoom_menu: None,
            lane_drag: None,
            anchor: NodeRef::default(),
            pointing: None,
            anchors: RefCell::new(HashMap::new()),
            ruler: NodeRef::default(),
            clipboard: Vec::new(),
            track: None,
            pressed: None,
            band: None,
            lanes: NodeRef::default(),
            width: SizeWatch::new(),
            ruler_width: 0.0,
            shifted: false,
            drafts: HashMap::new(),
            hovering: None,
            seam: None,
            fade: None,
            seam_menu: None,
            fade_menu: None,
            grabbing: false,
            snap_open: false,
            snap_anchor: NodeRef::default(),
            import_input: NodeRef::default(),
            importing: None,
            removing: None,
            remove_lane_anchor: NodeRef::default(),
            removing_takes: false,
            remove_takes_anchor: NodeRef::default(),
            menu: None,
            head_sizing: None,
            head_drag: None,
            sizing: None,
            peaks: HashMap::new(),
            asking: HashMap::new(),
            drawn: HashMap::new(),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props().ready != old.ready
    }

    /// Ask for the waveforms of whatever is already there.
    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
        if first_render {
            self.want_peaks(ctx);
        }

        self.width
            .measure(&self.ruler, ctx.link().callback(Msg::RulerWidth));
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                true
            }
            Msg::Frame => true,
            Msg::Reconnected => {
                self.asking.clear();
                self.peaks.clear();
                self.drawn.clear();

                self.want_peaks(ctx);
                true
            }
            Msg::Changed => {
                {
                    let tracks = self.global.tracks().borrow();

                    if self.picking.is_some_and(|p| match p {
                        Picking::Add => false,
                        Picking::Strip(id) | Picking::Feed(id) => tracks.get(&id).is_none(),
                    }) {
                        self.picking = None;
                    }

                    if self.pointing.is_some_and(|p| tracks.get(&p.at.0).is_none()) {
                        self.pointing = None;
                    }

                    if self.track.is_some_and(|id| tracks.get(&id).is_none()) {
                        self.track = None;
                    }

                    if self.menu_lane.is_some_and(|m| tracks.get(&m.at).is_none()) {
                        self.menu_lane = None;
                    }

                    let alive = |snippet: &SnippetId| {
                        tracks.values().any(|t| t.snippets.contains_key(snippet))
                    };

                    if self.menu.as_ref().is_some_and(|m| !alive(&m.at)) {
                        self.menu = None;
                    }

                    self.selected.retain(alive);
                    self.clipboard.retain(|(id, _, _)| alive(id));

                    self.anchors
                        .borrow_mut()
                        .retain(|id, _| tracks.get(id).is_some());

                    self.peaks.retain(|(id, _), _| alive(id));
                    self.drawn.retain(|(id, _), _| alive(id));
                    self.asking.retain(|(id, _), _| alive(id));
                }

                self.want_peaks(ctx);
                true
            }
            Msg::Zoom(steps, pointer) => {
                let next = (self.span * ZOOM_STEP.powi(steps)).clamp(MIN_SPAN, MAX_SPAN);

                if next == self.span {
                    return false;
                }

                let (focus, held) = match self.zoom_focus() {
                    api::ZoomFocus::Pointer => (self.start + pointer * self.span, pointer),
                    api::ZoomFocus::Playhead => {
                        let playhead = self.playhead();
                        let held = (playhead - self.start) / self.span;

                        if (0.0..=1.0).contains(&held) {
                            (playhead, held)
                        } else {
                            (playhead, 0.5)
                        }
                    }
                };

                self.span = next;
                self.focus_view(focus, held);
                true
            }
            Msg::ZoomMenu(at) => {
                if self.zoom_menu == at {
                    return false;
                }

                self.zoom_menu = at;
                true
            }
            Msg::SetSpan(span) => {
                self.zoom_menu = None;
                self.set_span(span);
                true
            }
            Msg::ZoomToFit => {
                self.zoom_menu = None;

                let rate = self.samples.samples().borrow().sample_rate();
                let rate = if rate == 0 { 48_000.0 } else { f64::from(rate) };
                let end = self.last_take() as f64 / rate;

                if end <= 0.0 {
                    self.set_span(DEFAULT_SPAN);
                    return true;
                }

                self.span = (end * FIT_MARGIN).clamp(MIN_SPAN, MAX_SPAN);
                self.start = 0.0;
                true
            }
            Msg::SetZoomFocus(focus) => {
                let mut next = self.global.tracks_config();

                if next.zoom_focus == focus {
                    return false;
                }

                next.zoom_focus = focus;
                self.store_tracks(next);
                true
            }
            Msg::ToggleArm(track_id) => {
                let armed = self
                    .global
                    .tracks()
                    .borrow()
                    .get(&track_id)
                    .is_some_and(|t| t.armed);

                self.global.set_track_arm(track_id, !armed);
                false
            }
            Msg::ToggleMute(track_id) => {
                let Some(state) = self.track_state(track_id) else {
                    return false;
                };

                self.global
                    .set_track_state(track_id, state.0, !state.1, state.2);
                false
            }
            Msg::ToggleSolo(track_id) => {
                let Some(state) = self.track_state(track_id) else {
                    return false;
                };

                self.global
                    .set_track_state(track_id, state.0, state.1, !state.2);
                false
            }
            Msg::ToggleTakeMute(snippet_id) => {
                let muted = self
                    .global
                    .tracks()
                    .borrow()
                    .values()
                    .flat_map(|t| t.snippets.values())
                    .find(|s| s.id == snippet_id)
                    .is_some_and(|s| s.muted);

                self.global.set_snippet_mute(snippet_id, !muted);
                true
            }
            Msg::SetGain(track_id, gain) => {
                let Some(state) = self.track_state(track_id) else {
                    return false;
                };

                self.global
                    .set_track_state(track_id, gain, state.1, state.2);
                false
            }
            Msg::ArmRemove(track_id) => {
                if self.removing == track_id {
                    return false;
                }

                self.removing = track_id;
                true
            }
            Msg::ArmRemoveTakes(arm) => {
                if self.removing_takes == arm {
                    return false;
                }

                self.removing_takes = arm;
                true
            }
            Msg::Remove(track_id) => {
                self.removing = None;
                self.global.remove_track(track_id);
                true
            }
            Msg::Editing(track_id, name) => {
                self.drafts.insert(track_id, name);

                false
            }
            Msg::Rename(track_id) => {
                let Some(name) = self.drafts.remove(&track_id) else {
                    return false;
                };

                self.global.set_track_config(
                    track_id,
                    api::ConfigField::Name.key(),
                    api::Value::from(name),
                );

                true
            }
            Msg::Revert(track_id) => self.drafts.remove(&track_id).is_some(),
            Msg::ResetName(track_id) => {
                self.drafts.remove(&track_id);

                self.global.set_track_config(
                    track_id,
                    api::ConfigField::Name.key(),
                    api::Value::from(String::new()),
                );

                true
            }
            Msg::Reorder(track_id, delta) => {
                self.global.reorder_track(track_id, delta);
                false
            }
            Msg::CarryLane(source) => {
                self.lane_drag = Some(LaneDrag {
                    source,
                    landing: None,
                });
                true
            }
            Msg::CarryLaneEnd => {
                if self.lane_drag.is_none() {
                    return false;
                }

                self.lane_drag = None;
                true
            }
            Msg::CarryOverLane(landing) => {
                let Some(drag) = self.lane_drag else {
                    return false;
                };

                let landing = (landing != drag.source).then_some(landing);

                if drag.landing == landing {
                    return false;
                }

                self.lane_drag = Some(LaneDrag { landing, ..drag });
                true
            }
            Msg::CarryOffLane(left) => {
                let Some(drag) = self.lane_drag else {
                    return false;
                };

                if drag.landing != Some(left) {
                    return false;
                }

                self.lane_drag = Some(LaneDrag {
                    landing: None,
                    ..drag
                });
                true
            }
            Msg::CarryDropLane(landing) => {
                let Some(drag) = self.lane_drag.take() else {
                    return false;
                };

                if let Some(delta) = self.lane_distance(drag.source, landing) {
                    self.global.reorder_track(drag.source, delta);
                }

                true
            }
            Msg::AddDetached => {
                self.global.add_track(None, Insertion::Unknown);
                self.picking = None;
                true
            }
            Msg::AddOn(target) => {
                self.global.add_track(Some(target), Insertion::Unknown);
                self.picking = None;
                true
            }
            Msg::RetapStrip(track_id, target) => {
                let Some(insertion) = self
                    .global
                    .tracks()
                    .borrow()
                    .get(&track_id)
                    .map(|t| t.insertion)
                else {
                    return false;
                };

                self.global
                    .set_track_tap(track_id, Some(target), insertion, ChannelMap::AUTO);

                self.picking = None;
                true
            }
            Msg::Feed(track_id, target) => {
                let at = self
                    .global
                    .tracks()
                    .borrow()
                    .get(&track_id)
                    .map(|t| t.feed.map(|f| f.insertion).unwrap_or(t.insertion));

                let Some(insertion) = at else {
                    return false;
                };

                self.global.set_track_feed(
                    track_id,
                    target.map(|target| api::TrackFeed { target, insertion }),
                );

                self.picking = None;
                true
            }
            Msg::FeedPoint(track_id, insertion) => {
                let target = self
                    .global
                    .tracks()
                    .borrow()
                    .get(&track_id)
                    .and_then(|t| t.feed)
                    .map(|f| f.target);

                let Some(target) = target else {
                    return false;
                };

                self.global
                    .set_track_feed(track_id, Some(api::TrackFeed { target, insertion }));

                true
            }
            Msg::Import(track_id) => {
                self.importing = Some(track_id);

                self.menu_lane = None;

                if let Some(input) = self.import_input.cast::<HtmlInputElement>() {
                    input.set_value("");
                    input.click();
                }

                false
            }
            Msg::Imported => {
                let Some(track_id) = self.importing.take() else {
                    return false;
                };

                let Some(input) = self.import_input.cast::<HtmlInputElement>() else {
                    return false;
                };

                let Some(file) = input.files().and_then(|files| files.get(0)) else {
                    return false;
                };

                let at = self.global.transport().borrow().transport.position;

                self.import(track_id, at, &file);
                false
            }
            Msg::SetFold(track_id, fold) => {
                self.global.set_track_fold(track_id, fold);
                self.menu = None;
                true
            }
            Msg::RetapPoint(track_id, insertion) => {
                let Some((target, channels)) = self
                    .global
                    .tracks()
                    .borrow()
                    .get(&track_id)
                    .map(|t| (t.target, t.channels))
                else {
                    return false;
                };

                self.global
                    .set_track_tap(track_id, target, insertion, channels);

                self.pointing = None;
                true
            }
            Msg::Pick(picking) => {
                if picking.is_some() {
                    self.menu_lane = None;
                }

                self.picking = picking;
                true
            }
            Msg::PointAt(aimed) => {
                if self.pointing == aimed {
                    return false;
                }

                self.pointing = aimed;
                true
            }
            Msg::ClearSelection => {
                if self.selected.is_empty() {
                    return false;
                }

                self.selected.clear();
                true
            }
            Msg::Cut => {
                let at = self.global.transport().borrow().transport.position;

                for snippet_id in &self.selected {
                    self.global.cut_snippet(*snippet_id, at);
                }

                false
            }
            Msg::SetTool(tool) => {
                if self.tool == tool {
                    return false;
                }

                self.tool = tool;
                self.pressed = None;
                self.band = None;
                self.drag = None;
                self.hovering = None;
                true
            }
            Msg::CutAt(at) => {
                let frame = self.frames_of(at);
                let position = self.snap_point(frame, Landing::Playhead).unwrap_or(frame);

                let cutting = {
                    let tracks = self.global.tracks().borrow();

                    tracks
                        .values()
                        .flat_map(|t| t.snippets.values())
                        .filter(|s| !s.recording && s.covers(position) && s.at != position)
                        .map(|s| s.id)
                        .collect::<Vec<_>>()
                };

                for snippet_id in cutting {
                    self.global.cut_snippet(snippet_id, position);
                }

                self.global
                    .set_transport(TransportCommand::Seek { position });

                false
            }
            Msg::GrabHead(x) => {
                self.head_sizing = Some((x, self.head_width()));
                false
            }
            Msg::DragHead(x) => {
                let Some((from, width)) = self.head_sizing else {
                    return false;
                };

                let next = (i64::from(width) + i64::from(x - from)).clamp(
                    i64::from(api::TracksConfig::MIN_HEAD_WIDTH),
                    i64::from(api::TracksConfig::MAX_HEAD_WIDTH),
                ) as u32;

                if self.head_drag == Some(next) {
                    return false;
                }

                self.head_drag = Some(next);
                true
            }
            Msg::DropHead => {
                let Some(_) = self.head_sizing.take() else {
                    return false;
                };

                let Some(width) = self.head_drag.take() else {
                    return true;
                };

                let mut next = self.global.tracks_config();
                next.head_width = Some(width);
                self.store_tracks(next);
                true
            }
            Msg::GrabLane(track_id, y) => {
                let height = self.lane_height(track_id);
                self.sizing = Some((track_id, y, height));
                false
            }
            Msg::DragLane(y) => {
                let Some((track_id, from, height)) = self.sizing else {
                    return false;
                };

                let next = (i64::from(height) + i64::from(y - from))
                    .clamp(i64::from(MIN_LANE_HEIGHT), i64::from(MAX_LANE_HEIGHT))
                    as u32;

                self.global
                    .tracks()
                    .borrow_mut()
                    .get_mut(&track_id)
                    .is_some_and(|t| {
                        let moved = t.height != next;
                        t.height = next;
                        moved
                    })
            }
            Msg::DropLane => {
                let Some((track_id, ..)) = self.sizing.take() else {
                    return false;
                };

                let height = self.lane_height(track_id);

                self.global.set_track_config(
                    track_id,
                    api::ConfigField::Height.key(),
                    api::Value::i64(i64::from(height)),
                );

                false
            }
            Msg::Restack(delta) => {
                if self.selected.is_empty() {
                    return false;
                }

                for snippet_id in &self.selected {
                    self.global.reorder_snippet(*snippet_id, delta);
                }

                true
            }
            Msg::RemoveSnippet => {
                self.removing_takes = false;

                if self.selected.is_empty() {
                    return false;
                }

                for snippet_id in self.selected.drain() {
                    self.global.remove_snippet(snippet_id);
                }

                true
            }
            Msg::Export(takes) => {
                self.export(takes);
                false
            }
            Msg::PressTake {
                snippet,
                grab,
                extend,
                draggable,
            } => {
                if extend {
                    if !self.selected.remove(&snippet) {
                        self.selected.insert(snippet);
                    }

                    return true;
                }

                if !self.selected.contains(&snippet) {
                    self.selected.clear();
                    self.selected.insert(snippet);
                }

                let grab = self.frames_of(grab);

                let lane = self.lane_of(snippet).unwrap_or(0);

                self.pressed = draggable.then_some(Gesture::Take {
                    snippet,
                    grab,
                    lane,
                });
                true
            }
            Msg::PressSurface { at, y, pan } => {
                self.pressed = Some(if pan {
                    Gesture::Pan {
                        from: at,
                        start: self.start,
                    }
                } else {
                    Gesture::Sweep {
                        at: self.frames_of(at),
                        y,
                    }
                });

                false
            }
            Msg::SnapMenu(open) => {
                if self.snap_open == open {
                    return false;
                }

                self.snap_open = open;
                true
            }
            Msg::ToggleSnap => {
                let mut next = self.global.tracks_config();
                next.snap = !next.snap;
                self.store_tracks(next);
                true
            }
            Msg::PressEdge {
                snippet,
                right,
                grab,
            } => {
                let Some((at, len)) = self.global.snippet_span(snippet) else {
                    return false;
                };

                let Some(offset) = self
                    .global
                    .tracks()
                    .borrow()
                    .values()
                    .find_map(|t| t.snippets.get(&snippet).map(|s| s.offset()))
                else {
                    return false;
                };

                if !self.selected.contains(&snippet) {
                    self.selected.clear();
                    self.selected.insert(snippet);
                }

                self.pressed = Some(Gesture::Edge {
                    snippet,
                    right,
                    grab: self.frames_of(grab),
                    at,
                    offset,
                    len,
                });

                true
            }
            Msg::SelectTrack(track_id) => {
                if self.track == Some(track_id) {
                    return false;
                }

                self.track = Some(track_id);
                true
            }
            Msg::Copy => {
                let Some(first) = self
                    .selected
                    .iter()
                    .filter_map(|id| self.global.snippet_at(*id))
                    .min()
                else {
                    return false;
                };

                let top = self
                    .selected
                    .iter()
                    .filter_map(|id| self.lane_of(*id))
                    .min()
                    .unwrap_or(0);

                let mut clipboard = self
                    .selected
                    .iter()
                    .filter_map(|id| {
                        let at = self.global.snippet_at(*id)?;
                        let lane = self.lane_of(*id)?;
                        Some((*id, at - first, lane - top))
                    })
                    .collect::<Vec<_>>();

                clipboard.sort_by_key(|&(id, from, lane)| (from, lane, id));

                self.clipboard = clipboard;
                false
            }
            Msg::Paste => {
                if self.clipboard.is_empty() {
                    return false;
                }

                let playhead = self.global.transport().borrow().transport.position;

                let column = self
                    .global
                    .tracks()
                    .borrow()
                    .values()
                    .map(|t| t.id)
                    .collect::<Vec<_>>();

                let aimed = self
                    .track
                    .and_then(|id| column.iter().position(|&other| other == id));

                for &(snippet_id, from, lane) in &self.clipboard {
                    let to = aimed
                        .map(|aimed| column.get((aimed + lane).min(column.len().saturating_sub(1))))
                        .and_then(|id| id.copied());

                    self.global.copy_snippet(snippet_id, playhead + from, to);
                }

                false
            }
            Msg::LaneMenu(aimed) => {
                if self.menu_lane == aimed {
                    return false;
                }

                self.menu_lane = aimed;
                true
            }
            Msg::MenuFor(aimed) => {
                if self.menu == aimed {
                    return false;
                }

                self.menu = aimed;
                true
            }
            Msg::DragPlayhead(at, held, shifted) => {
                self.shifted = shifted;

                if self.grabbing && !held {
                    return Component::update(self, ctx, Msg::DropPlayhead);
                }

                self.hover_playhead(at)
            }
            Msg::GrabPlayhead(at, shifted) => {
                self.shifted = shifted;
                self.grabbing = true;
                self.hover_playhead(at);
                true
            }
            Msg::DropPlayhead => {
                if !std::mem::take(&mut self.grabbing) {
                    return false;
                }

                let Some(position) = self.hovering else {
                    return false;
                };

                self.global
                    .set_transport(TransportCommand::Seek { position });

                true
            }
            Msg::LeftTimeline => {
                if self.grabbing {
                    return false;
                }

                if self.hovering.take().is_none() {
                    return false;
                }

                true
            }
            Msg::SeekEnd => {
                let end = self
                    .global
                    .tracks()
                    .borrow()
                    .values()
                    .flat_map(|t| t.snippets.values())
                    .map(|s| s.at.saturating_add(s.len()))
                    .max()
                    .unwrap_or(0);

                self.global
                    .set_transport(TransportCommand::Seek { position: end });

                false
            }
            Msg::PlayheadTo(position) => {
                self.global
                    .set_transport(TransportCommand::Seek { position });

                self.menu = None;
                true
            }
            Msg::RulerWidth(width) => {
                let was = ruler_ticks(self.ruler_width);
                self.ruler_width = width;
                ruler_ticks(width) != was
            }
            Msg::PanBy(seconds) => {
                let start = (self.start + seconds).max(0.0);

                if start == self.start {
                    return false;
                }

                self.start = start;
                true
            }
            Msg::Moved {
                at,
                y,
                held,
                shifted,
            } => {
                self.shifted = shifted;

                if let Some(seam) = self.seam {
                    if !held {
                        self.seam = None;
                        return true;
                    }

                    let Some(anchor) = seam.anchor else {
                        self.seam = Some(Seam {
                            anchor: Some(at),
                            ..seam
                        });

                        return false;
                    };

                    let moved = (at - anchor) * self.span * self.rate();
                    let start = (seam.start as f64 + moved).max(0.0) as u64;

                    self.global
                        .slide_part(seam.snippet_id, seam.part, start, false);
                    return true;
                }

                if let Some(fading) = self.fade {
                    if !held {
                        self.fade = None;
                        return true;
                    }

                    let Some(anchor) = fading.anchor else {
                        self.fade = Some(Fading {
                            anchor: Some(at),
                            ..fading
                        });

                        return false;
                    };

                    let moved = (at - anchor) * self.span * self.rate();

                    let moved = match fading.tail {
                        true => -moved,
                        false => moved,
                    };

                    let frames = (fading.frames as f64 + moved).max(0.0) as u64;

                    self.global.fade_snippet(
                        fading.snippet_id,
                        fading.part,
                        fading.tail,
                        frames,
                        false,
                    );

                    return true;
                }

                if matches!(self.tool, Tool::Cut) && self.pressed.is_none() && self.drag.is_none() {
                    return self.hover_playhead(at);
                }

                if !held {
                    return match (self.pressed.is_some(), self.drag.is_some()) {
                        (false, false) => false,
                        _ => Component::update(self, ctx, Msg::Released),
                    };
                }

                let to = self.frames_of(at);

                match self.pressed {
                    Some(Gesture::Take {
                        snippet,
                        grab: from,
                        lane,
                    }) => {
                        let over = self.lane_at(y);

                        let was = *self.drag.get_or_insert(Drag {
                            snippet,
                            from,
                            to: from,
                            from_lane: lane,
                            to_lane: lane,
                            restack: 0,
                        });

                        let mut drag = Drag {
                            to,
                            to_lane: over.unwrap_or(was.to_lane),
                            restack: 0,
                            ..was
                        };

                        self.drag = Some(drag);

                        drag.restack = self.pushed(drag, y);

                        self.drag = Some(drag);

                        drag != was
                    }
                    Some(Gesture::Sweep {
                        at: from,
                        y: from_y,
                    }) => {
                        let band = Band {
                            from_at: from,
                            to_at: to,
                            from_y,
                            to_y: y,
                        };

                        if self.band == Some(band) {
                            return false;
                        }

                        self.band = Some(band);
                        self.selected = self.swept(band);
                        true
                    }
                    Some(Gesture::Edge {
                        snippet,
                        right,
                        grab,
                        at: was_at,
                        offset: was_offset,
                        len: was_len,
                    }) => {
                        let edge = if right {
                            was_at.saturating_add(was_len)
                        } else {
                            was_at
                        };

                        let want = edge.saturating_add_signed(to as i64 - grab as i64);
                        let landed = self.snap_point(want, Landing::Take).unwrap_or(want);
                        let delta = landed as i64 - edge as i64;

                        let (at, offset, len) = resized(right, delta, was_at, was_offset, was_len);

                        self.global.resize_snippet(snippet, at, offset, len, false);
                        true
                    }
                    Some(Gesture::Pan { from, start }) => {
                        let start = (start - (at - from) * self.span).max(0.0);

                        if start == self.start {
                            return false;
                        }

                        self.start = start;
                        true
                    }
                    None => false,
                }
            }
            Msg::GrabSeam(snippet_id, part) => {
                let Some(start) = self.part_start(snippet_id, part) else {
                    return false;
                };

                self.seam = Some(Seam {
                    snippet_id,
                    part,
                    anchor: None,
                    start,
                });

                true
            }
            Msg::SeamMenu(at) => {
                self.seam_menu = at;
                true
            }
            Msg::FadeMenu(at) => {
                self.fade_menu = at;
                true
            }
            Msg::ResetFade(snippet_id, part, tail) => {
                self.global.fade_snippet(snippet_id, part, tail, 0, true);
                self.fade_menu = None;
                true
            }
            Msg::GrabFade(snippet_id, part, tail) => {
                let Some(frames) = self.fade_of(snippet_id, part, tail) else {
                    return false;
                };

                self.fade = Some(Fading {
                    snippet_id,
                    part,
                    tail,
                    anchor: None,
                    frames,
                });

                true
            }
            Msg::SetShape(snippet_id, part, shape, fade) => {
                self.global.shape_snippet(snippet_id, part, shape, fade);
                self.seam_menu = None;
                true
            }
            Msg::JoinSelected => {
                let selected = self.selected.iter().copied().collect::<Vec<_>>();

                self.global
                    .join_snippets(&selected, api::FadeShape::default());

                self.menu = None;
                true
            }
            Msg::PartSelected => {
                let aimed = self.menu.map(|m| m.at);

                for snippet_id in aimed.into_iter().chain(
                    self.selected
                        .iter()
                        .copied()
                        .filter(|id| Some(*id) != aimed)
                        .collect::<Vec<_>>(),
                ) {
                    self.global.part_snippet(snippet_id);
                }

                self.menu = None;
                true
            }
            Msg::Released => {
                let pressed = self.pressed.take();
                let band = self.band.take();

                if let Some(seam) = self.seam.take() {
                    if let Some(start) = self.part_start(seam.snippet_id, seam.part) {
                        self.global
                            .slide_part(seam.snippet_id, seam.part, start, true);
                    }

                    return true;
                }

                if let Some(fading) = self.fade.take() {
                    if let Some(frames) = self.fade_of(fading.snippet_id, fading.part, fading.tail)
                    {
                        self.global.fade_snippet(
                            fading.snippet_id,
                            fading.part,
                            fading.tail,
                            frames,
                            true,
                        );
                    }

                    return true;
                }

                if let Some(Gesture::Edge { snippet, .. }) = pressed {
                    if let Some((at, offset, len)) = self.stretch(snippet) {
                        self.global.resize_snippet(snippet, at, offset, len, true);
                    }

                    self.want_peaks(ctx);
                    return true;
                }

                if band.is_none() && matches!(pressed, Some(Gesture::Sweep { .. })) {
                    let had = !self.selected.is_empty() || self.track.is_some();
                    self.selected.clear();
                    self.track = None;

                    if had {
                        return true;
                    }
                }

                let Some(drag) = self.drag.take() else {
                    if let Some(Gesture::Take { snippet, .. }) = pressed
                        && self.selected.len() > 1
                    {
                        self.selected.clear();
                        self.selected.insert(snippet);
                        return true;
                    }

                    return band.is_some();
                };

                let delta = self.snapped(drag);

                let lanes = self.lane_delta(drag);

                if drag.restack != 0 {
                    self.global.reorder_snippet(drag.snippet, drag.restack);
                }

                if delta == 0 && lanes == 0 {
                    return true;
                }

                let moves = {
                    let tracks = self.global.tracks().borrow();
                    let column = tracks.values().map(|t| t.id).collect::<Vec<_>>();
                    let mut moves = Vec::new();

                    for (lane, track) in tracks.values().enumerate() {
                        let to = column.get(lane.saturating_add_signed(lanes)).copied();

                        for snippet in track.snippets.values() {
                            if self.selected.contains(&snippet.id) {
                                moves.push((
                                    snippet.id,
                                    snippet.at.saturating_add_signed(delta),
                                    to,
                                ));
                            }
                        }
                    }

                    moves
                };

                for (snippet_id, at, to) in moves {
                    self.global.move_snippet(snippet_id, at, to);
                }

                true
            }
            Msg::Peaks(key, tail) => {
                self.asking.remove(&key);

                let Some(tail) = tail else {
                    self.drawn.remove(&key);
                    return false;
                };

                let peaks = Rc::make_mut(self.peaks.entry(key).or_default());

                peaks.absorb(
                    tail.first,
                    tail.bucket,
                    tail.channels,
                    tail.origin,
                    &tail.min,
                    &tail.max,
                );

                self.want_peaks(ctx);

                true
            }
            Msg::Seek(at) => {
                let position = self.frames_of(at);

                self.global
                    .set_transport(TransportCommand::Seek { position });

                false
            }
        }
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();
        let tracks = self.global.tracks().borrow();

        if tracks.values().next().is_none() {
            return html! {
                <section class="tracks">
                    {self.transport(ctx)}
                    <section class="tracks-empty">
                        {self.l10n.text("tracks-empty")}
                    </section>
                </section>
            };
        }

        let lanes = tracks
            .values()
            .enumerate()
            .map(|(lane, track)| self.lane(ctx, &tracks, lane, track))
            .collect::<Html>();

        let ruler = self.ruler.clone();
        let lanes_ref = self.lanes.clone();

        let onpointerdown = {
            let ruler = ruler.clone();
            let lanes_ref = lanes_ref.clone();
            let tool = self.tool;

            link.batch_callback(move |e: PointerEvent| {
                if let Some(target) = e.target_dyn_into::<web_sys::Element>()
                    && target
                        .closest("button, input, select, textarea, rotary, [contenteditable]")
                        .ok()
                        .flatten()
                        .is_some()
                {
                    return None;
                }

                if e.button() == 2 {
                    return None;
                }

                let pan = e.button() == 1;

                if pan {
                    e.prevent_default();
                }

                if matches!(tool, Tool::Cut) && !pan {
                    return Some(Msg::CutAt(fraction_of(&ruler, &e)?));
                }

                if let Some(lanes) = lanes_ref.cast::<web_sys::Element>() {
                    let _ = lanes.set_pointer_capture(e.pointer_id());
                }

                Some(Msg::PressSurface {
                    at: fraction_of(&ruler, &e)?,
                    y: down_of(&lanes_ref, &e)?,
                    pan,
                })
            })
        };

        let onpointermove = link.batch_callback(move |e: PointerEvent| {
            Some(Msg::Moved {
                at: fraction_of(&ruler, &e)?,
                y: down_of(&lanes_ref, &e)?,
                held: e.buttons() != 0,
                shifted: e.shift_key(),
            })
        });

        let onpointerup = link.callback(|_: PointerEvent| Msg::Released);

        let onkeydown = link.batch_callback(|e: KeyboardEvent| {
            if is_typing(e.target()) {
                return None;
            }

            match e.key().as_str() {
                "Delete" | "Backspace" => {
                    e.prevent_default();
                    Some(Msg::RemoveSnippet)
                }
                "Home" => {
                    e.prevent_default();
                    Some(Msg::Seek(0.0))
                }
                "End" => {
                    e.prevent_default();
                    Some(Msg::SeekEnd)
                }
                "ArrowUp" => {
                    e.prevent_default();
                    Some(Msg::Restack(1))
                }
                "ArrowDown" => {
                    e.prevent_default();
                    Some(Msg::Restack(-1))
                }
                "c" | "C" if e.ctrl_key() || e.meta_key() => {
                    e.prevent_default();
                    Some(Msg::Copy)
                }
                "v" | "V" if e.ctrl_key() || e.meta_key() => {
                    e.prevent_default();
                    Some(Msg::Paste)
                }
                "Escape" => Some(Msg::ClearSelection),
                _ => None,
            }
        });

        html! {
            <section class="tracks" data-test="tracks">
                <input
                    ref={self.import_input.clone()}
                    type="file"
                    class="offscreen"
                    accept="audio/wav,audio/x-wav,.wav"
                    data-test="import-file"
                    onchange={link.callback(|_: Event| Msg::Imported)}
                />

                {self.prompts(ctx)}
                {self.transport(ctx)}
                <section
                    ref={self.lanes.clone()}
                    class={classes!("tracks-lanes", matches!(self.tool, Tool::Cut).then_some("cutting"))}
                    style={format!("--head-width: {}px", self.head_width())}
                    tabindex="0"
                    {onpointerdown}
                    {onpointermove}
                    {onpointerup}
                    onpointercancel={link.callback(|_: PointerEvent| Msg::Released)}
                    onpointerleave={link.callback(|_: PointerEvent| Msg::LeftTimeline)}
                    {onkeydown}
                >
                    {self.ruler(ctx)}
                    {lanes}
                    <button
                        ref={self.anchor.clone()}
                        type="button"
                        class="tracks-add"
                        data-test="add-track"
                        title={self.l10n.text("tracks-add")}
                        onpointerdown={|e: PointerEvent| e.stop_propagation()}
                        onclick={link.callback(|_: MouseEvent| Msg::Pick(Some(Picking::Add)))}
                    >
                        <span class="icon plus" />
                    </button>
                    {self.band_mark()}
                </section>
            </section>
        }
    }
}

impl Tracks {
    /// Where the playhead is, drawn.
    fn playhead_mark(&self) -> Html {
        let at = (self.playhead() - self.start) / self.span * 100.0;

        if !(0.0..=100.0).contains(&at) {
            return Html::default();
        }

        html! {
            <span class="tracks-playhead" style={format!("left: {at:.4}%")} />
        }
    }

    /// Where a drag would put the playhead.
    fn ghost_mark(&self) -> Html {
        let Some(position) = self.hovering else {
            return Html::default();
        };

        let seconds = position as f64 / self.rate();
        let at = (seconds - self.start) / self.span * 100.0;

        if !(0.0..=100.0).contains(&at) {
            return Html::default();
        }

        html! {
            <span class="tracks-ghost" style={format!("left: {at:.4}%")}>
                <span class="tracks-ghost-at">{self.reading(seconds)}</span>
            </span>
        }
    }

    /// How far apart the ruler's readings are when they follow the grid.
    fn ruler_grid(&self, count: usize) -> Option<f64> {
        let config = self.global.tracks_config();

        if !config.has_grid() {
            return None;
        }

        let grid = config.grid();

        if !grid.is_finite() || grid <= 0.0 || self.span <= 0.0 {
            return None;
        }

        let per = (self.span / grid / count as f64).ceil().max(1.0);
        let step = grid * per;

        (step <= self.span).then_some(step)
    }

    /// The graph's sample rate, or a fallback.
    fn rate(&self) -> f64 {
        let rate = self.samples.samples().borrow().sample_rate();

        if rate == 0 { 48_000.0 } else { f64::from(rate) }
    }

    /// Where the playhead is, in seconds.
    fn playhead(&self) -> f64 {
        self.global.transport().borrow().transport.position as f64 / self.rate()
    }

    /// A fraction across the timeline, as a frame on the transport.
    fn frames_of(&self, fraction: f64) -> u64 {
        let seconds = (self.start + fraction.clamp(0.0, 1.0) * self.span).max(0.0);
        (seconds * self.rate()) as u64
    }

    /// Where a frame sits across the timeline, as a percentage.
    fn percent_of(&self, frames: u64) -> f64 {
        let seconds = frames as f64 / self.rate();
        (seconds - self.start) / self.span * 100.0
    }

    /// How far a drag has actually moved, once it has been allowed to land on
    /// something.
    fn snapped(&self, drag: Drag) -> i64 {
        self.held(self.aimed(drag))
    }

    /// **How far the selection may travel, which is as far as its earliest take
    /// may.**
    fn held(&self, delta: i64) -> i64 {
        let earliest = self
            .selected
            .iter()
            .filter_map(|id| self.global.snippet_at(*id))
            .min()
            .unwrap_or(0);

        held_delta(delta, earliest)
    }

    /// Where a drag has reached, once snapping has had its say.
    fn aimed(&self, drag: Drag) -> i64 {
        let raw = drag.to as i64 - drag.from as i64;

        let Some((at, len)) = self.global.snippet_span(drag.snippet) else {
            return raw;
        };

        let start = at.saturating_add_signed(raw);
        let end = start.saturating_add(len);

        let head = self.snap_point(start, Landing::Take);
        let tail = self.snap_point(end, Landing::Take);

        match (head, tail) {
            (Some(head), Some(tail)) => {
                if head.abs_diff(start) <= tail.abs_diff(end) {
                    raw + (head as i64 - start as i64)
                } else {
                    raw + (tail as i64 - end as i64)
                }
            }
            (Some(head), None) => raw + (head as i64 - start as i64),
            (None, Some(tail)) => raw + (tail as i64 - end as i64),
            (None, None) => raw,
        }
    }

    /// The nearest thing `frame` would land on, if snapping is on and anything
    /// is near enough.
    fn snap_point(&self, frame: u64, landing: Landing) -> Option<u64> {
        let config = self.global.tracks_config();

        if !config.snap || self.shifted {
            return None;
        }

        let near = (self.span * SNAP_NEAR * self.rate()) as u64;
        let mut best: Option<u64> = None;

        let mut offer = |candidate: u64| {
            if candidate.abs_diff(frame) > near {
                return;
            }

            if best.is_none_or(|best| candidate.abs_diff(frame) < best.abs_diff(frame)) {
                best = Some(candidate);
            }
        };

        if matches!(landing, Landing::Take) {
            offer(self.global.transport().borrow().transport.position);
        }

        {
            let tracks = self.global.tracks().borrow();

            for snippet in tracks.values().flat_map(|t| t.snippets.values()) {
                if self.selected.contains(&snippet.id) {
                    continue;
                }

                offer(snippet.at);
                offer(snippet.at.saturating_add(snippet.len()));
            }
        }

        if best.is_some() {
            return best;
        }

        let grid = config.has_grid().then(|| config.grid() * self.rate())?;

        (grid >= 1.0).then(|| ((frame as f64 / grid).round() * grid).max(0.0) as u64)
    }

    /// Note where a drag on the playhead has reached.
    fn hover_playhead(&mut self, at: f64) -> bool {
        let frame = self.frames_of(at);
        let position = Some(self.snap_point(frame, Landing::Playhead).unwrap_or(frame));

        if self.hovering == position {
            return false;
        }

        self.hovering = position;
        true
    }

    /// Move the view so that `focus` seconds sits `at` across it.
    fn focus_view(&mut self, focus: f64, at: f64) {
        self.start = (focus - at.clamp(0.0, 1.0) * self.span).max(0.0);
    }

    /// The transport bar: what the playhead is doing, and the zoom.
    fn transport(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let edits = (!self.selected.is_empty()).then(|| {
            let cut = Block::new("cut", "cut", self.l10n.text("tracks-cut"))
                .icon("scissors")
                .onclick(link.callback(|_: MouseEvent| Msg::Cut));

            let remove = Block::new("remove", "remove-snippet", self.l10n.text("tracks-remove"))
                .icon("trash")
                .active(self.removing_takes)
                .anchor(self.remove_takes_anchor.clone())
                .onclick(link.callback(|_: MouseEvent| Msg::ArmRemoveTakes(true)));

            html! { {row([cut, remove])} }
        });

        let takes = (!self.selected.is_empty()).then(|| {
            Block::new(
                "export",
                "export-takes",
                self.l10n.text("tracks-export-takes"),
            )
            .icon("arrow-down-on-square")
            .onclick(link.callback(|_: MouseEvent| Msg::Export(true)))
        });

        let export = row([
            Block::new("export", "export", self.l10n.text("tracks-export"))
                .icon("arrow-down-tray")
                .onclick(link.callback(|_: MouseEvent| Msg::Export(false))),
        ]
        .into_iter()
        .chain(takes));

        let config = self.global.tracks_config();

        let tools = html! {
            <span class="segmented tracks-tools" data-test="tracks-tools">
                {for [
                    (Tool::Hand, "tool-hand", "hand-raised", "tracks-tool-hand"),
                    (Tool::Cut, "tool-cut", "scissors", "tracks-tool-cut"),
                ]
                .into_iter()
                .map(|(tool, test, icon, title)| {
                    let active = self.tool == tool;

                    html! {
                        <button
                            type="button"
                            class={classes!("form-toggle", active.then_some("active"))}
                            data-test={test}
                            title={self.l10n.text(title)}
                            aria-pressed={active.to_string()}
                            onclick={link.callback(move |_: MouseEvent| Msg::SetTool(tool))}
                        >
                            <span class={classes!("icon", icon)} />
                        </button>
                    }
                })}
            </span>
        };

        let snap = Block::new("snap", "snap", self.l10n.text("tracks-snap"))
            .icon("cursor-arrow-rays")
            .pressed(config.snap)
            .onclick(link.callback(|_: MouseEvent| Msg::ToggleSnap));

        let grid = Block::new("snap", "grid", self.l10n.text("tracks-grid"))
            .icon("view-columns")
            .pressed(config.has_grid())
            .anchor(self.snap_anchor.clone())
            .onclick(link.callback(|_: MouseEvent| Msg::SnapMenu(true)));

        let zoom = html! {
            <readout
                class="tracks-span clickable"
                data-test="tracks-span"
                title={self.l10n.text("tracks-zoom-hint")}
                oncontextmenu={link.callback(|e: MouseEvent| {
                    e.prevent_default();
                    Msg::ZoomMenu(Some((f64::from(e.client_x()), f64::from(e.client_y()))))
                })}
            >
                {span_label(self.span)}
            </readout>
        };

        html! {
            <section class="tracks-transport">
                <TransportBar ready={ctx.props().ready} />
                {edits}
                {export}
                {tools}
                {row([snap, grid])}
                {self.snap_menu(ctx)}
                <section class="tracks-zoom">{zoom}</section>
                {self.zoom_menu(ctx)}
                {self.seam_menu(ctx)}
                {self.fade_menu(ctx)}
                {self.picker(ctx)}
                {self.point_picker(ctx)}
            </section>
        }
    }

    /// The strips a lane can be made on, or repointed to.
    fn lane_anchors(&self, track_id: TrackId) -> (NodeRef, NodeRef) {
        self.anchors
            .borrow_mut()
            .entry(track_id)
            .or_insert_with(|| (NodeRef::default(), NodeRef::default()))
            .clone()
    }

    /// Where a lane's source picker places itself.
    fn lane_source_anchor(&self, track_id: TrackId) -> NodeRef {
        let (source, head) = self.lane_anchors(track_id);

        if source.get().is_some() { source } else { head }
    }

    /// How tall a lane is drawn.
    fn lane_height(&self, track_id: TrackId) -> u32 {
        let height = self
            .global
            .tracks()
            .borrow()
            .get(&track_id)
            .map(|t| t.height)
            .unwrap_or(0);

        if height == 0 {
            LANE_HEIGHT
        } else {
            height.clamp(MIN_LANE_HEIGHT, MAX_LANE_HEIGHT)
        }
    }

    /// A moment as the window is currently reading time.
    fn reading(&self, seconds: f64) -> String {
        match self.global.tracks_config().tempo {
            Some(tempo) => tempo.label(seconds),
            None => timecode(seconds),
        }
    }

    /// Whether anything selected has somewhere to go in the stack.
    fn can_restack(&self, delta: i32) -> bool {
        let tracks = self.global.tracks().borrow();

        tracks.values().any(|track| {
            let mut order = track.snippets.values().collect::<Vec<_>>();
            order.sort_by_key(|s| (s.ord, s.at, s.id));

            order.iter().enumerate().any(|(index, snippet)| {
                if !self.selected.contains(&snippet.id) {
                    return false;
                }

                if delta > 0 {
                    index + 1 < order.len()
                } else {
                    index > 0
                }
            })
        })
    }

    /// Where a take begins and what stretch of its recording it plays.
    fn stretch(&self, snippet_id: SnippetId) -> Option<(u64, u64, u64)> {
        let tracks = self.global.tracks().borrow();

        tracks
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .map(|s| (s.at, s.offset(), s.len()))
    }

    /// A part's fade length at one end, read fresh off the model.
    fn fade_of(&self, snippet_id: SnippetId, part: usize, tail: bool) -> Option<u64> {
        self.global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part))
            .map(|p| match tail {
                true => p.fade_out,
                false => p.fade_in,
            })
    }

    /// Where a part sits inside its take, read fresh off the model.
    fn part_start(&self, snippet_id: SnippetId, part: usize) -> Option<u64> {
        self.global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part))
            .map(|p| p.start)
    }

    /// How wide a lane's head is, drag included.
    fn head_width(&self) -> u32 {
        self.head_drag
            .unwrap_or_else(|| self.global.tracks_config().head_width())
    }

    /// Write the tracks settings back.
    fn store_tracks(&self, next: api::TracksConfig) {
        if let Some(payload) = next.encode() {
            self.global
                .set_config(api::TracksConfig::KEY, payload, api::TracksConfig::SCOPE);
        }
    }

    /// What a zoom holds still, as stored.
    fn zoom_focus(&self) -> api::ZoomFocus {
        self.global.tracks_config().zoom_focus
    }

    /// The grid, drawn down every lane.
    fn grid_marks(&self) -> Html {
        let config = self.global.tracks_config();

        if !config.has_grid() {
            return Html::default();
        }

        let grid = config.grid();
        let count = self.span / grid;

        if !(1.0..=MAX_GRID_LINES).contains(&count) {
            return Html::default();
        }

        let first = (self.start / grid).ceil();
        let lines = (count.ceil() as usize) + 1;

        let bar = config.bar();

        (0..lines)
            .map(|n| {
                let line = first + n as f64;
                let at = line * grid;
                let x = (at - self.start) / self.span * 100.0;

                let downbeat = bar.is_some_and(|bar| (line as i64).rem_euclid(bar as i64) == 0);

                html! {
                    <span
                        class={classes!("tracks-grid", downbeat.then_some("bar"))}
                        style={format!("left: {x:.4}%")}
                    />
                }
            })
            .collect()
    }

    /// The sweep, drawn.
    fn band_mark(&self) -> Html {
        let Some(band) = self.band else {
            return Html::default();
        };

        let (from_at, to_at, from_y, to_y) = band.bounds();

        let Some(lanes) = self.lanes.cast::<web_sys::Element>() else {
            return Html::default();
        };

        let Some(ruler) = self.ruler.cast::<web_sys::Element>() else {
            return Html::default();
        };

        let lanes = lanes.get_bounding_client_rect();
        let ruler = ruler.get_bounding_client_rect();

        let offset = ruler.left() - lanes.left();
        let width = ruler.width();

        let left = offset + self.percent_of(from_at) / 100.0 * width;
        let right = offset + self.percent_of(to_at) / 100.0 * width;

        html! {
            <span
                class="tracks-band"
                style={format!(
                    "left: {left:.1}px; width: {:.1}px; top: {from_y:.1}px; height: {:.1}px",
                    (right - left).max(0.0),
                    (to_y - from_y).max(0.0),
                )}
            />
        }
    }

    /// Every take a sweep covers.
    fn lane_of(&self, snippet_id: SnippetId) -> Option<usize> {
        self.global
            .tracks()
            .borrow()
            .values()
            .position(|t| t.snippets.contains_key(&snippet_id))
    }

    /// Which lane a pointer is over, or `None` past either end of the column.
    fn lane_at(&self, y: f64) -> Option<usize> {
        let tracks = self.global.tracks().borrow();

        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        if y < top {
            return None;
        }

        for (index, track) in tracks.values().enumerate() {
            let bottom = top + f64::from(self.lane_height(track.id));

            if y < bottom {
                return Some(index);
            }

            top = bottom;
        }

        None
    }

    /// How many lanes a drag would move the selection down the column.
    fn lane_delta(&self, drag: Drag) -> isize {
        let delta = drag.to_lane as isize - drag.from_lane as isize;

        if delta == 0 {
            return 0;
        }

        let tracks = self.global.tracks().borrow();
        let lanes = tracks.values().count();

        let mut highest = usize::MAX;
        let mut lowest = 0;

        for (index, track) in tracks.values().enumerate() {
            if track
                .snippets
                .values()
                .any(|s| self.selected.contains(&s.id) && !s.recording)
            {
                highest = highest.min(index);
                lowest = lowest.max(index);
            }
        }

        if highest == usize::MAX {
            return 0;
        }

        delta.clamp(
            -(highest as isize),
            lanes.saturating_sub(1 + lowest) as isize,
        )
    }

    /// Every take that lands in one lane, where it lands, and which row it is
    /// drawn in — the gesture in force.
    fn arranged<'a>(
        &self,
        tracks: &'a ById<TrackId, Track>,
        track: &'a Track,
        lane: usize,
    ) -> (Vec<(Placed<'a>, usize)>, usize) {
        let drag = self.drag;

        let crossing = drag.map(|d| self.lane_delta(d)).unwrap_or(0);
        let moved = drag.map(|d| self.snapped(d)).unwrap_or(0);

        let mut here = Vec::new();

        let mut push = |index: usize, snippet: &'a Snippet| {
            let carried = self.selected.contains(&snippet.id) && !snippet.recording;

            let lands = if carried {
                index.saturating_add_signed(crossing)
            } else {
                index
            };

            if lands != lane {
                return;
            }

            let at = if carried {
                snippet.at.saturating_add_signed(moved)
            } else {
                snippet.at
            };

            here.push(Placed {
                snippet,
                at,
                ord: snippet.ord,
            });
        };

        if crossing == 0 {
            for snippet in track.snippets.values() {
                push(lane, snippet);
            }
        } else {
            for (index, other) in tracks.values().enumerate() {
                for snippet in other.snippets.values() {
                    push(index, snippet);
                }
            }
        }

        if let Some(drag) = drag.filter(|d| d.restack != 0) {
            let mut run = here.iter().map(|p| p.snippet.id).collect::<Vec<_>>();
            run.sort_by_key(|id| {
                here.iter()
                    .find(|p| p.snippet.id == *id)
                    .map(|p| (p.ord, p.at, p.snippet.id))
                    .unwrap_or_default()
            });

            if let Some(from) = run.iter().position(|id| *id == drag.snippet) {
                let moved = run.remove(from);
                run.insert(reordered(from, run.len() + 1, drag.restack), moved);

                for (ord, id) in run.into_iter().enumerate() {
                    if let Some(p) = here.iter_mut().find(|p| p.snippet.id == id) {
                        p.ord = ord as u32;
                    }
                }
            }
        }

        stack(here)
    }

    fn pushed(&self, drag: Drag, y: f64) -> i32 {
        if drag.to_lane != drag.from_lane || self.selected.len() > 1 {
            return 0;
        }

        let tracks = self.global.tracks().borrow();

        let Some(track) = tracks.values().nth(drag.to_lane) else {
            return 0;
        };

        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        for other in tracks.values().take(drag.to_lane) {
            top += f64::from(self.lane_height(other.id));
        }

        let height = f64::from(self.lane_height(track.id));

        let mut run = track.snippets.values().map(placed_at).collect::<Vec<_>>();
        run.sort_by_key(|p| (p.ord, p.at, p.snippet.id));

        let Some(from) = run.iter().position(|p| p.snippet.id == drag.snippet) else {
            return 0;
        };

        let span = Placed {
            at: run[from].at.saturating_add_signed(self.snapped(drag)),
            ..run[from]
        }
        .span();

        let column = run
            .iter()
            .enumerate()
            .filter(|(index, p)| *index != from && p.overlaps(span))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();

        let (_, stacked) = self.arranged(&tracks, track, drag.to_lane);
        let row = ((y - top) / height * stacked as f64).floor().max(0.0) as usize;

        pushed_to(&column, from, row.min(column.len()))
    }

    fn swept(&self, band: Band) -> HashSet<SnippetId> {
        let (from_at, to_at, from_y, to_y) = band.bounds();

        let tracks = self.global.tracks().borrow();
        let mut swept = HashSet::new();

        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        for track in tracks.values() {
            let height = f64::from(self.lane_height(track.id));
            let lane_top = top;
            let lane_bottom = top + height;
            top = lane_bottom;

            if lane_bottom <= from_y || lane_top >= to_y {
                continue;
            }

            let (placed, stacked) = stack(track.snippets.values().map(placed_at).collect());
            let row_height = height / stacked as f64;

            for (take, row) in placed {
                let row_top = lane_top + row as f64 * row_height;
                let row_bottom = row_top + row_height;

                if row_bottom <= from_y || row_top >= to_y {
                    continue;
                }

                if take.overlaps((from_at, to_at)) {
                    swept.insert(take.snippet.id);
                }
            }
        }

        swept
    }

    /// Zooming with the wheel, and panning it sideways.
    fn zoom_wheel(&self, ctx: &Context<Self>) -> Callback<WheelEvent> {
        let ruler = self.ruler.clone();
        let span = self.span;

        ctx.link().batch_callback(move |e: WheelEvent| {
            let sideways = if e.ctrl_key() {
                e.delta_y()
            } else {
                e.delta_x()
            };

            if sideways != 0.0 {
                e.prevent_default();

                let width = ruler
                    .cast::<web_sys::Element>()
                    .map(|ruler| ruler.get_bounding_client_rect().width())
                    .unwrap_or_default();

                if width <= 0.0 {
                    return None;
                }

                return Some(Msg::PanBy(sideways / width * span));
            }

            let delta = e.delta_y();

            if delta == 0.0 {
                return None;
            }

            e.prevent_default();

            let pointer = fraction_of(&ruler, &e).unwrap_or(0.5);

            Some(Msg::Zoom(if delta > 0.0 { 1 } else { -1 }, pointer))
        })
    }

    fn picker(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let Some(picking) = self.picking else {
            return Html::default();
        };

        let current = match picking {
            Picking::Add => None,
            Picking::Strip(track_id) => self
                .global
                .tracks()
                .borrow()
                .get(&track_id)
                .and_then(|t| t.target),
            Picking::Feed(track_id) => self
                .global
                .tracks()
                .borrow()
                .get(&track_id)
                .and_then(|t| t.feed)
                .map(|f| f.target),
        };

        let ports = self.global.ports().borrow();

        let detached = match picking {
            Picking::Add => Some(html! {
                <menu-group>
                    <button
                        type="button"
                        class="menu-item"
                        data-test="track-pick-none"
                        onclick={link.callback(|_: MouseEvent| Msg::AddDetached)}
                    >
                        {self.l10n.text("tracks-source-none")}
                    </button>
                </menu-group>
            }),
            Picking::Feed(track_id) => Some(html! {
                <menu-group>
                    <button
                        type="button"
                        class={classes!(
                            "menu-item",
                            current.is_none().then_some("active"),
                        )}
                        data-test="track-feed-tap"
                        onclick={link.callback(move |_: MouseEvent| Msg::Feed(track_id, None))}
                    >
                        {self.l10n.text("tracks-feed-tap")}
                    </button>
                </menu-group>
            }),
            Picking::Strip(_) => None,
        };

        let section = |heading: AttrValue, strips: Vec<(TrackTarget, String)>| -> Html {
            if strips.is_empty() {
                return Html::default();
            }

            let entries = strips
                .into_iter()
                .map(|(target, name)| {
                    let onclick = link.callback(move |_: MouseEvent| match picking {
                        Picking::Add => Msg::AddOn(target),
                        Picking::Strip(track_id) => Msg::RetapStrip(track_id, target),
                        Picking::Feed(track_id) => Msg::Feed(track_id, Some(target)),
                    });

                    html! {
                        <button
                            key={name.clone()}
                            type="button"
                            class={classes!(
                                "menu-item",
                                (current == Some(target)).then_some("active"),
                            )}
                            data-test="track-pick"
                            {onclick}
                        >
                            {self.strip_swatch(Some(target))}
                            <span class="fill">{name}</span>
                        </button>
                    }
                })
                .collect::<Html>();

            html! {
                <>
                    <menu-label>{heading}</menu-label>
                    <menu-group>{entries}</menu-group>
                </>
            }
        };

        let of_direction = |direction: api::Direction| -> Vec<(TrackTarget, String)> {
            ports
                .values()
                .filter(|p| p.direction == direction)
                .map(|p| (TrackTarget::Port { id: p.id }, p.name.clone()))
                .collect()
        };

        let inputs = section(
            self.l10n.text("tracks-source-inputs"),
            of_direction(api::Direction::Input),
        );

        let outputs = section(
            self.l10n.text("tracks-source-outputs"),
            of_direction(api::Direction::Output),
        );

        let buses = section(
            self.l10n.text("tracks-source-buses"),
            self.global
                .buses()
                .borrow()
                .values()
                .map(|b| (TrackTarget::Bus { id: b.id }, b.name.clone()))
                .collect(),
        );

        html! {
            <ContextMenu
                icon="arrow-right-circle"
                prompt={self.l10n.text(match picking {
                    Picking::Add => "tracks-add",
                    Picking::Strip(_) => "tracks-source-prompt",
                    Picking::Feed(_) => "tracks-feed-prompt",
                })}
                anchor={match picking {
                    Picking::Add => self.anchor.clone(),
                    Picking::Strip(track_id) | Picking::Feed(track_id) => {
                        self.lane_source_anchor(track_id)
                    }
                }}
                on_close={link.callback(|()| Msg::Pick(None))}
            >
                {detached}
                {inputs}
                {outputs}
                {buses}
            </ContextMenu>
        }
    }

    /// Where on the strip a lane taps.
    fn point_button(
        &self,
        ctx: &Context<Self>,
        track_id: TrackId,
        point: Point,
        insertion: Insertion,
    ) -> Block {
        let title = match point {
            Point::Tap => "tracks-tap",
            Point::Feed => "tracks-feed-at",
        };

        Block::new("meter-tap", "lane-menu-point", self.l10n.text(title))
            .body(tap_glyph(insertion))
            .active(self.pointing.is_some_and(|p| p.at == (track_id, point)))
            .onclick(ctx.link().callback(move |e: MouseEvent| {
                Msg::PointAt(Some(Aimed::of((track_id, point), &e)))
            }))
    }

    fn point_picker(&self, ctx: &Context<Self>) -> Html {
        let Some(aimed) = self.pointing else {
            return Html::default();
        };

        let (track_id, point) = aimed.at;
        let link = ctx.link();

        let current = self
            .global
            .tracks()
            .borrow()
            .get(&track_id)
            .map(|t| match point {
                Point::Tap => t.insertion,
                Point::Feed => t.feed.map(|f| f.insertion).unwrap_or(t.insertion),
            })
            .unwrap_or_default();

        let on_change = link.callback(move |at| match point {
            Point::Tap => Msg::RetapPoint(track_id, at),
            Point::Feed => Msg::FeedPoint(track_id, at),
        });

        html! {
            <ContextMenu
                glyph={tap_glyph(current)}
                prompt={self.l10n.text(match point {
                    Point::Tap => "tracks-tap-prompt",
                    Point::Feed => "tracks-feed-prompt-at",
                })}
                at={aimed.point()}
                on_close={link.callback(|()| Msg::PointAt(None))}
            >
                {insertion_toggle(current, on_change)}
            </ContextMenu>
        }
    }

    /// The ruler: where the playhead is, and where a press puts it.
    fn ruler(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let ruler = self.ruler.clone();

        let onpointerdown = {
            let ruler = ruler.clone();
            let tool = self.tool;

            link.batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                if matches!(tool, Tool::Cut) {
                    return Some(Msg::CutAt(fraction_of(&ruler, &e)?));
                }

                if let Some(ruler) = ruler.cast::<web_sys::Element>() {
                    let _ = ruler.set_pointer_capture(e.pointer_id());
                }

                let shifted = e.shift_key();
                fraction_of(&ruler, &e).map(move |at| Msg::GrabPlayhead(at, shifted))
            })
        };

        let onpointermove = {
            let ruler = ruler.clone();

            link.batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                let held = e.buttons() != 0;
                let shifted = e.shift_key();
                fraction_of(&ruler, &e).map(move |at| Msg::DragPlayhead(at, held, shifted))
            })
        };

        let onpointerup = link.callback(|e: PointerEvent| {
            e.stop_propagation();
            Msg::DropPlayhead
        });

        let onwheel = self.zoom_wheel(ctx);

        let count = ruler_ticks(self.ruler_width);

        let ticks = match self.ruler_grid(count) {
            Some(step) => {
                let first = (self.start / step).ceil();
                let lines = (self.span / step).ceil() as usize + 1;

                (0..lines)
                    .map(|n| {
                        let seconds = (first + n as f64) * step;
                        let at = (seconds - self.start) / self.span * 100.0;

                        let downbeat = self
                            .global
                            .tracks_config()
                            .bar()
                            .is_some_and(|bar| ((first as i64 + n as i64) % bar as i64) == 0);

                        html! {
                            <span
                                class={classes!("tracks-tick", downbeat.then_some("bar"))}
                                style={format!("left: {at:.4}%")}
                            >
                                {self.reading(seconds)}
                            </span>
                        }
                    })
                    .collect::<Html>()
            }
            None => (0..=count)
                .map(|n| {
                    let at = n as f64 / count as f64;
                    let seconds = self.start + at * self.span;

                    html! {
                        <span class="tracks-tick" style={format!("left: {:.4}%", at * 100.0)}>
                            {timecode(seconds)}
                        </span>
                    }
                })
                .collect::<Html>(),
        };

        html! {
            <section
                ref={self.ruler.clone()}
                class="tracks-ruler"
                data-test="tracks-ruler"
                {onpointerdown}
                {onpointermove}
                {onpointerup}
                onpointercancel={link.callback(|_: PointerEvent| Msg::DropPlayhead)}
                onpointerleave={link.callback(|_: PointerEvent| Msg::LeftTimeline)}
                {onwheel}
            >
                {ticks}
                {self.playhead_mark()}
                {self.ghost_mark()}
            </section>
        }
    }

    /// One lane: what the track is, and the takes on it.
    fn lane(
        &self,
        ctx: &Context<Self>,
        tracks: &ById<TrackId, Track>,
        lane: usize,
        track: &Track,
    ) -> Html {
        let link = ctx.link();
        let track_id = track.id;

        let room = Room::of(self.lane_height(track_id));

        let style = format!(
            "--lane-height: {}px; {}",
            self.lane_height(track_id),
            track.style.port_style()
        );

        let at = |control| ControlAddress::Track {
            track: track_id,
            control,
        };

        let arm = Block::new("record", "arm", self.l10n.text("tracks-arm"))
            .icon("record-circle")
            .pressed(track.armed)
            .address(at(api::TrackControl::Arm), &self.global)
            .onclick(link.callback(move |_: MouseEvent| Msg::ToggleArm(track_id)));

        let mute = Some(
            Block::new("mute", "mute", self.l10n.text("tracks-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(track.muted)
                .address(at(api::TrackControl::Mute), &self.global)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleMute(track_id))),
        );

        let solo = Some(
            Block::new("solo", "solo", self.l10n.text("tracks-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(track.soloed)
                .address(at(api::TrackControl::Solo), &self.global)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleSolo(track_id))),
        );

        let (source_anchor, head_anchor) = self.lane_anchors(track_id);

        let ongain = link.callback(move |knob: i32| {
            let gain = gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS);
            Msg::SetGain(track_id, gain)
        });

        let oninput = link.batch_callback(move |e: InputEvent| {
            let input = e.target_dyn_into::<web_sys::HtmlInputElement>()?;
            Some(Msg::Editing(track_id, input.value()))
        });

        let onblur = link.callback(move |_: FocusEvent| Msg::Rename(track_id));

        let onrename = link.batch_callback(move |e: KeyboardEvent| {
            match e.key().to_ascii_lowercase().as_str() {
                "enter" => Some(Msg::Rename(track_id)),
                "escape" => Some(Msg::Revert(track_id)),
                _ => None,
            }
        });

        let aim = link.batch_callback(move |e: MouseEvent| {
            let target = e.target_dyn_into::<web_sys::Element>()?;

            if target
                .closest("button, input, select, textarea, rotary, [contenteditable]")
                .ok()
                .flatten()
                .is_some()
            {
                return None;
            }

            Some(Msg::SelectTrack(track_id))
        });

        let lane_class = classes!(
            "tracks-lane",
            (self.track == Some(track_id)).then_some("aimed"),
            self.silenced(tracks, track).then_some("muted"),
        );

        let carry = self.lane_drag;

        let head_class = classes!(
            "tracks-head",
            (!room.stacked).then_some("inline"),
            carry
                .is_some_and(|drag| drag.source == track_id)
                .then_some("dragging"),
            carry
                .is_some_and(|drag| drag.landing == Some(track_id))
                .then_some("drop-target"),
        );

        let (placed, stacked) = self.arranged(tracks, track, lane);

        let takes = placed
            .into_iter()
            .map(|(take, row)| self.take(ctx, track, take, row, stacked))
            .collect::<Html>();

        html! {
            <section class={lane_class} {style} data-test="lane" key={Key::from(track_id)}>
                <section
                    ref={head_anchor}
                    class={head_class}
                    data-test="lane-head"
                    draggable="true"
                    ondragstart={link.callback(move |e: DragEvent| {
                        if let Some(transfer) = e.data_transfer() {
                            let _ = transfer.set_data("text/plain", "lane");
                        }

                        Msg::CarryLane(track_id)
                    })}
                    ondragend={link.callback(|_: DragEvent| Msg::CarryLaneEnd)}
                    ondragover={link.callback(move |e: DragEvent| {
                        e.prevent_default();
                        Msg::CarryOverLane(track_id)
                    })}
                    ondragleave={link.callback(move |_: DragEvent| {
                        Msg::CarryOffLane(track_id)
                    })}
                    ondrop={link.callback(move |e: DragEvent| {
                        e.prevent_default();
                        Msg::CarryDropLane(track_id)
                    })}
                    onclick={aim}
                    oncontextmenu={link.callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();
                        Msg::LaneMenu(Some(Aimed::of(track_id, &e)))
                    })}
                    onpointerdown={|e: PointerEvent| e.stop_propagation()}
                >
                    <div class="tracks-title">
                        if room.stacked {
                            <input
                                type="text"
                                class="tracks-name"
                                data-test="lane-name"
                                value={
                                    self.drafts
                                        .get(&track_id)
                                        .cloned()
                                        .unwrap_or_else(|| track.name.clone())
                                }
                                placeholder={self.source_name(track)}
                                {oninput}
                                {onblur}
                                onkeydown={onrename}
                            />
                        } else {
                            <span class="tracks-name" data-test="lane-name">
                                {self.lane_name(track)}
                            </span>
                        }
                        if room.source {
                            <button
                                ref={source_anchor}
                                type="button"
                                class="tracks-source"
                                data-test="lane-source"
                                title={self.l10n.text("tracks-source-prompt")}
                                onclick={link.callback(move |_: MouseEvent| {
                                    Msg::Pick(Some(Picking::Strip(track_id)))
                                })}
                            >
                                <span class="tracks-strip">{self.source_name(track)}</span>
                                <span class="tracks-point">{track.insertion.label()}</span>
                            </button>
                        }
                    </div>
                    if room.stacked {
                        <div class="tracks-controls">
                            {row(mute.into_iter().chain(solo).chain([arm]))}
                            <Rotary
                                name={self.l10n.text("tracks-gain")}
                                label={self.l10n.text("tracks-gain-label")}
                                readout={Readout::Gain}
                                value={gain::from_gain(track.gain, gain::FADER_STEPS) as i32}
                                min={0}
                                max={gain::FADER_MAX as i32}
                                detent={gain::UNARY as i32}
                                step={10}
                                address={at(api::TrackControl::Gain)}
                                onchange={ongain} />
                        </div>
                    } else {
                        <div class="tracks-buttons">
                            {row(mute.into_iter().chain(solo).chain([arm]))}
                        </div>
                    }
                    {self.lane_menu(ctx, track, room)}
                    <span
                        class="tracks-head-grip"
                        data-test="head-grip"
                        onpointerdown={link.callback(move |e: PointerEvent| {
                            e.stop_propagation();

                            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                                let _ = target.set_pointer_capture(e.pointer_id());
                            }

                            Msg::GrabHead(e.client_x())
                        })}
                        onpointermove={link.callback(|e: PointerEvent| {
                            e.stop_propagation();
                            Msg::DragHead(e.client_x())
                        })}
                        onpointerup={link.callback(|e: PointerEvent| {
                            e.stop_propagation();
                            Msg::DropHead
                        })}
                        onpointercancel={link.callback(|_: PointerEvent| Msg::DropHead)}
                    />
                </section>
                <section class="tracks-timeline" onwheel={self.zoom_wheel(ctx)}>
                    {self.grid_marks()}
                    {takes}
                    {self.playhead_mark()}
                    {self.ghost_mark()}
                    <span
                        class="tracks-grip"
                        data-test="lane-grip"
                        onpointerdown={link.callback(move |e: PointerEvent| {
                            e.stop_propagation();

                            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                                let _ = target.set_pointer_capture(e.pointer_id());
                            }

                            Msg::GrabLane(track_id, e.client_y())
                        })}
                        onpointermove={link.callback(|e: PointerEvent| {
                            e.stop_propagation();
                            Msg::DragLane(e.client_y())
                        })}
                        onpointerup={link.callback(|e: PointerEvent| {
                            e.stop_propagation();
                            Msg::DropLane
                        })}
                        onpointercancel={link.callback(|_: PointerEvent| Msg::DropLane)}
                    />
                </section>
            </section>
        }
    }

    /// One take, drawn where it sits and as wide as it is long.
    fn take(
        &self,
        ctx: &Context<Self>,
        track: &Track,
        take: Placed<'_>,
        row: usize,
        stacked: usize,
    ) -> Html {
        let link = ctx.link();
        let Placed { snippet, at, .. } = take;
        let snippet_id = snippet.id;

        let selected = self.selected.contains(&snippet_id);

        let left = self.percent_of(at);
        let width = (self.percent_of(at + snippet.len()) - left).max(0.2);

        let seen = left < 100.0 && left + width > 0.0;

        let recording = self
            .global
            .recordings()
            .borrow()
            .get(&snippet.recording_id())
            .cloned();
        let graph = self.samples.samples().borrow().sample_rate();

        let stale = recording
            .as_ref()
            .is_some_and(|r| graph != 0 && r.rate != 0 && r.rate != graph);

        let fits = self.fits(track, snippet);

        let class = classes!(
            "tracks-take",
            selected.then_some("selected"),
            snippet.recording.then_some("recording"),
            stale.then_some("stale"),
            (!fits).then_some("mismatched"),
            snippet.muted.then_some("muted"),
        );

        let recording = snippet.recording;

        let ruler = self.ruler.clone();
        let lanes = self.lanes.clone();
        let tool = self.tool;

        let onpointerdown = link.batch_callback(move |e: PointerEvent| {
            if e.button() != 0 {
                return None;
            }

            e.stop_propagation();

            if matches!(tool, Tool::Cut) {
                return Some(Msg::CutAt(fraction_of(&ruler, &e)?));
            }

            if let Some(lanes) = lanes.cast::<web_sys::Element>() {
                let _ = lanes.set_pointer_capture(e.pointer_id());
            }

            Some(Msg::PressTake {
                snippet: snippet_id,
                grab: fraction_of(&ruler, &e)?,
                extend: e.ctrl_key() || e.shift_key() || e.meta_key(),
                draggable: !recording,
            })
        });

        let mut title = self.l10n.msg(
            "tracks-take-title",
            &args([
                ("track", track.name.clone()),
                ("at", timecode(at as f64 / self.rate())),
                ("len", timecode(snippet.len() as f64 / self.rate())),
            ]),
        );

        if !fits && let Some(reason) = self.mismatch(track, snippet) {
            title.push_str(". ");
            title.push_str(&reason);
        }

        let oncontextmenu = link.callback(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();
            Msg::MenuFor(Some(Aimed::of(snippet_id, &e)))
        });

        html! {
            <section
                {class}
                style={format!(
                    "left: {left:.4}%; width: {width:.4}%; \
                     --take-top: {:.4}%; --take-height: {:.4}%",
                    row as f64 / stacked as f64 * 100.0,
                    100.0 / stacked as f64,
                )}
                data-test="take"
                key={Key::from(snippet_id)}
                {onpointerdown}
                {oncontextmenu}
                {title}
            >
                if seen {
                    {for snippet.parts.iter().enumerate().map(|(at, part)| {
                        let held = self.peaks.get(&(snippet_id, at));
                        let take = snippet.len().max(1) as f64;

                        html! {
                            <span
                                class="tracks-part"
                                data-test="take-part"
                                key={at}
                                style={format!(
                                    "left: {:.4}%; width: {:.4}%",
                                    part.start as f64 / take * 100.0,
                                    part.len as f64 / take * 100.0,
                                )}
                            >
                                <Waveform
                                    peaks={held.cloned()}
                                    from={held.map_or(0, |p| p.origin as i64 - part.offset as i64)}
                                    len={part.len} />
                            </span>
                        }
                    })}
                }
                {for snippet.crossings().map(|(at, from, to)| {
                    self.crossing(ctx, snippet, at, from, to)
                })}
                if !recording {
                    {self.fade_handle(ctx, snippet, false)}
                    {self.fade_handle(ctx, snippet, true)}
                }
                {self.take_menu(ctx, track, snippet)}
                if !recording {
                    {self.edge(ctx, snippet_id, false)}
                    {self.edge(ctx, snippet_id, true)}
                }
            </section>
        }
    }

    /// **What the level does across one seam**, drawn over the two parts it
    /// joins: one line falling and one rising, which is the pair of levels the
    /// mixer is about to read.
    fn crossing(
        &self,
        ctx: &Context<Self>,
        snippet: &Snippet,
        at: usize,
        from: u64,
        to: u64,
    ) -> Html {
        let take = snippet.len().max(1) as f64;

        let Some(part) = snippet.parts.get(at) else {
            return Html::default();
        };

        let shape = part.shape;
        let snippet_id = snippet.id;
        let link = ctx.link();

        const STEPS: usize = 24;

        let line = |rising: bool| {
            let mut points = String::new();

            for step in 0..=STEPS {
                let over = step as f32 / STEPS as f32;

                let level = match rising {
                    true => shape.level(over),
                    false => shape.opposite(over),
                };

                use std::fmt::Write;
                let _ = write!(points, "{:.3},{:.3} ", over * 100.0, 100.0 - level * 100.0);
            }

            points
        };

        let left = from as f64 / take * 100.0;
        let width = (to.saturating_sub(from)) as f64 / take * 100.0;

        let ongrip = link.callback(move |e: PointerEvent| {
            e.stop_propagation();

            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                let _ = target.set_pointer_capture(e.pointer_id());
            }

            Msg::GrabSeam(snippet_id, at)
        });

        let onmenu = link.callback(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();
            Msg::SeamMenu(Some((
                snippet_id,
                at,
                (f64::from(e.client_x()), f64::from(e.client_y())),
            )))
        });

        html! {
            <span
                class="tracks-crossing"
                data-test="crossing"
                data-part={at.to_string()}
                data-shape={shape.key()}
                style={format!("left: {left:.4}%; width: {width:.4}%")}
                oncontextmenu={onmenu}
            >
                <svg viewBox="0 0 100 100" preserveAspectRatio="none">
                    <polyline class="tracks-crossing-out" points={line(false)} />
                    <polyline class="tracks-crossing-in" points={line(true)} />
                </svg>
                <span
                    class="tracks-seam-grip"
                    data-test="take-seam"
                    data-part={at.to_string()}
                    onpointerdown={ongrip}
                />
            </span>
        }
    }

    /// **The fade at one end of a take**: the level it travels, and the handle
    /// that lengthens it.
    fn fade_handle(&self, ctx: &Context<Self>, snippet: &Snippet, tail: bool) -> Html {
        let at = match tail {
            true => snippet.parts.len().saturating_sub(1),
            false => 0,
        };

        let Some(part) = snippet.parts.get(at) else {
            return Html::default();
        };

        let frames = match tail {
            true => part.fade_out,
            false => part.fade_in,
        };

        let take = snippet.len().max(1) as f64;
        let snippet_id = snippet.id;
        let shape = part.fade_shape;

        let onpointerdown = ctx.link().callback(move |e: PointerEvent| {
            e.stop_propagation();

            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                let _ = target.set_pointer_capture(e.pointer_id());
            }

            Msg::GrabFade(snippet_id, at, tail)
        });

        let line = (frames > 0).then(|| {
            const STEPS: usize = 16;
            let mut points = String::new();

            for step in 0..=STEPS {
                let over = step as f32 / STEPS as f32;

                let level = match tail {
                    true => shape.opposite(over),
                    false => shape.level(over),
                };

                use std::fmt::Write;
                let _ = write!(points, "{:.3},{:.3} ", over * 100.0, 100.0 - level * 100.0);
            }

            html! {
                <svg viewBox="0 0 100 100" preserveAspectRatio="none">
                    <polyline class="tracks-fade-line" points={points} />
                </svg>
            }
        });

        let width = frames as f64 / take * 100.0;

        let style = match tail {
            true => format!("right: 0; width: {width:.4}%"),
            false => format!("left: 0; width: {width:.4}%"),
        };

        html! {
            <span
                class={classes!("tracks-fade", tail.then_some("tracks-fade-tail"))}
                data-test="take-fade"
                data-tail={tail.to_string()}
                style={style}
                {onpointerdown}
                oncontextmenu={ctx.link().callback(move |e: MouseEvent| {
                    e.prevent_default();
                    e.stop_propagation();

                    Msg::FadeMenu(Some((
                        snippet_id,
                        at,
                        tail,
                        (f64::from(e.client_x()), f64::from(e.client_y())),
                    )))
                })}
            >
                {line}
                <span class="tracks-fade-grip" />
            </span>
        }
    }

    /// **The menu a crossfade opens on itself**, which is where its shape is
    /// chosen. Opened by a right-click on the crossing rather than on the take,
    /// so the two questions -- what this take is, and how this seam travels --
    /// are asked of the thing each is about.
    fn seam_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((snippet_id, part, at)) = self.seam_menu else {
            return Html::default();
        };

        let link = ctx.link();

        let held = self
            .global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part))
            .map(|p| p.shape);

        let shapes = api::FadeShape::ALL.into_iter().map(|shape| {
            let on = held == Some(shape);

            html! {
                <button
                    key={shape.key()}
                    type="button"
                    class={classes!("menu-item", on.then_some("active"))}
                    data-test="crossing-shape"
                    data-shape={shape.key()}
                    aria-pressed={on.to_string()}
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::SetShape(snippet_id, part, shape, false)
                    })}
                >
                    {self.l10n.text(shape_key(shape))}
                </button>
            }
        });

        html! {
            <ContextMenu
                icon="arrows-right-left"
                prompt={self.l10n.text("tracks-crossing")}
                {at}
                on_close={link.callback(|()| Msg::SeamMenu(None))}
            >
                <menu-label>{self.l10n.text("tracks-crossing-shape")}</menu-label>
                <menu-group>{for shapes}</menu-group>
            </ContextMenu>
        }
    }

    /// **The menu one end fade opens on itself**, which is where it is taken
    /// back to nothing and where its curve is chosen.
    fn fade_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((snippet_id, part, tail, at)) = self.fade_menu else {
            return Html::default();
        };

        let link = ctx.link();

        let held = self
            .global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part).map(|p| p.fade_shape));

        let shape = held.unwrap_or_default();

        let shapes = api::FadeShape::ALL.into_iter().map(|choice| {
            let on = shape == choice;

            html! {
                <button
                    key={choice.key()}
                    type="button"
                    class={classes!("menu-item", on.then_some("active"))}
                    data-test="fade-shape"
                    data-shape={choice.key()}
                    aria-pressed={on.to_string()}
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::SetShape(snippet_id, part, choice, true)
                    })}
                >
                    {self.l10n.text(shape_key(choice))}
                </button>
            }
        });

        html! {
            <ContextMenu
                icon="arrow-trending-up"
                prompt={self.l10n.text(match tail {
                    true => "tracks-fade-out",
                    false => "tracks-fade-in",
                })}
                {at}
                on_close={link.callback(|()| Msg::FadeMenu(None))}
            >
                <menu-group>
                    <button
                        type="button"
                        class="menu-item"
                        data-test="fade-reset"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::ResetFade(snippet_id, part, tail)
                        })}
                    >
                        {self.l10n.text("tracks-fade-reset")}
                    </button>
                </menu-group>

                <menu-label>{self.l10n.text("tracks-fade-shape")}</menu-label>
                <menu-group>{for shapes}</menu-group>
            </ContextMenu>
        }
    }

    /// How far apart the grid lines are, and whether there are any.
    fn zoom_menu(&self, ctx: &Context<Self>) -> Html {
        let Some(at) = self.zoom_menu else {
            return Html::default();
        };

        let link = ctx.link();
        let focus = self.zoom_focus();

        let showing = span_label(self.span);

        let stops = ZOOM_STOPS.into_iter().map(|span| {
            let label = span_label(span);
            let on = label == showing;

            html! {
                <button
                    key={label.clone()}
                    type="button"
                    class={classes!("menu-item", on.then_some("active"))}
                    data-test="zoom-stop"
                    onclick={link.callback(move |_: MouseEvent| Msg::SetSpan(span))}
                >
                    {label}
                </button>
            }
        });

        let focuses = api::ZoomFocus::ALL.into_iter().map(|choice| {
            let on = choice == focus;

            let key = match choice {
                api::ZoomFocus::Playhead => "tracks-zoom-focus-playhead",
                api::ZoomFocus::Pointer => "tracks-zoom-focus-pointer",
            };

            html! {
                <button
                    key={key}
                    type="button"
                    class={classes!("menu-item", on.then_some("active"))}
                    data-test="zoom-focus"
                    data-choice={key}
                    onclick={link.callback(move |_: MouseEvent| Msg::SetZoomFocus(choice))}
                >
                    {self.l10n.text(key)}
                </button>
            }
        });

        html! {
            <ContextMenu
                icon="magnifying-glass"
                prompt={self.l10n.text("tracks-zoom")}
                {at}
                on_close={link.callback(|()| Msg::ZoomMenu(None))}
            >
                <menu-label>{self.l10n.text("tracks-zoom-span")}</menu-label>
                <menu-group>
                    {for stops}

                    <button
                        type="button"
                        class="menu-item"
                        data-test="zoom-fit"
                        onclick={link.callback(|_: MouseEvent| Msg::ZoomToFit)}
                    >
                        {self.l10n.text("tracks-zoom-fit")}
                    </button>
                </menu-group>

                <menu-label>{self.l10n.text("tracks-zoom-focus")}</menu-label>
                <menu-group>{for focuses}</menu-group>
            </ContextMenu>
        }
    }

    /// What a take is placed against, put up by the grid button in the head.
    fn snap_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.snap_open {
            return Html::default();
        }

        html! {
            <GridMenu
                anchor={self.snap_anchor.clone()}
                onclose={ctx.link().callback(|()| Msg::SnapMenu(false))} />
        }
    }

    /// One edge of a take, as something to take hold of.
    fn edge(&self, ctx: &Context<Self>, snippet_id: SnippetId, right: bool) -> Html {
        let ruler = self.ruler.clone();
        let tool = self.tool;

        let onpointerdown = ctx.link().batch_callback(move |e: PointerEvent| {
            if e.button() != 0 {
                return None;
            }

            e.stop_propagation();

            if matches!(tool, Tool::Cut) {
                return Some(Msg::CutAt(fraction_of(&ruler, &e)?));
            }

            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                let _ = target.set_pointer_capture(e.pointer_id());
            }

            Some(Msg::PressEdge {
                snippet: snippet_id,
                right,
                grab: fraction_of(&ruler, &e)?,
            })
        });

        html! {
            <span
                class={classes!("tracks-edge", right.then_some("right"))}
                data-test={if right { "take-end" } else { "take-start" }}
                {onpointerdown}
            />
        }
    }

    /// What a take's own menu offers.
    fn lane_menu(&self, ctx: &Context<Self>, track: &Track, room: Room) -> Html {
        let Some(aimed) = self.menu_lane.filter(|m| m.at == track.id) else {
            return Html::default();
        };

        let link = ctx.link();
        let track_id = track.id;
        let icon = |name: &'static str| html! { <span class={classes!("icon", name)} /> };

        let at = |control| ControlAddress::Track {
            track: track_id,
            control,
        };

        let mute = Some(
            Block::new("mute", "lane-menu-mute", self.l10n.text("tracks-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(track.muted)
                .address(at(api::TrackControl::Mute), &self.global)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleMute(track_id))),
        );

        let solo = Some(
            Block::new("solo", "lane-menu-solo", self.l10n.text("tracks-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(track.soloed)
                .address(at(api::TrackControl::Solo), &self.global)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleSolo(track_id))),
        );

        let arm = Block::new("record", "lane-menu-arm", self.l10n.text("tracks-arm"))
            .icon("record-circle")
            .pressed(track.armed)
            .address(at(api::TrackControl::Arm), &self.global)
            .onclick(link.callback(move |_: MouseEvent| Msg::ToggleArm(track_id)));

        let ongain = link.callback(move |knob: i32| {
            let gain = gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS);
            Msg::SetGain(track_id, gain)
        });

        let onblur = link.callback(move |()| Msg::Rename(track_id));

        let onrename = link.batch_callback(move |e: KeyboardEvent| {
            match e.key().to_ascii_lowercase().as_str() {
                "enter" => Some(Msg::Rename(track_id)),
                "escape" => Some(Msg::Revert(track_id)),
                _ => None,
            }
        });

        html! {
            <ContextMenu
                icon="adjustments-horizontal"
                prompt={self.lane_name(track)}
                at={aimed.point()}
                on_close={link.callback(|()| Msg::LaneMenu(None))}
            >
                <TextInput
                    test="lane-menu-name"
                    title={self.l10n.text("tracks-name")}
                    value={
                        self.drafts
                            .get(&track_id)
                            .cloned()
                            .unwrap_or_else(|| track.name.clone())
                    }
                    placeholder={self.source_name(track)}
                    reset_title={self.l10n.text("tracks-name-reset")}
                    onreset={link.callback(move |()| Msg::ResetName(track_id))}
                    oninput={link.callback(move |name: String| Msg::Editing(track_id, name))}
                    onkeydown={onrename}
                    {onblur} />
                {menu_row(mute.into_iter().chain(solo).chain([arm]))}

                if !room.stacked {
                    <div class="lane-field">
                        <span class="lane-item-label">{self.l10n.text("tracks-gain")}</span>
                        <Rotary
                            name={self.l10n.text("tracks-gain")}
                            label={self.l10n.text("tracks-gain-label")}
                            readout={Readout::Gain}
                            value={gain::from_gain(track.gain, gain::FADER_STEPS) as i32}
                            min={0}
                            max={gain::FADER_MAX as i32}
                            detent={gain::UNARY as i32}
                            step={10}
                            address={at(api::TrackControl::Gain)}
                            onchange={ongain} />
                    </div>
                }

                <menu-label>{self.l10n.text("tracks-menu-tap")}</menu-label>
                {row([
                    Block::new("source", "lane-menu-source", self.l10n.text("tracks-source-prompt"))
                        .extra("lane-item")
                        .fill()
                        .body(html! {
                            <>
                                {self.strip_swatch(track.target)}
                                <span class="lane-item-label">{self.source_name(track)}</span>
                            </>
                        })
                        .onclick(link.callback(move |_: MouseEvent| {
                            Msg::Pick(Some(Picking::Strip(track_id)))
                        })),
                    self.point_button(ctx, track_id, Point::Tap, track.insertion),
                ])}

                <menu-label>{self.l10n.text("tracks-menu-feed")}</menu-label>
                {row([
                    Block::new("source", "lane-menu-feed", self.l10n.text("tracks-feed-prompt"))
                        .extra("lane-item")
                        .fill()
                        .body(html! {
                            <>
                                if track.feed.is_none() {
                                    {icon("arrow-uturn-left")}
                                }
                                {self.strip_swatch(track.feeds().map(|(target, _)| target))}
                                <span class="lane-item-label">{self.feed_name(track)}</span>
                            </>
                        })
                        .onclick(link.callback(move |_: MouseEvent| {
                            Msg::Pick(Some(Picking::Feed(track_id)))
                        })),
                    self.point_button(
                        ctx,
                        track_id,
                        Point::Feed,
                        track.feed.map(|f| f.insertion).unwrap_or(track.insertion),
                    ),
                ])}

                {self.records(track)}

                <menu-label>{self.l10n.text("tracks-menu-lane")}</menu-label>

                <menu-group>
                    {menu_item(
                        "source",
                        "lane-menu-import",
                        self.l10n.text("tracks-import").to_string(),
                        self.l10n.text("tracks-import-label").to_string(),
                        icon("arrow-up-tray"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::Import(track_id)),
                    )}
                </menu-group>

                {row([
                    Block::new("reorder", "lane-menu-up", self.l10n.text("tracks-move-up"))
                        .icon("chevron-up")
                        .onclick(link.callback(move |_: MouseEvent| Msg::Reorder(track_id, -1))),
                    Block::new("reorder", "lane-menu-down", self.l10n.text("tracks-move-down"))
                        .icon("chevron-down")
                        .onclick(link.callback(move |_: MouseEvent| Msg::Reorder(track_id, 1))),
                    Block::new("remove", "lane-menu-remove", self.l10n.text("tracks-remove-track"))
                        .extra("lane-item")
                        .fill()
                        .active(self.removing == Some(track_id))
                        .anchor(self.remove_lane_anchor.clone())
                        .body(html! {
                            <>
                                {icon("trash")}
                                <span class="lane-item-label">
                                    {self.l10n.text("tracks-remove-track-label")}
                                </span>
                            </>
                        })
                        .onclick(link.callback(move |_: MouseEvent| {
                            Msg::ArmRemove(Some(track_id))
                        })),
                ])}
            </ContextMenu>
        }
    }

    /// Where a recording's file is, as a path somebody can paste elsewhere.
    fn take_path(&self, recording: &Recording) -> String {
        let transport = self.global.transport();
        let directory = transport.borrow().directory.clone();

        if directory.is_empty() {
            return recording.file.clone();
        }

        format!("{}/{}", directory.trim_end_matches('/'), recording.file)
    }

    /// Why a recording cannot be played, where the reason is its rate.
    fn rate_note(&self, recording: &Recording) -> Html {
        let graph = self.samples.samples().borrow().sample_rate();

        if graph == 0 || recording.rate == 0 || recording.rate == graph {
            return Html::default();
        }

        html! {
            <menu-note data-test="take-rate-mismatch">
                {self.l10n.msg(
                    "tracks-take-rate-mismatch",
                    &args([
                        ("take", recording.rate.to_string()),
                        ("graph", graph.to_string()),
                    ]),
                )}
            </menu-note>
        }
    }

    /// What a lane records: how fast, how wide, and what its samples are.
    fn records(&self, track: &Track) -> Html {
        let Some(channels) = self.tap_width(track) else {
            return Html::default();
        };

        html! {
            <Format
                rate={self.samples.samples().borrow().sample_rate()}
                channels={channels.min(usize::from(u8::MAX)) as u8}
                format={api::SampleFormat::Float32}
                test="lane-format"
            />
        }
    }

    /// How wide the strip a lane *taps* is, if this copy knows.
    fn tap_width(&self, track: &Track) -> Option<usize> {
        match track.target? {
            TrackTarget::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.kind.channels()),
            TrackTarget::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.kind.channels()),
        }
    }

    /// The two questions this window asks before something goes for good.
    fn prompts(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let lane = self.removing.and_then(|track_id| {
            let tracks = self.global.tracks().borrow();
            let track = tracks.get(&track_id)?;

            let takes = track.snippets.len();
            let name = self.lane_name(track);

            Some(html! {
                <Confirm
                    prompt={self.l10n.msg(
                        "tracks-remove-track-prompt",
                        &args([("name", name)]),
                    )}
                    cost={self.l10n.msg(
                        "tracks-remove-track-cascade",
                        &args([("count", takes.to_string())]),
                    )}
                    action={self.l10n.text("tracks-remove-track-label")}
                    anchor={self.remove_lane_anchor.clone()}
                    onconfirm={link.callback(move |()| Msg::Remove(track_id))}
                    oncancel={link.callback(|()| Msg::ArmRemove(None))}
                    test="lane-remove-confirm"
                />
            })
        });

        let takes = (self.removing_takes && !self.selected.is_empty()).then(|| {
            let alone = self
                .selected
                .iter()
                .filter(|id| self.is_only_take(**id))
                .count();

            html! {
                <Confirm
                    prompt={self.l10n.msg(
                        "tracks-remove-takes-prompt",
                        &args([("count", self.selected.len().to_string())]),
                    )}
                    cost={self.l10n.msg(
                        "tracks-remove-takes-cascade",
                        &args([("count", alone.to_string())]),
                    )}
                    action={self.l10n.text("tracks-remove")}
                    anchor={self.remove_takes_anchor.clone()}
                    onconfirm={link.callback(|()| Msg::RemoveSnippet)}
                    oncancel={link.callback(|()| Msg::ArmRemoveTakes(false))}
                    test="take-remove-confirm"
                />
            }
        });

        html! { <>{lane}{takes}</> }
    }

    /// Whether this take is the only one playing its recording.
    fn is_only_take(&self, snippet_id: SnippetId) -> bool {
        let tracks = self.global.tracks().borrow();

        let Some(recording) = tracks
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == snippet_id)
            .map(|s| s.recording_id())
        else {
            return false;
        };

        tracks
            .values()
            .flat_map(|t| t.snippets.values())
            .filter(|s| s.recording_id() == recording)
            .count()
            <= 1
    }

    fn take_menu(&self, ctx: &Context<Self>, track: &Track, snippet: &Snippet) -> Html {
        let Some(aimed) = self.menu.filter(|m| m.at == snippet.id) else {
            return Html::default();
        };

        let link = ctx.link();
        let snippet_id = snippet.id;
        let start = snippet.at;
        let end = snippet.at.saturating_add(snippet.len());
        let icon = |name: &'static str| html! { <span class={classes!("icon", name)} /> };

        let track_id = track.id;
        let fold = track.fold;
        let widths = self.widths(track, snippet);
        let mismatch = widths.and_then(|_| self.mismatch(track, snippet));

        let joinable = self.selected.len() > 1 && self.selected.contains(&snippet_id);
        let faded = snippet.is_faded();

        let (fold_title, fold_label, fold_icon) = if widths.is_some_and(|(t, f)| t > f) {
            (
                "tracks-fold-down",
                "tracks-fold-down-label",
                "arrows-pointing-in",
            )
        } else {
            (
                "tracks-fold-up",
                "tracks-fold-up-label",
                "arrows-pointing-out",
            )
        };

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recordings.get(&snippet.recording_id());

        let takes = self
            .global
            .tracks()
            .borrow()
            .values()
            .flat_map(|t| t.snippets.values())
            .filter(|s| s.recording_id() == snippet.recording_id())
            .count();

        html! {
            <ContextMenu
                icon="map-pin"
                prompt={self.l10n.text("tracks-take-menu")}
                at={aimed.point()}
                on_close={link.callback(|()| Msg::MenuFor(None))}
            >
                if let Some(recording) = recording {
                    <menu-identity>
                        <data
                            class="fill"
                            data-test="take-recording"
                            value={recording.file.clone()}
                            title={self.take_path(recording)}
                        >
                            {recording.file.clone()}
                        </data>

                        <bullet
                            data-test="take-users"
                            title={self.l10n.msg(
                                "tracks-take-users-hint",
                                &args([("count", takes.to_string())]),
                            )}
                        >
                            {takes.to_string()}
                        </bullet>

                        <button
                            type="button"
                            class="btn"
                            data-test="take-copy-path"
                            title={self.l10n.text("tracks-take-copy-path")}
                            onclick={{
                                let path = self.take_path(recording);
                                Callback::from(move |_: MouseEvent| crate::ui::copy(&path))
                            }}
                        >
                            <span class="icon clipboard-document" />
                        </button>
                    </menu-identity>
                }

                if let Some(recording) = recording {
                    {self.rate_note(recording)}

                    <menu-label>{self.l10n.text("tracks-take-audio")}</menu-label>
                    <Format
                        rate={recording.rate}
                        channels={recording.channels}
                        format={recording.format}
                        test="take-format"
                    />
                }

                if let Some(mismatch) = mismatch {
                    <menu-note data-test="take-mismatch">{mismatch}</menu-note>
                    <menu-group>
                        {menu_item(
                            "remove",
                            "take-refuse",
                            self.l10n.text("tracks-fold-refuse").to_string(),
                            self.l10n.text("tracks-fold-refuse-label").to_string(),
                            icon("no-symbol"),
                            Some(fold == api::Fold::Refuse),
                            link.callback(move |_: MouseEvent| {
                                Msg::SetFold(track_id, api::Fold::Refuse)
                            }),
                        )}
                        {menu_item(
                            "source",
                            "take-fold",
                            self.l10n.text(fold_title).to_string(),
                            self.l10n.text(fold_label).to_string(),
                            icon(fold_icon),
                            Some(fold == api::Fold::Natural),
                            link.callback(move |_: MouseEvent| {
                                Msg::SetFold(track_id, api::Fold::Natural)
                            }),
                        )}
                    </menu-group>
                }

                if joinable || faded {
                    <menu-group>
                        if joinable {
                            {menu_item(
                                "source",
                                "take-join",
                                self.l10n.text("tracks-join").to_string(),
                                self.l10n.text("tracks-join-label").to_string(),
                                icon("arrows-pointing-in"),
                                None,
                                link.callback(|_: MouseEvent| Msg::JoinSelected),
                            )}
                        }
                        if faded {
                            {menu_item(
                                "source",
                                "take-separate",
                                self.l10n.text("tracks-part").to_string(),
                                self.l10n.text("tracks-part-label").to_string(),
                                icon("arrows-pointing-out"),
                                None,
                                link.callback(|_: MouseEvent| Msg::PartSelected),
                            )}
                        }
                    </menu-group>
                }

                <menu-label>{self.l10n.text("tracks-menu-heard")}</menu-label>
                {row([
                    menu_block(
                        "mute",
                        "take-mute",
                        self.l10n.text("tracks-take-mute").to_string(),
                        self.l10n.text("strip-mute-label").to_string(),
                        icon("speaker-x-mark"),
                        Some(snippet.muted),
                        link.callback(move |_: MouseEvent| Msg::ToggleTakeMute(snippet_id)),
                    ),
                ])}

                <menu-label>{self.l10n.text("tracks-menu-playhead")}</menu-label>
                {row([
                    menu_block(
                        "play",
                        "playhead-to-start",
                        self.l10n.text("tracks-playhead-to-start").to_string(),
                        self.l10n.text("tracks-playhead-to-start-label").to_string(),
                        icon("playhead-start"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::PlayheadTo(start)),
                    ),
                    menu_block(
                        "play",
                        "playhead-to-end",
                        self.l10n.text("tracks-playhead-to-end").to_string(),
                        self.l10n.text("tracks-playhead-to-end-label").to_string(),
                        icon("playhead-end"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::PlayheadTo(end)),
                    ),
                ])}
                if self.can_restack(1) || self.can_restack(-1) {
                    <menu-label>{self.l10n.text("tracks-menu-stack")}</menu-label>
                    {row([
                        menu_block(
                            "reorder",
                            "raise-take",
                            self.l10n.text("tracks-raise").to_string(),
                            self.l10n.text("tracks-raise-label").to_string(),
                            icon("chevron-double-up"),
                            None,
                            link.callback(|_: MouseEvent| Msg::Restack(1)),
                        ),
                        menu_block(
                            "reorder",
                            "lower-take",
                            self.l10n.text("tracks-lower").to_string(),
                            self.l10n.text("tracks-lower-label").to_string(),
                            icon("chevron-double-down"),
                            None,
                            link.callback(|_: MouseEvent| Msg::Restack(-1)),
                        ),
                    ])}
                }
            </ContextMenu>
        }
    }

    /// Ask for the part of every drawn take's waveform this copy has not got.
    fn want_peaks(&mut self, ctx: &Context<Self>) {
        let dragging = match self.pressed {
            Some(Gesture::Edge { snippet, .. }) => Some(snippet),
            _ => None,
        };

        let bucket = api::peak_bucket(self.want_bucket());
        let mut wanted = Vec::new();

        let live = {
            let tracks = self.global.tracks().borrow();

            tracks
                .values()
                .flat_map(|track| track.snippets.values())
                .flat_map(|snippet| (0..snippet.parts.len()).map(move |at| (snippet.id, at)))
                .collect::<std::collections::HashSet<_>>()
        };

        self.peaks.retain(|key, _| live.contains(key));
        self.drawn.retain(|key, _| live.contains(key));
        self.asking.retain(|key, _| live.contains(key));

        {
            let tracks = self.global.tracks().borrow();

            for track in tracks.values() {
                for snippet in track.snippets.values() {
                    for (at, part) in snippet.parts.iter().enumerate() {
                        let key = (snippet.id, at);

                        if self.asking.contains_key(&key) || Some(snippet.id) == dragging {
                            continue;
                        }

                        let ask = self.ask_for(snippet, part, bucket);

                        if self.drawn.get(&key) == Some(&ask) {
                            continue;
                        }

                        if ask.to <= ask.from {
                            self.drawn.insert(key, ask);
                            continue;
                        }

                        let held = self.peaks.get(&key);

                        let carries_on = snippet.recording
                            && self.drawn.get(&key).is_some_and(|was| {
                                continues(was, &ask) && held.is_some_and(|p| p.bucket == ask.bucket)
                            });

                        let from = match (carries_on, held) {
                            (true, Some(held)) => (held.first + held.len()) as u32,
                            _ => ask.from,
                        };

                        if from >= ask.to {
                            self.drawn.insert(key, ask);
                            continue;
                        }

                        wanted.push((key, ask, from));
                    }
                }
            }
        }

        for (key, ask, from) in wanted {
            let on_peaks = ctx.link().callback(move |tail| Msg::Peaks(key, tail));

            let Some(request) = self.global.snippet_peaks(
                key.0,
                key.1,
                ask.recording_id,
                ask.offset,
                ask.len,
                from,
                ask.to,
                ask.bucket,
                on_peaks,
            ) else {
                continue;
            };

            self.asking.insert(key, request);

            self.drawn.insert(key, ask);
        }
    }

    /// How many frames one drawn column of a waveform is worth at this zoom.
    fn want_bucket(&self) -> u32 {
        let frames = self.span * self.rate() / VIEW_COLUMNS;
        frames.max(1.0).min(f64::from(u32::MAX)) as u32
    }

    /// What a take's waveform is wanted at: which stretch it plays, at what
    /// resolution, and which window of it is on screen.
    fn ask_for(&self, snippet: &Snippet, part: &crate::state::Part, bucket: u32) -> Ask {
        let rate = self.rate();

        let at = snippet.at.saturating_add(part.start) as f64 / rate;

        let near = ((self.start - self.span * VIEW_MARGIN) - at).max(0.0) * rate;
        let far = ((self.start + self.span * (1.0 + VIEW_MARGIN)) - at).max(0.0) * rate;

        let stride = u64::from(bucket.max(1));

        let len = part.len;

        let from = (near as u64).min(len) / stride;
        let to = (far as u64).min(len).div_ceil(stride);

        Ask {
            recording_id: part.recording_id,
            offset: part.offset,
            len,
            bucket,
            from: from.min(u64::from(u32::MAX)) as u32,
            to: to.min(u64::from(u32::MAX)) as u32,
        }
    }

    /// What a lane is called: its own name, or the strip it taps.
    fn lane_name(&self, track: &Track) -> String {
        if !track.name.is_empty() {
            return track.name.clone();
        }

        self.source_name(track)
    }

    /// Whether nothing is heard from this lane.
    fn silenced(&self, tracks: &ById<TrackId, Track>, track: &Track) -> bool {
        track.muted || (!track.soloed && tracks.values().any(|t| t.soloed))
    }

    /// This lane's level and its two switches, as `set_track_state` takes them.
    fn track_state(&self, track_id: TrackId) -> Option<(f32, bool, bool)> {
        let tracks = self.global.tracks().borrow();
        let track = tracks.get(&track_id)?;
        Some((track.gain, track.muted, track.soloed))
    }

    /// The strip a track taps, named.
    fn source_name(&self, track: &Track) -> String {
        let Some(target) = track.target else {
            return self.l10n.text("tracks-source-none").to_string();
        };

        self.strip_name(target)
    }

    /// How wide the strip a lane is heard through is, if this copy knows.
    fn feed_width(&self, track: &Track) -> Option<usize> {
        let (target, _) = track.feeds()?;

        match target {
            TrackTarget::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.kind.channels()),
            TrackTarget::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.kind.channels()),
        }
    }

    /// The recording's width and the feed's, when the two do not agree.
    fn widths(&self, track: &Track, snippet: &Snippet) -> Option<(usize, usize)> {
        let feed = self.feed_width(track)?.max(1);

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let take = usize::from(recordings.get(&snippet.recording_id())?.channels.max(1));

        (take != feed).then_some((take, feed))
    }

    /// Whether a take can be played where its lane is heard.
    fn fits(&self, track: &Track, snippet: &Snippet) -> bool {
        track.fold != api::Fold::Refuse || self.widths(track, snippet).is_none()
    }

    /// The two widths that do not agree, said as a sentence.
    fn mismatch(&self, track: &Track, snippet: &Snippet) -> Option<String> {
        let (take, feed) = self.widths(track, snippet)?;

        Some(self.l10n.msg(
            "tracks-take-mismatch",
            &args([
                ("take", take.to_string()),
                ("feed", feed.to_string()),
                ("name", self.feed_name(track)),
            ]),
        ))
    }

    /// Which channel the lane is heard through, as a word.
    fn feed_name(&self, track: &Track) -> String {
        match track.feeds() {
            Some((target, _)) => self.strip_name(target),
            None => self.l10n.text("tracks-source-none").to_string(),
        }
    }

    /// What one strip is called.
    /// Show this much of the timeline, keeping whatever `ZoomFocus` says still.
    fn set_span(&mut self, span: f64) {
        let next = span.clamp(MIN_SPAN, MAX_SPAN);

        if next == self.span {
            return;
        }

        let playhead = self.playhead();
        let held = ((playhead - self.start) / self.span).clamp(0.0, 1.0);

        self.span = next;
        self.focus_view(playhead, held);
    }

    /// Where the last take on any lane ends, in frames.
    fn last_take(&self) -> u64 {
        self.global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .map(|snippet| snippet.at.saturating_add(snippet.len()))
            .max()
            .unwrap_or(0)
    }

    /// How far one lane is from another down the column, as a delta
    /// `reorder_track` takes.
    fn lane_distance(&self, source: TrackId, landing: TrackId) -> Option<i32> {
        let tracks = self.global.tracks().borrow();

        let at = |id: TrackId| tracks.values().position(|t| t.id == id);

        let from = at(source)?;
        let to = at(landing)?;

        (from != to).then(|| to as i32 - from as i32)
    }

    /// What colour a strip is drawn in, wherever a lane names it.
    fn strip_style(&self, target: TrackTarget) -> api::Style {
        match target {
            TrackTarget::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.style)
                .unwrap_or_default(),
            TrackTarget::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.style)
                .unwrap_or_default(),
        }
    }

    /// That colour as a dot, or nothing at all.
    fn strip_swatch(&self, target: Option<TrackTarget>) -> Html {
        let Some(target) = target else {
            return Html::default();
        };

        let style = self.strip_style(target);

        if style.color == api::Color::EMPTY {
            return Html::default();
        }

        html! { <Swatch color={style.color} label={self.strip_name(target)} /> }
    }

    fn strip_name(&self, target: TrackTarget) -> String {
        match target {
            TrackTarget::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| self.l10n.text("tracks-source-missing").to_string()),
            TrackTarget::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.name.clone())
                .unwrap_or_else(|| self.l10n.text("tracks-source-missing").to_string()),
        }
    }

    /// Send a file to the server, to become a take on `track_id` at `at`.
    fn import(&self, track_id: TrackId, at: u64, file: &web_sys::File) {
        let request = match web_sys::XmlHttpRequest::new() {
            Ok(request) => request,
            Err(error) => {
                self.errors
                    .emit(Error::new(Message::Importing, format!("{error:?}")));
                return;
            }
        };

        let url = format!("/tracks/import?track={track_id}&at={at}");

        if let Err(error) = request.open_with_async("POST", &url, true) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
            return;
        }

        let errors = self.errors.clone();
        let watching = request.clone();

        let onload = Closure::<dyn FnMut()>::new(move || {
            if !(200..300).contains(&watching.status().unwrap_or(0)) {
                let detail = watching.response_text().ok().flatten().unwrap_or_default();
                errors.emit(Error::new(Message::Importing, detail));
            }
        });

        request.set_onload(Some(onload.as_ref().unchecked_ref()));

        onload.forget();

        if let Err(error) = request.send_with_opt_blob(Some(file)) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
        }
    }

    /// Ask the browser to save the lanes the selection is on, or every lane if
    /// nothing is selected.
    fn export(&self, takes: bool) {
        let tracks = self.global.tracks().borrow();
        let mut query = String::new();

        let mut push = |key: &str, id: String| {
            query.push(if query.is_empty() { '?' } else { '&' });
            query.push_str(key);
            query.push('=');
            query.push_str(&id);
        };

        if takes && !self.selected.is_empty() {
            let mut ordered = tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .filter(|s| self.selected.contains(&s.id))
                .collect::<Vec<_>>();

            ordered.sort_by_key(|s| (s.at, s.id));

            for snippet in ordered {
                push("snippet", snippet.id.to_string());
            }
        } else {
            let selected: HashSet<TrackId> = self
                .selected
                .iter()
                .filter_map(|snippet| self.global.track_of(*snippet))
                .collect();

            for track in tracks.values() {
                if !selected.is_empty() && !selected.contains(&track.id) {
                    continue;
                }

                push("track", track.id.to_string());
            }
        }

        if query.is_empty() {
            return;
        }

        let Some(window) = web_sys::window() else {
            return;
        };

        let _ = window
            .location()
            .set_href(&format!("/tracks/export{query}"));
    }
}

/// How much of the timeline is on screen, said in whichever unit reads.
fn span_label(span: f64) -> String {
    if span < 60.0 {
        format!("{span:.1}s")
    } else if span < 600.0 {
        format!("{:.1}m", span / 60.0)
    } else {
        format!("{:.0}m", span / 60.0)
    }
}

/// Where in an element a pointer or a drop landed, as a fraction across it.
fn down_of(track: &NodeRef, event: &MouseEvent) -> Option<f64> {
    let element = track.cast::<web_sys::Element>()?;
    let rect = element.get_bounding_client_rect();

    Some(f64::from(event.client_y()) - rect.top() + f64::from(element.scroll_top()))
}

fn fraction_of(track: &NodeRef, event: &MouseEvent) -> Option<f64> {
    let element = track.cast::<web_sys::Element>()?;
    let rect = element.get_bounding_client_rect();

    if rect.width() <= 0.0 {
        return None;
    }

    Some(((f64::from(event.client_x()) - rect.left()) / rect.width()).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::timecode;

    /// **The hours are always there**, even at zero.
    #[test]
    fn a_reading_always_carries_its_hours() {
        assert_eq!(timecode(0.0), "0:00:00.000");
        assert_eq!(timecode(1.5), "0:00:01.500");
        assert_eq!(timecode(61.25), "0:01:01.250");
        assert_eq!(timecode(600.0), "0:10:00.000");
        assert_eq!(timecode(3661.5), "1:01:01.500");
    }

    /// **What a waveform is fetched for, and what makes it be fetched again.**
    #[test]
    fn a_waveform_is_asked_for_again_only_when_something_moved() {
        use super::Ask;

        let base = Ask {
            recording_id: api::RecordingId::new(1),
            offset: 100,
            len: 500,
            bucket: 64,
            from: 0,
            to: 8,
        };

        assert_ne!(
            base,
            Ask {
                len: 900,
                to: 14,
                ..base
            }
        );

        assert_ne!(
            base,
            Ask {
                offset: 150,
                len: 450,
                ..base
            }
        );

        assert_ne!(
            base,
            Ask {
                bucket: 512,
                to: 1,
                ..base
            }
        );

        assert_ne!(base, Ask { from: 4, ..base });

        assert_eq!(base, Ask { ..base });
    }

    /// **A take that got shorter is a different question, not a shorter answer
    /// to the same one.**
    #[test]
    fn only_a_take_that_grew_at_its_far_end_carries_on() {
        use super::{Ask, continues};

        let base = Ask {
            recording_id: api::RecordingId::new(1),
            offset: 100,
            len: 500,
            bucket: 64,
            from: 0,
            to: 8,
        };

        let grown = Ask {
            len: 900,
            to: 14,
            ..base
        };

        assert!(continues(&base, &grown));

        let cut = Ask {
            len: 250,
            to: 4,
            ..base
        };

        assert!(!continues(&base, &cut));

        assert!(!continues(
            &base,
            &Ask {
                offset: 350,
                len: 250,
                ..base
            }
        ));

        assert!(!continues(
            &base,
            &Ask {
                bucket: 512,
                to: 1,
                ..base
            }
        ));
        assert!(!continues(&base, &Ask { from: 4, ..base }));

        assert!(continues(&base, &base));
    }

    /// **A selection dragged past the start stops as one.**
    #[test]
    fn a_selection_dragged_past_the_start_keeps_its_shape() {
        use super::held_delta;

        let takes = [1_000u64, 2_000, 3_000];
        let earliest = 1_000;

        let delta = held_delta(-400, earliest);
        assert_eq!(delta, -400);

        let moved: Vec<u64> = takes
            .iter()
            .map(|&at| at.saturating_add_signed(delta))
            .collect();
        assert_eq!(moved, vec![600, 1_600, 2_600]);

        let delta = held_delta(-5_000, earliest);
        assert_eq!(delta, -1_000, "as far as the earliest take may travel");

        let moved: Vec<u64> = takes
            .iter()
            .map(|&at| at.saturating_add_signed(delta))
            .collect();
        assert_eq!(moved, vec![0, 1_000, 2_000]);

        assert_eq!(moved[1] - moved[0], takes[1] - takes[0]);
        assert_eq!(moved[2] - moved[1], takes[2] - takes[1]);

        assert_eq!(held_delta(9_000, earliest), 9_000);
    }

    /// **Pulling an edge moves that edge and nothing else.**
    #[test]
    fn resizing_moves_only_the_edge_being_pulled() {
        use super::resized;

        let (at, offset, len) = (1_000u64, 500u64, 1_000u64);

        let (a, o, l) = resized(false, 200, at, offset, len);
        assert_eq!(a, 1_200, "the take now begins later");
        assert_eq!(o, 700, "further into the recording, by the same amount");
        assert_eq!(l, 800, "and is shorter, which is the whole point");
        assert_eq!(a + l, at + len, "the far edge did not move");

        let (a, o, l) = resized(false, -300, at, offset, len);
        assert_eq!((a, o, l), (700, 200, 1_300));
        assert_eq!(a + l, at + len, "and still the far edge did not move");

        let (a, o, l) = resized(false, -9_000, at, offset, len);
        assert_eq!(o, 0, "at the start of the recording");
        assert_eq!(a, 500, "and the take begins where that puts it");
        assert_eq!(a + l, at + len);

        let (a, o, l) = resized(true, 400, at, offset, len);
        assert_eq!((a, o, l), (1_000, 500, 1_400));

        let (a, o, l) = resized(true, -9_000, at, offset, len);
        assert_eq!((a, o), (1_000, 500), "the near edge never moves");
        assert_eq!(l, 1, "and a take is never pulled inside out");
    }

    /// **Every reading is on a grid line, and there are never more than fit.**
    #[test]
    fn ruler_readings_land_on_grid_lines() {
        /// The step the ruler would use, as `Tracks::ruler_grid` computes it.
        fn step(grid: f64, span: f64, count: usize) -> Option<f64> {
            let per = (span / grid / count as f64).ceil().max(1.0);
            let step = grid * per;
            (step <= span).then_some(step)
        }

        assert_eq!(step(1.0, 10.0, 10), Some(1.0));

        let s = step(1.0, 60.0, 10).unwrap();
        assert_eq!(s, 6.0);
        assert!((s / 1.0).fract() < 1e-9, "a whole number of grid lines");

        let s = step(0.25, 10.0, 10).unwrap();
        assert_eq!(s, 1.0);
        assert!((s / 0.25 - 4.0).abs() < 1e-9);

        for (grid, span) in [(0.1, 10.0), (0.25, 3.0), (1.0, 3_600.0), (5.0, 12.0)] {
            let s = step(grid, span, 10).unwrap();
            assert!(span / s <= 10.0 + 1e-9, "{grid} over {span} gave {s}");
            assert!((s / grid).fract() < 1e-9, "and is a whole number of lines");
        }

        assert_eq!(step(30.0, 10.0, 10), None);
    }

    /// **A ruler shows as many readings as fit and no more.**
    #[test]
    fn a_ruler_shows_as_many_readings_as_fit() {
        use super::{MAX_TICKS, ruler_ticks};

        assert_eq!(ruler_ticks(0.0), MAX_TICKS, "unmeasured draws the full set");
        assert_eq!(ruler_ticks(-1.0), MAX_TICKS, "and so does nonsense");

        assert_eq!(ruler_ticks(60.0), 2, "never fewer than two");
        assert_eq!(ruler_ticks(400.0), 4);
        assert_eq!(ruler_ticks(4_000.0), MAX_TICKS, "never more than ten");

        let mut was = 0;

        for width in (1..4_000).step_by(7) {
            let count = ruler_ticks(f64::from(width));
            assert!(count >= was, "{count} at {width}, after {was}");
            was = count;
        }
    }

    /// **The rows a lane stacks its takes into.**
    #[test]
    fn takes_that_overlap_get_a_row_each() {
        use api::{RecordingId, SnippetId};

        use super::{placed_at, stack};
        use crate::state::Snippet;

        let take = |id: u64, at: u64, len: u64, ord: u32| Snippet {
            id: SnippetId::new(id),
            at,
            ord,
            recording: false,
            muted: false,
            parts: vec![api::parts::whole(RecordingId::new(1), 0, len)],
        };

        let a = take(1, 0, 100, 0);
        let b = take(2, 100, 100, 0);
        let c = take(3, 200, 100, 0);
        let (placed, stacked) = stack(vec![placed_at(&a), placed_at(&b), placed_at(&c)]);

        assert_eq!(stacked, 1, "nothing overlaps, so nothing has to stack");
        assert!(placed.iter().all(|&(_, row)| row == 0));

        let under = take(1, 0, 100, 0);
        let over = take(2, 50, 100, 1);
        let (placed, stacked) = stack(vec![placed_at(&under), placed_at(&over)]);

        assert_eq!(stacked, 2);

        let row = |id: u64| {
            placed
                .iter()
                .find(|(p, _)| p.snippet.id == SnippetId::new(id))
                .map(|&(_, row)| row)
        };

        assert_eq!(row(2), Some(0), "what is heard is drawn on top");
        assert_eq!(row(1), Some(1));

        let clear = take(3, 400, 100, 0);
        let (_, stacked) = stack(vec![placed_at(&under), placed_at(&over), placed_at(&clear)]);

        assert_eq!(stacked, 2, "packed, not one row per take");
    }

    /// **A take dragged up or down its stack lands where the hand aimed it.**
    #[test]
    fn a_take_is_pushed_past_the_takes_it_covers() {
        use super::pushed_to;

        assert_eq!(pushed_to(&[7], 5, 0), 2);

        assert_eq!(pushed_to(&[3], 5, 1), -2);

        assert_eq!(pushed_to(&[7], 5, 1), 0);
        assert_eq!(pushed_to(&[3], 5, 0), 0);

        assert_eq!(pushed_to(&[2, 8], 5, 0), 3, "above both");
        assert_eq!(pushed_to(&[2, 8], 5, 1), 0, "between them, where it is");
        assert_eq!(pushed_to(&[2, 8], 5, 2), -3, "below both");

        assert_eq!(pushed_to(&[], 5, 0), 0);
        assert_eq!(pushed_to(&[], 5, 3), 0);
    }

    /// **End is where the material stops, not where the view does.**
    #[test]
    fn the_end_of_a_tape_is_past_the_last_take() {
        fn end(takes: &[(u64, u64)]) -> u64 {
            takes
                .iter()
                .map(|&(at, len)| at.saturating_add(len))
                .max()
                .unwrap_or(0)
        }

        assert_eq!(end(&[]), 0, "a tape with nothing on it has one end");
        assert_eq!(end(&[(0, 100)]), 100, "past the take, not at its start");

        assert_eq!(
            end(&[(500, 100), (0, 200)]),
            600,
            "the furthest edge, whichever lane it is on and whatever order"
        );

        assert_eq!(
            end(&[(0, 1_000), (100, 50)]),
            1_000,
            "a take inside another does not shorten it"
        );
    }

    /// A playhead cannot be before the start, and a reading that showed one
    /// would be a minus sign appearing in a column of digits.
    #[test]
    fn a_negative_reading_reads_as_zero() {
        assert_eq!(timecode(-1.0), "0:00:00.000");
    }
}
