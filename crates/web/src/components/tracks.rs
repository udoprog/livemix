//! Every recording track, as lanes of takes against one ruler.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use api::{Insertion, SnippetId, TrackId, TrackTarget, TransportCommand};
use sockel::{Gap, stack};
use wasm_bindgen::JsCast;
use yew::prelude::*;

use musli_web::web03::prelude::*;

use crate::Global;
use crate::class;
use crate::components::{
    BarHost, Block, ConfigTarget, ControlAddress, Grab, GridMenu, NameField, Note, NoteKey,
    PianoRoll, Pitch, QuantizeMenu, Readout, RollBand, Rotary, Swatch, TrackPlayback, TrackSource,
    Waveform, block_row, quantize_label, timecode,
};
use crate::ctx::link_ctx;
use crate::gain;
use crate::l10n::{Phrases, args};
use crate::state::{
    ById, Change, GlobalSamples, Listener, Peaks, PeaksTail, Recording, Snippet, Track,
    player_target, reordered,
};

use crate::components::seam::Seamed;
use crate::components::{Confirm, Format, MidiFormat};
use crate::error::{Error, ErrorSink, Message};
use crate::ui::{
    ContextMenu, MenuItem, MenuRow, OpenWindows, SizeWatch, TakeFolder, TakeLocation, Ticker,
    is_typing, now_ms, press,
};

mod editor;
mod lane;
mod menus;
mod mismatch;
pub(crate) use mismatch::{Boundary, MismatchPolicy};
mod notes;
mod project;
mod takes;
mod transport;
mod view;
mod waveform;

use self::editor::Editing;
use self::notes::{NoteBand, NoteDrag, Roll, RollBox, VELOCITY_STEP};
pub(crate) use self::transport::{follow_padding_fraction, follow_target};
use self::waveform::RetrySchedule;
pub(crate) use self::waveform::{ASKING_TIMEOUT_MS, continuation_from};

/// How much of the timeline is on screen, in seconds, before anything is
/// zoomed.
const DEFAULT_SPAN: f64 = 60.0;

/// The closest the timeline zooms in, in seconds across.
const MIN_SPAN: f64 = 5.0;

/// The furthest it zooms out. Not "indefinitely" — a fit or a zoom still has to
/// land on a finite, storable number — but a week is wider than any real
/// session or take runs, so nothing legitimate is ever cut short by it.
const MAX_SPAN: f64 = 604_800.0;

/// What one notch of the wheel multiplies or divides the span by.
const ZOOM_STEP: f64 = 1.25;

/// The spans the zoom menu offers, in seconds. Stops past a day are not
/// offered here even though [`MAX_SPAN`] reaches further: a fit still reaches
/// a longer session, but a preset that wide is not a reading anybody chooses
/// by hand.
const ZOOM_STOPS: [f64; 9] = [
    5.0, 15.0, 60.0, 300.0, 900.0, 3600.0, 14_400.0, 43_200.0, 86_400.0,
];

/// How much more than the material a fit shows.
const FIT_MARGIN: f64 = 1.05;

/// The column budget a waveform is fetched at before the ruler has reported
/// its own measured width -- see [`Tracks::want_bucket`], which otherwise
/// derives it from that width and the device pixel ratio.
const VIEW_COLUMNS: f64 = 2048.0;

/// How much either side of the view a waveform is fetched for, as a share of the
/// view.
const VIEW_MARGIN: f64 = 0.25;

/// The padding kept around the playhead while following, as a share of the
/// timeline surface width on each side.
const FOLLOW_PADDING: f64 = 0.10;

/// The widest the padding share is allowed to grow to, so widening it for a
/// narrow pane never eats the travel room between the two padded edges.
const FOLLOW_PADDING_MAX: f64 = 0.4;

/// The narrowest a follow padding may be, in pixels, before the share is
/// widened to reach it. A padded edge a handful of pixels wide is not
/// something a moving playhead can meaningfully be said to be kept clear of.
const FOLLOW_PADDING_MIN_PX: f64 = 32.0;

/// How tall a lane is before anybody has resized one, in pixels.
const LANE_HEIGHT: u32 = 144;

/// The shortest a lane may be dragged.
const MIN_LANE_HEIGHT: u32 = 48;

/// **How tall a MIDI take has to be drawn before it carries a velocity lane.**
/// The strip takes its room from the roll above it, and a take shorter than this
/// has too few rows left to say anything about pitch - at which point the
/// colour a note is drawn in is the better reading of the two. A lane is
/// stacked as well as resized, so this is measured on the take rather than on
/// the lane.
const VELOCITY_ROOM: u32 = 72;

/// The tallest, so a slip cannot leave one lane filling the window with the rest
/// somewhere below the fold.
const MAX_LANE_HEIGHT: u32 = 480;

/// The heights a lane's menu offers, shortest first: as short as a lane goes,
/// the height it starts at, and twice that.
const LANE_SIZES: [(&str, &str, u32); 3] = [
    (
        "lane-menu-height-small",
        "tracks-height-small",
        MIN_LANE_HEIGHT,
    ),
    (
        "lane-menu-height-medium",
        "tracks-height-medium",
        LANE_HEIGHT,
    ),
    (
        "lane-menu-height-large",
        "tracks-height-large",
        LANE_HEIGHT * 2,
    ),
];

/// How near the playhead a drag has to come to land on it, as a fraction of
/// what is on screen.
const SNAP_NEAR: f64 = 0.005;

/// The most grid lines worth drawing across one view.
const MAX_GRID_LINES: f64 = 200.0;

/// What a strip picker is being opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picking {
    Add,
}

/// **What a press on the timeline means.** Modal, because the three answers
/// want the same gesture: a razor that needed a modifier held would be a razor
/// you cannot use with the hand that is holding the mouse, and the same is true
/// of a brush.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    #[default]
    Hand,
    Cut,
    Paint,
}

/// **What a press on the roll means**, which is the pane's own answer and not
/// the list's.
///
/// **The words are the list's own on purpose.** Drag selects and moves, and
/// paint makes the thing the surface it is on is made of - a take on the
/// lanes, a note in the roll. What a tool is about is the surface it stands
/// over, so the same two words on two bars are two answers to one question
/// rather than one answer serving two.
///
/// The field is still the pane's own: arming the brush to draw a note must not
/// arm the brush that drags out takes on the lanes above. See [`Tool`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RollTool {
    #[default]
    Drag,
    Paint,
}

/// What a press on a note carries: the note, how it was grabbed, and the event.
type NotePress = (NoteKey, Grab, PointerEvent);

/// A lane being dragged up or down the column of heads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LaneDrag {
    source: TrackId,
    landing: Option<TrackId>,
}

/// Which of a track's insertion points is being asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    Tap,
    Feed,
}

/// Whether a track's given point carries audio at all, so a picker can grey on
/// what the channel there is set up to carry - the same reading the strip
/// itself draws from, rather than on what routing is delivering right now.
/// Shared with [`crate::components::config`], whose track settings page holds
/// the actual pickers.
pub(crate) fn point_has_audio(global: &Global, track: &Track, point: Point) -> bool {
    let target = match point {
        Point::Tap => track.target,
        Point::Feed => track.feeds().map(|(target, _)| target),
    };

    match target {
        Some(TrackTarget::Port { id }) => global
            .ports()
            .borrow()
            .get(&id)
            .is_some_and(|port| port.capabilities().audio),
        Some(TrackTarget::Bus { id }) => global
            .buses()
            .borrow()
            .get(&id)
            .is_some_and(|bus| bus.capabilities().audio),
        None => false,
    }
}

/// **Whether the open take player feeds the channel this lane records, past
/// the point the lane records at** -- so arming it would take a recording with
/// none of the player in it.
///
/// A capture at a stage runs before the player injects at that same stage, so a
/// capture only ever hears a player fed in ahead of it. Equal counts as past
/// for that reason. Only audio is asked about: all four points carry the same
/// run of messages, so a lane recording notes is never deaf to a player this
/// way. Shared with [`crate::components::config`], whose track settings page
/// says the same thing in words beside the recording tap.
pub(crate) fn player_feed_past_tap(global: &Global, track: &Track) -> bool {
    let Some((target, feed)) = global.player_feed() else {
        return false;
    };

    track.capture.audio()
        && track.target == Some(target)
        && feed.tap_index() >= track.insertion.tap_index()
}

/// Whether the strip a lane taps offers audio, notes, or both. Shared with
/// [`crate::components::config`], whose track settings page holds the
/// capture-mode picker.
pub(crate) fn capture_offers(global: &Global, track: &Track) -> (bool, bool) {
    track.target.map_or((false, false), |target| {
        target.offers(|id| {
            global
                .ports()
                .borrow()
                .get(&id)
                .map(|port| port.capabilities())
        })
    })
}

/// Resolve endpoint audio width consistently for recording and feed controls.
pub(crate) fn target_width(global: &Global, target: TrackTarget) -> Option<usize> {
    match target {
        TrackTarget::Port { id } => global.ports().borrow().get(&id).map(|p| p.kind.channels()),
        TrackTarget::Bus { id } => global.buses().borrow().get(&id).map(|b| b.kind.channels()),
    }
}

pub(crate) fn boundary_widths(
    global: &Global,
    track: &Track,
    boundary: Boundary,
) -> Option<(usize, usize)> {
    let width = usize::from(track.audio_layout.channels());
    let (from, to) = match boundary {
        Boundary::Tap if track.capture.audio() => (target_width(global, track.target?)?, width),
        Boundary::Feed => (width, target_width(global, track.feeds()?.0)?),
        _ => return None,
    };
    mismatch::audio_mismatch(from, to).then_some((from, to))
}

/// How often, and how many times, to look for a fold choice the settings
/// window has not drawn yet.
const FOCUS_FOLD_MS: i32 = 50;
const FOCUS_FOLD_TRIES: u8 = 20;

/// Bring a track settings window's fold choice for `boundary` into view and
/// focus its chosen answer. `false` while the window has not drawn it yet.
fn focus_fold(boundary: Boundary) -> bool {
    let name = match boundary {
        Boundary::Take => "take",
        Boundary::Tap => "tap",
        Boundary::Feed => "feed",
    };

    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return false;
    };

    let Ok(Some(policy)) = document.query_selector(&format!(
        "[data-test='track-mismatch-policy'][data-boundary='{name}']"
    )) else {
        return false;
    };

    policy.scroll_into_view_with_bool(false);

    if let Ok(Some(choice)) = policy.query_selector(".livemix-active, button")
        && let Ok(choice) = choice.dyn_into::<web_sys::HtmlElement>()
    {
        let _ = choice.focus();
    }

    true
}

/// A take being dragged, and where it would land.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Drag {
    snippet: SnippetId,
    from: u64,
    to: u64,
    from_lane: usize,
    to_lane: usize,
    restack: i32,
    /// Whether dropping copies the carried takes rather than moving them,
    /// which Ctrl held at the last pointer move says.
    copy: bool,
}

/// A library recording currently over a lane, before it becomes a take.
/// The start and length are the same frame values sent by the drop path, so
/// the preview never promises a different placement than releasing would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LibraryDrag {
    recording: api::RecordingId,
    track: TrackId,
    at: u64,
    len: u64,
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
pub(crate) struct Band {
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
    /// A press on a take. Pressed with Ctrl, the take joins the selection at
    /// once so a drag carries it, and a click that never becomes a drag takes
    /// it back out if it was already `selected`.
    Take {
        snippet: SnippetId,
        grab: u64,
        lane: usize,
        extend: bool,
        selected: bool,
    },
    Sweep {
        at: u64,
        y: f64,
    },
    Edge {
        snippet: SnippetId,
        right: bool,
        grab: u64,
        take: Stretch,
        /// Whether this take may be longer than the material it holds, which
        /// notes may be and audio may not; see [`resized`].
        free: bool,
    },
    Pan {
        from: f64,
        start: f64,
    },
    /// A stretch being dragged out on `lane` for a take that has not been
    /// recorded. `from` and `to` are frames, in the order they were pressed and
    /// dragged rather than in order.
    Paint {
        lane: usize,
        from: u64,
        to: u64,
    },
}

/// What fits in a lane head at a given height.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Room {
    stacked: bool,
}

impl Room {
    /// Off the head's 4px padding and gaps: the name band is about 30px, a
    /// source or playback row of pickers about 30 more, a row of buttons is
    /// 32, and buttons beside the labelled gain dial are about 46. Each number
    /// is where the thing it names stops fitting under the ones above it - a
    /// control drawn where there is no room is one the head clips, which reads
    /// as broken rather than as put away.
    fn of(height: u32) -> Self {
        Self {
            stacked: height >= 88,
        }
    }
}

/// What is being placed, which decides what it may land on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Landing {
    Take,
    Playhead,
    Note,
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

/// What a lane last asked for a take's waveform. Shared with the take player
/// window (`ui::window::player_waveform`), which asks the same way for the
/// one take it has open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) recording_id: api::RecordingId,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    pub(crate) bucket: u32,
    pub(crate) from: u32,
    pub(crate) to: u32,
}

/// Every press one lane's head needs, built once per lane. The window redraws
/// on the meter frame, and a callback made in `view` is a fresh `Rc` that leaves
/// each block's props unequal to the last frame's.
pub(crate) struct LanePresses {
    pub(crate) arm: Callback<MouseEvent>,
    pub(crate) mute: Callback<MouseEvent>,
    pub(crate) solo: Callback<MouseEvent>,
    pub(crate) gain: Callback<i32>,
    pub(crate) aim: Callback<MouseEvent>,
    /// **A double-click on a lane's head opens its notes.** It reads the same
    /// guard the single click does: the head carries a run of buttons, and a
    /// double-click on one of those is not free for opening notes.
    pub(crate) edit: Callback<MouseEvent>,
    pub(crate) menu: Callback<MouseEvent>,
    pub(crate) keys: Callback<KeyboardEvent>,
    pub(crate) carry_start: Callback<DragEvent>,
    pub(crate) carry_end: Callback<DragEvent>,
    pub(crate) carry_over: Callback<DragEvent>,
    pub(crate) carry_off: Callback<DragEvent>,
    pub(crate) carry_drop: Callback<DragEvent>,
    pub(crate) library_over: Callback<DragEvent>,
    pub(crate) library_off: Callback<DragEvent>,
    pub(crate) library_drop: Callback<DragEvent>,
    pub(crate) grab_head: Callback<PointerEvent>,
    pub(crate) drag_head: Callback<PointerEvent>,
    pub(crate) drop_head: Callback<PointerEvent>,
    pub(crate) cancel_head: Callback<PointerEvent>,
    pub(crate) grab_lane: Callback<PointerEvent>,
    pub(crate) drag_lane: Callback<PointerEvent>,
    pub(crate) drop_lane: Callback<PointerEvent>,
    pub(crate) cancel_lane: Callback<PointerEvent>,
    /// **A double-click on a lane's height grip shrinks it as far as it goes.**
    pub(crate) shrink_lane: Callback<MouseEvent>,
    /// Keeps a press on a grip from also aiming or editing the lane under it.
    pub(crate) keep: Callback<MouseEvent>,
    pub(crate) swallow: Callback<PointerEvent>,
    pub(crate) release_head: Callback<PointerEvent>,
    /// **The one wheel handler the lane's timeline carries**, because an
    /// element has one. It reads the modifier first and hands the notch to the
    /// axis that claims it: `alt` is the lane's keyboard, and everything else
    /// is the window's timeline, untouched.
    pub(crate) wheel: Callback<WheelEvent>,
}

impl LanePresses {
    fn new(
        link: &html::Scope<Tracks>,
        track_id: TrackId,
        ruler: &NodeRef,
        resizing: &Rc<Cell<bool>>,
    ) -> Self {
        let wheel = {
            let time = Tracks::wheel(link, ruler);
            let pitch = notes::pitch_wheel(link, track_id);

            Callback::from(move |e: WheelEvent| match e.alt_key() {
                true => pitch.emit(e),
                false => time.emit(e),
            })
        };

        let control_press = Rc::new(Cell::new(false));
        Self {
            wheel,
            arm: link.callback(move |_: MouseEvent| Msg::ToggleArm(track_id)),
            mute: link.callback(move |_: MouseEvent| Msg::ToggleMute(track_id)),
            solo: link.callback(move |_: MouseEvent| Msg::ToggleSolo(track_id)),
            gain: link.callback(move |knob: i32| {
                let gain = gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS);
                Msg::SetGain(track_id, gain)
            }),
            aim: link.batch_callback(move |e: MouseEvent| {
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
            }),
            edit: link.batch_callback(move |e: MouseEvent| {
                let target = e.target_dyn_into::<web_sys::Element>()?;

                if target
                    .closest("button, input, select, textarea, rotary, [contenteditable]")
                    .ok()
                    .flatten()
                    .is_some()
                {
                    return None;
                }

                Some(Msg::EditNotes(track_id))
            }),
            menu: link.callback(move |e: MouseEvent| {
                e.prevent_default();
                e.stop_propagation();
                Msg::LaneMenu(Some(Aimed::of(track_id, &e)))
            }),
            keys: link.batch_callback(move |e: KeyboardEvent| {
                if e.key() != "ContextMenu" && !(e.key() == "F10" && e.shift_key()) {
                    press().emit(e);
                    return None;
                }
                let head = e.current_target()?.dyn_into::<web_sys::Element>().ok()?;
                e.prevent_default();
                e.stop_propagation();
                let rect = head.get_bounding_client_rect();
                Some(Msg::LaneMenu(Some(Aimed {
                    at: track_id,
                    x: rect.left(),
                    y: rect.bottom(),
                })))
            }),
            carry_start: {
                let resizing = resizing.clone();
                let control_press = control_press.clone();

                link.batch_callback(move |e: DragEvent| {
                    let control = e
                        .target_dyn_into::<web_sys::Element>()
                        .and_then(|target| {
                            target
                                .closest(
                                    "button, input, select, textarea, rotary, [contenteditable]",
                                )
                                .ok()
                                .flatten()
                        })
                        .is_some();
                    let from_control = control_press.replace(false);
                    if resizing.get() || from_control || control {
                        e.prevent_default();
                        e.stop_propagation();
                        return None;
                    }

                    if let Some(transfer) = e.data_transfer() {
                        let _ = transfer.set_data("text/plain", "lane");
                    }

                    Some(Msg::CarryLane(track_id))
                })
            },
            carry_end: link.callback(|_: DragEvent| Msg::CarryLaneEnd),
            carry_over: link.callback(move |e: DragEvent| {
                e.prevent_default();
                Msg::CarryOverLane(track_id)
            }),
            carry_off: link.callback(move |_: DragEvent| Msg::CarryOffLane(track_id)),
            carry_drop: link.callback(move |e: DragEvent| {
                e.prevent_default();
                Msg::CarryDropLane(track_id)
            }),
            library_over: {
                let ruler = ruler.clone();
                link.callback(move |e: DragEvent| {
                    let Some(id) = crate::ui::carried_recording(&e) else {
                        return Msg::LibraryDragOff;
                    };
                    e.prevent_default();
                    let fraction = fraction_of_drag(&ruler, &e).unwrap_or_default();
                    Msg::LibraryDragOver(id, track_id, fraction)
                })
            },
            library_off: link.callback(|_: DragEvent| Msg::LibraryDragOff),
            library_drop: {
                let ruler = ruler.clone();
                link.callback(move |e: DragEvent| {
                    e.prevent_default();
                    let id = crate::ui::carried_recording(&e);
                    let fraction = fraction_of_drag(&ruler, &e).unwrap_or_default();
                    Msg::LibraryDrop(id, track_id, fraction)
                })
            },
            grab_head: {
                let resizing = resizing.clone();

                link.callback(move |e: PointerEvent| {
                    e.stop_propagation();
                    resizing.set(true);

                    if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                        let _ = target.set_pointer_capture(e.pointer_id());
                    }

                    Msg::GrabHead(e.client_x())
                })
            },
            drag_head: link.callback(|e: PointerEvent| {
                e.stop_propagation();
                Msg::DragHead(e.client_x())
            }),
            drop_head: {
                let resizing = resizing.clone();

                link.callback(move |e: PointerEvent| {
                    e.stop_propagation();
                    resizing.set(false);
                    Msg::DropHead
                })
            },
            cancel_head: {
                let resizing = resizing.clone();

                link.callback(move |_: PointerEvent| {
                    resizing.set(false);
                    Msg::CancelHead
                })
            },
            grab_lane: {
                let resizing = resizing.clone();

                link.callback(move |e: PointerEvent| {
                    e.stop_propagation();
                    resizing.set(true);

                    if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                        let _ = target.set_pointer_capture(e.pointer_id());
                    }

                    Msg::GrabLane(track_id, e.client_y())
                })
            },
            drag_lane: link.callback(|e: PointerEvent| {
                e.stop_propagation();
                Msg::DragLane(e.client_y())
            }),
            drop_lane: {
                let resizing = resizing.clone();

                link.callback(move |e: PointerEvent| {
                    e.stop_propagation();
                    resizing.set(false);
                    Msg::DropLane
                })
            },
            cancel_lane: {
                let resizing = resizing.clone();

                link.callback(move |_: PointerEvent| {
                    resizing.set(false);
                    Msg::CancelLane
                })
            },
            shrink_lane: link.callback(move |e: MouseEvent| {
                e.stop_propagation();
                Msg::SizeLane(track_id, MIN_LANE_HEIGHT)
            }),
            keep: Callback::from(|e: MouseEvent| e.stop_propagation()),
            swallow: {
                let control_press = control_press.clone();
                Callback::from(move |e: PointerEvent| {
                    // Native dragstart names the draggable ancestor, not the
                    // control where the pointer went down. Only a press that
                    // can start a drag counts: a right-click opens the menu and
                    // never sees its release here.
                    control_press.set(e.button() == 0 && e.target_dyn_into::<web_sys::Element>()
                        .and_then(|target| target.closest("button, input, select, textarea, rotary, [contenteditable]").ok().flatten()).is_some());
                    e.stop_propagation();
                })
            },
            release_head: Callback::from(move |_: PointerEvent| control_press.set(false)),
        }
    }
}

/// Every press one take needs, built once per take. What it does with a press
/// depends on the tool, so the whole map is dropped when the tool changes -
/// which is a press, not a frame.
pub(crate) struct TakePresses {
    pub(crate) press: Callback<PointerEvent>,
    pub(crate) menu: Callback<MouseEvent>,
    pub(crate) start: Callback<PointerEvent>,
    pub(crate) end: Callback<PointerEvent>,
}

impl TakePresses {
    fn new(
        link: &html::Scope<Tracks>,
        snippet_id: SnippetId,
        tool: Tool,
        ruler: &NodeRef,
        lanes: &NodeRef,
    ) -> Self {
        let edge = |right: bool| {
            let ruler = ruler.clone();

            link.batch_callback(move |e: PointerEvent| {
                if e.button() != 0 || matches!(tool, Tool::Paint) {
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
            })
        };

        Self {
            press: {
                let ruler = ruler.clone();
                let lanes = lanes.clone();

                link.batch_callback(move |e: PointerEvent| {
                    if e.button() != 0 || matches!(tool, Tool::Paint) {
                        return None;
                    }

                    e.stop_propagation();

                    if matches!(tool, Tool::Cut) {
                        return Some(Msg::CutAt(fraction_of(&ruler, &e)?));
                    }

                    if let Some(lanes) = lanes.cast::<web_sys::Element>() {
                        let _ = lanes.set_pointer_capture(e.pointer_id());
                    }

                    if e.alt_key() {
                        return Some(Msg::PressNoteBand {
                            snippet: snippet_id,
                            event: e,
                        });
                    }

                    Some(Msg::PressTake {
                        snippet: snippet_id,
                        grab: fraction_of(&ruler, &e)?,
                        extend: e.ctrl_key() || e.shift_key() || e.meta_key(),
                        copy: e.ctrl_key() || e.meta_key(),
                    })
                })
            },
            menu: link.callback(move |e: MouseEvent| {
                e.prevent_default();
                e.stop_propagation();
                Msg::MenuFor(Some(Aimed::of(snippet_id, &e)))
            }),
            start: edge(false),
            end: edge(true),
        }
    }
}

/// A take's tooltip, held beside what it was built from. It is a Fluent format
/// and two timecodes, and nothing it says moves on the meter frame.
struct TakeTitle {
    at: u64,
    len: u64,
    rate: f64,
    name: String,
    mismatch: Option<(usize, usize)>,
    shadowed: bool,
    problem: Option<AttrValue>,
    title: AttrValue,
}

/// Whether `ask` is the same question as `was` reaching further, so what is held
/// can be kept and only the tail fetched.
pub(crate) fn continues(was: &Ask, ask: &Ask) -> bool {
    was.bucket == ask.bucket
        && was.from == ask.from
        && was.offset == ask.offset
        && was.len <= ask.len
        && was.to <= ask.to
}

/// How many times in a row the same ask may go unanswered before it is trusted
/// anyway, so that a take nothing can ever be read for stops being asked about.
const MAX_EMPTY_RETRIES: u32 = 5;

/// How often a take being rebuilt is asked about again, so its lane keeps
/// drawing over the old waveform as the rebuild reaches further into it.
const REBUILD_POLL_MS: i32 = 150;

/// **Whether an answer settles the ask it is for**, so it is safe to stop
/// asking rather than a reason to ask again.
///
/// **The desk says whether it answered at all.** A window of no samples from a
/// desk that *did* read the summary is the take's own answer - it is silent
/// there, or `Cache::window` resolved at a coarser bucket than the ask, and
/// asking again on the same terms would ask the same question forever. A window
/// of no samples from a desk that had nothing to read from - no tracks
/// directory yet, no such take, a summary it could not open - is a gap, and
/// that is what is worth asking again about. Before the answer carried
/// `answered` the two were the same three fields, and the second read as the
/// first: a lane drew flat and never asked again. That is D2's chain.
pub(crate) fn resolved(tail: &PeaksTail, tries: u32) -> bool {
    tail.answered || tries >= MAX_EMPTY_RETRIES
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
fn resized(right: bool, delta: i64, take: Stretch, free: bool) -> Stretch {
    let Stretch {
        at,
        lead,
        offset,
        len,
    } = take;

    if right {
        return Stretch {
            len: len.saturating_add_signed(delta).max(1),
            ..take
        };
    }

    // The head cannot pass the tail, and a take cannot begin before the
    // transport does.
    let delta = delta.min(take.end() as i64 - 1).max(-(at as i64));

    // **A take that cannot be longer than its material stops where the
    // material does**, which is the head's own version of the tail being
    // clamped: there are no samples out there for the take to have.
    let delta = match free {
        true => delta,
        false => delta.max(-(offset as i64)),
    };

    let (lead, offset, len) = if delta < 0 {
        // **Growing leftwards walks into the material first.** There may be
        // recording before the take's first frame, and revealing it is what a
        // person means before they mean anything about empty stretch.
        let grew = delta.unsigned_abs();
        let into = grew.min(offset);

        (
            lead.saturating_add(grew - into),
            offset - into,
            len.saturating_add(into),
        )
    } else {
        // **And shrinking eats the empty stretch first**, for the same reason
        // read backwards: what was last added is what is first taken away.
        let shrank = delta.unsigned_abs();
        let off_lead = shrank.min(lead);
        let rest = shrank - off_lead;

        (
            lead - off_lead,
            offset.saturating_add(rest),
            len.saturating_sub(rest).max(1),
        )
    };

    Stretch {
        at: at.saturating_add_signed(delta),
        lead,
        offset,
        len,
    }
}

/// **Where a take sits and what of its recording it plays.** `lead` is empty
/// stretch before the material begins, so a take can be longer than what it
/// holds; see [`api::ResizeSnippetRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stretch {
    pub(crate) at: u64,
    pub(crate) lead: u64,
    pub(crate) offset: u64,
    pub(crate) len: u64,
}

impl Stretch {
    /// How long the take is, which is its material plus whatever empty stretch
    /// stands before it.
    #[inline]
    pub(crate) fn span(&self) -> u64 {
        self.lead.saturating_add(self.len)
    }

    /// Where it ends on the transport.
    #[inline]
    pub(crate) fn end(&self) -> u64 {
        self.at.saturating_add(self.span())
    }
}

/// One take as the surface is about to draw it.
#[derive(Clone, Copy)]
pub(crate) struct Placed<'a> {
    snippet: &'a Snippet,
    at: u64,
    ord: u32,
    /// The take a copy is being dragged out of, drawn where it stays beside
    /// the copy carried to where it would land.
    left: bool,
}

/// A take exactly as the model holds it, for the walks no gesture is steering.
fn placed_at(snippet: &Snippet) -> Placed<'_> {
    Placed {
        snippet,
        at: snippet.at,
        ord: snippet.ord,
        left: false,
    }
}

impl Placed<'_> {
    fn key(&self) -> String {
        if self.left {
            format!("{}-left", self.snippet.id)
        } else {
            self.snippet.id.to_string()
        }
    }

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

    ((width / PER_TICK) as usize).clamp(1, MAX_TICKS)
}

/// The most readings a ruler is ever given.
const MAX_TICKS: usize = 10;

pub(crate) enum Msg {
    LaneScrolled,
    SetL10n(Phrases),
    SetOpenWindows(OpenWindows),
    Changed,
    Frame,
    Reconnected,
    CarryLane(TrackId),
    CarryLaneEnd,
    CarryOverLane(TrackId),
    CarryOffLane(TrackId),
    CarryDropLane(TrackId),
    LibraryDragOver(api::RecordingId, TrackId, f64),
    LibraryDragOff,
    LibraryDrop(Option<api::RecordingId>, TrackId, f64),
    LibraryPlaced(bool),
    ZoomMenu(Option<(f64, f64)>),
    SetSpan(f64),
    ZoomToFit,
    SetZoomFocus(api::ZoomFocus),
    SnapMenu(bool),
    ToggleSnap,
    ToggleFollow,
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
    CancelHead,
    AddDetached,
    /// Ask the desk again which project the timeline is on: any save, open,
    /// rename or removal anywhere can have moved the answer.
    AskProject,
    /// Which project the desk says the timeline came from, freshly asked for.
    CurrentProject(Option<api::LibraryProject>),
    ProjectMenu(bool),
    /// Whether starting a new project is being asked about.
    ArmNewProject(bool),
    /// Whether closing the open project is being asked about.
    ArmCloseProject(bool),
    CloseProject,
    KeepLayout,
    NewProject,
    NewProjectStarted(api::ProjectResponse),
    /// Whether the window listing the projects to open is standing open.
    OpenProjects(bool),
    /// Whether the editor's Edit menu is standing open.
    EditMenu(bool),
    /// Whether the editor's View menu is standing open.
    ViewMenu(bool),
    SaveProject,
    /// Whether a copy is being named, and the name as it is typed.
    NameCopy(bool),
    SetCopyName(String),
    SaveCopy,
    ProjectSaved(api::SaveProjectResponse),
    /// Write what is on the timeline out as a project file, and what the desk
    /// answered.
    ExportProjectFile,
    ProjectFileExported(api::ExportProjectResponse),
    /// Open the window listing the projects with a file being picked to
    /// import into it.
    ImportProjectFile,
    Copy,
    Paste,
    MenuFor(Option<Aimed<SnippetId>>),
    LaneMenu(Option<Aimed<TrackId>>),
    ArmRemoveLane(Option<TrackId>),
    RemoveLane,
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
    RenameTake(SnippetId, String),
    SetGain(TrackId, f32),
    Configure(TrackId),
    FixSilent(TrackId, Boundary),
    FocusFold(Boundary, u8),
    AddOn(TrackTarget),
    SetFold(TrackId, api::Fold),
    ArmRemoveTakes(bool),
    ArmRemoveTake(TrackId, SnippetId),
    Pick(Option<Picking>),
    ClearSelection,
    PointerCancelled,
    Cut,
    SetTool(Tool),
    CutAt(f64),
    RemoveSnippet,
    Restack(i32),
    GrabLane(TrackId, i32),
    DragLane(i32),
    DropLane,
    CancelLane,
    SizeLane(TrackId, u32),
    Export(bool),
    PressTake {
        snippet: SnippetId,
        grab: f64,
        extend: bool,
        copy: bool,
    },
    PressSurface {
        at: f64,
        y: f64,
        pan: bool,
    },
    PanBy(f64),
    PanAcross(f64),
    Moved {
        shifted: bool,
        copying: bool,
        at: f64,
        y: f64,
        held: bool,
    },
    Released,
    Seek(u64),
    Peaks((SnippetId, usize), Option<PeaksTail>),
    GrabSeam(SnippetId, usize),
    SeamMenu(Option<(SnippetId, usize, (f64, f64))>),
    FadeMenu(Option<(SnippetId, usize, bool, (f64, f64))>),
    ResetFade(SnippetId, usize, bool),
    SetShape(SnippetId, usize, api::FadeShape, bool),
    GrabFade(SnippetId, usize, bool),
    JoinSelected,
    PartSelected,
    Notes((SnippetId, usize), notes::NotesAsk, Option<Vec<api::Note>>),
    Edited((SnippetId, usize), bool),
    PressNote {
        snippet: SnippetId,
        part: usize,
        key: NoteKey,
        grab: Grab,
        event: PointerEvent,
    },
    PressNoteBand {
        snippet: SnippetId,
        event: PointerEvent,
    },
    OpenTakeAt(MouseEvent),
    PressPaintNote(MouseEvent),
    KeyDown(u8),
    KeyUp,
    SetRollTool(RollTool),
    Painted(bool),
    PitchWheel {
        track_id: TrackId,
        steps: i32,
        held: f64,
        pan: bool,
    },
    FitPitch(TrackId),
    PitchStep {
        steps: i32,
        pan: bool,
    },
    EditNotes(TrackId),
    EditTakeNotes(SnippetId),
    PlayTake(SnippetId),
    AddTakeToPlaylist(SnippetId),
    RebuildPeaks(api::RecordingId),
    OperationsChanged,
    PeaksRebuilt(api::RecordingId, api::RebuildPeaksResponse),
    RebuildTick,
    RetryTick,
    ShowInLibrary(api::RecordingId),
    EditorSeam(Seamed),
    Quantize,
    QuantizeWhat(bool),
    QuantizeMenu(bool),
    RemoveNotes,
    PickAllNotes,
    NudgeVelocity(i32),
    DeletePressed,
    Undo(bool),
}

#[derive(Properties, Clone, PartialEq)]
pub(crate) struct Props {
    pub(crate) ready: bool,
    /// The place the window's chrome leaves for this page's menus, inside the
    /// one band it draws above the page. Held by the window manager, which
    /// alone owns that band. Empty where this page is not standing in a
    /// window, and the row then draws a band of its own.
    #[prop_or_default]
    pub(crate) menus: BarHost,
}

pub(crate) struct Tracks {
    global: Global,
    _global_handle: Option<ContextHandle<Global>>,
    samples: GlobalSamples,
    _samples_handle: Option<ContextHandle<GlobalSamples>>,
    l10n: Phrases,
    _l10n_handle: Option<ContextHandle<Phrases>>,
    open_windows: OpenWindows,
    _open_windows_handle: Option<ContextHandle<OpenWindows>>,
    _tracks: Listener<Change<TrackId>>,
    _transport: Listener<()>,
    _recording_problems: Listener<()>,
    _operations: Listener<()>,
    _player_feed: Listener<()>,
    _ports: Listener<Change<api::PortId>>,
    _buses: Listener<Change<api::BusId>>,
    _connection: Listener<()>,
    span: f64,
    start: f64,
    /// Whether the view pages itself to keep the playhead in sight, padded,
    /// rather than sitting where manual pan and zoom last left it. A local
    /// viewer preference alongside `span`/`start` themselves -- never synced,
    /// never touching transport, audio, recording or take positions.
    follow: bool,
    tool: Tool,
    roll_tool: RollTool,
    /// What quantize moves. Two answers rather than one, because where a note
    /// begins and how long it is held are two things about it and a press that
    /// did both would be a press nobody could ask for half of.
    quantize_starts: bool,
    quantize_lengths: bool,
    /// Whether the interval quantize aligns to is being chosen. Its anchor is
    /// the block on the editor's own bar, which is where the reading of that
    /// interval stands.
    quantize_open: bool,
    quantize_anchor: NodeRef,
    /// **Whether the last note drawn was cut to fit the take it landed on.**
    /// Said on the bar while it stands, and taken away by the next note that
    /// fits: it happens often enough that anything which had to be dismissed
    /// would be worse than the silence it replaces.
    shortened: bool,
    note_paint: Option<notes::NotePaint>,
    key_note: Option<notes::KeyNote>,
    selected: HashSet<SnippetId>,
    /// Recordings a rebuild-waveform request is outstanding for, so the
    /// take's own menu can say so if it is reopened before the (possibly
    /// hours-long) reply arrives.
    rebuilding_peaks: HashSet<api::RecordingId>,
    /// Polls `want_peaks` while [`Self::rebuilding_peaks`] holds anything, so
    /// a take being rebuilt keeps drawing over its old waveform as the rebuild
    /// reaches further into it, rather than sitting still until the one reply
    /// that ends the rebuild. Absent otherwise -- nothing to poll for.
    rebuild_ticker: Option<Ticker>,
    drag: Option<Drag>,
    library_drag: Option<LibraryDrag>,
    clipboard: Vec<(SnippetId, u64, usize)>,
    track: Option<TrackId>,
    pressed: Option<Gesture>,
    band: Option<Band>,
    lanes: NodeRef,
    /// Saved CSS-pixel offset, pending until the initial lane list is ready.
    restore_scroll: Option<i32>,
    width: SizeWatch,
    ruler_width: f64,
    shifted: bool,
    hovering: Option<u64>,
    seam: Option<Seam>,
    fade: Option<Fading>,
    seam_menu: Option<(SnippetId, usize, (f64, f64))>,
    fade_menu: Option<(SnippetId, usize, bool, (f64, f64))>,
    grabbing: bool,
    errors: ErrorSink,
    _errors_handle: Option<ContextHandle<ErrorSink>>,
    snap_open: bool,
    snap_anchor: NodeRef,
    removing_takes: bool,
    /// The lane whose take menu asked for the removal, which the prompt
    /// stands beside instead of the Edit menu.
    removing_from: Option<TrackId>,
    /// **Which project the timeline came from**, so the editor can say where
    /// it is and save back over it without asking for a name.
    current_project: Option<api::LibraryProject>,
    _projects: Listener<()>,
    project_menu: bool,
    project_anchor: NodeRef,
    confirm_new_project: bool,
    confirm_close_project: bool,
    /// Whether a new project keeps the lanes, as last chosen anywhere.
    keep_layout: bool,
    starting_project: bool,
    opening_projects: bool,
    /// Whether the projects window opens by asking for a file to import.
    importing_project: bool,
    exporting_project: bool,
    /// Whether each of the editor's other two menus is open, and the button in
    /// the bar each one stands under. The anchors are also what the prompts
    /// those menus arm hang from -- the grid spacings under View, the remove
    /// confirm under Edit -- because the row those buttons stand in outlives
    /// the menu that opened the prompt.
    edit_menu: bool,
    edit_anchor: NodeRef,
    view_menu: bool,
    view_anchor: NodeRef,
    /// The name a copy is being saved under, while one is being asked for.
    /// What is typed lives on the field itself; this is kept only to say
    /// whether the prompt is open and whether its save is live.
    naming: Option<String>,
    naming_field: NodeRef,
    naming_wants_focus: bool,
    saving_project: bool,
    menu: Option<Aimed<SnippetId>>,
    head_sizing: Option<(i32, u32)>,
    head_drag: Option<u32>,
    /// **Whether the grip is holding the pointer**, which the head has to be
    /// able to answer at the moment the browser asks whether it may be carried.
    /// Reordering a lane is the browser's own drag and it begins on a press
    /// inside the head the grip stands in, so an answer that waits for the next
    /// render is an answer that arrives after the carry has already started.
    resizing_head: Rc<Cell<bool>>,
    sizing: Option<(TrackId, i32, u32)>,
    picking: Option<Picking>,
    anchor: NodeRef,
    menu_lane: Option<Aimed<TrackId>>,
    removing_lane: Option<TrackId>,
    zoom_menu: Option<(f64, f64)>,
    lane_drag: Option<LaneDrag>,
    anchors: RefCell<HashMap<TrackId, NodeRef>>,
    ruler: NodeRef,
    /// **The note editor's own ruler**, which is a second element and so a
    /// second reference. The two stand in the same column and are the same
    /// width, so either would read a press the same way; what they do not share
    /// is a lifetime, and a reference left pointing at the pane's ruler after
    /// the pane shut would measure a detached element and answer nothing.
    editor_ruler: NodeRef,
    peaks: HashMap<(SnippetId, usize), Rc<Peaks>>,
    asking: ws::KeyedRequests<(SnippetId, usize)>,
    /// **When an outstanding request went out, on the browser's monotonic
    /// clock.** A key leaves `asking` only when its response arrives; a
    /// response whose callback never fires at all -- a dropped or replaced
    /// [`musli_web::web03::Request`] handle invokes nothing -- would
    /// otherwise wedge that take's waveform for the rest of the session, with
    /// nothing to notice and nothing to retry. This is what `want_peaks`
    /// compares against the current time to give up on a request and ask
    /// again, rather than counting how many unrelated passes went by --
    /// counting made give-up race however busy the desk's other traffic
    /// happened to be, rather than how long this one request had actually
    /// been waiting.
    asking_since: HashMap<(SnippetId, usize), f64>,
    drawn: HashMap<(SnippetId, usize), Ask>,
    /// **The viewport the last `want_peaks` pass asked against**, as
    /// `(start, span, ruler_width)`.
    ///
    /// Every field of an [`Ask`] is a function of these three -- `ask_for`
    /// takes its window from `start`/`span` and its bucket from
    /// `want_bucket`, which is `span` over the measured width -- so a view
    /// that has moved since the last pass means every take on screen is
    /// holding peaks fetched for somewhere else, at a resolution chosen for
    /// a different zoom. Comparing this in `rendered` is what asks again.
    /// Calling `want_peaks` from each handler that moves the view instead
    /// was the original arrangement and it was simply incomplete: `Msg::Zoom`,
    /// `set_span`, `Msg::ZoomToFit`, `Msg::PanBy`, `Msg::PanAcross`,
    /// `Msg::Moved`'s pan gesture and `Msg::RulerWidth` all moved it without
    /// asking, so zooming or panning left the previous view's drawing in
    /// place until some unrelated desk update happened to run a pass -- which
    /// is why it appeared to right itself the moment the transport started.
    asked_view: Option<(f64, f64, f64)>,
    retried: HashMap<(SnippetId, usize), u32>,
    /// When each ask the desk could not answer may go out again.
    retry: RetrySchedule<(SnippetId, usize)>,
    /// Sends `Msg::RetryTick` while [`Self::retry`] holds anything.
    retry_ticker: Option<Ticker>,
    notes: HashMap<(SnippetId, usize), Rc<Vec<api::Note>>>,
    asks: notes::Asks,
    note_presses: RefCell<HashMap<(SnippetId, usize), Callback<NotePress>>>,
    pitch: HashMap<TrackId, Pitch>,
    fitted: HashMap<TrackId, Pitch>,
    roll: Option<Roll>,
    editing: Option<Editing>,
    note_drag: Option<NoteDrag>,
    note_band: Option<NoteBand>,
    note_box: Option<RollBox>,
    /// **One empty set, held rather than made.** Every take without a note
    /// selection hands its roll this, and the roll's props compare by pointer,
    /// so a fresh `Rc` per take per frame would leave every one of them unequal
    /// to the last frame's and redraw the lot.
    no_notes: Rc<HashSet<NoteKey>>,
    titles: RefCell<HashMap<SnippetId, TakeTitle>>,
    lane_presses: RefCell<HashMap<TrackId, Rc<LanePresses>>>,
    take_presses: RefCell<HashMap<SnippetId, Rc<TakePresses>>>,
    wheel: Callback<WheelEvent>,
}

impl Component for Tracks {
    type Message = Msg;
    type Properties = Props;

    fn create(ctx: &Context<Self>) -> Self {
        let (global, _global_handle) = link_ctx::<Self, Global>(ctx.link(), Callback::noop());

        let _tracks = global.on_tracks(ctx.link().callback(|_| Msg::Changed));
        let _transport = global.on_transport(ctx.link().callback(|()| Msg::Changed));
        let _recording_problems =
            global.on_recording_problems(ctx.link().callback(|()| Msg::Changed));
        let _player_feed = global.on_player_feed(ctx.link().callback(|()| Msg::Changed));
        let _ports = global.on_ports(ctx.link().callback(|_| Msg::Changed));
        let _buses = global.on_buses(ctx.link().callback(|_| Msg::Changed));

        let _connection = global.on_connection(ctx.link().callback(|()| Msg::Reconnected));
        let _projects = global.on_projects(ctx.link().callback(|()| Msg::AskProject));
        let _operations =
            global.on_recording_operations(ctx.link().callback(|()| Msg::OperationsChanged));
        let rebuild_ticker = (!global.rebuilding_recordings().is_empty())
            .then(|| Ticker::every(ctx, REBUILD_POLL_MS, || Msg::RebuildTick));

        let (samples, _samples_handle) = link_ctx(ctx.link(), ctx.link().callback(|_| Msg::Frame));

        let (l10n, _l10n_handle) = link_ctx(ctx.link(), ctx.link().callback(Msg::SetL10n));

        let (open_windows, _open_windows_handle) =
            link_ctx(ctx.link(), ctx.link().callback(Msg::SetOpenWindows));

        let (errors, _errors_handle) = link_ctx::<Self, ErrorSink>(ctx.link(), Callback::noop());

        let ruler = NodeRef::default();

        // Where this browser last left the view, before anything is drawn:
        // restoring after the first paint would be a visible jump.
        let view = view::load();

        Self {
            global,
            errors,
            _errors_handle,
            _global_handle,
            samples,
            _samples_handle,
            l10n,
            _l10n_handle,
            open_windows,
            _open_windows_handle,
            _tracks,
            _transport,
            _recording_problems,
            _operations,
            _player_feed,
            _ports,
            _buses,
            _connection,
            span: view.span,
            start: view.start,
            follow: view::load_follow(),
            tool: Tool::default(),
            roll_tool: RollTool::default(),
            quantize_starts: true,
            quantize_lengths: false,
            quantize_open: false,
            quantize_anchor: NodeRef::default(),
            shortened: false,
            note_paint: None,
            key_note: None,
            selected: HashSet::new(),
            rebuilding_peaks: HashSet::new(),
            rebuild_ticker,
            drag: None,
            library_drag: None,
            picking: None,
            menu_lane: None,
            removing_lane: None,
            zoom_menu: None,
            lane_drag: None,
            anchor: NodeRef::default(),
            anchors: RefCell::new(HashMap::new()),
            wheel: Tracks::wheel(ctx.link(), &ruler),
            ruler,
            editor_ruler: NodeRef::default(),
            clipboard: Vec::new(),
            track: None,
            pressed: None,
            band: None,
            lanes: NodeRef::default(),
            restore_scroll: Some(view::load_scroll()),
            width: SizeWatch::new(),
            ruler_width: 0.0,
            shifted: false,
            hovering: None,
            seam: None,
            fade: None,
            seam_menu: None,
            fade_menu: None,
            grabbing: false,
            snap_open: false,
            snap_anchor: NodeRef::default(),
            removing_takes: false,
            removing_from: None,
            current_project: None,
            _projects,
            project_menu: false,
            project_anchor: NodeRef::default(),
            confirm_new_project: false,
            confirm_close_project: false,
            keep_layout: false,
            starting_project: false,
            opening_projects: false,
            importing_project: false,
            exporting_project: false,
            edit_menu: false,
            edit_anchor: NodeRef::default(),
            view_menu: false,
            view_anchor: NodeRef::default(),
            naming: None,
            naming_field: NodeRef::default(),
            naming_wants_focus: false,
            saving_project: false,
            menu: None,
            head_sizing: None,
            head_drag: None,
            resizing_head: Rc::new(Cell::new(false)),
            sizing: None,
            peaks: HashMap::new(),
            asking: ws::KeyedRequests::new(),
            asking_since: HashMap::new(),
            drawn: HashMap::new(),
            asked_view: None,
            retried: HashMap::new(),
            retry: RetrySchedule::default(),
            retry_ticker: None,
            notes: HashMap::new(),
            asks: notes::Asks::default(),
            note_presses: RefCell::new(HashMap::new()),
            pitch: view::load_pitch(),
            fitted: HashMap::new(),
            roll: None,
            editing: None,
            note_drag: None,
            note_band: None,
            note_box: None,
            no_notes: Rc::new(HashSet::new()),
            titles: RefCell::new(HashMap::new()),
            lane_presses: RefCell::new(HashMap::new()),
            take_presses: RefCell::new(HashMap::new()),
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props().ready != old.ready
    }

    /// Ask for the waveforms and the notes of whatever is already there.
    fn rendered(&mut self, ctx: &Context<Self>, first_render: bool) {
        // The initial state arrives asynchronously. Applying scroll to an
        // empty lane list would clamp it to zero before its lanes are drawn.
        if ctx.props().ready
            && let Some(lanes) = self.lanes.cast::<web_sys::Element>()
            && let Some(top) = self.restore_scroll.take()
        {
            lanes.set_scroll_top(top);
        }
        if first_render {
            self.ask_current_project(ctx);
            self.want_peaks(ctx);
            self.want_notes(ctx);
        }

        self.focus_naming();

        // A zoom, a pan or a change of measured width makes every take on
        // screen need a different stretch of its waveform, at a different
        // resolution, and no handler that moves the view has to remember to
        // say so. See [`Self::asked_view`].
        if self.asked_view != Some(self.view_asked()) {
            self.want_peaks(ctx);
        }

        self.width
            .measure(&self.ruler, ctx.link().callback(Msg::RulerWidth));
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            Msg::LaneScrolled => {
                if self.restore_scroll.is_none()
                    && let Some(lanes) = self.lanes.cast::<web_sys::Element>()
                {
                    view::store_scroll(lanes.scroll_top());
                }
                false
            }
            Msg::SetL10n(l10n) => {
                self.l10n = l10n;
                self.titles.borrow_mut().clear();
                true
            }
            Msg::SetOpenWindows(open_windows) => {
                self.open_windows = open_windows;
                false
            }
            Msg::Frame => true,
            Msg::Reconnected => {
                self.ask_current_project(ctx);
                self.asking.clear();
                self.asking_since.clear();
                self.peaks.clear();
                self.drawn.clear();
                self.retried.clear();
                self.retry.clear();
                self.asks.clear();
                self.notes.clear();

                self.want_peaks(ctx);
                self.want_notes(ctx);
                true
            }
            Msg::Changed => {
                let mut shut = false;

                {
                    let tracks = self.global.tracks().borrow();

                    if self.track.is_some_and(|id| tracks.get(&id).is_none()) {
                        self.track = None;
                    }

                    if self.menu_lane.is_some_and(|m| tracks.get(&m.at).is_none()) {
                        self.menu_lane = None;
                    }
                    if self
                        .removing_lane
                        .is_some_and(|id| tracks.get(&id).is_none())
                    {
                        self.removing_lane = None;
                    }

                    let alive = |snippet: &SnippetId| {
                        tracks.values().any(|t| t.snippets.contains_key(snippet))
                    };

                    // The editor is closed with the track it was opened on. It
                    // draws nothing once the track is gone, but `lanes_style`
                    // asks only whether it is open - so the lanes stay pinned
                    // at half height over a blank pane with no close button on
                    // screen and no gesture that gives the room back.
                    if self.editing.as_ref().is_some_and(|e| {
                        tracks.get(&e.track).is_none() || e.take.is_some_and(|id| !alive(&id))
                    }) {
                        self.editing = None;
                        self.quantize_open = false;
                        shut = true;
                    }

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
                    waveform::forget_asking(&mut self.asking, &mut self.asking_since, |(id, _)| {
                        alive(id)
                    });
                    self.notes.retain(|(id, _), _| alive(id));
                    self.asks.retain(|(id, _)| alive(id));
                    self.note_presses
                        .borrow_mut()
                        .retain(|(id, _), _| alive(id));
                    self.titles.borrow_mut().retain(|id, _| alive(id));
                    self.take_presses.borrow_mut().retain(|id, _| alive(id));

                    if self.roll.as_ref().is_some_and(|r| !alive(&r.snippet)) {
                        self.roll = None;
                    }

                    if ctx.props().ready {
                        let before = self.pitch.len();
                        self.pitch.retain(|id, _| tracks.get(id).is_some());
                        if self.pitch.len() != before {
                            view::store_pitch(&self.pitch);
                        }
                    }

                    self.lane_presses
                        .borrow_mut()
                        .retain(|id, _| tracks.get(id).is_some());
                }

                // Out here because the lanes are no longer being read: a key
                // held as the pane shuts under it never gets its pointer
                // release, and the pitch would be left sounding.
                if shut {
                    self.release_audition();
                }

                // Ahead of `want_peaks`: a page here moves `self.start`, and
                // waveform requests and canvas rendering are both driven off
                // that for the same frame rather than a stale one.
                if self.follow {
                    self.follow_playhead();
                }

                self.want_peaks(ctx);
                self.want_notes(ctx);
                self.refit_pitch();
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
                self.store_view();

                if self.follow {
                    self.follow_playhead();
                }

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
                self.store_view();

                if self.follow {
                    self.follow_playhead();
                }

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
            Msg::RenameTake(snippet_id, name) => {
                self.global.set_snippet_name(snippet_id, &name);
                false
            }
            Msg::SetGain(track_id, gain) => {
                let Some(state) = self.track_state(track_id) else {
                    return false;
                };

                self.global
                    .set_track_state(track_id, gain, state.1, state.2);
                false
            }
            Msg::ArmRemoveTakes(arm) => {
                if self.removing_takes == arm {
                    return false;
                }

                self.removing_takes = arm;
                self.removing_from = None;
                true
            }
            Msg::ArmRemoveTake(track_id, snippet_id) => {
                if !self.selected.contains(&snippet_id) {
                    self.selected.clear();
                    self.selected.insert(snippet_id);
                }

                self.menu = None;
                self.removing_takes = true;
                self.removing_from = Some(track_id);
                true
            }
            Msg::Configure(track_id) => {
                self.menu_lane = None;
                self.open_windows.edit(ConfigTarget::Track(track_id));
                false
            }
            Msg::FixSilent(track_id, boundary) => {
                self.menu_lane = None;
                self.open_windows.edit(ConfigTarget::Track(track_id));
                ctx.link().send_message(Msg::FocusFold(boundary, 0));
                false
            }
            Msg::FocusFold(boundary, tries) => {
                if !focus_fold(boundary) && tries < FOCUS_FOLD_TRIES {
                    crate::ui::later(
                        FOCUS_FOLD_MS,
                        ctx.link()
                            .callback(move |()| Msg::FocusFold(boundary, tries + 1)),
                    );
                }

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
            Msg::LibraryDragOver(recording, track, fraction) => {
                let len = self
                    .global
                    .recordings()
                    .borrow()
                    .get(&recording)
                    .filter(|r| !r.file.is_empty() && r.frames > 0)
                    .map(|r| r.frames);
                let Some(len) = len else {
                    if self.library_drag.take().is_some() {
                        return true;
                    }
                    return false;
                };
                let next = LibraryDrag {
                    recording,
                    track,
                    at: self.frames_of(fraction),
                    len,
                };
                if self.library_drag == Some(next) {
                    return false;
                }
                self.library_drag = Some(next);
                true
            }
            Msg::LibraryDragOff => self.library_drag.take().is_some(),
            Msg::LibraryDrop(Some(recording_id), track_id, fraction) => {
                self.library_drag = None;
                let at = self.frames_of(fraction);
                self.global.place_library_take(
                    recording_id,
                    track_id,
                    at,
                    ctx.link().callback(Msg::LibraryPlaced),
                );
                true
            }
            Msg::LibraryDrop(None, _, _) => self.library_drag.take().is_some(),
            Msg::LibraryPlaced(true) => true,
            Msg::LibraryPlaced(false) => {
                self.errors.emit(Error::new(
                    Message::PlacingLibraryTake,
                    self.l10n.text("err-placing-library-take"),
                ));
                true
            }
            Msg::AddDetached => {
                self.global.add_track(None, Insertion::Unknown);
                self.picking = None;
                true
            }
            Msg::AskProject => {
                self.ask_current_project(ctx);
                false
            }
            Msg::CurrentProject(project) => {
                if self.current_project == project {
                    return false;
                }

                self.current_project = project;
                true
            }
            Msg::ProjectMenu(open) => {
                self.project_menu = open;
                true
            }
            Msg::ArmNewProject(armed) => {
                self.project_menu = false;
                self.confirm_new_project = armed;
                self.keep_layout = self.stored_keep_layout();
                true
            }
            Msg::ArmCloseProject(armed) => {
                self.project_menu = false;
                self.confirm_close_project = armed;
                true
            }
            Msg::CloseProject => {
                self.close_project(ctx);
                true
            }
            Msg::KeepLayout => {
                self.keep_layout = !self.keep_layout;
                self.global.set_config(
                    api::ConfigKey::field(api::ConfigField::KeepLayout),
                    api::Value::from(self.keep_layout),
                    api::ConfigScope::Global,
                );
                true
            }
            Msg::NewProject => {
                self.new_project(ctx);
                true
            }
            Msg::NewProjectStarted(response) => {
                self.new_project_started(ctx, response);
                true
            }
            Msg::OpenProjects(open) => {
                self.project_menu = false;
                self.opening_projects = open;
                self.importing_project = false;

                if !open {
                    self.ask_current_project(ctx);
                }

                true
            }
            Msg::EditMenu(open) => {
                self.edit_menu = open;
                true
            }
            Msg::ViewMenu(open) => {
                self.view_menu = open;
                true
            }
            Msg::SaveProject => {
                self.save_project(ctx);
                true
            }
            Msg::NameCopy(open) => {
                self.name_copy(open);
                true
            }
            Msg::SetCopyName(name) => {
                let Some(naming) = self.naming.as_mut() else {
                    return false;
                };

                let was = !naming.trim().is_empty();
                *naming = name;
                let now = !naming.trim().is_empty();

                was != now
            }
            Msg::SaveCopy => {
                self.save_project_copy(ctx);
                true
            }
            Msg::ProjectSaved(response) => {
                self.project_saved(ctx, response.project_id);
                true
            }
            Msg::ExportProjectFile => {
                self.export_project_file(ctx);
                true
            }
            Msg::ProjectFileExported(response) => {
                self.project_file_exported(response);
                true
            }
            Msg::ImportProjectFile => {
                self.project_menu = false;
                self.opening_projects = true;
                self.importing_project = true;
                true
            }
            Msg::AddOn(target) => {
                self.global.add_track(Some(target), Insertion::Unknown);
                self.picking = None;
                true
            }
            Msg::SetFold(track_id, fold) => {
                self.global.set_track_fold(track_id, fold);
                self.menu = None;
                true
            }
            Msg::Pick(picking) => {
                if picking.is_some() {
                    self.menu_lane = None;
                }

                self.picking = picking;
                true
            }
            Msg::ClearSelection => {
                let cancelled = self.note_paint.take().is_some();
                let cancelled = cancel_take(&mut self.pressed, &mut self.drag) || cancelled;
                if self.selected.is_empty() {
                    return cancelled;
                }

                self.selected.clear();
                true
            }
            Msg::PointerCancelled => {
                if self.note_paint.take().is_some() {
                    return true;
                }

                if cancel_take(&mut self.pressed, &mut self.drag) {
                    true
                } else {
                    Component::update(self, ctx, Msg::Released)
                }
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
                self.take_presses.borrow_mut().clear();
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
            Msg::CancelHead => {
                self.head_sizing = None;
                self.head_drag.take().is_some()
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

                self.store_lane_height(track_id);
                false
            }
            Msg::SizeLane(track_id, height) => {
                self.sizing = None;
                self.menu_lane = None;

                if let Some(track) = self.global.tracks().borrow_mut().get_mut(&track_id) {
                    track.height = height;
                }

                self.store_lane_height(track_id);
                true
            }
            Msg::CancelLane => {
                let Some((track_id, _, height)) = self.sizing.take() else {
                    return false;
                };

                self.global
                    .tracks()
                    .borrow_mut()
                    .get_mut(&track_id)
                    .is_some_and(|t| {
                        let moved = t.height != height;
                        t.height = height;
                        moved
                    })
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
                self.removing_from = None;

                if self.selected.is_empty() {
                    return false;
                }

                let mut snippets = self.selected.drain().collect::<Vec<_>>();
                snippets.sort_unstable();
                self.global.remove_snippets(snippets);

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
                copy,
            } => {
                let draggable = self.draggable(snippet);

                if extend && !(copy && draggable) {
                    if !self.selected.remove(&snippet) {
                        self.selected.insert(snippet);
                    }

                    return true;
                }

                let selected = self.selected.contains(&snippet);

                if !selected && !extend {
                    self.selected.clear();
                }

                self.selected.insert(snippet);

                let grab = self.frames_of(grab);

                let lane = self.lane_of(snippet).unwrap_or(0);

                self.pressed = draggable.then_some(Gesture::Take {
                    snippet,
                    grab,
                    lane,
                    extend,
                    selected,
                });
                true
            }
            Msg::PressSurface { at, y, pan } => {
                if pan {
                    self.pressed = Some(Gesture::Pan {
                        from: at,
                        start: self.start,
                    });

                    return false;
                }

                if matches!(self.tool, Tool::Paint) {
                    return self.press_paint(at, y);
                }

                self.pressed = Some(Gesture::Sweep {
                    at: self.frames_of(at),
                    y,
                });

                false
            }
            Msg::Painted(taken) => {
                if !taken {
                    self.errors.emit(Error::new(
                        Message::Painting,
                        self.l10n.text("tracks-paint-refused"),
                    ));
                }

                false
            }
            Msg::QuantizeMenu(open) => {
                if self.quantize_open == open {
                    return false;
                }

                self.quantize_open = open;
                true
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
            Msg::ToggleFollow => {
                self.follow = !self.follow;
                view::store_follow(self.follow);

                if self.follow {
                    self.follow_playhead();
                }

                true
            }
            Msg::PressEdge {
                snippet,
                right,
                grab,
            } => {
                let Some(take) = self.stretch(snippet) else {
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
                    take,
                    free: self.plays_notes(snippet),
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

                let snippets = self
                    .clipboard
                    .iter()
                    .map(|&(snippet_id, from, lane)| {
                        let to = aimed
                            .map(|aimed| {
                                column.get((aimed + lane).min(column.len().saturating_sub(1)))
                            })
                            .and_then(|id| id.copied());

                        api::CopySnippetRequest {
                            snippet_id,
                            at: playhead + from,
                            track_id: to,
                        }
                    })
                    .collect();
                self.global.copy_snippets(snippets);

                false
            }
            Msg::ArmRemoveLane(id) => {
                self.menu_lane = None;
                self.removing_lane = id;
                true
            }
            Msg::RemoveLane => {
                if let Some(id) = self.removing_lane.take() {
                    self.global.remove_track(id);
                }
                true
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

                let followed = self.follow && self.follow_playhead();

                ruler_ticks(width) != was || followed
            }
            Msg::PanAcross(fraction) => {
                Component::update(self, ctx, Msg::PanBy(fraction * self.span))
            }
            Msg::PanBy(seconds) => {
                let start = (self.start + seconds).max(0.0);

                if start == self.start {
                    return false;
                }

                self.start = start;
                self.stop_following();
                self.store_view();
                true
            }
            Msg::Moved {
                at,
                y,
                held,
                shifted,
                copying,
            } => {
                self.shifted = shifted;

                if self.note_paint.is_some() {
                    if !held {
                        return Component::update(self, ctx, Msg::Released);
                    }

                    return self.paint_drag(at);
                }

                if self.note_drag.is_some() || self.note_band.is_some() {
                    if !held {
                        return Component::update(self, ctx, Msg::Released);
                    }

                    return self.drag_notes(at, y) || self.sweep_notes(at, y);
                }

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
                        ..
                    }) => {
                        let over = self.lane_at(y);

                        let was = *self.drag.get_or_insert(Drag {
                            snippet,
                            from,
                            to: from,
                            from_lane: lane,
                            to_lane: lane,
                            restack: 0,
                            copy: copying,
                        });

                        let mut drag = Drag {
                            to,
                            to_lane: over.unwrap_or(was.to_lane),
                            restack: 0,
                            copy: copying,
                            ..was
                        };

                        self.drag = Some(drag);

                        if !copying {
                            drag.restack = self.pushed(drag, y);
                        }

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
                        take,
                        free,
                    }) => {
                        let edge = if right { take.end() } else { take.at };

                        let want = edge.saturating_add_signed(to as i64 - grab as i64);
                        let landed = self.snap_point(want, Landing::Take).unwrap_or(want);
                        let delta = landed as i64 - edge as i64;

                        self.global.resize_snippet(
                            snippet,
                            resized(right, delta, take, free),
                            false,
                        );
                        true
                    }
                    Some(Gesture::Pan { from, start }) => {
                        let start = (start - (at - from) * self.span).max(0.0);

                        if start == self.start {
                            return false;
                        }

                        self.start = start;
                        self.stop_following();
                        self.store_view();
                        true
                    }
                    Some(Gesture::Paint { lane, from, .. }) => {
                        let painting = Gesture::Paint {
                            lane,
                            from,
                            to: self.painted(at),
                        };

                        if self.pressed == Some(painting) {
                            return false;
                        }

                        self.pressed = Some(painting);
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
            Msg::Notes(key, ask, notes) => {
                if !self.asks.finish(key, &ask) {
                    return false;
                }

                let Some(notes) = notes else {
                    self.asks.forget(key);
                    return false;
                };

                self.notes.insert(key, Rc::new(notes));
                self.refit_pitch();
                true
            }
            Msg::PressNote { event, .. } | Msg::PressNoteBand { event, .. }
                if notes::in_editor(&event) && matches!(self.roll_tool, RollTool::Paint) =>
            {
                self.press_paint_note(ctx, event.unchecked_ref())
            }
            Msg::PressNote { event, .. } | Msg::PressNoteBand { event, .. }
                if !notes::in_editor(&event) && matches!(self.tool, Tool::Paint) =>
            {
                let (Some(at), Some(y)) = (
                    fraction_of(&self.ruler, &event),
                    down_of(&self.lanes, &event),
                ) else {
                    return false;
                };

                self.press_paint(at, y)
            }
            Msg::PressNote {
                snippet,
                part,
                key,
                grab,
                event,
            } => self.press_note(snippet, part, key, grab, &event),
            Msg::PressNoteBand { snippet, event } => {
                self.note_band = self.press_band(snippet, &event);
                true
            }
            Msg::OpenTakeAt(event) => self.open_take_at(ctx, &event),
            Msg::PressPaintNote(event) => self.press_paint_note(ctx, &event),
            Msg::KeyDown(pitch) => self.key_down(pitch),
            Msg::KeyUp => self.key_up(),
            Msg::SetRollTool(tool) => {
                if self.roll_tool == tool {
                    return false;
                }

                self.roll_tool = tool;
                true
            }
            Msg::Edited(key, taken) => !taken && self.edit_refused(ctx, key),
            Msg::PitchWheel {
                track_id,
                steps,
                held,
                pan,
            } => self.pitch_wheel(track_id, steps, held, pan),
            Msg::PitchStep { steps, pan } => match self.editing {
                Some(editing) => self.pitch_wheel(editing.track, steps, 0.5, pan),
                None => false,
            },
            Msg::FitPitch(track_id) => {
                self.menu_lane = None;
                self.fit_pitch(track_id)
            }
            Msg::EditNotes(track_id) => self.edit_notes(track_id),
            Msg::EditTakeNotes(snippet_id) => self.edit_take_notes(snippet_id),
            Msg::PlayTake(snippet_id) => {
                // The take's own menu (and its modal catcher) must actually
                // close here, not just stop mattering: the player it opens is
                // a window now, sitting below $layer-menu, so a catcher left
                // standing on top of it would swallow every click into it.
                self.menu = None;
                self.open_windows.play(snippet_id);
                true
            }
            Msg::AddTakeToPlaylist(snippet_id) => {
                self.menu = None;
                self.open_windows.add_to_playlist(snippet_id);
                true
            }
            Msg::RebuildPeaks(recording_id) => {
                if self.global.recording_busy(recording_id)
                    || !self.rebuilding_peaks.insert(recording_id)
                {
                    return false;
                }

                if self.rebuild_ticker.is_none() {
                    self.rebuild_ticker =
                        Some(Ticker::every(ctx, REBUILD_POLL_MS, || Msg::RebuildTick));
                }

                let link = ctx.link().clone();
                self.global.rebuild_peaks(
                    recording_id,
                    link.callback(move |response| Msg::PeaksRebuilt(recording_id, response)),
                );

                true
            }
            Msg::RebuildTick => {
                if self.rebuilding_peaks.is_empty()
                    && self.global.rebuilding_recordings().is_empty()
                {
                    self.rebuild_ticker = None;
                    return false;
                }

                self.want_peaks(ctx);
                false
            }
            Msg::RetryTick => {
                if self.retry.take_due(now_ms()) {
                    self.want_peaks(ctx);
                }

                if self.retry.is_empty() {
                    self.retry_ticker = None;
                }

                false
            }
            Msg::OperationsChanged => {
                if !self.global.rebuilding_recordings().is_empty() && self.rebuild_ticker.is_none()
                {
                    self.rebuild_ticker =
                        Some(Ticker::every(ctx, REBUILD_POLL_MS, || Msg::RebuildTick));
                }
                self.drawn.clear();
                self.want_peaks(ctx);
                true
            }
            Msg::PeaksRebuilt(recording_id, response) => {
                self.rebuilding_peaks.remove(&recording_id);
                if !self
                    .global
                    .rebuild_response_is_current(recording_id, &response)
                {
                    return true;
                }

                if self.rebuilding_peaks.is_empty()
                    && self.global.rebuilding_recordings().is_empty()
                {
                    self.rebuild_ticker = None;
                }

                if !response.rebuilt {
                    let message = self.rebuild_refusal_text(response.refusal).to_string();

                    // `Global::report_recording_problem` is also what marks
                    // the take (here and in the take player) and answers the
                    // menu's "why", so a retry that hits the identical
                    // refusal only refreshes that mark rather than writing a
                    // second, indistinguishable row to the log -- and neither
                    // does a refusal the recording last synced with, such as
                    // its file being gone.
                    if self.global.report_recording_refusal(
                        recording_id,
                        response.refusal,
                        message.clone(),
                    ) {
                        self.errors
                            .emit(Error::new(Message::RebuildingPeaks, message));
                    }

                    return true;
                }

                self.global.clear_recording_problem(recording_id);

                // Nothing about the snippet or its ask changed -- only what
                // the file holds under it -- so `want_peaks` would otherwise
                // see the same ask it already drew and skip re-asking. Forget
                // what was drawn for every part sharing this recording so it
                // re-fetches the rebuilt summary instead of the one already
                // in hand.
                let keys: Vec<_> = self
                    .global
                    .tracks()
                    .borrow()
                    .values()
                    .flat_map(|t| t.snippets.values())
                    .filter(|s| s.recording_id() == recording_id)
                    .flat_map(|s| (0..s.parts.len()).map(move |at| (s.id, at)))
                    .collect();

                for key in keys {
                    self.drawn.remove(&key);
                    self.peaks.remove(&key);
                    self.asking.remove(&key);
                    self.asking_since.remove(&key);
                    self.retried.remove(&key);
                    self.retry.forget(&key);
                }

                self.want_peaks(ctx);

                true
            }
            Msg::ShowInLibrary(recording_id) => {
                self.menu = None;
                self.open_windows.show_history(recording_id);
                true
            }
            Msg::EditorSeam(seamed) => self.editor_seam(seamed),
            Msg::Quantize => self.quantize(ctx),
            Msg::QuantizeWhat(lengths) => {
                match lengths {
                    true => self.quantize_lengths = !self.quantize_lengths,
                    false => self.quantize_starts = !self.quantize_starts,
                }

                true
            }
            Msg::RemoveNotes => {
                self.menu = None;
                self.remove_notes(ctx)
            }
            Msg::PickAllNotes => {
                self.menu = None;
                self.pick_all_notes()
            }
            Msg::NudgeVelocity(steps) => {
                self.menu = None;
                self.nudge_velocity(ctx, steps)
            }
            Msg::Undo(redo) => {
                self.global.undo(redo);
                false
            }
            Msg::DeletePressed => match self.roll.as_ref().is_some_and(|r| !r.picked.is_empty()) {
                true => Component::update(self, ctx, Msg::RemoveNotes),
                false => Component::update(self, ctx, Msg::RemoveSnippet),
            },
            Msg::Released => {
                if self.drop_paint(ctx) {
                    return true;
                }

                if self.note_drag.is_some() {
                    self.note_band = None;
                    self.note_box = None;
                    return self.drop_notes(ctx);
                }

                if self.note_band.take().is_some() {
                    self.note_box = None;
                    return true;
                }

                let pressed = self.pressed.take();
                let band = self.band.take();

                if let Some(Gesture::Paint { lane, from, to }) = pressed {
                    return self.paint(ctx, lane, from, to);
                }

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
                    if let Some(take) = self.stretch(snippet) {
                        self.global.resize_snippet(snippet, take, true);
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
                    if let Some(Gesture::Take {
                        snippet,
                        extend: true,
                        selected,
                        ..
                    }) = pressed
                    {
                        if selected {
                            self.selected.remove(&snippet);
                        }

                        return true;
                    }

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

                if delta == 0 && lanes == 0 && drag.restack == 0 {
                    return true;
                }

                let landed = {
                    let tracks = self.global.tracks().borrow();
                    let column = tracks.values().map(|t| t.id).collect::<Vec<_>>();
                    let mut landed = Vec::new();

                    for (lane, track) in tracks.values().enumerate() {
                        let to = column.get(lane.saturating_add_signed(lanes)).copied();

                        for snippet in track.snippets.values() {
                            if self.selected.contains(&snippet.id)
                                && !(drag.copy && snippet.recording)
                            {
                                landed.push((
                                    snippet.id,
                                    snippet.at.saturating_add_signed(delta),
                                    to,
                                ));
                            }
                        }
                    }

                    landed
                };

                if drag.copy {
                    self.global.copy_snippets(
                        landed
                            .into_iter()
                            .map(|(snippet_id, at, track_id)| api::CopySnippetRequest {
                                snippet_id,
                                at,
                                track_id,
                            })
                            .collect(),
                    );

                    return true;
                }

                let moves = landed
                    .into_iter()
                    .map(|(snippet_id, at, track_id)| api::MoveSnippetRequest {
                        snippet_id,
                        at,
                        track_id,
                    })
                    .collect();

                self.global.move_snippets(
                    moves,
                    (drag.restack != 0).then_some(api::ReorderSnippetRequest {
                        snippet_id: drag.snippet,
                        delta: drag.restack,
                    }),
                );

                true
            }
            Msg::Peaks(key, tail) => {
                self.asking.remove(&key);
                self.asking_since.remove(&key);

                let Some(tail) = tail else {
                    self.drawn.remove(&key);
                    let tries = self.retried.get(&key).copied().unwrap_or(0) + 1;
                    self.retried.insert(key, tries);
                    self.retry_later(ctx, key, tries);
                    return false;
                };

                // The ask this answers was forgotten while it was in flight --
                // `OperationsChanged` clears `drawn` without cancelling what is
                // already asked, and its own pass skips a key still in
                // `asking` -- so the answer may predate what changed and is
                // dropped. Nothing else is going to ask again for a take that
                // has stopped changing, so this does, or the take draws no
                // waveform until something unrelated runs a pass.
                if !self.drawn.contains_key(&key) {
                    if !self.take_rebuilding(key.0) {
                        self.want_peaks(ctx);
                    }

                    return false;
                }

                let tries = self.retried.get(&key).copied().unwrap_or(0);

                if !resolved(&tail, tries) {
                    self.drawn.remove(&key);
                    self.retried.insert(key, tries + 1);
                    self.retry_later(ctx, key, tries + 1);
                    return false;
                }

                self.retried.remove(&key);
                self.retry.forget(&key);

                let peaks = Rc::make_mut(self.peaks.entry(key).or_default());

                peaks.absorb(
                    tail.first,
                    tail.bucket,
                    tail.channels,
                    tail.origin,
                    &tail.min,
                    &tail.max,
                );

                // A rebuilding take's own ask never changes, so chaining
                // straight into another `want_peaks` pass here would ask
                // again the instant this reply lands -- as fast as the round
                // trip allows, rather than at `RebuildTick`'s pace. Leave it
                // to the next tick; every other key still gets its usual
                // immediate follow-up.
                if !self.take_rebuilding(key.0) {
                    self.want_peaks(ctx);
                }

                true
            }
            Msg::Seek(position) => {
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
            // **A window with no lanes still has to be able to make the first
            // one.** The button is the same one the list draws, anchored where
            // it stands here; the picker it opens is drawn by the timeline
            // bar, which the empty state already keeps.
            return html! {
                <div class={classes!(stack(Gap::None), class::TRACKS)} data-test="tracks">
                    {self.command_bar(ctx)}
                    {self.timeline_bar(ctx)}
                    <section
                        class={class::TRACKS_EMPTY}
                        data-test="tracks-empty"
                        style={format!("--head-width: {}px", self.head_width())}
                    >
                        <button
                            ref={self.anchor.clone()}
                            type="button"
                            class={class::TRACKS_ADD}
                            data-test="add-track"
                            title={self.l10n.text("tracks-add")}
                            onpointerdown={|e: PointerEvent| e.stop_propagation()}
                            onclick={link.callback(|_: MouseEvent| Msg::Pick(Some(Picking::Add)))}
                        >
                            <icon name="plus" />
                            <span>{self.l10n.text("tracks-add")}</span>
                        </button>
                    </section>
                </div>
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
                copying: e.ctrl_key() || e.meta_key(),
            })
        });

        let onpointerup = link.callback(|_: PointerEvent| Msg::Released);

        let onkeydown = self.surface_keys(ctx);

        html! {
            <div class={classes!(stack(Gap::None), class::TRACKS)} data-test="tracks">
                {self.prompts(ctx)}
                {self.command_bar(ctx)}
                {self.timeline_bar(ctx)}
                <section
                    class={class::TRACKS_SPLIT}
                    style={format!("--head-width: {}px", self.head_width())}
                >
                <section
                    ref={self.lanes.clone()}
                    class={classes!(
                        class::TRACKS_LANES,
                        matches!(self.tool, Tool::Cut).then_some(class::CUTTING),
                        matches!(self.tool, Tool::Paint).then_some(class::PAINTING),
                    )}
                    style={self.lanes_style()}
                    onscroll={link.callback(|_: Event| Msg::LaneScrolled)}
                    tabindex="0"
                    {onpointerdown}
                    {onpointermove}
                    {onpointerup}
                    onpointercancel={link.callback(|_: PointerEvent| Msg::PointerCancelled)}
                    onpointerleave={link.callback(|_: PointerEvent| Msg::LeftTimeline)}
                    ondblclick={link.callback(Msg::OpenTakeAt)}
                    {onkeydown}
                >
                    {self.ruler(ctx, &self.ruler, "tracks-ruler", self.wheel.clone())}
                    {lanes}
                    {self.paint_mark()}
                    <button
                        ref={self.anchor.clone()}
                        type="button"
                        class={class::TRACKS_ADD}
                        data-test="add-track"
                        title={self.l10n.text("tracks-add")}
                        onpointerdown={|e: PointerEvent| e.stop_propagation()}
                        onclick={link.callback(|_: MouseEvent| Msg::Pick(Some(Picking::Add)))}
                    >
                        <icon name="plus" />
                        <span>{self.l10n.text("tracks-add")}</span>
                    </button>
                    {self.band_mark()}
                </section>
                {self.editor(ctx)}
                </section>
            </div>
        }
    }
}

impl Tracks {
    /// Why a rebuild did not run, in plain words -- read from the take's
    /// problem mark and the log entry it wrote.
    fn rebuild_refusal_text(&self, refusal: Option<api::ActionRefusal>) -> AttrValue {
        self.l10n
            .text(match refusal {
                Some(api::ActionRefusal::Recording) => "tracks-take-rebuild-refused-recording",
                Some(api::ActionRefusal::Missing) => "tracks-take-rebuild-refused-missing",
                Some(api::ActionRefusal::Removed) => "tracks-take-recording-removed",
                Some(api::ActionRefusal::Unreadable) => "tracks-take-rebuild-refused-unreadable",
                Some(api::ActionRefusal::Busy) => "tracks-take-rebuild-refused-busy",
                Some(api::ActionRefusal::Stale) | Some(api::ActionRefusal::Failed) | None => {
                    "tracks-take-rebuild-refused-failed"
                }
            })
            .into()
    }

    /// **The presses the window answers, wherever they land in it.** They are
    /// the same in the list and in the editor pane, and Delete is why that
    /// matters: a note picked in the pane is removed by the same key as one
    /// picked in the list, and a pane that did not answer it would leave the
    /// gesture working only where the focus happened to be.
    fn surface_keys(&self, ctx: &Context<Self>) -> Callback<KeyboardEvent> {
        ctx.link().batch_callback(|e: KeyboardEvent| {
            if is_typing(e.target()) {
                return None;
            }

            match e.key().as_str() {
                "Delete" | "Backspace" => {
                    e.prevent_default();
                    Some(Msg::DeletePressed)
                }
                "a" | "A" if e.ctrl_key() || e.meta_key() => {
                    e.prevent_default();
                    Some(Msg::PickAllNotes)
                }
                "z" | "Z" if e.ctrl_key() || e.meta_key() => {
                    e.prevent_default();
                    Some(Msg::Undo(e.shift_key()))
                }
                "y" | "Y" if e.ctrl_key() || e.meta_key() => {
                    e.prevent_default();
                    Some(Msg::Undo(true))
                }
                "Home" => {
                    e.prevent_default();
                    Some(Msg::Seek(0))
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
        })
    }

    /// The graph's sample rate, or a fallback.
    fn rate(&self) -> f64 {
        let rate = self.samples.samples().borrow().sample_rate();

        if rate == 0 { 48_000.0 } else { f64::from(rate) }
    }

    /// **Where an edge of a painted stretch lands**, which is wherever a take's
    /// own edge would land: the same grid, the same takes and the same playhead.
    fn painted(&self, at: f64) -> u64 {
        let frame = self.frames_of(at);
        self.snap_point(frame, Landing::Take).unwrap_or(frame)
    }

    /// Begin painting a take out on whichever lane the press landed on.
    fn press_paint(&mut self, at: f64, y: f64) -> bool {
        let Some(lane) = self.lane_at(y) else {
            return false;
        };

        let frame = self.painted(at);

        self.pressed = Some(Gesture::Paint {
            lane,
            from: frame,
            to: frame,
        });

        true
    }

    /// Create the take at the drawn endpoints. The server rejects zero-length
    /// takes, so only a draw whose endpoints coincide needs a one-frame floor.
    fn paint(&mut self, ctx: &Context<Self>, lane: usize, from: u64, to: u64) -> bool {
        let Some(track_id) = self
            .global
            .tracks()
            .borrow()
            .values()
            .nth(lane)
            .map(|t| t.id)
        else {
            return true;
        };

        let at = from.min(to);
        let len = from.abs_diff(to).max(1);

        self.global.draw_take(
            track_id,
            at,
            len,
            Vec::new(),
            ctx.link().callback(Msg::Painted),
        );

        true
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

    /// A moment as the window is currently reading time.
    fn reading(&self, seconds: f64) -> String {
        match self.global.tracks_config().tempo {
            Some(tempo) => tempo.label(seconds),
            None => timecode(seconds),
        }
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

    /// Write a lane's height, as drawn, back to its track.
    fn store_lane_height(&self, track_id: TrackId) {
        let height = self.lane_height(track_id);

        self.global.set_track_config(
            track_id,
            api::ConfigField::Height.key(),
            api::Value::i64(i64::from(height)),
        );
    }

    /// Remember where the view is looking, so a reload lands back on it.
    fn store_view(&self) {
        view::store(self.span, self.start);
    }

    fn picker(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let Some(picking) = self.picking else {
            return Html::default();
        };

        let ports = self.global.ports().borrow();

        let Picking::Add = picking;

        let detached = html! {
            <menu-group>
                <sockel::MenuItem
                    testid="track-pick-none"
                    onclick={link.callback(|_: MouseEvent| Msg::AddDetached)}
                >
                    {self.l10n.text("tracks-source-none")}
                </sockel::MenuItem>
            </menu-group>
        };

        let section = |heading: AttrValue, strips: Vec<(TrackTarget, String)>| -> Html {
            if strips.is_empty() {
                return Html::default();
            }

            let entries = strips
                .into_iter()
                .map(|(target, name)| {
                    let onclick = link.callback(move |_: MouseEvent| Msg::AddOn(target));

                    let key = name.clone();

                    html! {
                        <MenuItem
                            {key}
                            test="track-pick"
                            {onclick}
                        >
                            {self.strip_swatch(Some(target))}
                            <span class={class::FILL}>{name}</span>
                        </MenuItem>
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
            self.l10n.text("tracks-source-inputs").into(),
            of_direction(api::Direction::Input),
        );

        let outputs = section(
            self.l10n.text("tracks-source-outputs").into(),
            of_direction(api::Direction::Output),
        );

        let buses = section(
            self.l10n.text("tracks-source-buses").into(),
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
                prompt={self.l10n.text("tracks-add")}
                anchor={self.anchor.clone()}
                on_close={link.callback(|()| Msg::Pick(None))}
            >
                {detached}
                {inputs}
                {outputs}
                {buses}
            </ContextMenu>
        }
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
        strip_source_name(&self.global, &self.l10n, Some(target))
    }
}

/// The strip a track taps, named -- or what to call a track that taps
/// nothing. Shared by the lane view, the library's used-by column and the
/// track's own name field, so none of them can drift from the others.
pub(crate) fn strip_source_name(
    global: &Global,
    l10n: &Phrases,
    target: Option<TrackTarget>,
) -> String {
    let Some(target) = target else {
        return l10n.text("tracks-source-none").to_string();
    };

    match target {
        TrackTarget::Port { id } => global
            .ports()
            .borrow()
            .get(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| l10n.text("tracks-source-missing").to_string()),
        TrackTarget::Bus { id } => global
            .buses()
            .borrow()
            .get(&id)
            .map(|b| b.name.clone())
            .unwrap_or_else(|| l10n.text("tracks-source-missing").to_string()),
    }
}

/// What a track is called: its own name, or the strip it taps.
pub(crate) fn track_name(global: &Global, l10n: &Phrases, track: &Track) -> String {
    if !track.name.is_empty() {
        return track.name.clone();
    }

    strip_source_name(global, l10n, track.target)
}

/// How much of the timeline is on screen, said in whichever unit reads.
fn span_label(span: f64) -> String {
    const MINUTE: f64 = 60.0;
    const HOUR: f64 = 60.0 * MINUTE;
    const DAY: f64 = 24.0 * HOUR;

    if span < MINUTE {
        format!("{span:.1}s")
    } else if span < 10.0 * MINUTE {
        format!("{:.1}m", span / MINUTE)
    } else if span < HOUR {
        format!("{:.0}m", span / MINUTE)
    } else if span < 10.0 * HOUR {
        format!("{:.1}h", span / HOUR)
    } else if span < DAY {
        format!("{:.0}h", span / HOUR)
    } else if span < 10.0 * DAY {
        format!("{:.1}d", span / DAY)
    } else {
        format!("{:.0}d", span / DAY)
    }
}

/// Where in an element a pointer or a drop landed, as a fraction across it.
fn down_of(track: &NodeRef, event: &MouseEvent) -> Option<f64> {
    let element = track.cast::<web_sys::Element>()?;
    let rect = element.get_bounding_client_rect();

    Some(f64::from(event.client_y()) - rect.top() + f64::from(element.scroll_top()))
}

/// **The deepest element the pointer is over.** A press inside the lanes takes
/// the pointer captive, so the click that follows one is delivered to the lanes
/// rather than to what the pointer is actually on, and the event's own target
/// answers a question nobody asked.
fn element_at(event: &MouseEvent) -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .element_from_point(event.client_x() as f32, event.client_y() as f32)
}

pub(crate) fn fraction_of(track: &NodeRef, event: &MouseEvent) -> Option<f64> {
    let element = track.cast::<web_sys::Element>()?;
    let rect = element.get_bounding_client_rect();

    if rect.width() <= 0.0 {
        return None;
    }

    Some(((f64::from(event.client_x()) - rect.left()) / rect.width()).clamp(0.0, 1.0))
}

/// Where a native drag landed across the timeline ruler.
fn fraction_of_drag(track: &NodeRef, event: &DragEvent) -> Option<f64> {
    let element = track.cast::<web_sys::Element>()?;
    let rect = element.get_bounding_client_rect();
    (rect.width() > 0.0)
        .then(|| ((f64::from(event.client_x()) - rect.left()) / rect.width()).clamp(0.0, 1.0))
}

/// A take move/restack is preview-only until released. Resize and fade
/// gestures have their own live updates and keep their existing release path.
fn cancel_take(pressed: &mut Option<Gesture>, drag: &mut Option<Drag>) -> bool {
    if !matches!(pressed, Some(Gesture::Take { .. })) && drag.is_none() {
        return false;
    }
    *pressed = None;
    *drag = None;
    true
}

#[cfg(test)]
mod tests {
    use super::timecode;

    #[test]
    fn cancelling_a_take_discards_move_and_restack_but_not_a_resize() {
        use super::{Drag, Gesture, cancel_take};
        let snippet = api::SnippetId::new(1);
        let mut pressed = Some(Gesture::Take {
            snippet,
            grab: 10,
            lane: 0,
            extend: false,
            selected: true,
        });
        let mut drag = Some(Drag {
            snippet,
            from: 10,
            to: 30,
            from_lane: 0,
            to_lane: 1,
            restack: 2,
            copy: false,
        });
        assert!(cancel_take(&mut pressed, &mut drag));
        assert!(pressed.is_none() && drag.is_none());
        assert!(!cancel_take(&mut pressed, &mut drag));

        pressed = Some(Gesture::Edge {
            snippet,
            right: true,
            grab: 0,
            take: super::Stretch {
                at: 0,
                lead: 0,
                offset: 0,
                len: 100,
            },
            free: false,
        });
        assert!(!cancel_take(&mut pressed, &mut drag));
        assert!(matches!(pressed, Some(Gesture::Edge { .. })));
    }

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

    /// **An answer the desk could not make is not an answer** -- it is retried,
    /// not trusted, short of the retry cap. This is D2's chain: a desk with no
    /// tracks directory yet answers a well-formed ask with no samples, and a
    /// lane that took that for the take's own answer drew flat for ever.
    #[test]
    fn an_unanswered_ask_is_retried_up_to_the_cap() {
        use super::{MAX_EMPTY_RETRIES, PeaksTail, resolved};

        let unanswered = PeaksTail {
            first: 0,
            bucket: 64,
            channels: 0,
            origin: 0,
            min: Vec::new(),
            max: Vec::new(),
            answered: false,
        };

        for tries in 0..MAX_EMPTY_RETRIES {
            assert!(
                !resolved(&unanswered, tries),
                "try {tries} trusted an answer the desk never made"
            );
        }

        assert!(
            resolved(&unanswered, MAX_EMPTY_RETRIES),
            "the cap was reached and the answer is still not trusted"
        );
    }

    /// **A take really can have nothing to show.** An answer the desk *made* is
    /// the take's own answer whether or not it carries samples - it is silent
    /// there, or the summary resolved at a coarser bucket than the ask - and
    /// asking again would ask the same question forever.
    #[test]
    fn an_answer_the_desk_made_is_trusted_at_once() {
        use super::{PeaksTail, resolved};

        let silent = PeaksTail {
            first: 0,
            bucket: 64,
            channels: 1,
            origin: 0,
            min: Vec::new(),
            max: Vec::new(),
            answered: true,
        };

        assert!(
            resolved(&silent, 0),
            "a stretch the take is silent over was retried instead of drawn"
        );

        let coarser = PeaksTail {
            bucket: 128,
            ..silent.clone()
        };

        assert!(resolved(&coarser, 0));

        let with_samples = PeaksTail {
            min: vec![0.0],
            max: vec![0.0],
            ..silent
        };

        assert!(resolved(&with_samples, 0));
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
        use super::{Stretch, resized};

        let take = Stretch {
            at: 1_000,
            lead: 0,
            offset: 500,
            len: 1_000,
        };

        let now = resized(false, 200, take, true);
        assert_eq!(now.at, 1_200, "the take now begins later");
        assert_eq!(
            now.offset, 700,
            "further into the recording, by the same amount"
        );
        assert_eq!(now.len, 800, "and is shorter, which is the whole point");
        assert_eq!(now.end(), take.end(), "the far edge did not move");

        let now = resized(false, -300, take, true);
        assert_eq!(
            (now.at, now.lead, now.offset, now.len),
            (700, 0, 200, 1_300)
        );
        assert_eq!(now.end(), take.end(), "and still the far edge did not move");

        let now = resized(true, 400, take, true);
        assert_eq!(
            (now.at, now.lead, now.offset, now.len),
            (1_000, 0, 500, 1_400)
        );

        let now = resized(true, -9_000, take, true);
        assert_eq!(
            (now.at, now.offset),
            (1_000, 500),
            "the near edge never moves"
        );
        assert_eq!(now.len, 1, "and a take is never pulled inside out");
    }

    /// **Growing a take leftwards walks into the recording first, and carries
    /// on past it.** There may be material before the take's first frame, and
    /// revealing it is what the drag means while there is any; once the take
    /// begins at the recording's own first frame there is nothing further in,
    /// and what the drag asks for after that is empty stretch in front.
    ///
    /// The three numbers a take was kept in could not say that - `at` and
    /// `offset` moved together, so a take could not begin before its material
    /// - which is why the take carries where its material sits inside it.
    #[test]
    fn a_take_grows_past_the_front_of_its_material() {
        use super::{Stretch, resized};

        let take = Stretch {
            at: 1_000,
            lead: 0,
            offset: 500,
            len: 1_000,
        };

        let now = resized(false, -900, take, true);
        assert_eq!(now.at, 100, "the take begins where the drag put it");
        assert_eq!(now.offset, 0, "at the recording's own first frame");
        assert_eq!(now.lead, 400, "and the rest of the drag is empty stretch");
        assert_eq!(
            now.len, 1_500,
            "which is not material, so the material grew by 500"
        );
        assert_eq!(now.span(), 1_900, "the take is as long as the drag asked");
        assert_eq!(now.end(), take.end(), "and the far edge did not move");

        assert_eq!(
            resized(false, -1_000, take, true).at,
            0,
            "a take never begins before the transport does"
        );

        // **A take of audio stops where its material does.** There are no
        // samples in front of the recording to play, so the head is held at
        // them the way the tail is held to the end.
        let held = resized(false, -900, take, false);
        assert_eq!(
            held.at, 500,
            "the head stopped at the recording's first frame"
        );
        assert_eq!(
            (held.lead, held.offset),
            (0, 0),
            "with nothing in front of it"
        );
        assert_eq!(held.len, 1_500, "and the whole recording behind it");
        assert_eq!(held.end(), take.end(), "the far edge did not move");
    }

    /// **And shrinking it takes the empty stretch back before the material**,
    /// which is the same gesture read backwards: what was last added is what
    /// is first taken away, so a drag out and back leaves the take it started
    /// as.
    #[test]
    fn shrinking_a_grown_take_eats_the_empty_stretch_first() {
        use super::{Stretch, resized};

        let take = Stretch {
            at: 1_000,
            lead: 400,
            offset: 0,
            len: 1_500,
        };

        let now = resized(false, 250, take, true);
        assert_eq!(
            (now.at, now.lead),
            (1_250, 150),
            "the empty stretch gave way"
        );
        assert_eq!(
            (now.offset, now.len),
            (0, 1_500),
            "and the material was not touched at all"
        );

        let now = resized(false, 900, take, true);
        assert_eq!(now.lead, 0, "the empty stretch is gone");
        assert_eq!(
            (now.offset, now.len),
            (500, 1_000),
            "and only then does the head walk into the material"
        );
        assert_eq!(now.at, 1_900, "and the head is where the drag put it");
        assert_eq!(now.end(), take.end(), "the far edge never moved");

        assert_eq!(
            resized(false, 250, resized(false, -250, take, true), true),
            take,
            "out and back leaves the take it started as"
        );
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

        assert_eq!(ruler_ticks(60.0), 1, "one stretch where two would overlap");
        assert_eq!(ruler_ticks(200.0), 2);
        assert_eq!(ruler_ticks(400.0), 4);
        assert_eq!(ruler_ticks(4_000.0), MAX_TICKS, "never more than ten");

        let mut was = 0;

        for width in (1..4_000).step_by(7) {
            let count = ruler_ticks(f64::from(width));
            assert!(count >= was, "{count} at {width}, after {was}");
            was = count;
        }
    }

    /// **A span reads in whichever unit is closest to it**, all the way out to
    /// the days a week-wide [`MAX_SPAN`] can reach.
    #[test]
    fn a_span_reads_in_the_unit_that_fits_it() {
        use super::span_label;

        assert_eq!(span_label(5.0), "5.0s");
        assert_eq!(span_label(59.9), "59.9s");
        assert_eq!(span_label(60.0), "1.0m");
        assert_eq!(span_label(300.0), "5.0m");
        assert_eq!(span_label(600.0), "10m");
        assert_eq!(span_label(900.0), "15m");
        assert_eq!(span_label(3_600.0), "1.0h");
        assert_eq!(span_label(14_400.0), "4.0h");
        assert_eq!(span_label(36_000.0), "10h");
        assert_eq!(span_label(86_400.0), "1.0d");
        assert_eq!(span_label(604_800.0), "7.0d");
        assert_eq!(span_label(864_000.0), "10d");
    }

    /// **The rows a lane stacks its takes into.**
    #[test]
    fn takes_that_overlap_get_a_row_each() {
        use api::{RecordingId, SnippetId};

        use super::lane::stack;
        use super::placed_at;
        use crate::state::Snippet;

        let take = |id: u64, at: u64, len: u64, ord: u32| Snippet {
            id: SnippetId::new(id),
            at,
            ord,
            recording: false,
            muted: false,
            parts: vec![api::parts::whole(RecordingId::new(1), 0, len)],
            name: String::new(),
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
