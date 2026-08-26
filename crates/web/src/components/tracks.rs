//! Every recording track, as lanes of takes against one ruler.
//!
//! One window rather than one per lane, and that is the whole point of a shared
//! transport: two strips armed together produce two takes that line up, and they
//! can only be *seen* to if they are drawn against the same ruler.
//!
//! ## What is drawn
//!
//! A transport bar across the top — play, stop, record, and where the playhead
//! is — then a row per track: a head carrying what the lane is and what it does,
//! and a timeline holding its takes. A take is drawn as its waveform, which the
//! server sends as a summary rather than as samples; see `tracks::file`.
//!
//! ## Editing
//!
//! Non-destructive, all of it. Dragging a take writes where it sits, cutting one
//! leaves two rows over the same recording, and removing one drops a row. **No
//! recorded file is ever rewritten**, which is what makes an edit free and a
//! mis-cut undoable by hand.
//!
//! The drag follows the two rules the window manager already lives by: nothing
//! moves until it is dropped, and what is being carried is held in one place. It
//! is [`MixView::drag`]-shaped rather than [`ui::Carry`]-shaped — the `Drag` here
//! holds both what was picked up and where it would land — because a take lands
//! in the lane it left rather than in whatever element is under the pointer.
//!
//! [`MixView::drag`]: crate::components::MixView
//! [`ui::Carry`]: crate::ui::Carry

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::{ChannelMap, Insertion, SnippetId, TrackId, TrackTarget, TransportCommand};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, UnwrapThrowExt};
use yew::prelude::*;
use yew::virtual_dom::Key;

use crate::Global;
use crate::components::{
    Block, GridMenu, Readout, Rotary, Swatch, TextInput, TransportBar, Waveform, insertion_toggle,
    row, tap_glyph, timecode,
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
///
/// A minute is long enough that a take of a verse is a shape rather than a
/// sliver, and short enough that a take of a few seconds is not one either.
const DEFAULT_SPAN: f64 = 60.0;

/// The closest the timeline zooms in, in seconds across.
///
/// Five seconds is a take you can see the shape of a syllable in, which is as
/// close as a summary drawn from peak buckets can honestly be read.
const MIN_SPAN: f64 = 5.0;

/// The furthest it zooms out. An hour, which is a session.
const MAX_SPAN: f64 = 3600.0;

/// What one notch of the wheel multiplies or divides the span by.
///
/// **Continuous rather than a run of named stops.** The stops were offered as
/// buttons, which meant the zoom was a list of six places you were allowed to
/// stand — and the one you wanted was always between two of them. A ratio is
/// what a zoom actually is: every notch changes the view by the same
/// *proportion*, so it feels the same at five seconds and at an hour, which a
/// fixed step in seconds does not.
///
/// A quarter per notch puts the whole range about thirty notches apart, which is
/// a few flicks of a wheel end to end and fine enough that no view is
/// unreachable.
const ZOOM_STEP: f64 = 1.25;

/// The spans the zoom menu offers, in seconds.
///
/// **Stops on a continuous zoom, not the zoom itself.** The wheel moves the view
/// by a proportion per notch and always will; these are the handful worth being
/// able to *ask* for by name — a take, a phrase, a verse, a song, a set — where
/// spinning to them is a dozen notches and a look at the reading each time.
///
/// Held inside [`MIN_SPAN`]/[`MAX_SPAN`] by construction, so a stop nobody can
/// reach is a compile-time impossibility rather than a clamp nobody notices.
const ZOOM_STOPS: [f64; 6] = [5.0, 15.0, 60.0, 300.0, 900.0, 3600.0];

/// How much more than the material a fit shows.
///
/// A view exactly as long as the tape ends the last take at its own edge, where
/// it reads as one the window has cut off rather than one that stops there.
const FIT_MARGIN: f64 = 1.05;

/// The most columns a waveform is worth drawing across the whole view.
///
/// What decides which resolution of a take's summary a lane asks for: the view
/// divided by this is how many frames one column covers, and the answer comes
/// back at the finest level that is at least that fine. About one column a pixel
/// on an ordinary screen, which is as much as a drawing can say.
///
/// A property of the *zoom* rather than of any take, so two takes on screen
/// together are drawn from the same resolution and read against each other.
const VIEW_COLUMNS: f64 = 2048.0;

/// How much either side of the view a waveform is fetched for, as a share of the
/// view.
///
/// A window exactly the size of the view is one that has to be fetched again the
/// moment anything scrolls. A quarter each way costs half as much again and
/// covers an ordinary drag of the timeline without a round trip.
const VIEW_MARGIN: f64 = 0.25;

/// How tall a lane is before anybody has resized one, in pixels.
///
/// Enough for a waveform to have a shape and for the head beside it to hold its
/// name, its source and two rows of buttons without squeezing.
const LANE_HEIGHT: u32 = 108;

/// The shortest a lane may be dragged.
///
/// A waveform read at a glance is the whole reason a lane is drawn at all, and
/// below this there is not enough of one left to read — so this is a floor
/// rather than a preference. It is also what stops a lane being dragged to
/// nothing and then being impossible to get hold of again.
const MIN_LANE_HEIGHT: u32 = 48;

/// The tallest, so a slip cannot leave one lane filling the window with the rest
/// somewhere below the fold.
const MAX_LANE_HEIGHT: u32 = 480;

/// How near the playhead a drag has to come to land on it, as a fraction of
/// what is on screen.
///
/// A fraction rather than a number of frames, so that a snap feels the same
/// distance at every zoom: it is a gesture aimed with a pointer, and the pointer
/// is working in pixels. Half a percent of the view is a few pixels across any
/// window worth reading a timeline in.
const SNAP_NEAR: f64 = 0.005;

/// The most grid lines worth drawing across one view.
///
/// Past this they are closer together than they are wide, which is a wash rather
/// than a grid — and it is the same number of elements per lane, built on every
/// render. The grid still *works* when it is not drawn: what is landed on is
/// arithmetic, and only the drawing has a limit.
const MAX_GRID_LINES: f64 = 200.0;

/// What a strip picker is being opened for.
///
/// The same list of strips answers both, which is why they are one thing: adding
/// a lane and repointing one are the same question — which strip — asked at two
/// moments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picking {
    /// A new lane, on whichever strip is picked.
    Add,
    /// Which strip this lane records.
    Strip(TrackId),
    /// Which strip this lane is *heard* through, which is a different question
    /// with the same list of answers — and one more, since a lane may be heard
    /// where it is recorded and that is what every lane does until it is told
    /// otherwise. See [`api::TrackFeed`].
    Feed(TrackId),
}

/// A lane being dragged up or down the column of heads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LaneDrag {
    /// What was picked up.
    source: TrackId,
    /// Whose place it would take, if the pointer is over one at all.
    landing: Option<TrackId>,
}

/// Which of a lane's two points a menu is asking about.
///
/// A lane has two, and they are the same four choices about two different
/// things: where a take is captured from, and where it is summed back in. One
/// picker answers both, told which by this, because a second copy of four
/// buttons would be four buttons to keep in step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    Tap,
    Feed,
}

/// A take being dragged, and where it would land.
///
/// Both halves in one value, like a strip drag and unlike an effect drag: what
/// is being carried and where it would go are read together by the one lane
/// drawing the ghost, and holding them apart would mean the lane under the
/// pointer asking a second place where the answer was.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    snippet: SnippetId,
    /// Where on the transport the pointer was when the take was picked up.
    ///
    /// **The pointer, not the take.** What a drag moves things by is how far the
    /// hand has travelled, so both ends of that measurement have to be the hand:
    /// measured from where the *take* began instead, the delta included however
    /// far into the take the grab was, and dropping it put its start under the
    /// pointer. A take grabbed near its end therefore jumped backwards by its
    /// own length the moment it was touched.
    from: u64,
    /// Where the pointer is now.
    to: u64,
    /// Which lane the take was picked up from, and which the pointer is over
    /// now, counted down the column.
    ///
    /// **Indices rather than identifiers**, because what a drag across lanes
    /// moves a selection by is a *number of lanes*: two takes two lanes apart
    /// have to still be two lanes apart when they land, exactly as two takes a
    /// bar apart do. See `Tracks::lane_delta`.
    from_lane: usize,
    to_lane: usize,
    /// How far the hand has pushed the take through its lane's stack, in the
    /// places [`api::ReorderSnippetRequest`] counts — so the drop is the same
    /// edit the raise and lower items in the take's menu make, and the preview is
    /// that edit applied.
    ///
    /// **Only within one lane, and only for one take.** Across lanes the vertical
    /// axis is already answering which lane, and it cannot answer two questions
    /// at once; with several takes picked up, a place in one lane's stack is not
    /// a thing the gesture can be aiming at. Both cases leave it at zero, which
    /// is a drag that reorders nothing.
    restack: i32,
}

/// A menu that was asked for by pointing: what it is about, and where the
/// pointer was.
///
/// **A menu opened by a right-click opens at the pointer**, which is the one
/// place it is certain to be on screen and next to what was aimed at. Placed
/// against the thing it is about instead, a take's menu is placed against that
/// take's *layout* box — and a take on a panned timeline has a box running off
/// the side of the window, so the menu was clamped into a corner or off the
/// screen entirely. See `ui::context_menu::Props::at`.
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
///
/// Two corners in the coordinates each axis is actually read in: **frames**
/// across, because that is what a take's position is and the ruler is the thing
/// that says where a moment is; and **pixels down the scrolled column**, because
/// lanes are each their own height and a fraction of what is on screen says
/// nothing about which one a sweep fell in.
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
///
/// A press on a take might be a selection or the start of a move, and a press on
/// the background might be a click that clears the selection or the start of a
/// sweep — and which it is, is decided by whether the pointer moves. Holding the
/// undecided state is what lets one press mean either without the surface
/// guessing on the way down.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gesture {
    /// Pressed on a take that may yet be dragged, with the pointer here and in
    /// this lane.
    Take {
        snippet: SnippetId,
        grab: u64,
        lane: usize,
    },
    /// Pressed on the background, from this corner.
    Sweep { at: u64, y: f64 },
    /// An edge of a take, being pulled in or out.
    ///
    /// Which edge, and both of the take's numbers as they were when it was taken
    /// hold of — because a resize is worked out from where the drag *started*
    /// rather than accumulated per event, exactly as a move is.
    Edge {
        snippet: SnippetId,
        /// `false` for the left edge, `true` for the right.
        right: bool,
        grab: u64,
        at: u64,
        offset: u64,
        len: u64,
    },
    /// The middle button, which pans rather than selects.
    ///
    /// Both halves as they were when the hand took hold: where across the ruler
    /// the pointer was, and which second the view started at. The view is then
    /// placed so that the point grabbed stays under the pointer — which is what
    /// dragging *content* means, as against dragging a scrollbar.
    ///
    /// Held as a pair rather than applied as a running delta, so a gesture the
    /// browser coalesced does not drift: every move is measured from the grab.
    Pan { from: f64, start: f64 },
}

/// What fits in a lane head at a given height.
///
/// **Arm and mute are not in here**, because they are never given up: a column
/// of lanes is read across, and the two things read across it are whether a lane
/// is capturing and whether it is heard. Nor is the name, which is what says
/// which lane you are reading them on.
///
/// Everything else gives way as a lane is dragged shorter, in the order it is
/// least missed — the fader first, since a take is played at the level it was
/// recorded at far more often than it is trimmed; then moving the lane among its
/// neighbours; then the tap and the bin; then the line under the name, which is
/// the only one of them the name itself half answers.
///
/// Nothing is *lost* at any height. The right-click menu on the head carries all
/// of it, which is what makes hiding any of it reasonable in the first place.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Room {
    /// Whether the head is a column at all.
    ///
    /// Below this there is not room for one row under another, so the head
    /// becomes a single row — the name taking what is left after the two
    /// buttons. That is the layout that makes a lane draggable down to a couple
    /// of centimetres and still readable, which is the whole point of being
    /// able to drag it: a column of short lanes is one you can see all of at
    /// once.
    ///
    /// It also answers whether the button row is drawn at all, and with it the
    /// fader beside them — they share a row, so they fit or they do not
    /// together.
    stacked: bool,
    /// Whether the line under the name saying what the lane records is drawn.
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
///
/// The one difference between the two: the playhead is something a take lands
/// on, and nothing lands on itself.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Landing {
    Take,
    Playhead,
}

/// What a lane last asked for a take's waveform.
///
/// **Every reason a waveform has to be fetched again, and nothing else.** The
/// stretch of the recording the take plays (a cut or a resize changes it), the
/// resolution the zoom wants, and the window of the take that is on screen. An
/// ask that has not changed is not made again — which is what stops this being a
/// request loop when an answer comes back short, and a take the server has no
/// audio for is exactly that case.
///
/// A take that has merely *grown* changes `len` and `to` while leaving `from`,
/// `bucket` and `offset` alone, which is how a take being recorded is followed
/// by a tail per tick rather than by a copy of everything so far — the
/// difference is quadratic over a long take, and a long take is what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ask {
    /// Where in its recording the take starts, and how much of it it plays.
    offset: u64,
    len: u64,
    /// How many frames one bucket covers, which is which level of the summary
    /// the answer comes from.
    bucket: u32,
    /// The window wanted, in buckets of that resolution, from the take's start.
    from: u32,
    to: u32,
}

/// Whether `ask` is the same question as `was` reaching further, so what is held
/// can be kept and only the tail fetched.
///
/// That is what a take being recorded does four times a second: the same window
/// at the same resolution over the same stretch, with the far end moved
/// *outwards*. Asking for the tail alone is the difference between a tail per
/// tick and a copy of everything so far, which is quadratic over a long take.
///
/// **Growing only, and that is the whole of what this is careful about.** A take
/// that got *shorter* — the head of a cut, an edge pulled in — matches on every
/// other count. Read as a continuation, it asked for a tail that was already
/// held, found there was nothing left to fetch, and recorded the new ask as
/// satisfied: so the summary went on describing audio the take no longer plays,
/// and was never asked about again. What that draws is the waveform the take had
/// *before* it was cut — the buckets past the new end are clipped by the box,
/// but how many of them one column stands for is decided by how many there are
/// (`waveform::drawn_buckets` is the other half of this fix), so the shape
/// inside the box did not change at all. A shrink is a different question: it is
/// asked from the start of the window, and the answer replaces.
fn continues(was: &Ask, ask: &Ask) -> bool {
    was.bucket == ask.bucket
        && was.from == ask.from
        && was.offset == ask.offset
        && was.len <= ask.len
        && was.to <= ask.to
}

/// One item of a menu: the button a head wears, carrying its glyph and a word
/// for what it does.
///
/// **The same `block` as everywhere else**, so what is learned in a menu is where
/// to press outside it — same element, same tint, same pressed state, same
/// minimum width. A tile with a caption floating beside it is two things where
/// there is one, and only half of it looks pressable.
///
/// `title` and `label` are deliberately two arguments. The label is what fits on
/// a button — a couple of words, read at a glance beside its picture — and the
/// title is the sentence saying what pressing it will actually do, which is what
/// a hover is for. A menu of sentences is a wall to read; a menu of two-word
/// buttons with nothing behind them is a guess.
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
///
/// **For the pairs that belong together**: send the playhead to a take's start
/// or its end, raise it or lower it. Those are one question with two answers,
/// and two rows of a list is the shape of two unrelated things — where a `row`
/// joins them side to side into the run they are, exactly as the arrows on a
/// lane's own menu already are.
///
/// Both halves carry a name, so both fill: a run of two equals rather than one
/// wide button and one square. See `row:has(> block.fill)`.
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

    // Only the ones that *are* switches say so. An item that does something once
    // is not a control that is off, and marking it as one is the button lying
    // about itself to whatever is reading the page aloud.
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
///
/// `column` is where those takes stand in the run, lowest first, and `from` is
/// where the take itself stands. A place in the run is an index, and the run is
/// what [`api::ReorderSnippetRequest`] counts along, so both directions come out
/// as the same subtraction.
///
/// Its own function because the rule is the whole of the gesture and is easy to
/// get out by one: landing a take *on* the one it was aimed past rather than
/// above it is a drag that looks like it did nothing.
fn pushed_to(column: &[usize], from: usize, want: usize) -> i32 {
    if column.is_empty() {
        return 0;
    }

    // How many of them are above it now. The run counts upwards to the top of
    // the stack, so those are the ones standing later in it.
    let above = column.iter().filter(|&&index| index > from).count();

    if want == above {
        return 0;
    }

    // Going up, it has to end up above the take that should be the lowest of
    // those left above it; going down, below the lowest of those that should be
    // above it. Counted from the top of the column either way, since that is the
    // end `want` is measured from.
    let target = if want < above {
        column[column.len() - 1 - want]
    } else {
        column[column.len() - want]
    };

    target as i32 - from as i32
}

/// How far a selection may travel, given where its earliest take starts.
///
/// The whole of the rule: the *delta* is clamped, once, so every take moves by
/// the same amount or none of them does. Its own function because the invariant
/// is worth asserting — what a multiple drag moves is the arrangement, so the
/// distances between takes have to survive it.
fn held_delta(delta: i64, earliest: u64) -> i64 {
    delta.max(-(earliest as i64))
}

/// Where a take's edge lands, as the three numbers that say so.
///
/// **Pulling an edge moves that edge and nothing else.** The far edge changes
/// only how much of the recording is played; the near edge moves `at` and
/// `offset` *together*, which is the whole of what pulling a left edge means —
/// the audio stays where it is on the timeline and less of it is played. Moving
/// one without the other slides the take's audio along, and moving `at` alone
/// slides the take.
///
/// Its own function because it is arithmetic with an invariant worth asserting:
/// the edge that is not being dragged does not move.
fn resized(right: bool, delta: i64, at: u64, offset: u64, len: u64) -> (u64, u64, u64) {
    if right {
        // Never shorter than a frame, so a take cannot be pulled inside out.
        return (at, offset, len.saturating_add_signed(delta).max(1));
    }

    // Clamped so the take never turns inside out, and so that pulling further
    // left than there is recording simply stops.
    let delta = delta.max(-(offset as i64)).min(len as i64 - 1);

    (
        at.saturating_add_signed(delta),
        offset.saturating_add_signed(delta),
        len.saturating_add_signed(-delta),
    )
}

/// Pack a lane's takes into rows, so two that overlap are both visible.
///
/// **One arithmetic, used twice.** The lane draws from it and the rubber band
/// measures against it, and if the two were written separately the band would
/// eventually be selecting a take that is drawn somewhere else — a selection
/// that is right about which takes it names and wrong about which ones the hand
/// went over.
///
/// The order in is the order the audio side walks them (`ord`, then where they
/// sit, then identity, highest first), so row 0 holds the take that is heard.
/// The rows are packed rather than one per take: a lane of takes that do not
/// overlap is one row tall however many there are.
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
///
/// **Where a take is, and where it stands, with the gesture in force** — not as
/// the model holds them. A drag moves nothing until it is dropped, so a stack
/// packed from the stored values is a stack of where things *were*: a take
/// carried on top of another was drawn straight over it, both claiming the same
/// row, and the one thing the gesture is asking — which of them ends up on top —
/// was the one thing not on screen.
#[derive(Clone, Copy)]
struct Placed<'a> {
    snippet: &'a Snippet,
    /// Where it begins on the transport, the drag's snapped delta included.
    at: u64,
    /// Where it stands in its lane's run, the drag's push through the stack
    /// included; see [`Tracks::arranged`].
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
        (self.at, self.at.saturating_add(self.snippet.len))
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
///
/// A timecode here is always `h:mm:ss.mmm` — eleven characters, because a clock
/// that grew a field as it passed an hour would change width while it ran — so
/// each one needs a fixed slice of the ruler and the count is simply how many of
/// those fit. Bounded at both ends: two readings are the least that says which
/// way time runs, and above ten the ruler is a scale rather than a row of
/// numbers however wide the window is.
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
    /// Redraw for the playhead, which arrives with the meters rather than on a
    /// topic of its own.
    Frame,
    /// The socket came back, so nothing that was asked for is still coming.
    Reconnected,
    /// A lane was picked up by its head, let go, carried over another lane's
    /// head, carried off one, or dropped on one.
    ///
    /// Named for the *carry* rather than the drag, because `DragLane` above is
    /// already a lane being dragged — by its edge, to a different height. Two
    /// gestures on one element, and only one of them moves the lane.
    CarryLane(TrackId),
    CarryLaneEnd,
    CarryOverLane(TrackId),
    CarryOffLane(TrackId),
    CarryDropLane(TrackId),
    /// Put the zoom menu up where the pointer is, or take it down. A
    /// right-click on the reading, which is where a hand already is when the
    /// view is the question.
    ZoomMenu(Option<(f64, f64)>),
    /// Show this much of the timeline, whatever the wheel had it at.
    SetSpan(f64),
    /// Show all of it, which is the one span that is not a number somebody
    /// could have picked: it depends on what has been recorded.
    ZoomToFit,
    /// What a zoom holds still.
    SetZoomFocus(api::ZoomFocus),
    /// Open the menu that says what a drag lands on, or close it.
    SnapMenu(bool),
    /// What a drag lands on.
    /// Turn landing on and off.
    ToggleSnap,
    /// An edge of a take was taken hold of, with the pointer here.
    PressEdge {
        snippet: SnippetId,
        right: bool,
        grab: f64,
    },
    /// Solo a lane among the lanes, or take it out of solo. Nothing to do with
    /// the desk's solo; see `api::SetTrackStateRequest`.
    ToggleSolo(TrackId),
    /// Aim the lane a paste lands in.
    SelectTrack(TrackId),
    /// The seam between the heads and the timelines was taken hold of, dragged,
    /// and let go.
    GrabHead(i32),
    DragHead(i32),
    DropHead,
    /// Make a lane with no tap at all.
    AddDetached,
    /// Hold the selected takes, to be pasted later.
    Copy,
    /// Put what was copied down at the playhead.
    Paste,
    /// Open a take's menu where the pointer is, or close whichever is open.
    MenuFor(Option<Aimed<SnippetId>>),
    /// Open a lane's own menu where the pointer is, or close whichever is open.
    LaneMenu(Option<Aimed<TrackId>>),
    /// Put the playhead at a take's start, or at its end.
    PlayheadTo(u64),
    /// Put it past the last take there is.
    SeekEnd,
    /// The playhead was taken hold of, dragged, and let go.
    GrabPlayhead(f64, bool),
    DragPlayhead(f64, bool, bool),
    DropPlayhead,
    /// The pointer left the timeline, so there is nowhere it would land.
    LeftTimeline,
    /// How wide the ruler is now.
    RulerWidth(f64),
    /// Step the zoom one stop, which is what the wheel does over the timeline.
    ///
    /// A step rather than a span, for the reason every other press here carries
    /// what it is on rather than what it would set: the handler is built once
    /// and the stop it lands on is read when the wheel actually turns.
    ///
    /// The second value is where the pointer was, as a fraction across the
    /// timeline — carried whether or not the setting says to use it, because the
    /// setting is read in `update` where the model is to hand, and a handler
    /// built to carry it only when it was wanted would have to be rebuilt every
    /// time the setting moved.
    Zoom(i32, f64),
    ToggleArm(TrackId),
    /// Silence a lane's playback, or let it play again.
    ToggleMute(TrackId),
    /// Silence one take, or let it play again. A take rather than the lane it
    /// is on: what a lane plays is a stack of them, and one of them being in
    /// the way is the ordinary reason to reach for this.
    ToggleTakeMute(SnippetId),
    SetGain(TrackId, f32),
    Remove(TrackId),
    /// Rename a lane, as it is typed.
    /// A lane's name as it is being typed, and as it is committed or given up.
    Editing(TrackId, String),
    Rename(TrackId),
    Revert(TrackId),
    /// Give a lane's own name up, so it goes back to being called after whatever
    /// it records.
    ResetName(TrackId),
    /// Move a lane up or down the column.
    Reorder(TrackId, i32),
    /// Make a lane on this strip.
    AddOn(TrackTarget),
    /// Point a lane at another strip, keeping where on it it taps.
    RetapStrip(TrackId, TrackTarget),
    /// Point a lane's playback at a strip, or `None` to hear it where it is
    /// recorded.
    Feed(TrackId, Option<TrackTarget>),
    /// Move where on that strip it is summed in.
    FeedPoint(TrackId, Insertion),
    /// Say what a lane does with a take that does not fit where it feeds.
    SetFold(TrackId, api::Fold),
    /// Put the prompt that asks before a lane goes up, or take it away.
    ArmRemove(Option<TrackId>),
    /// The same for the takes that are selected.
    ArmRemoveTakes(bool),
    /// Ask for a file to bring into this lane, which opens the picker.
    Import(TrackId),
    /// The picker came back. Whatever it holds goes to the server as it is.
    Imported,
    /// Move where on its strip a lane taps, keeping the strip.
    ///
    /// Two messages rather than one carrying both, because they are two
    /// gestures: the menu asks which strip, and the row above it asks where.
    /// One press must not quietly answer the other's question.
    RetapPoint(TrackId, Insertion),
    /// Open the picker that adds a track, or the one that repoints a lane.
    ///
    /// `None` closes whichever is open. One at a time, because both are the same
    /// question — which strip — and two of them up at once would be two answers
    /// to it.
    Pick(Option<Picking>),
    /// Open the menu that says *where on* a strip a lane taps, or close it.
    ///
    /// A second menu rather than a section of the first, because they are two
    /// questions: one is where a lane is pointed and the other where on it, and
    /// a menu answering both meant every repoint asking you to confirm a point
    /// you had not come to change.
    PointAt(Option<Aimed<(TrackId, Point)>>),
    /// Press a take. `extend` is whether the hand was holding a modifier, which
    /// is what makes it a second selection rather than a replacement.
    /// Press the background: nothing is selected.
    ClearSelection,
    Cut,
    RemoveSnippet,
    /// Move the selected takes up or down their lanes' stacks.
    Restack(i32),
    /// A lane's resize handle was taken hold of, at this point down the window.
    GrabLane(TrackId, i32),
    /// The handle moved. Carries where the pointer is, not a delta, because a
    /// delta computed per event drifts by whatever the browser coalesced.
    DragLane(i32),
    /// The handle was let go, so the height is worth writing down.
    DropLane,
    /// Save what is selected. `true` saves the *takes* — each one its own
    /// stretch of its recording — and `false` the lanes they are on, rendered
    /// whole. Two answers to one selection, so the press says which.
    Export(bool),
    /// A take was pressed. Whether that is a selection or the start of a move is
    /// not known yet; see [`Gesture`].
    PressTake {
        snippet: SnippetId,
        /// Where the pointer is, as a fraction across the timeline. Resolved to
        /// a frame in `update`, where the graph rate is to hand — the same way
        /// every other reading across this window is taken.
        grab: f64,
        extend: bool,
        draggable: bool,
    },
    /// The background was pressed, at this fraction across and down.
    ///
    /// `pan` is the middle button, which drags the view rather than selecting
    /// across it.
    PressSurface {
        at: f64,
        y: f64,
        pan: bool,
    },
    /// Slide the view along by a number of seconds.
    ///
    /// What a wheel tilted sideways does. A delta rather than a place, because
    /// that is what a wheel reports and there is no gesture in progress for it
    /// to be measured against.
    PanBy(f64),
    /// The pointer moved while a press was held.
    Moved {
        shifted: bool,
        at: f64,
        y: f64,
        /// Whether a button is still down.
        ///
        /// **A press can end where this page never hears about it** — off the
        /// edge of the window, or over the browser's own furniture — and then
        /// the release that would have finished the drag is delivered to the
        /// desktop. The first move back carries the answer, so it is asked here
        /// rather than watched for on the window.
        held: bool,
    },
    /// The pointer came up, wherever it was.
    Released,
    /// Move the playhead to where the ruler was pressed.
    Seek(f64),
    /// A stretch of a take's waveform came back.
    Peaks(SnippetId, PeaksTail),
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
    /// What this component watches. Held because dropping a listener is how you
    /// stop watching.
    _tracks: Listener<Change<TrackId>>,
    _transport: Listener<()>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _connection: Listener<()>,
    /// How many seconds are on screen.
    span: f64,
    /// Which second the left edge stands at.
    ///
    /// Zero until something zooms: a zoom keeps the point it is aimed at where
    /// it already was on screen, which means moving this. Without it every zoom
    /// snapped the view back to the beginning, so zooming in to look at
    /// something was the one gesture guaranteed to stop you looking at it.
    start: f64,
    /// Which takes the edit buttons act on.
    ///
    /// A set, because moving and removing are things you do to a handful of
    /// takes at once — the drums of one pass, everything after a bad bar — and
    /// doing them one at a time is the same edit repeated. A **cut** is the one
    /// that is not: it happens at the playhead, so it acts on whatever the
    /// playhead is over, which is at most one take per lane and is asked for
    /// directly rather than being a special reading of this.
    selected: HashSet<SnippetId>,
    drag: Option<Drag>,
    /// What was copied, and how far each take sat from the earliest of them.
    ///
    /// Identifiers rather than audio, which is the whole point: a copy names the
    /// same recording, so what is held here is *which takes* and the shape they
    /// made. Their spacing is kept so that pasting an arrangement is pasting an
    /// arrangement rather than a heap.
    clipboard: Vec<(SnippetId, u64, usize)>,
    /// Which lane is selected, which is where a paste lands.
    ///
    /// One rather than a set, unlike the takes: what this answers is "where do
    /// these go", and that question has one answer. Selecting takes and
    /// selecting a lane are deliberately independent — copying takes, aiming a
    /// lane and pasting is one gesture in three parts, and a lane press that
    /// cleared the takes would undo the first part on the way to the second.
    track: Option<TrackId>,
    /// A press that has not yet become a drag or a sweep.
    pressed: Option<Gesture>,
    /// The sweep in progress, if the pointer has moved far enough for the press
    /// to have become one.
    band: Option<Band>,
    /// The lanes, measured for the vertical half of a sweep and for working out
    /// which lane a pointer is over.
    lanes: NodeRef,
    /// How wide the ruler is, and the watcher that keeps it current.
    ///
    /// **Measured rather than asked of CSS**, for the reason `SizeWatch`
    /// exists at all: a container query cannot be used inside a window here, and
    /// this is a *count* rather than a layout — how many readings fit along the
    /// ruler without running into each other.
    width: SizeWatch,
    ruler_width: f64,
    /// Whether shift is down, which suspends landing for as long as it is.
    ///
    /// **A modifier rather than a mode**, which is what makes it worth having
    /// beside the toggle: snapping is right almost always and wrong exactly
    /// once — when a take has to go *just* off the grid — and reaching for a
    /// button to say so, then reaching back, is two gestures around the one that
    /// mattered. Read from every pointer event over the window, so it is true
    /// for as long as the key is held and no longer.
    shifted: bool,
    /// A lane name part-typed.
    ///
    /// **Held because this window redraws on every meter frame.** A field whose
    /// value comes straight from the model is given that value back sixty times
    /// a second, so each keystroke was overwritten before the next could be
    /// made: the name could not be edited at all. The draft is what is in the
    /// field, and the model is what it is a draft *of*; see `components::rules`,
    /// which holds one for the same reason.
    ///
    /// Always a value and never an absent one — a redraw arriving mid-word must
    /// give the field back exactly what is in it, or the caret jumps.
    drafts: HashMap<TrackId, String>,
    /// Where a click would put the playhead: under the pointer, snapped.
    ///
    /// **Shown while the pointer is over the ruler, not only while dragging.**
    /// Where a press will land is worth knowing *before* pressing, and with
    /// snapping in force it is not simply where the pointer is. Cleared when the
    /// pointer leaves, so nothing is left pointing at where a hand used to be.
    ///
    /// The ruler and nowhere else: the lanes are where takes are aimed at, and a
    /// playhead ghost tracking the pointer across them would be a second thing
    /// following the hand while it is trying to place a first.
    hovering: Option<u64>,
    /// Whether a press on the ruler started a drag.
    ///
    /// Apart from `hovering`, because the two answer different questions: one is
    /// where the pointer is, which is true whenever it is over the window, and
    /// the other is whether letting go should move anything. Together they are
    /// what lets the ghost be drawn on a hover that must not move the playhead.
    grabbing: bool,
    /// Whether the snap menu is up, and what it positions itself against.
    /// Where an import that was refused is reported; see [`Tracks::import`].
    errors: ErrorSink,
    _errors_handle: ContextHandle<ErrorSink>,
    snap_open: bool,
    snap_anchor: NodeRef,
    /// The file picker an import goes through, and which lane it is aimed at.
    ///
    /// **One input for the whole window**, not one per lane: a picker is a
    /// browser dialog and only one can be open, so a hidden input per lane would
    /// be a hundred elements to serve a gesture that can only happen once at a
    /// time. What it is aimed at is remembered here instead, and read when the
    /// dialog comes back.
    import_input: NodeRef,
    importing: Option<TrackId>,
    /// The lane whose removal is being confirmed, and the button the prompt
    /// hangs off.
    ///
    /// Interaction state and not the model's: a prompt somebody put up is one
    /// browser's business, and a second browser watching this session has no
    /// reason to see a question it was not asked. Held on the component for the
    /// reason the mixer's edit lock is not persisted.
    removing: Option<TrackId>,
    remove_lane_anchor: NodeRef,
    /// Whether the selection's removal is being confirmed, and the button it is
    /// asked against. One flag rather than a set, because what is being removed
    /// is *the selection* — one question however many takes are in it.
    removing_takes: bool,
    remove_takes_anchor: NodeRef,
    /// Which take has its menu open, and where the press that opened it landed.
    menu: Option<Aimed<SnippetId>>,
    /// The heads' shared width while it is being dragged: where the grab
    /// started and how wide they were then, and what the drag has reached.
    ///
    /// Held rather than written through for the reason a lane's height is: a
    /// drag is one stored row at the end of it rather than one per pointer
    /// event.
    head_sizing: Option<(i32, u32)>,
    head_drag: Option<u32>,
    /// The lane being resized: which, where the grab started, and what it was
    /// tall then.
    ///
    /// Held rather than written straight through, so that a drag is one stored
    /// row at the end of it rather than one per pointer event — the same reason
    /// a fader is coalesced, arrived at from the other direction.
    sizing: Option<(TrackId, i32, u32)>,
    /// Which strip picker is up, and what it will do with the answer.
    picking: Option<Picking>,
    /// What the strip picker positions itself against. One ref for adding and
    /// for repointing, since only one of them is ever up.
    anchor: NodeRef,
    /// Which lane has a point menu open, which of its two points it is about,
    /// and where the press that opened it landed.
    pointing: Option<Aimed<(TrackId, Point)>>,
    /// Which lane has its own menu open — the one a right-click on a head
    /// opens, carrying everything the head may have given up for height — and
    /// where the press that opened it landed.
    menu_lane: Option<Aimed<TrackId>>,
    /// Where the zoom menu was asked for, while it is up.
    zoom_menu: Option<(f64, f64)>,
    /// A lane being carried up or down the column, and where it would land.
    ///
    /// **Both halves, like the mixer's own strip drag** (`components::Drag`): a
    /// drag moves nothing until it is dropped, so what is on screen has to say
    /// two things at once — which lane was picked up, and which place it would
    /// take. One of them alone is a gesture with no answer.
    lane_drag: Option<LaneDrag>,
    /// **A ref per lane, rather than one for whichever menu is open.**
    ///
    /// One shared ref cannot work, and it fails two ways at once. Handed to
    /// every lane it is overwritten by each in turn, so a menu opens against
    /// whichever was drawn last; handed only to the lane whose menu is open, it
    /// is attached by the very render that mounts the menu — and `ContextMenu`
    /// measures its anchor in `rendered` and stays `visibility: hidden` until it
    /// has been placed, so the menu comes up invisible and the press looks like
    /// it did nothing.
    ///
    /// A ref that is always attached to the thing it names has neither problem.
    /// Kept in a map rather than on a lane, because a lane is drawn from the
    /// model rather than being a component with state of its own.
    ///
    /// Takes have none: what a take's menu is placed against is the pointer that
    /// asked for it, so there is nothing to measure; see [`Aimed`].
    anchors: RefCell<HashMap<TrackId, (NodeRef, NodeRef)>>,
    /// The ruler, which every reading along the timeline is measured against.
    ///
    /// Measured directly rather than off the event, because `client_x` is
    /// viewport-relative and Yew's *delegated* dispatch makes `current_target`
    /// whatever the listener happens to be mounted on rather than the element
    /// the handler was written against — the same reason `rta.rs` and `dsp.rs`
    /// each hold one. A press on the ruler landed wherever that resolved to,
    /// which is why seeking worked intermittently.
    ///
    /// One ref for the ruler *and* every lane, because it is the ruler that says
    /// where a moment is: the two stand in the same grid column and are the same
    /// width, so a take dropped at a place and the playhead seeked to it have to
    /// be read off the same edge or the drop lands where the ruler does not say.
    ruler: NodeRef,
    /// The waveform of every take being drawn, as far as it has answered.
    ///
    /// Kept here rather than in the model because it is *asked for* rather than
    /// broadcast; see [`Global::snippet_peaks`]. Appended to rather than
    /// replaced, which is what makes a take being recorded affordable to watch:
    /// each ask costs the buckets that have closed since the last one.
    peaks: HashMap<SnippetId, Rc<Peaks>>,
    /// Takes with an ask in flight, so a lane redrawing sixty times a second
    /// does not ask sixty times, and a take that grows while an ask is out does
    /// not have two.
    asking: HashSet<SnippetId>,
    /// What each cached waveform was last asked for.
    ///
    /// **What makes a cut, a zoom and a scroll redraw, and what stops anything
    /// else asking at all.** A waveform is a summary of one take's own stretch
    /// of a recording at one resolution over one window, so it is only good for
    /// the [`Ask`] it was made with — and a cut changes the stretch, a zoom
    /// changes the resolution, and a scroll changes the window. Without it the
    /// head of a cut kept the whole take's waveform and drew it squeezed into
    /// its new shorter box, and never asked again, because "have I got enough
    /// buckets" was answered against the *new* length and the answer was yes.
    ///
    /// It is equally what makes an ask that came back short not be made again:
    /// nothing about it moved, so there is nothing to ask.
    drawn: HashMap<SnippetId, Ask>,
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
        // The lane heads name the strip each track taps and draw it in that
        // strip's colours, so a rename or a recolour over there moves what is
        // drawn here.
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));

        // A reconnect takes every request in flight with it, so a take with an
        // ask out would wait for an answer that is never coming. Everything held
        // here is re-askable, so the cheapest correct answer is to forget it and
        // start again.
        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));

        // The playhead rides the meter frame, so this window is re-rendered by
        // the same context the meters are: a topic firing sixty times a second
        // would be this component asking to redraw for a number it is about to
        // read anyway.
        let (samples, _samples_handle) = ctx
            .link()
            .context(ctx.link().callback(|_| Msg::Frame))
            .expect_throw("missing samples");

        let (l10n, _l10n_handle) = ctx
            .link()
            .context(ctx.link().callback(Msg::SetL10n))
            .expect_throw("missing l10n");

        // Where an import that was refused is said. Everything else this window
        // does goes through `Global`, which has its own; an import does not,
        // because it is the one request here that is not a message.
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
            asking: HashSet::new(),
            drawn: HashMap::new(),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props().ready != old.ready
    }

    /// Ask for the waveforms of whatever is already there.
    ///
    /// **A listener only hears what happens next.** On a reload the socket
    /// delivers the state, the model fills, and *then* this window is mounted —
    /// so there is no `tracks_changed` left to fire and nothing ever asked for a
    /// waveform. The takes were drawn as empty boxes until something unrelated
    /// happened to fire the topic, which in practice meant moving the playhead:
    /// the transport is on the same `Msg::Changed`, so seeking asked for every
    /// waveform on the window as a side effect.
    ///
    /// Here rather than in `create` because it is the same question asked in the
    /// same way — what is on screen that has no waveform yet — and `want_peaks`
    /// already answers "nothing" cheaply when the model has not arrived.
    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
        if first_render {
            self.want_peaks(ctx);
        }

        // Idempotent, so it is safe from every render; the ruler only exists
        // once there is something to measure.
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
                // Nothing that was asked for is still coming, and what is held
                // was drawn from a session that has ended.
                self.asking.clear();
                self.peaks.clear();
                self.drawn.clear();

                // Asked for again outright rather than left to the next change,
                // for the reason `rendered` gives: the state arriving after a
                // reconnect is not a change this window hears, so waiting for
                // one is waiting for something unrelated to happen.
                self.want_peaks(ctx);
                true
            }
            Msg::Changed => {
                // **Nothing aims at something that is no longer there.**
                //
                // A menu is opened *at* a lane or a take, and one can go while
                // its menu is up — removed here, or by another browser. A menu
                // left aimed at nothing is not merely empty: it lays a catcher
                // over the whole window to hear the press that would close it,
                // so the next press anywhere is swallowed by a menu that is not
                // even visible. Which is what "the add button stopped working
                // after I removed a track" was.
                //
                // The same for the selection and the clipboard, which name takes
                // that removal has taken with them.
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

                    // A lane removed under the aim. Left set it is a paste
                    // pointed at nothing, which the server answers by putting
                    // the copies back where they came from — which is right,
                    // but arrived at as a fallback rather than as the thing the
                    // surface was showing.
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

                    // The anchors of lanes that are gone, which would otherwise
                    // be one entry per lane ever made.
                    self.anchors
                        .borrow_mut()
                        .retain(|id, _| tracks.get(id).is_some());

                    // And the waveform of a take that has gone, which is by far
                    // the largest of these: a summary is tens of kilobytes, and
                    // it is no longer thrown away by a resize, so nothing else
                    // would ever take it off this window.
                    self.peaks.retain(|id, _| alive(id));
                    self.drawn.retain(|id, _| alive(id));
                    self.asking.retain(alive);
                }

                // The one place a waveform is asked for. A take appearing wants
                // one; a take being *recorded* restates its length four times a
                // second and wants the piece that has been added since, which is
                // what makes the waveform grow with the recording rather than
                // appearing when it stops.
                self.want_peaks(ctx);
                true
            }
            Msg::Zoom(steps, pointer) => {
                // A proportion per notch rather than a step in seconds, which is
                // what makes a turn of the wheel feel the same at five seconds
                // and at an hour.
                let next = (self.span * ZOOM_STEP.powi(steps)).clamp(MIN_SPAN, MAX_SPAN);

                if next == self.span {
                    return false;
                }

                // What to hold still, and *where* it currently is. Worked out
                // before the span changes, because the whole point is that this
                // point does not move: after the change the old span is gone and
                // there is nothing left to say where it was.
                let (focus, held) = match self.zoom_focus() {
                    api::ZoomFocus::Pointer => (self.start + pointer * self.span, pointer),
                    api::ZoomFocus::Playhead => {
                        let playhead = self.playhead();
                        let held = (playhead - self.start) / self.span;

                        // A playhead off screen has no place to keep, so it is
                        // brought to the middle — which is the honest reading of
                        // "zoom into the playhead" when the playhead is not
                        // where you are looking.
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
            // **Through the same hold the wheel uses.** A span set from a list
            // is still a zoom, so what stays put is still whatever
            // `ZoomFocus` says — a stop that snapped the view back to the start
            // would be the one way of zooming that loses your place.
            Msg::SetSpan(span) => {
                self.zoom_menu = None;
                self.set_span(span);
                true
            }
            Msg::ZoomToFit => {
                self.zoom_menu = None;

                // A tape with nothing on it fits at whatever livemix comes up
                // with: there is no material to measure, and a view of no
                // seconds is a view of nothing at all.
                let rate = self.samples.samples().borrow().sample_rate();
                let rate = if rate == 0 { 48_000.0 } else { f64::from(rate) };
                let end = self.last_take() as f64 / rate;

                if end <= 0.0 {
                    self.set_span(DEFAULT_SPAN);
                    return true;
                }

                // A little more than the material, so the last take ends inside
                // the view rather than exactly at its edge — where it reads as
                // one that has been cut off by the window.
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
            // **Mute and solo are the lane's own.**
            //
            // They used to be the tapped strip's, on the argument that a lane
            // plays back into one and a second mute would be a second answer to
            // one question. It is a different question: a strip's mute silences
            // the channel, live signal and all, where a lane's is about which of
            // the takes you are listening to. Soloing a lane is muting the other
            // lanes and stops there — the desk's own solo carries dim, cue and
            // solo safe with it and is a question asked of strips.
            //
            // The lane's state is carried whole, as `set_track_state` requires:
            // it is knob-rate, so a request naming one of the three would
            // restate the other two from whatever this surface last saw.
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

                // **Not redrawn.** The field already holds what was typed, and
                // giving it back on the very keystroke that produced it is how a
                // caret ends up somewhere other than where the hand left it.
                // Everything else that draws the name reads the model, which has
                // not moved.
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
                // The draft goes too, or the field puts back what was being
                // typed the next time it is left.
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
            // Fires whether the drag was dropped or abandoned, which is why the
            // put-down is here rather than only in the drop: a lane released
            // over nothing still has to go back to being drawn as a lane.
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

                // A lane cannot be dropped on itself: that is a drop that would
                // move nothing, and lighting it says the opposite.
                let landing = (landing != drag.source).then_some(landing);

                if drag.landing == landing {
                    return false;
                }

                self.lane_drag = Some(LaneDrag { landing, ..drag });
                true
            }
            // Only if it is still the one being aimed at: the pointer leaves one
            // head by entering the next, and the two events arrive in that
            // order.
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

                // **Where it lands is worked out from the run, not carried.**
                // `reorder_track` moves a lane by a delta, and the run is what
                // says how far apart two of them are — the same walk
                // `StripKey::distance_to` makes for a strip.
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
                // The point is livemix's own default, which a lane can be moved
                // off afterwards: see `Tracks::picker`.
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

                // The channel fold goes back to the natural one, because the
                // strip may be a different width: a map written for a stereo
                // source is not a map for a mono one, and keeping it would be
                // carrying an answer to a question that has changed.
                self.global
                    .set_track_tap(track_id, Some(target), insertion, ChannelMap::AUTO);

                self.picking = None;
                true
            }
            Msg::Feed(track_id, target) => {
                // Where on the new strip: whatever the feed already said, or the
                // tap's own point for a lane being given a feed for the first
                // time. The point a take was recorded at is the honest starting
                // guess for where to hear it.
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

                // Only a lane that *has* a feed has a point on one to move. A
                // lane heard where it is recorded is pointed with the tap's own
                // control, which is the one above this in the menu.
                let Some(target) = target else {
                    return false;
                };

                self.global
                    .set_track_feed(track_id, Some(api::TrackFeed { target, insertion }));

                true
            }
            Msg::Import(track_id) => {
                self.importing = Some(track_id);

                // The menu has said what it was opened to say. It goes now
                // rather than when the picker comes back, because what is about
                // to be in front of it is the browser's own dialog — and a menu
                // still up behind one is a menu waiting to be dismissed by a
                // press aimed at whatever it is covering.
                self.menu_lane = None;

                // The dialog is the browser's, so this is all there is to do:
                // what comes back arrives as `Imported`.
                if let Some(input) = self.import_input.cast::<HtmlInputElement>() {
                    // Whatever was picked last time is cleared first, so
                    // importing the same file twice is two imports rather than
                    // one and then a `change` that never fires.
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

                // Where the playhead is, which is the one place on the timeline
                // a hand has already aimed at. A take dropped at zero would be
                // one to drag every time.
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

                // The strip has not changed, so neither has the fold: this is
                // the same signal read at a different point.
                self.global
                    .set_track_tap(track_id, target, insertion, channels);

                // Answered, so the menu goes: it asked one question and there is
                // nothing left of it.
                self.pointing = None;
                true
            }
            Msg::Pick(picking) => {
                // The lane menu is one of the two places this is asked from, and
                // it is the place the answer replaces: a picker standing over
                // the menu that opened it is two menus asking one question.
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
                // Cut at the playhead rather than at the pointer: the playhead is
                // where you have just heard the thing you want to cut at, which
                // is how a cut is actually decided.
                //
                // Every selected take is offered to it, and the server keeps the
                // ones the playhead is actually inside — which is what makes
                // "cut here" mean the same thing across a selection spanning
                // several lanes as it does on one take.
                let at = self.global.transport().borrow().transport.position;

                for snippet_id in &self.selected {
                    self.global.cut_snippet(*snippet_id, at);
                }

                false
            }
            // **The heads are one column, so one handle moves all of them.**
            // Unlike a lane's height, which is that lane's: a run of lanes can
            // only be read across if every name, arm and fader starts at the
            // same place, which is the same reason the takes share one ruler.
            Msg::GrabHead(x) => {
                self.head_sizing = Some((x, self.head_width()));
                false
            }
            Msg::DragHead(x) => {
                let Some((from, width)) = self.head_sizing else {
                    return false;
                };

                // Against where the grab started rather than the last event, so
                // a gesture the browser coalesced does not lose the frames it
                // merged.
                let next = (i64::from(width) + i64::from(x - from)).clamp(
                    i64::from(api::TracksConfig::MIN_HEAD_WIDTH),
                    i64::from(api::TracksConfig::MAX_HEAD_WIDTH),
                ) as u32;

                if self.head_drag == Some(next) {
                    return false;
                }

                // Held here rather than written through, so the column follows
                // the hand and the row is written once on release — the same
                // trade a lane's height makes, and the same reason a fader is
                // coalesced.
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

                // Against where the grab started rather than the last event, so
                // a drag that the browser coalesced does not lose the frames it
                // merged. Floored at something a waveform is still readable in.
                let next = (i64::from(height) + i64::from(y - from))
                    .clamp(i64::from(MIN_LANE_HEIGHT), i64::from(MAX_LANE_HEIGHT))
                    as u32;

                // Applied to the model as it goes, so the lane follows the hand;
                // written down only on release.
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

                // One row per drag rather than one per pointer event. The value
                // is read back out of the model rather than carried, because the
                // model is what the lane has been drawing all along.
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
                    // Toggled, so the modifier both adds and takes away: a
                    // selection built by hand is one a slip can be undone in
                    // without starting again. An extending press never begins a
                    // drag — the hand is picking things out, not moving them.
                    if !self.selected.remove(&snippet) {
                        self.selected.insert(snippet);
                    }

                    return true;
                }

                // Pressing something outside the selection selects just it, and
                // takes the selection with it — the alternative is a drag that
                // silently moves takes off screen because they were still
                // selected from three gestures ago. Pressing something already
                // selected leaves the selection alone, because that press is how
                // a whole selection is picked up.
                if !self.selected.contains(&snippet) {
                    self.selected.clear();
                    self.selected.insert(snippet);
                }

                // Held rather than acted on: whether this is a move is decided
                // by whether the pointer goes anywhere. What is held is where
                // the *pointer* was, so that a drag moves things by how far the
                // hand travelled; see `Drag::from`.
                let grab = self.frames_of(grab);

                // Which lane it came from, taken at the press rather than
                // measured later: the pointer is over the take, so the lane it
                // is in is known exactly, where reading it back off the pointer
                // would be the same answer arrived at less reliably.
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

                // Not cleared yet. A press on the background that turns out to
                // be a sweep replaces the selection anyway, and one that turns
                // out to be a click clears it on release — clearing here would
                // make a sweep begin by discarding what the hand is about to
                // add to with a modifier.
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
                    .find_map(|t| t.snippets.get(&snippet).map(|s| s.offset))
                else {
                    return false;
                };

                // **A press on an edge selects the take, exactly as a press on
                // its middle does.**
                //
                // A take narrow enough is *entirely* edge — the two grab regions
                // are a fixed few pixels each and meet in the middle — so
                // without this there is no way to select a short take at all,
                // and no way to remove one. The resize still only happens if the
                // pointer goes anywhere, so the two gestures do not compete:
                // pressing selects, dragging resizes.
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

                // The selection above is what has to be drawn.
                true
            }
            Msg::SelectTrack(track_id) => {
                // Set rather than toggled. Every control on a head is inside the
                // press, so a toggle would be flipped by the second press of
                // arm or mute — the aim moving because a *different* control was
                // used twice. Letting go of it is a click on the lanes behind
                // the takes, which is where letting go of a selection already
                // is; see `Msg::Released`.
                if self.track == Some(track_id) {
                    return false;
                }

                self.track = Some(track_id);
                true
            }
            Msg::Copy => {
                // Where each take sits *relative to the earliest of them*,
                // worked out now rather than at the paste: what is being copied
                // is the arrangement as it was when the hand pressed copy, and
                // moving one of them afterwards must not silently reshape it.
                let Some(first) = self
                    .selected
                    .iter()
                    .filter_map(|id| self.global.snippet_at(*id))
                    .min()
                else {
                    return false;
                };

                // The same question down the column: which lane each sat in
                // relative to the topmost of them, so that a copy spanning
                // lanes is pasted as the shape it was rather than as a heap in
                // one lane. A copy taken from a single lane — which is what
                // this mostly is — has every offset zero, so a paste puts the
                // lot in whichever lane it is aimed at.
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

                // In the order they sit, so a paste lays them down the way they
                // are read.
                clipboard.sort_by_key(|&(id, from, lane)| (from, lane, id));

                self.clipboard = clipboard;
                false
            }
            Msg::Paste => {
                if self.clipboard.is_empty() {
                    return false;
                }

                let playhead = self.global.transport().borrow().transport.position;

                // Where the paste is aimed: the lane that was last clicked, and
                // the lane each take came from when nothing has been. That is
                // what selecting a lane is *for* — a copy is very often wanted
                // somewhere other than where it was taken, and the alternative
                // is pasting in place and then dragging, which is two gestures
                // for one intention.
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

                // The earliest lands on the playhead and the rest keep their
                // spacing. A take that has gone since it was copied is skipped
                // rather than refusing the paste: what is left is still the
                // arrangement, minus something that is not there any more.
                for &(snippet_id, from, lane) in &self.clipboard {
                    // Anything past the last lane lands in the last lane. Unlike
                    // a drag — which holds a whole selection inside the column so
                    // that the arrangement survives — a paste is putting down
                    // copies, so the honest answer to "there is no lane there" is
                    // the nearest one rather than refusing the paste.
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

                // The hand let go somewhere off the page — over the browser's
                // own furniture, or outside the window — so the release was
                // delivered to the desktop. Finish as if it had let go here.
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
                // **Only a press moves it.** The ghost follows the pointer over
                // the whole window, and letting go somewhere it was merely
                // passing over must not be a seek.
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
                if self.hovering.take().is_none() {
                    return false;
                }

                true
            }
            Msg::SeekEnd => {
                // Where the material stops. Nothing recorded is position zero,
                // which is the same answer Home gives — right, since a tape with
                // nothing on it has one end.
                let end = self
                    .global
                    .tracks()
                    .borrow()
                    .values()
                    .flat_map(|t| t.snippets.values())
                    .map(|s| s.at.saturating_add(s.len))
                    .max()
                    .unwrap_or(0);

                self.global
                    .set_transport(TransportCommand::Seek { position: end });

                false
            }
            Msg::PlayheadTo(position) => {
                self.global
                    .set_transport(TransportCommand::Seek { position });

                // Closed, because the question it was asking has been answered.
                self.menu = None;
                true
            }
            Msg::RulerWidth(width) => {
                // Only when it changes the answer. A window being dragged
                // reports every pixel, and all but a handful of those leave the
                // same number of readings on the ruler.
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

                // The hand let go somewhere off the page; finish the gesture as
                // if it had let go here. Nothing is in progress most of the time
                // — a pointer merely crossing the lanes reports this too — so it
                // is asked against what is actually held rather than dispatched
                // as a release per pointer event.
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
                        // Which lane the pointer is over. Off the ends of the
                        // column it stays where it last was, so a drag that
                        // strays above the first lane or below the last does
                        // not snap the selection back to the lane it started
                        // in — the pointer having left the lanes says nothing
                        // about where the hand is going.
                        let over = self.lane_at(y);

                        let was = *self.drag.get_or_insert(Drag {
                            snippet,
                            from,
                            to: from,
                            from_lane: lane,
                            to_lane: lane,
                            restack: 0,
                        });

                        // **Where it lands is settled before where it stands
                        // in the stack**, and the two are separate passes for a
                        // reason: the column a take can be pushed through is the
                        // takes it is drawn *over*, which is a fact about where
                        // the drag has carried it. Measured against the previous
                        // pointer event's position, a take is aimed into the
                        // stack it was over one frame ago.
                        let mut drag = Drag {
                            to,
                            to_lane: over.unwrap_or(was.to_lane),
                            restack: 0,
                            ..was
                        };

                        self.drag = Some(drag);

                        // **Down the column picks a lane; within one, a row.**
                        // The same axis answering both, in that order — which is
                        // the order it has to be, since a row only means anything
                        // once it is known which lane's stack it is a row of.
                        //
                        // Worked out from where the pointer is rather than
                        // accumulated as it crosses rows, so it is the same
                        // answer wherever the hand arrived from and a drag pulled
                        // back the way it came puts everything back.
                        drag.restack = self.pushed(drag, y);
                        self.drag = Some(drag);

                        // Only on a change, so a drag costs a render per place
                        // aimed at rather than one per pointer event — the rule
                        // `MixView::drag` already follows. Every axis, since a
                        // drag straight down the column moves no frames at all
                        // and would otherwise redraw nothing.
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
                        // How far the hand has gone, measured from the grab —
                        // never accumulated, so a coalesced move loses nothing.
                        //
                        // **Snapped at the edge being dragged**, which is the
                        // whole of what snapping means for a resize: a move
                        // aims a whole take and lands whichever of its two ends
                        // is nearer, where a resize aims one end and the other
                        // is not going anywhere. Without it a take could be
                        // butted up against the playhead by dragging it there
                        // and not by pulling its edge there, which is the same
                        // gesture aimed two ways.
                        let edge = if right {
                            was_at.saturating_add(was_len)
                        } else {
                            was_at
                        };

                        let want = edge.saturating_add_signed(to as i64 - grab as i64);
                        let landed = self.snap_point(want, Landing::Take).unwrap_or(want);
                        let delta = landed as i64 - edge as i64;

                        let (at, offset, len) = resized(right, delta, was_at, was_offset, was_len);

                        // Applied straight to the model rather than through a
                        // ghost, because a resize has no ghost to draw: what the
                        // edge is being dragged to *is* where the take now ends,
                        // and the bounds are the same ones the drop will use.
                        //
                        // **Locally only.** The wire hears once, when the edge
                        // is let go; see `Global::resize_snippet`.
                        self.global.resize_snippet(snippet, at, offset, len, false);
                        true
                    }
                    Some(Gesture::Pan { from, start }) => {
                        // The point taken hold of stays under the pointer, so
                        // the view slides *against* the hand: drag left and the
                        // material comes with you. Measured from the grab rather
                        // than from the last event, so a coalesced move does not
                        // lose the pixels it merged.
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
            Msg::Released => {
                let pressed = self.pressed.take();
                let band = self.band.take();

                // **The one request a resize makes.** The take has been
                // following the pointer in the local model all along, so what
                // is sent is simply where it ended up — one edit on the wire,
                // and one step in the edit history, for one gesture.
                if let Some(Gesture::Edge { snippet, .. }) = pressed {
                    if let Some((at, offset, len)) = self.stretch(snippet) {
                        self.global.resize_snippet(snippet, at, offset, len, true);
                    }

                    // The summary was held through the drag rather than asked
                    // for on every frame of it; this is where it is put right.
                    // `pressed` has already been taken, so the guard that held
                    // it is no longer in force.
                    self.want_peaks(ctx);
                    return true;
                }

                // A press on the background that never moved is a click, and a
                // click on nothing clears the selection — the takes and the
                // lane a paste is aimed at alike, since both are the same
                // "never mind" and there is nowhere else to say it.
                if band.is_none() && matches!(pressed, Some(Gesture::Sweep { .. })) {
                    let had = !self.selected.is_empty() || self.track.is_some();
                    self.selected.clear();
                    self.track = None;

                    if had {
                        return true;
                    }
                }

                let Some(drag) = self.drag.take() else {
                    return band.is_some();
                };

                // One delta applied to every selected take, rather than every
                // take landing where the pointer is: what a multiple drag moves
                // is the *arrangement*, so two takes a bar apart have to still
                // be a bar apart when they land.
                //
                // Held at the start by the earliest take in the selection, and
                // snapped: both are the same one delta being told what it may be
                // rather than each take deciding for itself. See
                // `Tracks::held` and `Tracks::aimed`.
                let delta = self.snapped(drag);

                // The other axis, worked out the same way; see
                // `Tracks::lane_delta` for why it is clamped once rather than
                // per take.
                let lanes = self.lane_delta(drag);

                // **The push through the stack, which is the whole of a drag
                // straight up or down.** Sent first, so the take is still where
                // this was worked out against — `reorder_snippet` counts places
                // in the lane it is *in*, and a move that has already carried it
                // somewhere else is a place counted in the wrong column.
                if drag.restack != 0 {
                    self.global.reorder_snippet(drag.snippet, drag.restack);
                }

                if delta == 0 && lanes == 0 {
                    return true;
                }

                // **Worked out in full before anything is written**, because a
                // move edits the model this reads: the first take to cross
                // lanes changes which lane the second one is found in, so a
                // destination resolved inside the loop is resolved against a
                // column the previous iteration has already moved.
                let moves = {
                    let tracks = self.global.tracks().borrow();
                    let column = tracks.values().map(|t| t.id).collect::<Vec<_>>();
                    let mut moves = Vec::new();

                    for (lane, track) in tracks.values().enumerate() {
                        // Where this lane's takes land. `lane_delta` has already
                        // held the selection inside the ends, so this cannot
                        // fall off one.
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
            Msg::Peaks(snippet_id, tail) => {
                self.asking.remove(&snippet_id);

                // `make_mut` is what publishes the change: a summary that grows
                // moves to a new address, which is precisely what `Waveform`
                // compares. The copy costs a memcpy of a few tens of kilobytes
                // four times a second on the one take being recorded, against
                // rebuilding a thousand polygons sixty times a second on every
                // take on screen.
                let peaks = Rc::make_mut(self.peaks.entry(snippet_id).or_default());

                // **A reply that does not carry straight on replaces what is
                // held**, rather than being glued to the end of a summary of
                // something else: a take can be re-cut, and a lane zoomed or
                // scrolled, while a request is in flight, and the answer to the
                // old question is still an answer about the same recording. What
                // it cannot be is a continuation, and `absorb` says which of the
                // two it was.
                //
                // Placed by `origin` either way, so even a stale window is drawn
                // exactly against the audio it summarises; see `Waveform::from`.
                peaks.absorb(
                    tail.first,
                    tail.bucket,
                    tail.channels,
                    tail.origin,
                    &tail.min,
                    &tail.max,
                );

                // **An answer is where the next question comes from.** A reply
                // only ever carries the piece that was asked for, and by the time
                // it lands the take may want more than that — it was resized
                // while this was in flight, and `want_peaks` declined to ask
                // again because this was still out. Waiting for the next model
                // change to notice means waiting for something unrelated to
                // happen, which in practice meant dragging the take: an edge
                // pulled in and then back out left the waveform stopping short at
                // the old edge until it was moved or the page reloaded.
                //
                // Unconditional, and it terminates for the reason `want_peaks`
                // does at all: an ask that has not changed is not made again, so
                // this asks at most once more and only when something moved
                // while the reply was in flight.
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

        // One gesture, owned here: down begins it, move decides what it is, and
        // up commits it. Pointer capture so the last two go on arriving when the
        // hand leaves the window, which every drag does at some point — without
        // it a sweep that ran off the edge would simply stop, leaving the band
        // drawn and nothing selected.
        let ruler = self.ruler.clone();
        let lanes_ref = self.lanes.clone();

        let onpointerdown = {
            let ruler = ruler.clone();
            let lanes_ref = lanes_ref.clone();

            link.batch_callback(move |e: PointerEvent| {
                // **A press on a control is not a gesture across the lanes.**
                //
                // Everything in this window is inside the lanes, and a press on
                // them takes pointer capture to run a rubber band — after which
                // the click that follows is delivered to the lanes rather than
                // to whatever was pressed. So a control anywhere in here could
                // be aimed at, held down, and never heard from; it happened to
                // the ruler, to every button on a lane head, and to the button
                // that adds a lane, each of which had to remember to stop its
                // own press.
                //
                // Asked once, here, so the next control added does not have to
                // know. Controls stop their own presses as well where they have
                // another reason to — a lane head must not begin a rubber band
                // either — but nothing depends on their remembering to.
                if let Some(target) = e.target_dyn_into::<web_sys::Element>()
                    && target
                        .closest("button, input, select, textarea, rotary, [contenteditable]")
                        .ok()
                        .flatten()
                        .is_some()
                {
                    return None;
                }

                // The middle button pans. Taken before anything else looks at
                // the press, and `prevent_default` because the alternative is
                // the browser's own middle-drag autoscroll — which is a second
                // thing dragging the same view in the same gesture.
                let pan = e.button() == 1;

                if pan {
                    e.prevent_default();
                }

                // **Captured on the lanes, never on what was pressed.** The
                // element under the pointer does not survive the gesture: a
                // take being dragged across lanes is drawn in the lane it would
                // land in, so it is torn out of one subtree and built in
                // another, and a capture held by it goes with it. The lanes are
                // there for the whole drag by construction.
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
                // Whether anything is still held down. See `Msg::Moved`.
                held: e.buttons() != 0,
                // Whether landing is suspended; see `Tracks::shifted`.
                shifted: e.shift_key(),
            })
        });

        let onpointerup = link.callback(|_: PointerEvent| Msg::Released);

        // Delete removes the selection, which is what makes selecting several
        // takes worth doing: the button in the bar is one press per gesture
        // either way, and the key is what a hand reaches for after picking
        // things out. Escape drops the selection, the way it leaves every other
        // mode here.
        //
        // On the lanes rather than on the document, and `tabindex` so they can
        // hold focus: a key handler on the window would delete a take while the
        // hand was in another window entirely.
        //
        // **That is not enough on its own, and it never could be.** Every lane
        // head is *inside* the lanes, so a press in the field a lane's name is
        // typed into bubbles to here — which took backspace and delete off the
        // hand that was typing and spent them on the selected take instead. A
        // name could be added to and never shortened. Narrowing the listener to
        // this window cannot narrow it to outside the fields within it, so it is
        // asked the same question every unaimed shortcut here is asked; see
        // [`is_typing`].
        let onkeydown = link.batch_callback(|e: KeyboardEvent| {
            if is_typing(e.target()) {
                return None;
            }

            match e.key().as_str() {
                "Delete" | "Backspace" => {
                    // Stopped, or the browser treats Backspace as "go back" on the
                    // page that is the whole application.
                    e.prevent_default();
                    Some(Msg::RemoveSnippet)
                }
                // Which of two overlapping takes is heard, from the keyboard. Up is
                // forward, because forward is up in the stack and up on screen: the
                // take drawn at the top of a lane is the one that plays.
                //
                // Stopped, or the column scrolls under the very takes being
                // restacked.
                // **Home and End are the ends of the tape**, which is what they mean
                // in every other timeline there is: the start of the transport, and
                // the far edge of the last take on it. End is asked of the takes
                // rather than of the view, because what a hand wants after a pass is
                // where the material stops, not where the window happens to be
                // scrolled to — those are only the same thing by accident.
                //
                // Stopped, or the lanes scroll to their own ends instead.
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
                // The platform's own copy and paste, because this is the platform's
                // own gesture. What is different here is only that the audio is
                // never copied — which is a fact about the model rather than about
                // the keystroke, and is exactly why a copy is free.
                // Undo and redo are **not** here. What they undo is a take, but the
                // mistake they exist for is a press aimed at the wrong thing — which
                // very often means the wrong window is in front. They answer from
                // anywhere, on the always-mounted transport; see
                // `components::transport`.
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
                // **One picker for the window**, hidden, and aimed by whichever
                // lane asked. A picker is a browser dialog and only one can be
                // open, so an input per lane would be a hundred elements to
                // serve a gesture that happens once at a time. It is inside the
                // window rather than at the root because it is this window's
                // gesture; nothing else in the application imports anything.
                <input
                    ref={self.import_input.clone()}
                    type="file"
                    class="offscreen"
                    accept="audio/wav,audio/x-wav,.wav"
                    data-test="import-file"
                    onchange={link.callback(|_: Event| Msg::Imported)}
                />

                // **Drawn here rather than beside the buttons that arm them.** A
                // lane's bin is inside a menu, and a prompt rendered within it
                // would go the moment that menu did; the anchors are still the
                // buttons, so each question stands against the thing that asked
                // it.
                {self.prompts(ctx)}
                {self.transport(ctx)}
                // A press on the background clears the selection, which is the
                // only way to reach "nothing selected" once something is: the
                // edit buttons act on a take, and leaving one armed after you
                // have stopped looking at it is how the wrong take gets cut.
                <section
                    ref={self.lanes.clone()}
                    class="tracks-lanes"
                    style={format!("--head-width: {}px", self.head_width())}
                    tabindex="0"
                    {onpointerdown}
                    {onpointermove}
                    {onpointerup}
                    onpointercancel={link.callback(|_: PointerEvent| Msg::Released)}
                    {onkeydown}
                >
                    {self.ruler(ctx)}
                    {lanes}
                    // **Where the next lane will be**, drawn as the space it
                    // would take rather than as a button somewhere else.
                    //
                    // It stands at the foot of the column of heads, in the
                    // column of heads, because that is the answer to "and then
                    // what" — a button up in the bar says a lane will appear
                    // and leaves you to find out where. A ghost rather than a
                    // solid control since it is not a lane yet, and it is its
                    // own grid row so nothing about the lanes above it moves.
                    <button
                        ref={self.anchor.clone()}
                        type="button"
                        class="tracks-add"
                        data-test="add-track"
                        title={self.l10n.text("tracks-add")}
                        // **The press stops here.** It is inside the lanes, and
                        // a press on those takes pointer capture to run a rubber
                        // band — after which the click that follows is delivered
                        // to the lanes rather than to whatever was pressed, so
                        // this button was aimed at, held down, and never heard
                        // from. The same reason the ruler and every lane head
                        // stop theirs.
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
    ///
    /// One of these in the ruler and one in every lane's timeline, rather than a
    /// single element laid over the whole column. A lane is a grid row and the
    /// column scrolls, so a single overlay would have to be positioned against
    /// the grid's second track and re-measured on every scroll and every resize;
    /// a mark inside each timeline is simply at a percentage of the box it is
    /// already in, and lines up because every timeline is the same box.
    ///
    /// The seam between two of them falls exactly on the border between the
    /// lanes, so what is read is one line down the window — which is the point:
    /// the playhead is the one thing here read *across* the rows.
    fn playhead_mark(&self) -> Html {
        let at = (self.playhead() - self.start) / self.span * 100.0;

        // Off the view entirely: not drawn, rather than drawn against whichever
        // edge it is past. A mark pinned to the left of every lane says the
        // playhead is here, and it is not.
        if !(0.0..=100.0).contains(&at) {
            return Html::default();
        }

        html! {
            <span class="tracks-playhead" style={format!("left: {at:.4}%")} />
        }
    }

    /// Where a drag would put the playhead.
    ///
    /// **A ghost, and the real playhead is left where playback is.** Dragging
    /// the head itself says *this is where you are*, which is the one thing it
    /// is not: it is where you are asking to go, and nothing has gone there yet.
    /// The two are only the same once it is let go.
    ///
    /// It carries its own reading rather than borrowing the transport's, for the
    /// same reason: the clock over the transport says where the tape is, and a
    /// clock that ran ahead to wherever a hand was hovering would be the same
    /// lie one line further away from the mark.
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
    ///
    /// `None` where there is no grid in force, or where following it would put
    /// the readings somewhere useless — a grid so fine that a whole screen of it
    /// is a solid row of numbers, or so coarse that none of it is on screen.
    /// Then the ruler falls back to dividing the view evenly, which is what it
    /// has always done.
    ///
    /// Where the grid is finer than there is room for, the step is a *multiple*
    /// of it: every reading still lands on a line, there are simply fewer of
    /// them than there are lines.
    fn ruler_grid(&self, count: usize) -> Option<f64> {
        let config = self.global.tracks_config();

        if !config.has_grid() {
            return None;
        }

        let grid = config.grid();

        // Guarded against a grid of nothing rather than trusted: the step below
        // divides by it, and a zero or a NaN would put every reading in the same
        // place or in none.
        if !grid.is_finite() || grid <= 0.0 || self.span <= 0.0 {
            return None;
        }

        // How many lines a reading has to span for them all to fit.
        let per = (self.span / grid / count as f64).ceil().max(1.0);
        let step = grid * per;

        // A step wider than the view puts no reading on screen at all, which is
        // a ruler with nothing on it.
        (step <= self.span).then_some(step)
    }

    /// The graph's sample rate, or a fallback.
    ///
    /// Everything on this window is measured in frames, and the only thing that
    /// turns frames into seconds is the rate. Zero until the graph has started,
    /// where a fallback keeps the ruler drawn rather than collapsing it — the
    /// numbers on it are then wrong, and there is nothing recorded for them to
    /// be wrong about.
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
    ///
    /// Deliberately **not** clamped. A take that begins before the view or ends
    /// after it is drawn running off the edge, which is what `overflow: hidden`
    /// on the timeline is for; clamped, a take an hour long and a take a second
    /// long both became a bar the width of the window, and a take entirely off
    /// screen was pinned to whichever edge it was past — a sliver of something
    /// that is not there.
    fn percent_of(&self, frames: u64) -> f64 {
        let seconds = frames as f64 / self.rate();
        (seconds - self.start) / self.span * 100.0
    }

    /// How far a drag has actually moved, once it has been allowed to land on
    /// something.
    ///
    /// **One delta for the whole selection, worked out from the take that was
    /// grabbed.** What a multiple drag moves is the arrangement, so the takes
    /// have to keep their spacing — which means exactly one of them can land on
    /// anything, and it is the one under the hand.
    ///
    /// Two things are worth landing on, in this order:
    ///
    /// 1. **The playhead**, when the drag brings either edge of the take near
    ///    it. It wins over the grid because it is the one placement on a
    ///    timeline that is never arbitrary — it is where you have just been
    ///    listening — and a grid that overrode it would be the grid getting in
    ///    the way of the reason to snap at all.
    /// 2. **The grid**, which the *start* rounds to. The start rather than the
    ///    nearer edge, because a take rounded by its end has a start nowhere in
    ///    particular, and it is starts that two takes are lined up by.
    ///
    /// Near enough is a fraction of what is on screen rather than a number of
    /// frames, so that a snap feels the same distance at every zoom: it is a
    /// gesture aimed with a pointer, and the pointer is working in pixels.
    fn snapped(&self, drag: Drag) -> i64 {
        self.held(self.aimed(drag))
    }

    /// **How far the selection may travel, which is as far as its earliest take
    /// may.**
    ///
    /// The transport has no negative time, so something has to give when a
    /// selection is dragged past the start — and it must be the *delta*, once,
    /// rather than each take saturating at zero on its own. Saturating per take
    /// let the rest go on sliding after the leftmost had stopped, which closes
    /// the gaps between them: the arrangement being destroyed by the gesture
    /// that is meant to move it. Two takes a bar apart have to still be a bar
    /// apart when they land, in both axes; see `Tracks::lane_delta`, which is
    /// this rule on the other one.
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

        // **Whichever edge is closer.** A take is dropped *against* something
        // from either side: butting the end of one up to where the next begins
        // is the same gesture as starting one there, and a drag that only ever
        // landed by its head could not do it.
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
    ///
    /// **One switch, and everything worth landing on.** The playhead, the edges
    /// of other takes, and the grid where there is one: a timeline with nothing
    /// to land on is one where two takes meant to start together never quite do,
    /// and a timeline that only lands on a grid is one you cannot put a take
    /// exactly where you are listening or exactly where the last one ended.
    ///
    /// The grid is the fallback rather than a candidate, because it is
    /// *everywhere*: offered alongside the others it would always be within
    /// half a division and would win most of the time, which is the grid getting
    /// in the way of the two placements that are never arbitrary.
    fn snap_point(&self, frame: u64, landing: Landing) -> Option<u64> {
        let config = self.global.tracks_config();

        // Held down, nothing sticks — for this event and no longer; see
        // `Tracks::shifted`.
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

        // The playhead, unless it is the playhead being placed: a thing snapping
        // to itself says nothing.
        if matches!(landing, Landing::Take) {
            offer(self.global.transport().borrow().transport.position);
        }

        // Every other take's edges. **Not the ones being moved**, which for a
        // multiple drag is all of them: a selection snapping to its own members
        // would hold it wherever it started.
        {
            let tracks = self.global.tracks().borrow();

            for snippet in tracks.values().flat_map(|t| t.snippets.values()) {
                if self.selected.contains(&snippet.id) {
                    continue;
                }

                offer(snippet.at);
                offer(snippet.at.saturating_add(snippet.len));
            }
        }

        if best.is_some() {
            return best;
        }

        // The grid, which is everywhere there is one.
        let grid = config.has_grid().then(|| config.grid() * self.rate())?;

        (grid >= 1.0).then(|| ((frame as f64 / grid).round() * grid).max(0.0) as u64)
    }

    /// Note where a drag on the playhead has reached.
    ///
    ///
    /// **The playhead lands on things too**, on everything a take does except
    /// itself — the edges of takes, and the grid. Putting the playhead exactly
    /// at the start of a take is one of the two or three things anybody does
    /// with it.
    fn hover_playhead(&mut self, at: f64) -> bool {
        let frame = self.frames_of(at);
        let position = Some(self.snap_point(frame, Landing::Playhead).unwrap_or(frame));

        // Only on a change, so a pointer crossing the window costs a render per
        // place it could land on rather than one per event — which with a grid
        // in force is a great many fewer.
        if self.hovering == position {
            return false;
        }

        self.hovering = position;
        true
    }

    /// Move the view so that `focus` seconds sits `at` across it.
    ///
    /// What makes a zoom land somewhere rather than snapping back to the start:
    /// the point being looked at keeps the place on screen it already had, so
    /// the material either side of it grows or shrinks around it.
    ///
    /// Clamped at zero because the transport has no negative time. That is a
    /// real clamp and not a formality — zooming out around a focus near the
    /// start would otherwise scroll the view to before the beginning, and the
    /// beginning is where every take is when you have just recorded one.
    fn focus_view(&mut self, focus: f64, at: f64) {
        self.start = (focus - at.clamp(0.0, 1.0) * self.span).max(0.0);
    }

    /// The transport bar: what the playhead is doing, and the zoom.
    ///
    /// The four transport buttons and the reading are [`TransportBar`], which is
    /// also what the toolbar draws — one component rather than two copies,
    /// because a record circle, which of `playing`/`recording` lights which
    /// button, and the reading's format are each one fact. What is left here is
    /// what belongs to *this window*: what to do with the selected take, how to
    /// make a lane, and the zoom.
    fn transport(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        // Only while something is selected. A button that does nothing still
        // asks to be read, and the rule on a strip — a control it cannot use is
        // removed rather than drawn inert — is the same rule here.
        let edits = (!self.selected.is_empty()).then(|| {
            let cut = Block::new("cut", "cut", self.l10n.text("tracks-cut"))
                .icon("scissors")
                .onclick(link.callback(|_: MouseEvent| Msg::Cut));

            let remove = Block::new("remove", "remove-snippet", self.l10n.text("tracks-remove"))
                .icon("trash")
                .active(self.removing_takes)
                .anchor(self.remove_takes_anchor.clone())
                .onclick(link.callback(|_: MouseEvent| Msg::ArmRemoveTakes(true)));

            // **Which of two overlapping takes is heard is not here.** It is a
            // question about one take's place among the ones it is drawn over,
            // which is answered by dragging it there — and, for the same reason
            // every other thing that can be said to one take is, from its own
            // menu. On the bar it was two buttons that did nothing on most lanes,
            // because most lanes hold nothing to be on top of.
            html! { {row([cut, remove])} }
        });

        // **Both ways of saving, side by side.** One writes the lanes as they
        // would be heard and the other writes the takes that were picked out —
        // the same act at two scopes, and a hand looking for either is looking
        // in the same place. Apart, the one that acts on a selection sat among
        // the cut and the bin and read as an edit.
        //
        // The takes button only appears while something is picked, which is the
        // rule every control here follows: one that cannot act is removed rather
        // than drawn inert.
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

        // What a drag lands on, and how far apart the lines are — one button
        // opening one menu, rather than two runs of stops laid out across the
        // bar. They were nine buttons permanently on show for a setting that is
        // changed a handful of times a session, next to a transport that is
        // pressed constantly; and the two runs are one question asked in two
        // halves — whether to land on anything, and on what — so the menu is
        // where they belong together.
        let config = self.global.tracks_config();

        // **Whether things stick**, which is what a hand wants to know mid-drag
        // — not which of three modes it is in. Everything worth landing on is
        // behind this one switch; see `Tracks::snap_point`.
        let snap = Block::new("snap", "snap", self.l10n.text("tracks-snap"))
            .icon("cursor-arrow-rays")
            .pressed(config.snap)
            .onclick(link.callback(|_: MouseEvent| Msg::ToggleSnap));

        // How far apart the lines are, which is a setting about the *ruler*
        // rather than about a gesture. Lit while there are any.
        let grid = Block::new("snap", "grid", self.l10n.text("tracks-grid"))
            .icon("view-columns")
            .pressed(config.has_grid())
            .anchor(self.snap_anchor.clone())
            .onclick(link.callback(|_: MouseEvent| Msg::SnapMenu(true)));

        // The other way to make a lane. Arming a channel on the mixer is the
        // first, and is what most tracks come from; this is for the one that has
        // to exist before anything is armed — a second take of a channel that
        // already has one, kept beside it rather than over it.
        //
        // A `.btn.btn-primary` rather than a `Block`: a block is a control *on*
        // something — a strip, a lane — sized to stand in a row of them, and
        // this is the one action in the window that makes something new. It says
        // so in words as well as a glyph, which is the other half of being the
        // primary action: a bare `+` among a row of transport glyphs is one more
        // symbol to work out.
        // How much is on screen, as a reading rather than a row of places you
        // are allowed to stand. The zoom is continuous — the wheel moves it by a
        // proportion per notch — so there are no stops to draw, and what is
        // worth saying is simply where it has got to.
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
                {row([snap, grid])}
                {self.snap_menu(ctx)}
                <section class="tracks-zoom">{zoom}</section>
                {self.zoom_menu(ctx)}
                {self.picker(ctx)}
                {self.point_picker(ctx)}
            </section>
        }
    }

    /// The strips a lane can be made on, or repointed to.
    ///
    /// One menu for both, because they are the same question. Every strip that
    /// carries a signal is offered — both sides of the graph and every bus —
    /// which is exactly what [`TrackTarget`] names and is why it names it.
    ///
    /// Repointing also picks the *point*, which adding does not: a new lane
    /// takes livemix's own default and can be moved afterwards, and a menu that
    /// asked both questions before it would make one would be asking the second
    /// about a thing that does not exist yet.
    /// The two anchors a lane owns: the line naming its strip, and the button
    /// naming its tap point.
    ///
    /// Made on first ask and kept, so a ref is attached to its element on every
    /// render rather than only while a menu is open; see [`Tracks::anchors`].
    fn lane_anchors(&self, track_id: TrackId) -> (NodeRef, NodeRef) {
        self.anchors
            .borrow_mut()
            .entry(track_id)
            .or_insert_with(|| (NodeRef::default(), NodeRef::default()))
            .clone()
    }

    /// Where a lane's source picker places itself.
    ///
    /// The button it normally hangs from is not drawn on a lane too short for
    /// it, and a menu measured against an anchor that was never attached comes
    /// up in the corner of the screen. The head is always there, so it is what
    /// the answer falls back to — which is also where the press came from in
    /// that case, since on such a lane the only way to ask is the head's own
    /// menu.
    fn lane_source_anchor(&self, track_id: TrackId) -> NodeRef {
        let (source, head) = self.lane_anchors(track_id);

        if source.get().is_some() { source } else { head }
    }

    /// How tall a lane is drawn.
    ///
    /// Stored zero means nobody has resized it, which takes the window's own
    /// height — a stored zero and an absent row are the same fact, and resolving
    /// it here is what lets everything else treat a height as a number.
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
    ///
    /// **A musical grid is read musically.** With a tempo in force the lines are
    /// bars and beats, and a ruler that answered in seconds beside them would be
    /// the one thing on screen that had not been told: what a hand is placing
    /// against is bar five beat three, and having to convert that from `0:09.230`
    /// is the conversion the tempo was set to avoid.
    ///
    /// Everywhere else — the transport's own clock, a take's detail line — stays
    /// in clock time, because those say how long something *is* rather than
    /// where it falls.
    fn reading(&self, seconds: f64) -> String {
        match self.global.tracks_config().tempo {
            Some(tempo) => tempo.label(seconds),
            None => timecode(seconds),
        }
    }

    /// Whether anything selected has somewhere to go in the stack.
    ///
    /// **A lane holding one take is a lane where this does nothing**, and that
    /// is most lanes — so the answer is worth asking rather than leaving the
    /// buttons live and letting a press find out. True if *any* of the selection
    /// can move, because the press acts on all of it and one take that can go is
    /// a press that does something.
    fn can_restack(&self, delta: i32) -> bool {
        let tracks = self.global.tracks().borrow();

        tracks.values().any(|track| {
            // Where each take stands in this lane's run, in the order the audio
            // side walks them. A take can go up while something is above it and
            // down while something is below.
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
            .map(|s| (s.at, s.offset, s.len))
    }

    /// How wide a lane's head is, drag included.
    fn head_width(&self) -> u32 {
        self.head_drag
            .unwrap_or_else(|| self.global.tracks_config().head_width())
    }

    /// Write the tracks settings back.
    ///
    /// One place, because several controls edit one envelope: each has to build
    /// on what is currently stored or it would put the others back.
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
    ///
    /// A grid you land on and cannot see is one you have to discover by feel, so
    /// the lines are exactly where a take will go. Drawn in each lane's timeline
    /// rather than as one overlay, for the reason the playhead is: a lane is a
    /// grid row, and a single overlay would have to be measured against the
    /// column on every scroll.
    ///
    /// Nothing is drawn when the lines would be closer together than they are
    /// wide — an hour on screen at a tenth of a second is thirty-six thousand of
    /// them, which is a solid wash rather than a grid, and thirty-six thousand
    /// elements to build it out of. The grid still *works* there: what is landed
    /// on is arithmetic, and only the drawing has a limit.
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

        // From the first line at or after the left edge, so the marks stay put
        // as the view is panned rather than being counted from it.
        let first = (self.start / grid).ceil();
        let lines = (count.ceil() as usize) + 1;

        // **Where the bars are**, on a grid that has any. A grid of even seconds
        // has none: every line is the same kind of line, and marking one out
        // would be inventing a downbeat nobody played. A musical grid's most
        // important line is the one at the top of each bar, and a player should
        // not have to count beats to find it.
        //
        // Counted from zero rather than from the left edge, so the first beat of
        // a bar is the first beat of *that* bar however the view is scrolled.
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
    ///
    /// Over the lanes rather than inside one, because that is what it crosses.
    /// It takes no pointer events, or it would be the thing under the pointer
    /// for the whole of the gesture that is drawing it.
    fn band_mark(&self) -> Html {
        let Some(band) = self.band else {
            return Html::default();
        };

        let (from_at, to_at, from_y, to_y) = band.bounds();

        // **Both axes in pixels down and across the lanes, because that is the
        // box this is placed in.**
        //
        // The horizontal half was a percentage of the *timeline*, which is what
        // every other placement here is — a take, a grid line, the playhead are
        // all inside a lane's own timeline and a percentage is exactly right for
        // them. This is not: it is laid over the whole grid, heads and all, so
        // the same percentage was measured from the left edge of the heads and
        // the band sat a head's width to the left of the pointer, closing on it
        // only at the far right — and travelled across the whole grid while the
        // pointer travelled only the timeline, so it moved faster than the hand.
        //
        // So the timeline is measured and the band placed against it: the ruler
        // is where it starts and how wide it is, which is the same element every
        // reading across this window is already taken from.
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
    ///
    /// A take is in when it *overlaps* the band rather than when it is contained
    /// by it, which is the rule a timeline wants: a sweep across the middle of a
    /// passage is aimed at the takes it crosses, and requiring containment would
    /// mean a take longer than the sweep — which is most of them — never being
    /// caught by one.
    ///
    /// Vertically it is the lane's own band down the column, so a sweep that
    /// clips the top of a lane takes it. What is being pointed at there is the
    /// lane, and a lane is either crossed or it is not.
    /// Which lane a take sits in, counted down the column.
    fn lane_of(&self, snippet_id: SnippetId) -> Option<usize> {
        self.global
            .tracks()
            .borrow()
            .values()
            .position(|t| t.snippets.contains_key(&snippet_id))
    }

    /// Which lane a pointer is over, or `None` past either end of the column.
    ///
    /// The same measurement [`Tracks::swept`] makes and for the same reason: the
    /// ruler's height is the stylesheet's and has to be read off the page, while
    /// every lane's own height is this component's and is known exactly. `None`
    /// rather than the nearest lane, so that the caller decides what leaving the
    /// column means — a drag holds its last answer, which is not the same as
    /// clamping to the first or last lane.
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
    ///
    /// **Clamped once, for the selection as a whole**, which is the one place
    /// this differs from the horizontal delta beside it. Time saturates per take
    /// at zero, because zero is a floor a selection can pile up against and
    /// nothing is lost by it. The lanes are a short list with two ends, and a
    /// selection clamped take by take would silently gather onto the last lane
    /// — two takes that were in different lanes ending up in one, which is the
    /// arrangement being destroyed by the gesture that was moving it.
    fn lane_delta(&self, drag: Drag) -> isize {
        let delta = drag.to_lane as isize - drag.from_lane as isize;

        if delta == 0 {
            return 0;
        }

        let tracks = self.global.tracks().borrow();
        let lanes = tracks.values().count();

        // Where the selection currently reaches, so the delta can be pulled back
        // to whichever end it would have run past.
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
    ///
    /// **The one place the surface works out what a drag is doing**, read by the
    /// lane that draws it and by the pointer that is steering it. Two answers to
    /// that, arrived at separately, is a preview of an edit other than the one the
    /// drop would make — which is the whole failure this window exists to avoid.
    ///
    /// The drag reaches it three ways: a take carried into another lane is here
    /// rather than where the model still has it, a take carried along the
    /// transport is packed at where it would land rather than where it sits, and a
    /// take pushed through the stack is renumbered exactly as
    /// [`Global::reorder_snippet`] would renumber it.
    fn arranged<'a>(
        &self,
        tracks: &'a ById<TrackId, Track>,
        track: &'a Track,
        lane: usize,
    ) -> (Vec<(Placed<'a>, usize)>, usize) {
        let drag = self.drag;

        // Only while a drag is actually crossing, because the walk that answers
        // it reads every lane rather than this one.
        let crossing = drag.map(|d| self.lane_delta(d)).unwrap_or(0);
        let moved = drag.map(|d| self.snapped(d)).unwrap_or(0);

        let mut here = Vec::new();

        let mut push = |index: usize, snippet: &'a Snippet| {
            // A take still being written never travels — where it started is
            // where the frames reaching the disk belong — so it stays in its lane
            // whatever the selection does, and stays where it is on the transport.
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

        // The push through the stack, applied to the ords this packing is about
        // to sort by. Done here rather than by moving rows about afterwards
        // because it is the *edit* — what the drop sends is this same number, so
        // what is drawn cannot be a different arrangement from what lands.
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

    /// How far a drag is pushing its take through the stack of the lane it is
    /// over, in the places [`api::ReorderSnippetRequest`] counts.
    ///
    /// **Which takes it can be pushed past is decided by the takes it covers**,
    /// and by nothing else. Two takes that do not overlap share a row whatever
    /// their order, so a push measured against the lane's whole run would spend
    /// itself moving the take past things it is not drawn near — the same press
    /// doing nothing visible twice and then jumping two places on the third. The
    /// takes it is drawn over are exactly the ones it cannot share a row with,
    /// which is exactly the column a hand is aiming within.
    ///
    /// Answered against the *undragged* run, so it is a function of where the
    /// pointer is rather than of how it got there: the same place always gives
    /// the same answer, and pulling back the way you came undoes it.
    fn pushed(&self, drag: Drag, y: f64) -> i32 {
        // Across lanes the vertical axis is already saying which lane, and with
        // several takes picked up a place in one lane's stack is not something
        // the gesture can be aiming at; see [`Drag::restack`].
        if drag.to_lane != drag.from_lane || self.selected.len() > 1 {
            return 0;
        }

        let tracks = self.global.tracks().borrow();

        let Some(track) = tracks.values().nth(drag.to_lane) else {
            return 0;
        };

        // Where the lane the pointer is over begins, measured the way every
        // other reading down this column is; see [`Tracks::lane_at`].
        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        for other in tracks.values().take(drag.to_lane) {
            top += f64::from(self.lane_height(other.id));
        }

        let height = f64::from(self.lane_height(track.id));

        // The run as it stands, lowest first — which is what a place in it is
        // counted along, and the reverse of the order the rows are drawn in.
        let mut run = track.snippets.values().map(placed_at).collect::<Vec<_>>();
        run.sort_by_key(|p| (p.ord, p.at, p.snippet.id));

        let Some(from) = run.iter().position(|p| p.snippet.id == drag.snippet) else {
            return 0;
        };

        // Where it would land, so the column it is aiming into is the one it
        // would actually be drawn in rather than the one it came from.
        let span = Placed {
            at: run[from].at.saturating_add_signed(self.snapped(drag)),
            ..run[from]
        }
        .span();

        // The takes it covers there, lowest in the run first. Its own place among
        // them is how many of them are above it.
        let column = run
            .iter()
            .enumerate()
            .filter(|(index, p)| *index != from && p.overlaps(span))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();

        // Which row of the lane's stack the pointer is in, and so how many of
        // that column the hand is asking to have above this take. Clamped to the
        // column rather than to the lane's rows: the rows a take shares with
        // nothing are not places this take can be put.
        let (_, stacked) = self.arranged(&tracks, track, drag.to_lane);
        let row = ((y - top) / height * stacked as f64).floor().max(0.0) as usize;

        pushed_to(&column, from, row.min(column.len()))
    }

    fn swept(&self, band: Band) -> HashSet<SnippetId> {
        let (from_at, to_at, from_y, to_y) = band.bounds();

        let tracks = self.global.tracks().borrow();
        let mut swept = HashSet::new();

        // Where the lanes start, which is under the ruler. Measured, because it
        // is the one part of this column whose height is the stylesheet's; every
        // lane's own height is this component's and is known exactly.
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

            // **A take is picked by where it is drawn, not by which lane it is
            // on.** Takes that overlap in time are stacked into rows, and a band
            // drawn over one row of a lane is aimed at the takes in that row —
            // sweeping the lane whole took every take under the band's *time*
            // whether or not the hand had gone anywhere near it, which on a lane
            // holding several passes of the same bar is every one of them.
            //
            // Against the same packing the lane draws from; see `stack`. Nothing
            // is being dragged while a band is being drawn, so the takes are
            // where the model has them.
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
    ///
    /// The ruler and every lane's timeline take this, and the heads deliberately
    /// do not: `.tracks-lanes` is the scroll container, so a wheel that zoomed
    /// wherever it fell would leave a window of twenty lanes with no way to
    /// scroll to the twentieth. Zoom over the part that has a time axis, scroll
    /// over the part that does not — which is also where each gesture means
    /// something.
    fn zoom_wheel(&self, ctx: &Context<Self>) -> Callback<WheelEvent> {
        // Measured against the ruler like everything else across the timeline,
        // so the point under the pointer is the point the ruler names.
        let ruler = self.ruler.clone();
        let span = self.span;

        ctx.link().batch_callback(move |e: WheelEvent| {
            // **Sideways is sideways.** A wheel tilted, and a wheel turned with
            // ctrl held, both move along the timeline rather than in and out of
            // it — the first because that is what a tilt means everywhere, and
            // the second because a mouse with no tilt is most mice, and a
            // timeline you can only zoom is one you cannot get across.
            //
            // Read before the zoom, so a tilt is never also a turn: a wheel that
            // reports both axes at once — which a trackpad does on any diagonal
            // — must do one thing, and the sideways reading is the one being
            // aimed.
            let sideways = if e.ctrl_key() {
                e.delta_y()
            } else {
                e.delta_x()
            };

            if sideways != 0.0 {
                // Ctrl-wheel is the browser's page zoom, so this has to be taken
                // before it is: without this the whole application grows.
                e.prevent_default();

                // The reported delta is in pixels, and what it has to become is
                // seconds — so it is measured against the ruler, which is the
                // element those pixels are across.
                let width = ruler
                    .cast::<web_sys::Element>()
                    .map(|ruler| ruler.get_bounding_client_rect().width())
                    .unwrap_or_default();

                if width <= 0.0 {
                    return None;
                }

                return Some(Msg::PanBy(sideways / width * span));
            }

            // A trackpad reports fractional deltas and a mouse reports whole
            // notches; either way it is the direction that says which way to
            // zoom. Away from the reader zooms *in*, matching every map and
            // every score editor.
            let delta = e.delta_y();

            if delta == 0.0 {
                return None;
            }

            e.prevent_default();

            // Carried whatever the setting says, because the setting is read
            // where the model is; see `Msg::Zoom`. Falling back to the middle
            // rather than refusing the turn: a wheel over a timeline that has
            // not been measured yet should still zoom.
            let pointer = fraction_of(&ruler, &e).unwrap_or(0.5);

            Some(Msg::Zoom(if delta > 0.0 { 1 } else { -1 }, pointer))
        })
    }

    fn picker(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let Some(picking) = self.picking else {
            return Html::default();
        };

        // What is being tapped now, so the menu says which of the things in it
        // is the answer. Nothing for an *add*, which has no answer yet — a menu
        // that marked one there would be claiming a choice nobody has made.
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

        // **Three sections, because there are three kinds of thing here.**
        // Inputs, outputs and buses are different questions — what is coming in,
        // what is going out, and what has been mixed — and a single list of
        // thirty names is one you have to read all of to find out which is
        // which. The graph's own two sides are already drawn apart everywhere
        // else in the application; this is the same division said in a menu.
        let ports = self.global.ports().borrow();

        // **A lane with nothing to tap**, offered only when adding one: it is a
        // place to put takes that is pointed at something later, and it is the
        // same state a lane is left in when its strip goes away. Repointing an
        // existing lane at nothing is the *disconnect* on its own menu, which is
        // a different sentence about a lane that already exists.
        //
        // A *feed* has its own version of the same row, and it says something
        // else: not "nowhere" but "back where it is recorded", which is where
        // every lane is heard until it is told otherwise. It is marked as the
        // answer while it is the answer, unlike this one, because it is a real
        // choice among the others rather than the absence of one.
        let detached = match picking {
            Picking::Add => Some(html! {
                <div class="menu-list">
                    <button
                        type="button"
                        class="menu-option"
                        data-test="track-pick-none"
                        onclick={link.callback(|_: MouseEvent| Msg::AddDetached)}
                    >
                        {self.l10n.text("tracks-source-none")}
                    </button>
                </div>
            }),
            Picking::Feed(track_id) => Some(html! {
                <div class="menu-list">
                    <button
                        type="button"
                        class={classes!(
                            "menu-option",
                            current.is_none().then_some("active"),
                        )}
                        data-test="track-feed-tap"
                        onclick={link.callback(move |_: MouseEvent| Msg::Feed(track_id, None))}
                    >
                        {self.l10n.text("tracks-feed-tap")}
                    </button>
                </div>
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
                        // Keeping the point it already taps: this menu answers
                        // *which strip*, and a press that quietly moved the tap
                        // point as well would be a second answer nobody gave.
                        Picking::Strip(track_id) => Msg::RetapStrip(track_id, target),
                        Picking::Feed(track_id) => Msg::Feed(track_id, Some(target)),
                    });

                    html! {
                        // **Every row carries the channel's colour**, for the
                        // reason the button that opens this menu does: a mixer
                        // tells one channel from the next by its band, and a list
                        // of names alone is a list somebody has to read all of.
                        // The same swatch the surfaces menu and the control menu
                        // draw, so a colour means one thing everywhere it is a
                        // dot beside a name.
                        <button
                            key={name.clone()}
                            type="button"
                            class={classes!(
                                "menu-option",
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
                    <span class="form-hint">{heading}</span>
                    <div class="menu-list">{entries}</div>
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
                    // The feed is only ever asked for from the lane's own menu,
                    // which is placed at the pointer and has no anchor to hand
                    // this on from; the head is where the press came from.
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
    ///
    /// **The same menu the meter's tap point opens**, down to the glyph it is
    /// headed with and the four buttons in it: it is the same question about the
    /// same four points on the same strip, and two menus that asked it
    /// differently would be two things to learn. See `Strip`'s own, which this
    /// is deliberately a copy of the shape of rather than of the code — what is
    /// shared is `insertion_toggle`, which is the part that draws the answer.
    ///
    /// Separate from the menu that says *which strip*, because they are two
    /// questions: one is about where a lane is pointed and the other about where
    /// on it, and a menu answering both meant every repoint asking you to
    /// confirm a point you had not come to change.
    /// One of a lane's two points, as the button that opens the menu about it.
    ///
    /// The strip's own tap glyph, tinted as `meter-tap` is, because it is the
    /// same picture answering the same question: the fader, the star for that
    /// side's effects, and a caret marking which of the four points is read. A
    /// lane tapping `PostFader` and a meter tapping `PostFader` are one fact
    /// about one strip, and drawing them differently would be saying they are
    /// two. The menu it opens is the same one for the same reason.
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

        // Which of the lane's two points this is about. A lane with no feed of
        // its own is heard at its tap, so that is the point the feed's button
        // shows and the one this opens on — the honest answer to "where is it
        // summed in", which is what the button was pressed to change.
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
                // The point it is at *now*, drawn with the same glyph the button
                // that opened this is wearing — and the same one the button that
                // would move it there wears.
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

        // **On the press, not on the click after it**, and the press is stopped
        // here rather than allowed to reach the lanes.
        //
        // Two reasons, and either alone would settle it. The lanes take pointer
        // capture when a gesture begins on them, and a captured pointer sends
        // its click to the element holding the capture — so a `click` handler on
        // the ruler inside them is one that stops being delivered the moment
        // anything captures, which is what left the playhead unmovable. And a
        // press on the ruler is aiming the playhead rather than sweeping takes,
        // so it has no business also starting a selection across the lanes
        // below it.
        // **The playhead is dragged, not only placed.**
        //
        // A press puts it somewhere, and holding on lets you see where it will
        // land before letting go — which is what the reading over the transport
        // is for. Nothing is sent until the release, so no other browser watches
        // the playhead follow a hand that has not decided yet; see
        // `Global::hold_playhead`.
        let onpointerdown = {
            let ruler = ruler.clone();

            link.batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                // **Captured on the ruler, not on what was pressed.** What is
                // under the pointer here is a tick or the playhead's own mark,
                // and those are redrawn as the view moves — a capture held by an
                // element that is then replaced is a capture that is gone, along
                // with the release that would have ended the drag.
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

                // Whether anything is still held down. A press can end where
                // this page never hears about it — off the edge of the window,
                // or over the browser's own furniture — and then the release
                // that would have let the playhead go is delivered to the
                // desktop. The first move back carries the answer, which is why
                // it is asked here rather than watched for on the window.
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

        // **As many readings as fit, and no more.**
        //
        // The count is the same at every zoom — a ruler that grew ticks as it
        // was zoomed out would be a solid line at a minute across — but it is
        // not the same at every *width*: the window is docked at whatever share
        // of the screen a hand has left it, and eleven full timecodes across a
        // narrow one is a row of overlapping numbers. See `ruler_ticks`.
        let count = ruler_ticks(self.ruler_width);

        // **On the grid where there is one.** A ruler whose numbers fall between
        // the lines a take lands on is one you have to read twice to place
        // anything: the lines say where things go and the numbers say what time
        // it is, and if they disagree neither answers the question. Every reading
        // is on a line, and where there are more lines than readings it is every
        // second, fourth, fifth line — whatever divides them into the room there
        // is.
        let ticks = match self.ruler_grid(count) {
            Some(step) => {
                // From the first line at or after the left edge, so the numbers
                // stay put as the view is panned rather than being counted from
                // it — the same thing `grid_marks` does with the lines they sit
                // on, so the two cannot drift apart.
                let first = (self.start / step).ceil();
                let lines = (self.span / step).ceil() as usize + 1;

                (0..lines)
                    .map(|n| {
                        let seconds = (first + n as f64) * step;
                        let at = (seconds - self.start) / self.span * 100.0;

                        // On a musical grid this is a bar and a beat rather than
                        // a clock; see `Tracks::reading`. A reading on a
                        // *downbeat* is set apart, so the bars can be counted
                        // across the ruler without reading every number — the
                        // same fact the brighter line beneath it carries, said
                        // where the numbers are.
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
    ///
    /// Handed the whole column and its own place in it, because a drag crossing
    /// lanes draws a take in the lane it would *land* in rather than the one it
    /// sits in — so a lane has to be able to see the takes coming to it.
    fn lane(
        &self,
        ctx: &Context<Self>,
        tracks: &ById<TrackId, Track>,
        lane: usize,
        track: &Track,
    ) -> Html {
        let link = ctx.link();
        let track_id = track.id;

        // What the head has room to draw at this height; see `Room`.
        let room = Room::of(self.lane_height(track_id));

        // A lane wears the colours of the strip it taps unless it has been given
        // its own, which is what makes a column of lanes readable against the
        // mixer beside it: the take of the vocal is the colour the vocal is.
        // **Through `port_style`, never by writing the two properties out.**
        //
        // A colour nobody chose is `Color::EMPTY`, which is `(0, 0, 0, 0)` and
        // renders as `#00000000` — transparent black. Stated, that is a name
        // written in an invisible colour, which is exactly what an unstyled lane
        // drew: the text was there, laid out, selectable, and could not be seen.
        // `port_style` leaves an unchosen half *unsaid* precisely so the
        // stylesheet's `var()` fallback decides, and that contract only holds if
        // every caller goes through it.
        let style = format!(
            "--lane-height: {}px; {}",
            self.lane_height(track_id),
            track.style.port_style()
        );

        // The same circle the strip's arm and the transport wear, because they
        // are the same act asked in three places: this lane, the channel it
        // taps, and whether the tape is rolling at all.
        let arm = Block::new("record", "arm", self.l10n.text("tracks-arm"))
            .icon("record-circle")
            .pressed(track.armed)
            .onclick(link.callback(move |_: MouseEvent| Msg::ToggleArm(track_id)));

        // **Mute and solo are the lane's own**, and they are about the takes:
        // muting one silences what it plays, and soloing one silences every
        // other lane. Neither reaches the strip it taps — silencing a channel
        // would take what is live on it away with the takes, which is a
        // different question asked with the same word; see `tracks-mute` and
        // `api::SetTrackStateRequest`.
        //
        // Drawn on every lane, including a detached one: they are the lane's,
        // and a lane waiting to be pointed at a strip is still a lane whose
        // takes you can decide not to hear.
        let mute = Some(
            Block::new("mute", "mute", self.l10n.text("tracks-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(track.muted)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleMute(track_id))),
        );

        let solo = Some(
            Block::new("solo", "solo", self.l10n.text("tracks-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(track.soloed)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleSolo(track_id))),
        );

        // **Where on the strip a lane taps is not on the head.** It is a setting
        // rather than something worked: a lane is pointed once when it is made
        // and almost never after, where mute, solo and arm are pressed while
        // mixing. A button permanently on every head for it is one more thing to
        // read past on every one of them, and heads are read down a column.
        //
        // It is in the lane's own menu, beside the strip it names, which is also
        // the one place the two halves of "what is tapped, and where" can be read
        // as the one question they are; see [`Tracks::lane_menu`].
        //
        // This lane's own anchors, attached on every render whether a menu is
        // open or not; see [`Tracks::anchors`].
        let (source_anchor, head_anchor) = self.lane_anchors(track_id);

        // A knob rather than a fader, and it takes a row like the strip's trim
        // and balance do. [`Slider`] is the *fader*: a full-height vertical
        // throw with a meter beside it and a decibel scale down one side, which
        // in a lane head a few centimetres wide is a sliver on its side. A
        // track's playback level is a trim on a take that was already recorded
        // at a level, not something ridden while mixing, so it is the same kind
        // of control those two are.
        //
        // [`Slider`]: crate::components::Slider
        let ongain = link.callback(move |knob: i32| {
            let gain = gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS);
            Msg::SetGain(track_id, gain)
        });

        // On change rather than on input, like every other name field here: a
        // name is committed once it has been typed, and storing every keystroke
        // would write a row every other browser is watching for each letter.
        // Typed into a draft, committed when the field is left or Enter is
        // pressed. See `Tracks::drafts` for why the value cannot come straight
        // from the model.
        let oninput = link.batch_callback(move |e: InputEvent| {
            let input = e.target_dyn_into::<web_sys::HtmlInputElement>()?;
            Some(Msg::Editing(track_id, input.value()))
        });

        let onblur = link.callback(move |_: FocusEvent| Msg::Rename(track_id));

        let onrename = link.batch_callback(move |e: KeyboardEvent| {
            match e.key().to_ascii_lowercase().as_str() {
                "enter" => Some(Msg::Rename(track_id)),
                // The way out of a half-typed name, as it is everywhere else
                // here.
                "escape" => Some(Msg::Revert(track_id)),
                _ => None,
            }
        });

        // **Only the head's own surface aims the lane, never a control on it.**
        //
        // The press covers the whole head because anything done to a lane is a
        // reason to aim at it — but a *control* is already doing something, and
        // a fader that also moved the paste target would be one gesture with two
        // answers. So the widgets are cut out: what is left is the ground they
        // stand on, which is exactly the part of a head that means "this lane"
        // and nothing else.
        //
        // Asked of the target rather than by putting the handler on a bare
        // element, because the head has no such element — the controls fill it,
        // and the ground between them is the padding around them.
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

        // Aimed, which is what says a paste lands here. On the lane rather than
        // on the head, so that the timeline beside it is lit as well: what is
        // aimed is the *lane*, and a head that lit alone would read as one of
        // its own controls having been pressed.
        let lane_class = classes!(
            "tracks-lane",
            (self.track == Some(track_id)).then_some("aimed"),
            // **A lane nothing is being heard from is marked as a whole**, the
            // button on its head being one control among several and easy to
            // read past down a column of lanes. Soloing another lane is the
            // same state arrived at from elsewhere, so it draws the same:
            // what the mark says is "not heard", not "somebody pressed mute".
            self.silenced(tracks, track).then_some("muted"),
        );

        // The head is a column of controls until there is no room for one row
        // under another, and then it is a single row; see `Room::stacked`.
        //
        // **What a carry looks like is the mixer's own**: the lane being carried
        // is dimmed so the column it came out of keeps its shape, and the one
        // whose place it would take is lit whole. The same pair a strip draws
        // (`.dragging` / `.drop-target` in `style/_mix.scss`), because it is the
        // same gesture — a run of things being put in order — and a second
        // picture for it would be two ways of saying one thing.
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

        // **Takes stack, and where two overlap the top of the stack is the one
        // that plays.**
        //
        // Drawn in the same order the audio side walks them (`ord`, then where
        // they sit, then identity), and given a *row* each so that two takes
        // covering the same stretch are both visible rather than one hiding the
        // other. The rows are packed rather than one per take: a lane of takes
        // that do not overlap is one row tall however many there are.
        //
        // Assigned from the top of the stack down, so row 0 holds the take that
        // is heard — what is on top on screen is what is on top in the mix,
        // which is the whole point of being able to restack them.
        //
        // **A take being dragged across lanes is drawn in the lane it would land
        // in**, which is the whole of what makes that gesture legible: nothing
        // moves until the drop, so the ghost is the only thing on screen saying
        // where the drop would put it. Drawn in the lane it left instead, a
        // cross-lane drag looked exactly like one that was going nowhere, right
        // up until the take vanished from under the pointer.
        let (placed, stacked) = self.arranged(tracks, track, lane);

        let takes = placed
            .into_iter()
            .map(|(take, row)| self.take(ctx, track, take, row, stacked))
            .collect::<Html>();

        html! {
            <section class={lane_class} {style} data-test="lane" key={Key::from(track_id)}>
                // **The whole head is the press, controls included.** Anything
                // done to a lane is a reason to aim at it, so a press that had
                // to find bare ground between the controls would be a target
                // that shrinks as a lane gains buttons. The controls go on doing
                // their own jobs; this is what the press means on its way past.
                <section
                    ref={head_anchor}
                    class={head_class}
                    data-test="lane-head"
                    // **The head is the handle and the target both**, which is
                    // what the column of them is: a lane's timeline is where
                    // takes are worked, and a drop there would be a second
                    // meaning for a gesture that already has one.
                    //
                    // The transfer carries a word rather than the lane's name,
                    // for the reason a strip's does: a drag that carries nothing
                    // never starts in Firefox, and what is being carried is
                    // resolved from what this window knows.
                    draggable="true"
                    ondragstart={link.callback(move |e: DragEvent| {
                        if let Some(transfer) = e.data_transfer() {
                            let _ = transfer.set_data("text/plain", "lane");
                        }

                        Msg::CarryLane(track_id)
                    })}
                    ondragend={link.callback(|_: DragEvent| Msg::CarryLaneEnd)}
                    ondragover={link.callback(move |e: DragEvent| {
                        // Refusing the default is what makes a drop land at all:
                        // the browser's own answer to `dragover` is "no".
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
                    // **Everything this lane can be told, at every height.** The
                    // head gives controls up as it is dragged shorter, so the
                    // one place that never does is what makes that reasonable —
                    // and a right-click is what asks about the thing under the
                    // pointer everywhere else in the application, which is what
                    // it is doing here too.
                    oncontextmenu={link.callback(move |e: MouseEvent| {
                        e.prevent_default();
                        e.stop_propagation();
                        Msg::LaneMenu(Some(Aimed::of(track_id, &e)))
                    })}
                    // **A press on the head never reaches the lanes.** It is not
                    // a gesture across the timeline, so it must not begin a
                    // rubber band — and, more sharply, the lanes take pointer
                    // capture when one begins on them, which sends the click
                    // that follows to the lanes instead of to whatever was
                    // pressed. Every button on this head would have stopped
                    // working, the one that aims the lane included.
                    onpointerdown={|e: PointerEvent| e.stop_propagation()}
                >
                    // **The colour is a band carrying the name, not a wash
                    // behind the controls.** That is what a strip does on the
                    // surface (`channel`) and what a run does in every matrix:
                    // one thing is painted the strip's colour, and what stands
                    // on it is what names the strip. Flooding the head instead
                    // put a fader, four buttons and a text field on an
                    // arbitrary hue, so none of them looked like the controls
                    // they are everywhere else in the application.
                    // **The colour is a band carrying the name, not a wash
                    // behind the controls.** That is what a strip does on the
                    // surface (`channel`) and what a run does in every matrix:
                    // one thing is painted the strip's colour, and what stands
                    // on it is what names the strip.
                    //
                    // The line beneath the name says where the take comes from,
                    // and it takes *both* words to say: a lane on "Mic 1"
                    // pre-fader and one on "Mic 1" post-fader record different
                    // signals, and named by the strip alone the two read as the
                    // same lane twice. **The line that names the strip is also
                    // the one that changes it**, so there is no separate button
                    // saying the same thing; the tap button is about the
                    // *point*, which is the other half of the question.
                    <div class="tracks-title">
                        // **A name, not a field, on a lane too short for one.**
                        // A text input is a control, and a control asks to be
                        // aimed at — which at this height is a box the width of
                        // the lane holding what the lane is *called*, competing
                        // with the two buttons beside it for the one press the
                        // head has room to offer. Read as a line it is simply
                        // the name, which is all it is there to be; typing one
                        // is the head at any greater height, or the menu at
                        // this one.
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
                    // **Arm and mute are on the lane whatever its height**, and
                    // everything else gives way as it is dragged shorter — see
                    // `Room`. They read across the column, which is the whole
                    // reason a lane can be made short: a column of short lanes
                    // is one you can see all of at once, and one whose arms you
                    // cannot see is not.
                    //
                    // The rest is never *lost*, only put away: the right-click
                    // menu on this head carries all of it at every height.
                    if room.stacked {
                        // **The four things this lane *is*, and its level.**
                        //
                        // One row, because the fader is 1.9em and the buttons
                        // are 2em: side by side they cost a lane the same
                        // height as the buttons alone, where a row of its own
                        // was a third of the head spent on one knob.
                        //
                        // Moving a lane among its neighbours is not here. It is
                        // about the *column* rather than about the lane, it is
                        // done once when a lane is made and almost never after,
                        // and two buttons that are permanently on every head for
                        // that are two more things to read past on every one of
                        // them. The menu carries them; see `Tracks::lane_menu`.
                        <div class="tracks-controls">
                            // **The same three in the same order as a strip** —
                            // mute, solo, record — because they are the same
                            // three controls, and a hand that has learned where
                            // they are on the surface should not have to learn
                            // it again over here. The tap point follows, being
                            // the one thing only a lane has.
                            {row(mute.into_iter().chain(solo).chain([arm]))}
                            <Rotary
                                name={self.l10n.text("tracks-gain")}
                                label={self.l10n.text("tracks-gain-label")}
                                readout={Readout::Gain}
                                value={gain::from_gain(track.gain, gain::FADER_STEPS) as i32}
                                min={0}
                                max={gain::FADER_MAX as i32}
                                // Unity, which is where a double-click puts it
                                // back to. Left unset it was zero — the bottom
                                // of the throw — so putting a level "back"
                                // silenced the take. A fader's neutral is 0 dB,
                                // not -∞.
                                detent={gain::UNARY as i32}
                                // A thousand steps is far too fine to aim a
                                // wheel with, so a notch is a hundredth of the
                                // throw.
                                step={10}
                                onchange={ongain} />
                        </div>
                    } else {
                        // A lane too short for a row under another keeps the two
                        // that are read across a column; see `Room::stacked`.
                        <div class="tracks-buttons">
                            {row(mute.into_iter().chain(solo).chain([arm]))}
                        </div>
                    }
                    {self.lane_menu(ctx, track, room)}
                    // **The seam between the heads and the timelines.** One
                    // handle per lane because that is where the seam is, and
                    // they all move the same number: the heads are a grid
                    // column, and a run of lanes can only be read across if
                    // every name and fader starts in the same place.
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
                // No pointer handlers of its own: the press, the move and the
                // release are one gesture and they are the *lanes'*, so that a
                // sweep can run across several of them. What a take does with a
                // press is its own; everything after that is handled up there.
                <section class="tracks-timeline" onwheel={self.zoom_wheel(ctx)}>
                    // Under the takes, because it is what they are placed
                    // against rather than something drawn over them.
                    {self.grid_marks()}
                    {takes}
                    {self.playhead_mark()}
                    {self.ghost_mark()}
                    // The handle that makes a lane taller, along its bottom
                    // edge. Its own pointer handlers, and they stop the press
                    // from reaching the lanes underneath: a grab on the seam is
                    // a resize and never the start of a sweep.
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
    ///
    /// `row` is where it lands in the lane's stack and `stacked` how many rows
    /// the lane has, which together are its share of the lane's height. Row 0 is
    /// the top of the stack and so the take that is heard.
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

        // Where it is *drawn* is where the drop would put it, which is what
        // `Placed::at` already carries — the snapped delta included, so nothing
        // jumps on release, and worked out by the same pass that packed the rows
        // so the two cannot disagree. See [`Tracks::arranged`].
        let left = self.percent_of(at);
        let width = (self.percent_of(at + snippet.len) - left).max(0.2);

        // **A take that is not on screen has no waveform drawn for it.**
        //
        // `percent_of` is unclamped and the timeline clips, so a take outside
        // the view is laid out and painted nowhere — but the polygon for it is
        // built all the same: a few thousand coordinates formatted into a
        // `points` string, per channel, per take, and this window renders on the
        // meter frame. A session of takes is most of them off screen most of the
        // time, and none of that work says anything.
        //
        // The *box* stays, because that is what the take is and it costs two
        // numbers; and the summary stays held, so scrolling back to it draws
        // straight away rather than asking again. See `Tracks::ask_for`, which
        // is the same rule one layer up — an unseen take is not fetched either.
        let seen = left < 100.0 && left + width > 0.0;

        // A rate that is not the graph's is drawn but cannot be played, and the
        // lane says so rather than leaving a take that is simply silent. The
        // rate is the *recording's*: a take is a stretch of one and has no rate
        // of its own.
        let recording = self
            .global
            .recordings()
            .borrow()
            .get(&snippet.recording_id)
            .cloned();
        let graph = self.samples.samples().borrow().sample_rate();

        let stale = recording
            .as_ref()
            .is_some_and(|r| graph != 0 && r.rate != 0 && r.rate != graph);

        // **And a take that does not fit where the lane is heard**, which is the
        // other way a take is drawn and not played. Told apart from the rate,
        // because they are different faults with different answers: nothing can
        // be done about a rate, and a width has a fold.
        let fits = self.fits(track, snippet);

        let class = classes!(
            "tracks-take",
            selected.then_some("selected"),
            snippet.recording.then_some("recording"),
            stale.then_some("stale"),
            (!fits).then_some("mismatched"),
            // **A take that is not heard says so where it is drawn**, since
            // nothing else on the surface would: it is not read from the disk
            // at all, so its waveform is a picture of audio that is not going
            // anywhere. Marked rather than hidden — it is still a take, and
            // still something to move, cut and put back.
            snippet.muted.then_some("muted"),
        );

        let recording = snippet.recording;

        // **Pointer events, not HTML5 drag and drop.**
        //
        // Two reasons, and the second is the one that settles it. A native drag
        // paints a translucent copy of the element under the pointer, which here
        // is a second picture of a take that is *already* being drawn where it
        // would land — so the surface showed the same take twice, once
        // truthfully and once trailing the hand. And a native drag cannot
        // express a rubber band at all, because the gesture belongs to whatever
        // it started on; selecting several takes by sweeping across them needs
        // the press, the move and the release to be one gesture the window owns.
        //
        // The press does both jobs: it selects, and it begins a drag that goes
        // nowhere unless the pointer actually moves. A take still being written
        // is not draggable — where it started is where the frames reaching the
        // disk belong — but it is still selectable, so the press is not refused.
        // Where the pointer is, measured against the ruler like every other
        // reading across this window — and it is the pointer rather than the
        // take, because that is what a drag moves things by; see `Drag::from`.
        let ruler = self.ruler.clone();
        let lanes = self.lanes.clone();

        let onpointerdown = link.batch_callback(move |e: PointerEvent| {
            // Anything but the left button is not aimed at this take: the middle
            // one pans the view, and a pan that stopped working over a take
            // would be a gesture with holes in it. Let through rather than
            // handled here, so there is one place that knows what the middle
            // button does.
            if e.button() != 0 {
                return None;
            }

            // Stopped, or the press reaches the timeline underneath and starts a
            // rubber band over the take that was just pressed.
            e.stop_propagation();

            // Captured so the rest of the gesture keeps arriving once the hand
            // has left the take — which a drag of any distance does immediately.
            //
            // **On the lanes, never on the take.** A take being dragged across
            // lanes is drawn in the lane it would land in, so it is torn out of
            // one subtree and built in another the moment the pointer crosses a
            // seam — and a capture held by an element that has just been
            // destroyed is a capture that is gone, along with the release that
            // would have ended the drag.
            if let Some(lanes) = lanes.cast::<web_sys::Element>() {
                let _ = lanes.set_pointer_capture(e.pointer_id());
            }

            Some(Msg::PressTake {
                snippet: snippet_id,
                grab: fraction_of(&ruler, &e)?,
                // Either modifier extends, because both are what a hand reaches
                // for and neither means anything else here: ctrl is the
                // platform's "and this too", shift is a range everywhere it
                // exists, and takes spread over several lanes have no order for
                // a range to run along.
                extend: e.ctrl_key() || e.shift_key() || e.meta_key(),
                draggable: !recording,
            })
        });

        let mut title = self.l10n.msg(
            "tracks-take-title",
            &args([
                ("track", track.name.clone()),
                ("at", timecode(at as f64 / self.rate())),
                ("len", timecode(snippet.len as f64 / self.rate())),
            ]),
        );

        // **Why it is red, on the thing that is red.** A take drawn in the
        // danger colour and silent is a fault the surface has reported and not
        // explained; the two widths are what the reader needs and neither of
        // them is anywhere else on screen.
        if !fits && let Some(reason) = self.mismatch(track, snippet) {
            title.push_str(". ");
            title.push_str(&reason);
        }

        // The menu that puts the playhead against this take. A right-click,
        // because it is asking about the thing under the pointer and that is
        // what a right-click is for everywhere else in the application.
        let oncontextmenu = link.callback(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();
            Msg::MenuFor(Some(Aimed::of(snippet_id, &e)))
        });

        // **No anchor.** Its menu opens where the pointer is, so there is nothing
        // to measure — which is just as well, because what a take's box measures
        // as is not where it is seen: `percent_of` is unclamped, so a take
        // reaching past the view has a box running far off the side of the
        // window, and a menu placed against that came up in the corner or off the
        // screen. See [`Aimed`].
        html! {
            <section
                {class}
                // Its row's share of the lane, top to bottom. A lane with one
                // row is the whole height, which is every lane whose takes do
                // not overlap.
                //
                // Handed over as custom properties rather than as `top` and
                // `height` outright, so the stylesheet can take its own inset
                // out of the share — see `.tracks-take`. Written as `top` and
                // `height` directly, the inset had to be a margin, and a margin
                // on an absolutely positioned box with a height does not come
                // out of the height: every take was its whole row *plus* the
                // inset, hanging past the bottom of the row and clipped there.
                // On a lane dragged short that is most of the take.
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
                <Waveform
                    peaks={self.peaks.get(&snippet_id).cloned()}
                    // Where the held summary's first bucket sits, relative to
                    // this take's start.
                    //
                    // **Against what the answer says it is about, never against
                    // what was asked for.** The summary describes a stretch of
                    // the recording, and the take may have been resized since it
                    // was asked — during a drag, deliberately, and after one
                    // because the answer and the edit cross on the wire. Placed
                    // by what was asked, the drawing was right while dragging
                    // and wrong the moment it was dropped, and stayed wrong
                    // until the page was reloaded.
                    from={
                        self.peaks.get(&snippet_id).map_or(0, |p| {
                            p.origin as i64 - snippet.offset as i64
                        })
                    }
                    len={snippet.len} />
                }
                {self.take_menu(ctx, track, snippet)}
                // **The two edges, pulled to play more or less of the
                // recording.** Nothing is written and nothing is trimmed: a
                // resize is three numbers on the take's row, which is the whole
                // reason the audio is a row of its own.
                //
                // Not offered on a take still being written — its far edge is
                // wherever the disk has got to — and each stops the press from
                // reaching the take underneath, so a grab on an edge is a resize
                // and never the start of a move.
                if !recording {
                    {self.edge(ctx, snippet_id, false)}
                    {self.edge(ctx, snippet_id, true)}
                }
            </section>
        }
    }

    /// How far apart the grid lines are, and whether there are any.
    ///
    /// **Only the grid.** Whether a drag lands on things at all is a toggle
    /// beside this rather than an entry in it: it is what a hand asks mid-drag,
    /// and a question you answer by opening a menu is one you answer by not
    /// bothering. What is *in* here is a setting about the ruler, and that is
    /// the one thing this used to be mixed up with.
    /// Common places to stand, for a zoom that is otherwise a wheel.
    ///
    /// **Stops offered, not stops imposed.** The zoom is continuous and stays
    /// that way — a run of buttons would be a list of places you are allowed to
    /// stand, which is what it used to be and what the wheel replaced. What a
    /// menu adds is the ability to *ask* for a span by name: spinning from a
    /// take to a set is a dozen notches and a look at the reading each time.
    ///
    /// Asked for by right-clicking the reading, because that is the thing on
    /// screen the question is about — the same gesture the toolbar's clock
    /// answers with the grid.
    fn zoom_menu(&self, ctx: &Context<Self>) -> Html {
        let Some(at) = self.zoom_menu else {
            return Html::default();
        };

        let link = ctx.link();
        let focus = self.zoom_focus();

        // Marked against what is *drawn*, not against the number: the reading
        // says `1.0m` for a range of spans, and a stop lit only on an exact
        // match would be one that goes out while the reading beside it still
        // says the same thing.
        let showing = span_label(self.span);

        let stops = ZOOM_STOPS.into_iter().map(|span| {
            let label = span_label(span);
            let on = label == showing;

            html! {
                <button
                    key={label.clone()}
                    type="button"
                    class={classes!("menu-option", on.then_some("active"))}
                    data-test="zoom-stop"
                    onclick={link.callback(move |_: MouseEvent| Msg::SetSpan(span))}
                >
                    {label}
                </button>
            }
        });

        // The same two message keys the settings page names them by, so the
        // menu and the page cannot come to call one answer two things.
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
                    class={classes!("menu-option", on.then_some("active"))}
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
                <span class="form-hint">{self.l10n.text("tracks-zoom-span")}</span>
                <div class="menu-list">
                    {for stops}

                    // **The one span that is not a number somebody could have
                    // picked**, since it depends on what has been recorded — so
                    // it stands with the stops rather than above them, and is
                    // never marked: what it answers is a moment ago rather than
                    // a state the view is in.
                    <button
                        type="button"
                        class="menu-option"
                        data-test="zoom-fit"
                        onclick={link.callback(|_: MouseEvent| Msg::ZoomToFit)}
                    >
                        {self.l10n.text("tracks-zoom-fit")}
                    </button>
                </div>

                // **What a zoom holds still**, which is the other half of the
                // question and is a stored setting the settings page also
                // writes: the menu for the press, the page for the explanation,
                // which is the arrangement the buffer size already has.
                <span class="form-hint">{self.l10n.text("tracks-zoom-focus")}</span>
                <div class="menu-list">{for focuses}</div>
            </ContextMenu>
        }
    }

    /// What a take is placed against, put up by the grid button in the head.
    ///
    /// The menu itself is `components::GridMenu`, because the *readout* opens it
    /// too — a right-click on the clock, which stands in the toolbar as well as
    /// here. What is left in this window is the button and whether it is up.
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

        let onpointerdown = ctx.link().batch_callback(move |e: PointerEvent| {
            if e.button() != 0 {
                return None;
            }

            // Stopped, or the take underneath begins a move with the same press.
            e.stop_propagation();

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
    ///
    /// Putting the playhead at either end of it, which is the pair of gestures
    /// the timeline cannot express any other way: seeking by pressing the ruler
    /// lands wherever the pointer did, and "exactly where this take begins" is
    /// not a place a hand can aim at.
    ///
    /// It is the other direction from snapping — that moves a take to the
    /// playhead, this moves the playhead to a take — and having both is what
    /// makes lining things up work whichever of the two you have already got
    /// where you want it.
    /// Everything a lane can be told, on a right-click anywhere on its head.
    ///
    /// **It carries the whole set at every height**, which is what makes the
    /// head giving controls up as it is dragged shorter reasonable rather than
    /// lossy: a short lane is one whose controls have been put away, not one
    /// that can do less. The items are drawn whether or not the button for them
    /// is on the head, so there is no second layout to keep in step — and the
    /// one thing you cannot do on a lane too short to show a control is find out
    /// what it used to offer.
    ///
    /// **Each item is the head's own button with a description beside it**, not
    /// a line of text that happens to do the same thing. The tile carries the
    /// tint, the glyph and the pressed state a lane already wears, so what is
    /// learned here is where to press on the head afterwards; a menu of
    /// sentences would be a second vocabulary for the same six controls. The
    /// tile is a `<block>` rather than a button of its own, so the whole row is
    /// the press and the picture inside it is exactly the picture on the head.
    fn lane_menu(&self, ctx: &Context<Self>, track: &Track, room: Room) -> Html {
        let Some(aimed) = self.menu_lane.filter(|m| m.at == track.id) else {
            return Html::default();
        };

        let link = ctx.link();
        let track_id = track.id;
        let icon = |name: &'static str| html! { <span class={classes!("icon", name)} /> };

        // **The head's own three, and literally the head's own three.** Same
        // element, same tint, same pressed state, same order — so what is learned
        // here is where to press on the head afterwards, which is the whole
        // reason a lane too short for buttons still has this menu.
        let mute = Some(
            Block::new("mute", "lane-menu-mute", self.l10n.text("tracks-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(track.muted)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleMute(track_id))),
        );

        let solo = Some(
            Block::new("solo", "lane-menu-solo", self.l10n.text("tracks-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(track.soloed)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleSolo(track_id))),
        );

        let arm = Block::new("record", "lane-menu-arm", self.l10n.text("tracks-arm"))
            .icon("record-circle")
            .pressed(track.armed)
            .onclick(link.callback(move |_: MouseEvent| Msg::ToggleArm(track_id)));

        let ongain = link.callback(move |knob: i32| {
            let gain = gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS);
            Msg::SetGain(track_id, gain)
        });

        // Typed into a draft, committed when the field is left or Enter is
        // pressed. See `Tracks::drafts` for why the value cannot come straight
        // from the model.
        let onblur = link.callback(move |()| Msg::Rename(track_id));

        let onrename = link.batch_callback(move |e: KeyboardEvent| {
            match e.key().to_ascii_lowercase().as_str() {
                "enter" => Some(Msg::Rename(track_id)),
                // The way out of a half-typed name, as it is everywhere else
                // here.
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
                // The name is typed here as well as on the head, and on a lane
                // too short to hold a field this is the only place it can be:
                // see `Room::stacked`, where the head shows the name as a line
                // of text rather than as a control it has no room for.
                // **The way back to no name** is joined to the field, which is
                // what every field with a default to fall back to does here
                // (`components::TextInput`): a lane with no name of its own is
                // called after what it records, which is what the placeholder
                // is already showing.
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
                // **The same three, collapsed into the row the head draws them
                // in** — mute, solo, arm, in the mixer's own order. As a column
                // of captioned items they were three lines saying what three
                // glyphs say, and the shape of them was the one thing that did
                // *not* match the head they teach you to press.
                {row(mute.into_iter().chain(solo).chain([arm]))}

                // The fader only when it is not on the head: it is the one thing
                // here that is a *control* rather than an act, and two of them
                // live at once would be two places showing one number.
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
                            onchange={ongain} />
                    </div>
                }

                // **Which strip, and where on it, as one group.** They are two
                // halves of one sentence — *this channel, after its effects* —
                // and reading them as one is the whole reason they are joined:
                // apart, the point sat under a heading of its own as four
                // full-width buttons, which is four lines to say a thing the
                // glyph beside the name says.
                //
                // The point is a button rather than the four laid out, for the
                // same reason it is a button on a strip: it is a setting, asked
                // rarely, and the menu behind it is already the one the meter and
                // the analyzer are pointed with.
                <span class="form-hint">{self.l10n.text("tracks-menu-tap")}</span>
                {row([
                    // **Which strip this lane records, as a button like the rest
                    // of them.** It carried a purpose no stylesheet had a variant
                    // for, so it had no ground, no hover and no pressed state —
                    // which is a `block` drawn as bare markup, and read as a
                    // caption floating among the buttons rather than as one of
                    // them. The same gap `snap` and `reorder` had.
                    Block::new("source", "lane-menu-source", self.l10n.text("tracks-source-prompt"))
                        .extra("lane-item")
                        .fill()
                        .body(html! {
                            <>
                                // **The channel's own colour, where the channel
                                // is named.** A lane is about one channel, and
                                // what tells one from the next on a mixer is its
                                // band — so a menu naming it in words alone asked
                                // the reader to match a name against a surface
                                // that does not go by names. The arrow that stood
                                // here said only that this was a source, which
                                // the heading above it already says.
                                {self.strip_swatch(track.target)}
                                <span class="lane-item-label">{self.source_name(track)}</span>
                            </>
                        })
                        .onclick(link.callback(move |_: MouseEvent| {
                            Msg::Pick(Some(Picking::Strip(track_id)))
                        })),
                    self.point_button(ctx, track_id, Point::Tap, track.insertion),
                ])}

                // **Where the lane is *heard*, which is a different question
                // from where it records.** They are the same place until
                // somebody says otherwise — a take heard through exactly what it
                // was recorded through — and the reason to say otherwise is the
                // one thing a tap cannot express: summing every lane into one
                // aux bus rather than riding ten faders.
                //
                // Its own group rather than more of the one above, because the
                // two are opposite directions through the same lane; drawn to the
                // same shape, because they are the same pair of questions.
                <span class="form-hint">{self.l10n.text("tracks-menu-feed")}</span>
                {row([
                    Block::new("source", "lane-menu-feed", self.l10n.text("tracks-feed-prompt"))
                        .extra("lane-item")
                        .fill()
                        .body(html! {
                            <>
                                // **The channel it is actually heard through**,
                                // even when nobody has said which. A lane with no
                                // feed of its own is heard where it is recorded,
                                // and *Back where it is recorded* is the answer
                                // to a question the reader did not ask — the
                                // question is which channel, and the lane knows.
                                // The glyph is what says it is following the tap
                                // rather than pointed somewhere itself.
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
                    // A lane with no feed of its own is heard at its tap, so that
                    // is the point this shows: the honest answer to where it is
                    // summed in, rather than a blank standing for "the same as
                    // the one above".
                    self.point_button(
                        ctx,
                        track_id,
                        Point::Feed,
                        track.feed.map(|f| f.insertion).unwrap_or(track.insertion),
                    ),
                ])}

                // **And what all that comes out as**, after both directions
                // rather than between them. It is a reading and not a choice —
                // what a take *is* on the disk, decided by the channel above and
                // nothing here — so standing it between the two questions split
                // one pair of rows into two halves with a fact wedged in the
                // middle, and the eye read the feed as belonging to it rather
                // than to the tap it is the other direction of.
                {self.records(track)}

                // **What is done to the lane itself**, as one group. The two
                // arrows carry no words: what they do is the picture, and *up*
                // and *down* written beside a chevron pointing up and a chevron
                // pointing down is the same thing said twice at four times the
                // width. The bin keeps its words, because a picture is not enough
                // warning for the one control here that cannot be undone by
                // pressing it again.
                <span class="form-hint">{self.l10n.text("tracks-menu-lane")}</span>

                // **The other way audio gets onto a lane.** Recording is the
                // first, and it is the one a mixer is for; this is for the take
                // that was made somewhere else. In this group rather than beside
                // the transport because it is a thing said to *one lane*, which
                // is what everything else in this menu is.
                //
                // A list rather than one more block in the row below, because it
                // carries words: the row under it is the two arrows and the bin,
                // and a fourth thing with a name in it would be that row sized by
                // a sentence.
                <div class="menu-list">
                    {menu_item(
                        "source",
                        "lane-menu-import",
                        self.l10n.text("tracks-import").to_string(),
                        self.l10n.text("tracks-import-label").to_string(),
                        icon("arrow-up-tray"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::Import(track_id)),
                    )}
                </div>

                {row([
                    Block::new("reorder", "lane-menu-up", self.l10n.text("tracks-move-up"))
                        .icon("chevron-up")
                        .onclick(link.callback(move |_: MouseEvent| Msg::Reorder(track_id, -1))),
                    Block::new("reorder", "lane-menu-down", self.l10n.text("tracks-move-down"))
                        .icon("chevron-down")
                        .onclick(link.callback(move |_: MouseEvent| Msg::Reorder(track_id, 1))),
                    // **Armed rather than done.** A lane takes every take on it
                    // with it, and the last take on a recording takes the audio
                    // — which is the one thing in this model that cannot be made
                    // again. The prompt is where that is said; see
                    // `components::Confirm`.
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
    ///
    /// **The directory is the server's**, and it is already on the wire beside
    /// the transport — a browser on another machine is not looking at the same
    /// filesystem, so this is where the file is *for the mixer*, which is the
    /// only answer there is. A recording stores a name and never a path, for the
    /// reason the `recordings` table gives: the directory is a setting, and a
    /// path stored whole would survive a change to it as a row pointing at
    /// nothing. Put back together here, where it is being read rather than
    /// stored.
    fn take_path(&self, recording: &Recording) -> String {
        let transport = self.global.transport();
        let directory = transport.borrow().directory.clone();

        if directory.is_empty() {
            return recording.file.clone();
        }

        format!("{}/{}", directory.trim_end_matches('/'), recording.file)
    }

    /// Why a recording cannot be played, where the reason is its rate.
    ///
    /// **The one refusal the surface could not explain.** A take at the wrong
    /// rate is drawn in the danger colour and is silent, and until this there was
    /// nothing anywhere saying which two rates disagreed — where a width
    /// mismatch has said so all along. Said in the same place, in the same
    /// words, and directly above the field that can correct it.
    ///
    /// Nothing at all while the two agree, which is every take livemix recorded
    /// against the graph it recorded them on.
    fn rate_note(&self, recording: &Recording) -> Html {
        let graph = self.samples.samples().borrow().sample_rate();

        if graph == 0 || recording.rate == 0 || recording.rate == graph {
            return Html::default();
        }

        html! {
            <span class="form-hint" data-test="take-rate-mismatch">
                {self.l10n.msg(
                    "tracks-take-rate-mismatch",
                    &args([
                        ("take", recording.rate.to_string()),
                        ("graph", graph.to_string()),
                    ]),
                )}
            </span>
        }
    }

    /// What a lane records: how fast, how wide, and what its samples are.
    ///
    /// **Every part of it follows from somewhere else**, which is why it is only
    /// ever read. The rate is the graph's, the width is that of the strip being
    /// tapped, and everything livemix captures is 32-bit float — so there is
    /// nothing here to set, and a take made on this lane comes out saying
    /// exactly this. A lane pointed nowhere records nothing and says so by not
    /// drawing this at all.
    ///
    /// The same component the take's own file is shown with, because a signal
    /// and a file are the same three facts about audio, and the whole point of
    /// having both on screen is that they can be compared.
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
    ///
    /// The tap and not the feed: what a take comes out as is decided where it is
    /// captured. `None` for a lane pointed nowhere, or at a strip this browser
    /// has not been told about — neither of which records anything.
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
    ///
    /// Both drawn here rather than beside the buttons that arm them, because a
    /// lane's bin is inside a menu that is itself dismissed by the press: a
    /// prompt rendered within it would go with the menu the moment it appeared.
    /// The anchors are the buttons all the same, so each question stands against
    /// the thing that asked it.
    fn prompts(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let lane = self.removing.and_then(|track_id| {
            let tracks = self.global.tracks().borrow();
            let track = tracks.get(&track_id)?;

            // What it costs, counted rather than described: a lane with nothing
            // on it is a row going away, and one with six takes is six takes.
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
            // **How many of them are the last on their recording**, which is the
            // part that cannot be undone by making it again: everything else
            // here is a row, and a row the undo history can put back.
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
    ///
    /// Which is what says whether removing it takes the audio with it: a file is
    /// deleted once nothing names it (`tracks::store::reap`), and no recorded
    /// file is ever rewritten, so this is the one removal here that cannot be
    /// undone by making the thing again.
    fn is_only_take(&self, snippet_id: SnippetId) -> bool {
        let tracks = self.global.tracks().borrow();

        let Some(recording) = tracks
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == snippet_id)
            .map(|s| s.recording_id)
        else {
            return false;
        };

        tracks
            .values()
            .flat_map(|t| t.snippets.values())
            .filter(|s| s.recording_id == recording)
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
        let end = snippet.at.saturating_add(snippet.len);
        let icon = |name: &'static str| html! { <span class={classes!("icon", name)} /> };

        // The widths that do not agree, if they do not. Which way the fold would
        // go falls out of them, so the menu below can name the one case this is
        // rather than offering both and asking.
        let track_id = track.id;
        let fold = track.fold;
        let widths = self.widths(track, snippet);
        let mismatch = widths.and_then(|_| self.mismatch(track, snippet));

        // Named for the case rather than for the setting. Which way it goes is
        // decided by the two widths, so a menu offering "fold" and "spread"
        // would be handing you the arithmetic back.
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

        // **Which recording this take plays, and how many takes play it.**
        //
        // A take is a *stretch* of a recording rather than a copy of one, so one
        // file can be under several: a cut leaves two takes over one recording
        // and a copy makes a third, none of which touches a byte of audio. That
        // is invisible on the surface and it is exactly what you need to know
        // before removing one — a take with company is a row going away, and the
        // last take on a recording takes the audio with it (`tracks::store::reap`).
        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recordings.get(&snippet.recording_id);

        let takes = self
            .global
            .tracks()
            .borrow()
            .values()
            .flat_map(|t| t.snippets.values())
            .filter(|s| s.recording_id == snippet.recording_id)
            .count();

        html! {
            <ContextMenu
                icon="map-pin"
                prompt={self.l10n.text("tracks-take-menu")}
                at={aimed.point()}
                on_close={link.callback(|()| Msg::MenuFor(None))}
            >
                // **What this take is, as three things rather than a sentence.**
                //
                // The name of the file, how many takes are playing it, and the
                // way to get at it from outside livemix. They were one dimmed
                // line of prose with a middle dot in it, which read as a caption
                // and could not be told apart from the hints around it — and the
                // name, which is the one thing here somebody actually wants to
                // *take away*, was the least legible part of it.
                //
                // `<data>` is the element for a value that means something to a
                // machine as well as to a reader, which is exactly what a
                // filename in a directory is; `<bullet>` is livemix's own, for
                // the reason `<block>` and `<row>` are. See `.menu-identity`.
                if let Some(recording) = recording {
                    <div class="menu-identity">
                        <data
                            class="fill"
                            data-test="take-recording"
                            value={recording.file.clone()}
                            title={self.take_path(recording)}
                        >
                            {recording.file.clone()}
                        </data>

                        // **Its own field, not a clause.** How many takes play
                        // one recording is invisible on the surface and is
                        // exactly what you need before removing one: a take with
                        // company is a row going away, and the last take on a
                        // recording takes the audio with it.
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
                    </div>
                }

                // **What the file holds, read and not set.** It is a fact about
                // the file: livemix wrote it, or somebody brought it in, and
                // either way the audio on the disk is what it is. What is worth
                // having on screen is the comparison — this against what the
                // lane records, and against the graph — which is why both are
                // drawn with the same component.
                if let Some(recording) = recording {
                    {self.rate_note(recording)}

                    <span class="form-hint">{self.l10n.text("tracks-take-audio")}</span>
                    <Format
                        rate={recording.rate}
                        channels={recording.channels}
                        format={recording.format}
                        test="take-format"
                    />
                }

                // **What is wrong with it, and the two ways out.** First,
                // because a take that will not play is what you opened this to
                // find out about — and because the strategies are the only
                // things here that are not about a take that is working.
                //
                // Named for the case rather than for the setting: which way the
                // fold goes is decided by the two widths, so a menu offering
                // "fold" and "spread" would be asking you to work out which one
                // this is. It says the one it is.
                if let Some(mismatch) = mismatch {
                    <span class="form-hint" data-test="take-mismatch">{mismatch}</span>
                    <div class="menu-list">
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
                    </div>
                }

                // **Whether this take is heard at all**, which is the take's own
                // switch and not the lane's: a lane holds a stack of them, and
                // one being in the way of another is the ordinary reason to
                // reach for this. Silencing it stops the file being read rather
                // than pulling a fader down, so a muted take costs nothing.
                //
                // First among the acts, because it is the one that is pressed
                // and pressed again while listening — the others are edits.
                <span class="form-hint">{self.l10n.text("tracks-menu-heard")}</span>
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

                // **The same buttons a lane's menu wears**, and for the same
                // reason: a glyph and a word or two, with the sentence saying
                // what it does behind the hover where a sentence belongs. As
                // rows of prose these were a wall to read for two acts and a
                // reorder, and nothing on them said which was which at a glance.
                <span class="form-hint">{self.l10n.text("tracks-menu-playhead")}</span>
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
                // **Where this take sits among the ones it is drawn over.** The
                // gesture is to drag it there, which is what a hand reaches for
                // and what says on the way what the result will be; this is the
                // same edit for a hand that would rather press something, and it
                // is here rather than in the bar because it is a thing said to
                // one take.
                //
                // Absent, not dimmed, when there is nothing to be on top of —
                // which for a lane holding one take is always, and a lane holding
                // one take is most lanes.
                if self.can_restack(1) || self.can_restack(-1) {
                    <span class="form-hint">{self.l10n.text("tracks-menu-stack")}</span>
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
    ///
    /// Called when the model moves — not from `view`, which redraws sixty times
    /// a second with the meters and is not allowed to record that it has asked.
    /// That is also the right cadence: a take being recorded restates its length
    /// four times a second, so the waveform grows with it.
    ///
    /// `asking` is one ask in flight per take. A take being recorded grows four
    /// times a second, so without it every one of those updates would put
    /// another request on the wire for a tail the one already out is about to
    /// bring back.
    fn want_peaks(&mut self, ctx: &Context<Self>) {
        // **Nothing is asked about the take under the hand.** A resize from the
        // left moves `offset` on every pointer event, so this would ask again
        // dozens of times across one gesture. What is drawn meanwhile is the
        // summary already held, placed against the take's own offset — which is
        // exact for whatever it covers, since a summary says where in the
        // recording it begins.
        let dragging = match self.pressed {
            Some(Gesture::Edge { snippet, .. }) => Some(snippet),
            _ => None,
        };

        let bucket = api::peak_bucket(self.want_bucket());
        let mut wanted = Vec::new();

        {
            let tracks = self.global.tracks().borrow();

            for track in tracks.values() {
                for snippet in track.snippets.values() {
                    // **One ask in flight per take, and no exceptions.** A
                    // request that is still out is answered in order, so the way
                    // to ask about a stretch that has since changed is to wait
                    // for it and ask then — which is what `Msg::Peaks` does. A
                    // second request fired over the top of the first was two
                    // answers racing for one summary.
                    if self.asking.contains(&snippet.id) || Some(snippet.id) == dragging {
                        continue;
                    }

                    let ask = self.ask_for(snippet, bucket);

                    // **Nothing is asked twice.** The whole of what stops this
                    // being a request loop: an answer that came back short — a
                    // take with no audio, a coarse bucket the recorder has not
                    // filled yet — leaves the ask unchanged, so it is not asked
                    // again until something about it moves. What can move is in
                    // `Ask` and nothing else: the stretch the take plays, the
                    // resolution the zoom wants, and the window on screen.
                    if self.drawn.get(&snippet.id) == Some(&ask) {
                        continue;
                    }

                    // A take entirely off screen is not drawn, so there is
                    // nothing to fetch for it. Recorded all the same, so that
                    // scrolling back to it asks once rather than every tick.
                    if ask.to <= ask.from {
                        self.drawn.insert(snippet.id, ask);
                        continue;
                    }

                    // Whether this carries on from what is held; see
                    // [`continues`]. The summary has to be at the asked-for
                    // resolution as well, which is a fact about what is *held*
                    // rather than about either ask.
                    let held = self.peaks.get(&snippet.id);

                    let carries_on = self.drawn.get(&snippet.id).is_some_and(|was| {
                        continues(was, &ask) && held.is_some_and(|p| p.bucket == ask.bucket)
                    });

                    let from = match (carries_on, held) {
                        (true, Some(held)) => (held.first + held.len()) as u32,
                        _ => ask.from,
                    };

                    if from >= ask.to {
                        self.drawn.insert(snippet.id, ask);
                        continue;
                    }

                    wanted.push((snippet.id, ask, from));
                }
            }
        }

        for (snippet_id, ask, from) in wanted {
            self.asking.insert(snippet_id);

            // What this ask is *for*, so that a later cut, zoom or scroll can
            // tell that the answer no longer describes what is on screen.
            self.drawn.insert(snippet_id, ask);

            let on_peaks = ctx
                .link()
                .callback(move |tail| Msg::Peaks(snippet_id, tail));

            self.global
                .snippet_peaks(snippet_id, from, ask.to, ask.bucket, on_peaks);
        }
    }

    /// How many frames one drawn column of a waveform is worth at this zoom.
    ///
    /// The whole view divided by the most columns worth drawing across it. That
    /// is what decides which resolution of the summary a lane asks for, and it
    /// is a property of the *zoom* rather than of any take: two takes on screen
    /// together are drawn against the same ruler, so they are drawn from the
    /// same resolution.
    fn want_bucket(&self) -> u32 {
        let frames = self.span * self.rate() / VIEW_COLUMNS;
        frames.max(1.0).min(f64::from(u32::MAX)) as u32
    }

    /// What a take's waveform is wanted at: which stretch it plays, at what
    /// resolution, and which window of it is on screen.
    ///
    /// **The window is why this exists.** A take longer than the view is drawn
    /// through a hole, and at five seconds across that hole is a sliver of an
    /// hour-long recording — so asking for the whole take at a resolution chosen
    /// for the sliver is a hundred megabytes to draw two thousand columns. The
    /// margin either side is what keeps a small scroll from being a re-fetch.
    fn ask_for(&self, snippet: &Snippet, bucket: u32) -> Ask {
        let rate = self.rate();
        let at = snippet.at as f64 / rate;

        let near = ((self.start - self.span * VIEW_MARGIN) - at).max(0.0) * rate;
        let far = ((self.start + self.span * (1.0 + VIEW_MARGIN)) - at).max(0.0) * rate;

        let stride = u64::from(bucket.max(1));
        let len = snippet.len;

        let from = (near as u64).min(len) / stride;
        let to = (far as u64).min(len).div_ceil(stride);

        Ask {
            offset: snippet.offset,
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
    ///
    /// **Muted, or soloed out**: soloing a lane is muting the others, so a lane
    /// that is not soloed while another is is as silent as one somebody muted —
    /// and the surface has no business drawing those two states differently,
    /// since what a listener is asking is which lanes they can hear. Resolved
    /// here rather than on the server for the same reason the mixer resolves its
    /// own solo where it draws: it is a question about the run as a whole, and
    /// the run is to hand.
    fn silenced(&self, tracks: &ById<TrackId, Track>, track: &Track) -> bool {
        track.muted || (!track.soloed && tracks.values().any(|t| t.soloed))
    }

    /// This lane's level and its two switches, as `set_track_state` takes them.
    ///
    /// Read together because they are sent together: the request is knob-rate
    /// and carries all three, so one pressed on its own has to restate the
    /// other two from the model rather than from whatever this surface last
    /// drew.
    fn track_state(&self, track_id: TrackId) -> Option<(f32, bool, bool)> {
        let tracks = self.global.tracks().borrow();
        let track = tracks.get(&track_id)?;
        Some((track.gain, track.muted, track.soloed))
    }

    /// The strip a track taps, named.
    ///
    /// A lane with no tap says so: it is a real state — its strip has gone, or
    /// it has been disconnected by hand — and it is holding takes that are
    /// waiting to be pointed at something. Drawn as a name rather than left
    /// blank, because a lane with nothing written on it reads as one that has
    /// not loaded.
    fn source_name(&self, track: &Track) -> String {
        let Some(target) = track.target else {
            return self.l10n.text("tracks-source-none").to_string();
        };

        self.strip_name(target)
    }

    /// How wide the strip a lane is heard through is, if this copy knows.
    ///
    /// The *feed*, which is the tap until somebody says otherwise; see
    /// [`state::Track::feeds`]. `None` for a lane pointed nowhere, or at a strip
    /// this browser has not been told about — neither of which is a mismatch, and
    /// drawing one red would be the surface reporting a fault it cannot see.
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
    ///
    /// **One rule, asked in one place**, because three surfaces read it — the
    /// class that paints a take red, the sentence that says why, and the menu
    /// that offers the fold. A take drawn red whose menu offers nothing, or a
    /// menu offering a fold for a take that fits, are each the surface
    /// disagreeing with itself.
    ///
    /// `None` for a lane pointed nowhere, or at a strip this browser has not
    /// been told about, or for a take whose recording it has not been told
    /// about: none of those is a mismatch, and reporting a fault this copy
    /// cannot see is worse than reporting none.
    fn widths(&self, track: &Track, snippet: &Snippet) -> Option<(usize, usize)> {
        let feed = self.feed_width(track)?.max(1);

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let take = usize::from(recordings.get(&snippet.recording_id)?.channels.max(1));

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
    ///
    /// **Always a channel**, never *Back where it is recorded*: which of the two
    /// facts you are looking at is said by the glyph beside the name, and by the
    /// picker, where it is a choice among the channels rather than a reading.
    fn feed_name(&self, track: &Track) -> String {
        // **The channel, even when nobody has said which.** A lane with no feed
        // of its own is heard where it is recorded, and this said exactly that —
        // *Back where it is recorded*, which is the answer to a question the
        // reader did not ask. What they are asking is which channel, and
        // `Track::feeds` already knows: it is the one place either side of the
        // wire resolves the tap into the feed.
        //
        // The glyph beside it is what says it is following rather than pointed,
        // and the picker still offers *Back where it is recorded* as the choice,
        // since there it is a choice among the channels rather than a reading.
        match track.feeds() {
            Some((target, _)) => self.strip_name(target),
            None => self.l10n.text("tracks-source-none").to_string(),
        }
    }

    /// What one strip is called.
    /// Show this much of the timeline, keeping whatever `ZoomFocus` says still.
    ///
    /// The same hold the wheel takes, said once: a span set from the menu and a
    /// span reached by spinning are one thing, and a stop that snapped the view
    /// back to the start would be the one way of zooming that loses your place.
    fn set_span(&mut self, span: f64) {
        let next = span.clamp(MIN_SPAN, MAX_SPAN);

        if next == self.span {
            return;
        }

        // Worked out before the span changes, for the reason `Msg::Zoom` does
        // it there: after the change the old span is gone and there is nothing
        // left to say where the held point was.
        let playhead = self.playhead();
        let held = ((playhead - self.start) / self.span).clamp(0.0, 1.0);

        self.span = next;
        self.focus_view(playhead, held);
    }

    /// Where the last take on any lane ends, in frames.
    ///
    /// **The end of the material, not the end of the view**, which is what a fit
    /// is fitting to. The same question `TransportBar::last_take` asks of the
    /// same model, and zero for a session with nothing on it.
    fn last_take(&self) -> u64 {
        self.global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .map(|snippet| snippet.at.saturating_add(snippet.len))
            .max()
            .unwrap_or(0)
    }

    /// How far one lane is from another down the column, as a delta
    /// `reorder_track` takes.
    ///
    /// Read off the run rather than carried with the drag, for the reason the
    /// mixer reads its own: what is on screen is the order, a drag moves nothing
    /// until it is dropped, and a distance measured when the drag began is one
    /// that another browser can invalidate while it is in the air.
    fn lane_distance(&self, source: TrackId, landing: TrackId) -> Option<i32> {
        let tracks = self.global.tracks().borrow();

        let at = |id: TrackId| tracks.values().position(|t| t.id == id);

        let from = at(source)?;
        let to = at(landing)?;

        (from != to).then(|| to as i32 - from as i32)
    }

    /// What colour a strip is drawn in, wherever a lane names it.
    ///
    /// A lane is *about* one channel, and what tells one channel from the next
    /// on a mixer is its colour — so a menu naming three of them in words alone
    /// was asking the reader to match names against a surface that tells them
    /// apart by band. The strip's own `Style`, so a lane's swatch and the band
    /// on the strip it records cannot come to disagree.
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
    ///
    /// Nothing for a strip nobody has coloured, and nothing for a lane pointed
    /// nowhere: a swatch drawn in the never-chosen colour is a transparent hole
    /// where a reader is looking for a colour, which says *this one has none* in
    /// the same shape as *this one is missing*.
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
    ///
    /// **The `File` goes as the request body untouched**, which is the whole
    /// reason this is an `XMLHttpRequest` and not something that reads the file
    /// first: the browser streams it out of wherever it already is, so an import
    /// of half a gigabyte costs this side nothing. Reading it into wasm memory
    /// to hand it straight back would be that much again, in a heap that has to
    /// grow to hold it.
    ///
    /// A request body rather than a message, for the reason an export is a
    /// response: a WAV somebody is adding to a lane has no business travelling
    /// down the socket the faders are on. See the `/tracks/import` route.
    ///
    /// **Nothing is done with the reply on success**, and that is not laziness:
    /// a take is a *creation*, so the server reports it unattributed and this
    /// browser hears about it through the same door every other browser does.
    /// There is nothing here that a reply could tell it sooner.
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

        // The one thing worth hearing back. A refusal is the interesting case —
        // a file that is not a WAV, or one in a format livemix has no branch to
        // read — and it is the only one where nothing appears on the timeline to
        // say what happened.
        let errors = self.errors.clone();
        let watching = request.clone();

        let onload = Closure::<dyn FnMut()>::new(move || {
            if !(200..300).contains(&watching.status().unwrap_or(0)) {
                let detail = watching.response_text().ok().flatten().unwrap_or_default();
                errors.emit(Error::new(Message::Importing, detail));
            }
        });

        request.set_onload(Some(onload.as_ref().unchecked_ref()));

        // Handed to the browser to keep alive: the request outlives this call,
        // and a closure dropped here is one the callback would reach after it
        // had gone.
        onload.forget();

        if let Err(error) = request.send_with_opt_blob(Some(file)) {
            self.errors
                .emit(Error::new(Message::Importing, format!("{error:?}")));
        }
    }

    /// Ask the browser to save the lanes the selection is on, or every lane if
    /// nothing is selected.
    ///
    /// The lanes rather than the takes, because what is exported is a lane
    /// *rendered*: a take on its own is already a file on the disk, and asking
    /// for a rendering of one is asking for a copy of it. A selection spanning
    /// three lanes therefore exports three, which is the same rule as before
    /// said over a set.
    ///
    /// A navigation rather than a message, because a download *is* a response:
    /// see the `/tracks/export` route. Whichever tracks are named, the server
    /// renders each one's whole timeline and hands back a WAV, or a zip when
    /// there is more than one.
    fn export(&self, takes: bool) {
        let tracks = self.global.tracks().borrow();
        let mut query = String::new();

        let mut push = |key: &str, id: String| {
            query.push(if query.is_empty() { '?' } else { '&' });
            query.push_str(key);
            query.push('=');
            query.push_str(&id);
        };

        // Takes, when that is what was asked for and something is selected.
        // A take exports as its own stretch of the recording; a lane exports as
        // its whole timeline rendered. They are two different questions about
        // the same selection, which is why there are two buttons rather than one
        // that guesses.
        if takes && !self.selected.is_empty() {
            // In the order they sit rather than the set's own, so a zip of six
            // takes unpacks in the order they were picked out of.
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
            // The lanes the selection is on, or every lane when nothing is
            // selected.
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

        // Left to the browser's own download handling: the response carries a
        // `Content-Disposition`, so navigating to it saves rather than
        // replacing the page.
        let _ = window
            .location()
            .set_href(&format!("/tracks/export{query}"));
    }
}

/// How much of the timeline is on screen, said in whichever unit reads.
///
/// Seconds under a minute and minutes over it, to one decimal where the number
/// is small enough for the decimal to mean something. The zoom is continuous, so
/// this lands on values like `1.4m` — which is the honest reading, and better
/// than rounding to a stop that is not where the view actually is.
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
///
/// Takes a [`MouseEvent`] and is handed a `DragEvent` by deref: a drop lands at
/// a point on the element exactly as a click does, and the two are the same
/// question.
/// How far down an element's *content* the pointer is, in pixels.
///
/// The other axis of [`fraction_of`], measured the same way and for the same
/// reason: `client_y` is viewport-relative, and the element is measured rather
/// than the event asked, because Yew's delegated dispatch makes `current_target`
/// whatever the listener happens to be mounted on.
///
/// **Pixels rather than a fraction, and content rather than box.** Lanes are
/// each their own height and the column scrolls, so a fraction of what is on
/// screen says nothing about which lane it fell in — a sweep across the third
/// lane picked out the first. Pixels down the scrolled content is the one
/// coordinate the lanes can actually be laid out along, and it is the one the
/// component already knows every lane's extent in.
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
    ///
    /// A reading that grew a field as it passed an hour would be a clock that
    /// changes width while it runs, and — worse on a ruler, where readings are
    /// compared down a column — one where `1:01` means two different things an
    /// hour apart.
    #[test]
    fn a_reading_always_carries_its_hours() {
        assert_eq!(timecode(0.0), "0:00:00.000");
        assert_eq!(timecode(1.5), "0:00:01.500");
        assert_eq!(timecode(61.25), "0:01:01.250");
        assert_eq!(timecode(600.0), "0:10:00.000");
        assert_eq!(timecode(3661.5), "1:01:01.500");
    }

    /// **What a waveform is fetched for, and what makes it be fetched again.**
    ///
    /// The whole of the asking rule is that an [`Ask`] which has not changed is
    /// not made again, so what belongs in one is exactly the questions whose
    /// answers differ — and no more, or a take is re-fetched for a reason that
    /// does not change what comes back.
    #[test]
    fn a_waveform_is_asked_for_again_only_when_something_moved() {
        use super::Ask;

        let base = Ask {
            offset: 100,
            len: 500,
            bucket: 64,
            from: 0,
            to: 8,
        };

        // Still being recorded, or pulled longer by its right edge: the same
        // window at the same resolution, reaching further. Different, because
        // there is more to fetch — and the far end alone moved, which is what
        // `want_peaks` reads as a tail rather than a replacement.
        assert_ne!(
            base,
            Ask {
                len: 900,
                to: 14,
                ..base
            }
        );

        // Either edge pulled from the left moves `offset`, which is a different
        // stretch of the recording however long it now is.
        assert_ne!(
            base,
            Ask {
                offset: 150,
                len: 450,
                ..base
            }
        );

        // Zoomed: the same take, wanted at a coarser resolution, and the window
        // counted in that resolution's buckets.
        assert_ne!(
            base,
            Ask {
                bucket: 512,
                to: 1,
                ..base
            }
        );

        // Scrolled past its head: a later window of the same take.
        assert_ne!(base, Ask { from: 4, ..base });

        // And nothing having moved is the case that must *not* ask, since an
        // answer that came back short leaves this untouched.
        assert_eq!(base, Ask { ..base });
    }

    /// **A take that got shorter is a different question, not a shorter answer
    /// to the same one.**
    ///
    /// A continuation keeps what is held and fetches the tail, which is what
    /// makes watching a take grow cost a tail rather than a copy. Everything
    /// else has to *replace*: the head of a cut and an edge pulled in match on
    /// every other count, and read as continuations they left the summary
    /// describing audio the take no longer plays — drawn at the resolution the
    /// whole take had, so cutting one changed nothing on screen.
    #[test]
    fn only_a_take_that_grew_at_its_far_end_carries_on() {
        use super::{Ask, continues};

        let base = Ask {
            offset: 100,
            len: 500,
            bucket: 64,
            from: 0,
            to: 8,
        };

        // Recording, or an edge pulled outward: the far end alone, outwards.
        let grown = Ask {
            len: 900,
            to: 14,
            ..base
        };

        assert!(continues(&base, &grown));

        // Cut in half, or an edge pulled in. The same window, the same
        // resolution, the same stretch of the recording — and less of it.
        let cut = Ask {
            len: 250,
            to: 4,
            ..base
        };

        assert!(!continues(&base, &cut));

        // The tail of a cut, which is a stretch beginning somewhere else.
        assert!(!continues(
            &base,
            &Ask {
                offset: 350,
                len: 250,
                ..base
            }
        ));

        // Zoomed, and scrolled: neither is a tail of what is held.
        assert!(!continues(
            &base,
            &Ask {
                bucket: 512,
                to: 1,
                ..base
            }
        ));
        assert!(!continues(&base, &Ask { from: 4, ..base }));

        // Nothing moved at all, which is a continuation of length zero and is
        // exactly what stops this being a request loop.
        assert!(continues(&base, &base));
    }

    /// **A selection dragged past the start stops as one.**
    ///
    /// The transport has no negative time, so something gives — and it is the
    /// delta rather than each take. Saturating per take let the rest go on
    /// sliding after the leftmost had stopped, which closes the gaps between
    /// them: the arrangement destroyed by the gesture that moves it.
    #[test]
    fn a_selection_dragged_past_the_start_keeps_its_shape() {
        use super::held_delta;

        // Three takes a bar apart, the earliest at 1000.
        let takes = [1_000u64, 2_000, 3_000];
        let earliest = 1_000;

        // Dragged 400 back: nothing is in the way.
        let delta = held_delta(-400, earliest);
        assert_eq!(delta, -400);

        let moved: Vec<u64> = takes
            .iter()
            .map(|&at| at.saturating_add_signed(delta))
            .collect();
        assert_eq!(moved, vec![600, 1_600, 2_600]);

        // Dragged 5000 back, which is further than the earliest can go. It stops
        // at zero, and so does everything with it.
        let delta = held_delta(-5_000, earliest);
        assert_eq!(delta, -1_000, "as far as the earliest take may travel");

        let moved: Vec<u64> = takes
            .iter()
            .map(|&at| at.saturating_add_signed(delta))
            .collect();
        assert_eq!(moved, vec![0, 1_000, 2_000]);

        // The distances are what had to survive, and they did.
        assert_eq!(moved[1] - moved[0], takes[1] - takes[0]);
        assert_eq!(moved[2] - moved[1], takes[2] - takes[1]);

        // Forward is never held: there is no far end to run out of.
        assert_eq!(held_delta(9_000, earliest), 9_000);
    }

    /// **Pulling an edge moves that edge and nothing else.**
    ///
    /// The invariant a resize is read by: the end you are not holding stays
    /// where it is. A left edge that moved the take instead of cutting into it
    /// would keep its length, which is what this rules out.
    #[test]
    fn resizing_moves_only_the_edge_being_pulled() {
        use super::resized;

        // A take at 1000, playing 500..1500 of its recording.
        let (at, offset, len) = (1_000u64, 500u64, 1_000u64);

        // The left edge, pulled right: less is played, and the *right* edge
        // stays exactly where it was.
        let (a, o, l) = resized(false, 200, at, offset, len);
        assert_eq!(a, 1_200, "the take now begins later");
        assert_eq!(o, 700, "further into the recording, by the same amount");
        assert_eq!(l, 800, "and is shorter, which is the whole point");
        assert_eq!(a + l, at + len, "the far edge did not move");

        // The left edge, pulled left: more is played, from earlier.
        let (a, o, l) = resized(false, -300, at, offset, len);
        assert_eq!((a, o, l), (700, 200, 1_300));
        assert_eq!(a + l, at + len, "and still the far edge did not move");

        // Further left than the recording goes simply stops.
        let (a, o, l) = resized(false, -9_000, at, offset, len);
        assert_eq!(o, 0, "at the start of the recording");
        assert_eq!(a, 500, "and the take begins where that puts it");
        assert_eq!(a + l, at + len);

        // The right edge, which touches neither of the other two numbers.
        let (a, o, l) = resized(true, 400, at, offset, len);
        assert_eq!((a, o, l), (1_000, 500, 1_400));

        let (a, o, l) = resized(true, -9_000, at, offset, len);
        assert_eq!((a, o), (1_000, 500), "the near edge never moves");
        assert_eq!(l, 1, "and a take is never pulled inside out");
    }

    /// **Every reading is on a grid line, and there are never more than fit.**
    ///
    /// A ruler whose numbers fall between the lines a take lands on is one you
    /// have to read twice to place anything. Where the grid is finer than there
    /// is room for, the step is a *multiple* of it — fewer readings than lines,
    /// but every reading still on one.
    #[test]
    fn ruler_readings_land_on_grid_lines() {
        /// The step the ruler would use, as `Tracks::ruler_grid` computes it.
        fn step(grid: f64, span: f64, count: usize) -> Option<f64> {
            let per = (span / grid / count as f64).ceil().max(1.0);
            let step = grid * per;
            (step <= span).then_some(step)
        }

        // A one-second grid over ten seconds, with room for ten readings: every
        // line gets one.
        assert_eq!(step(1.0, 10.0, 10), Some(1.0));

        // The same grid over a minute: one every six lines, and still a whole
        // number of them.
        let s = step(1.0, 60.0, 10).unwrap();
        assert_eq!(s, 6.0);
        assert!((s / 1.0).fract() < 1e-9, "a whole number of grid lines");

        // A quarter-second grid over ten seconds is forty lines, so one reading
        // every fourth of them — ten readings, which is exactly the room there
        // is.
        let s = step(0.25, 10.0, 10).unwrap();
        assert_eq!(s, 1.0);
        assert!((s / 0.25 - 4.0).abs() < 1e-9);

        // Never more readings than there is room for.
        for (grid, span) in [(0.1, 10.0), (0.25, 3.0), (1.0, 3_600.0), (5.0, 12.0)] {
            let s = step(grid, span, 10).unwrap();
            assert!(span / s <= 10.0 + 1e-9, "{grid} over {span} gave {s}");
            assert!((s / grid).fract() < 1e-9, "and is a whole number of lines");
        }

        // A grid coarser than the view puts nothing on screen, so the ruler
        // divides the view evenly instead.
        assert_eq!(step(30.0, 10.0, 10), None);
    }

    /// **A ruler shows as many readings as fit and no more.**
    ///
    /// A timecode is eleven characters whatever it says, so this is only ever
    /// "how many of those fit" — and it is bounded at both ends: two is the
    /// least that says which way time runs, and past ten a ruler is a scale
    /// rather than a row of numbers however wide the window is.
    #[test]
    fn a_ruler_shows_as_many_readings_as_fit() {
        use super::{MAX_TICKS, ruler_ticks};

        assert_eq!(ruler_ticks(0.0), MAX_TICKS, "unmeasured draws the full set");
        assert_eq!(ruler_ticks(-1.0), MAX_TICKS, "and so does nonsense");

        assert_eq!(ruler_ticks(60.0), 2, "never fewer than two");
        assert_eq!(ruler_ticks(400.0), 4);
        assert_eq!(ruler_ticks(4_000.0), MAX_TICKS, "never more than ten");

        // Never decreasing as the window widens, which is what stops widening
        // a window from *losing* a reading.
        let mut was = 0;

        for width in (1..4_000).step_by(7) {
            let count = ruler_ticks(f64::from(width));
            assert!(count >= was, "{count} at {width}, after {was}");
            was = count;
        }
    }

    /// **The rows a lane stacks its takes into.**
    ///
    /// One arithmetic used twice — the lane draws from it and the rubber band
    /// measures against it — so it is worth pinning down. Takes that do not
    /// overlap share a row however many there are; takes that do get a row
    /// each, in the order the audio side walks them, so row 0 holds the take
    /// that is heard.
    #[test]
    fn takes_that_overlap_get_a_row_each() {
        use api::{RecordingId, SnippetId};

        use super::{placed_at, stack};
        use crate::state::Snippet;

        let take = |id: u64, at: u64, len: u64, ord: u32| Snippet {
            id: SnippetId::new(id),
            recording_id: RecordingId::new(1),
            at,
            offset: 0,
            len,
            ord,
            recording: false,
            muted: false,
        };

        // Three in a row, none touching: one row.
        let a = take(1, 0, 100, 0);
        let b = take(2, 100, 100, 0);
        let c = take(3, 200, 100, 0);
        let (placed, stacked) = stack(vec![placed_at(&a), placed_at(&b), placed_at(&c)]);

        assert_eq!(stacked, 1, "nothing overlaps, so nothing has to stack");
        assert!(placed.iter().all(|&(_, row)| row == 0));

        // Two over one stretch: two rows, and the higher `ord` is on top.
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

        // A third that clears both goes back in row 0 rather than growing the
        // stack: the rows are packed.
        let clear = take(3, 400, 100, 0);
        let (_, stacked) = stack(vec![placed_at(&under), placed_at(&over), placed_at(&clear)]);

        assert_eq!(stacked, 2, "packed, not one row per take");
    }

    /// **A take dragged up or down its stack lands where the hand aimed it.**
    ///
    /// The run counts upwards to the top of the stack, and only the takes this
    /// one is drawn *over* are places it can be put — so the push is measured
    /// against those and skips whatever else happens to stand between them.
    #[test]
    fn a_take_is_pushed_past_the_takes_it_covers() {
        use super::pushed_to;

        // Two takes over the same stretch, this one under the other, with an
        // unrelated take standing between them in the run — dragged to the top,
        // it has to clear the one it covers rather than moving one place.
        assert_eq!(pushed_to(&[7], 5, 0), 2);

        // And back down again, which has to be exactly the other way: a gesture
        // pulled back the way it came puts everything back.
        assert_eq!(pushed_to(&[3], 5, 1), -2);

        // Where it already is.
        assert_eq!(pushed_to(&[7], 5, 1), 0);
        assert_eq!(pushed_to(&[3], 5, 0), 0);

        // Three deep: one above and one below, aimed at each of the three places
        // in turn.
        assert_eq!(pushed_to(&[2, 8], 5, 0), 3, "above both");
        assert_eq!(pushed_to(&[2, 8], 5, 1), 0, "between them, where it is");
        assert_eq!(pushed_to(&[2, 8], 5, 2), -3, "below both");

        // A take covering nothing has nowhere to be put, whatever the hand does.
        assert_eq!(pushed_to(&[], 5, 0), 0);
        assert_eq!(pushed_to(&[], 5, 3), 0);
    }

    /// **End is where the material stops, not where the view does.**
    ///
    /// Taken across every lane, because a tape has one end however many lanes
    /// it has — and it is the far edge of the take, not its start, since what a
    /// hand wants after a pass is somewhere it can carry on from.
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
